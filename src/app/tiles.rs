use super::*;
use std::ops::Range;
use std::sync::{Mutex, atomic::AtomicUsize};
#[derive(Clone)]
struct Cache {
    generation: u64,
    colours: ColourSettings,
    vision: library::Vision,
    pixels: Arc<Mutex<Option<Vec<u8>>>>,
}
impl Cache {
    fn matches(&self, generation: u64, colours: &ColourSettings, vision: library::Vision) -> bool {
        self.generation == generation && self.colours == *colours && self.vision == vision
    }
}

struct Tile {
    generation: u64,
    top: usize,
    height: usize,
    pixels: egui::ColorImage,
}
pub(super) struct CanvasTiles {
    ctx: egui::Context,
    tx: mpsc::SyncSender<Tile>,
    rx: mpsc::Receiver<Tile>,
    pending: Arc<AtomicUsize>,
    cache: Option<Cache>,
    visible: Vec<(f32, f32, TextureHandle)>,
    generation: u64,
}
#[derive(Clone)]
pub(super) struct Plan {
    ctx: egui::Context,
    tx: mpsc::SyncSender<Tile>,
    rows: Vec<Range<usize>>,
    pending: Arc<AtomicUsize>,
    cache: Cache,
}

// Full-width tiles preserve horizontal effect kernels. Rank them by colour
// detail in the last visible image. Centre first on an empty or flat view.
fn order(height: usize, step: usize, previous: Option<&colour_worker::Frame>) -> Vec<Range<usize>> {
    let mut tiles: Vec<_> = (0..height)
        .step_by(step)
        .map(|top| top..(top + step).min(height))
        .collect();
    tiles.sort_by_cached_key(|tile| {
        let mid = tile.start + tile.len() / 2;
        let mut contrast = 0u32;
        if let Some(frame) = previous {
            let [w, h] = frame.size;
            for i in 0..6 {
                let y = (tile.start + i * tile.len() / 6) * h / height;
                let row = &frame.rgba[y * w * 4..(y + 1) * w * 4];
                for x in (1..w).step_by((w / 256).max(1)) {
                    for c in 0..3 {
                        contrast += u32::from(row[x * 4 + c].abs_diff(row[x * 4 + c - 4]));
                    }
                }
            }
        }
        (std::cmp::Reverse(contrast), mid.abs_diff(height / 2))
    });
    tiles
}
impl CanvasTiles {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = mpsc::sync_channel(3);
        Self {
            ctx: ctx.clone(),
            tx,
            rx,
            pending: Arc::new(AtomicUsize::new(0)),
            cache: None,
            visible: vec![],
            generation: 0,
        }
    }
    pub fn take_rgba(
        &self,
        generation: u64,
        colours: &ColourSettings,
        vision: library::Vision,
    ) -> Option<Vec<u8>> {
        let cache = self
            .cache
            .as_ref()
            .filter(|c| c.matches(generation, colours, vision))?;
        cache.pixels.lock().ok()?.take()
    }
    pub fn plan(
        &mut self,
        r: &RenderRequest,
        previous: Option<&colour_worker::Frame>,
        colours: ColourSettings,
        vision: library::Vision,
    ) -> Plan {
        let step = fractal::strip_height(r.width, r.samples)
            .min(r.height.div_ceil(8))
            .max(1);
        let cache = Cache {
            generation: r.generation,
            colours,
            vision,
            pixels: Default::default(),
        };
        self.cache = Some(cache.clone());
        Plan {
            ctx: self.ctx.clone(),
            tx: self.tx.clone(),
            rows: order(r.height, step, previous),
            pending: self.pending.clone(),
            cache,
        }
    }
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        generation: u64,
        complete: bool,
        colours: &ColourSettings,
        vision: library::Vision,
    ) {
        let complete = complete
            || self
                .cache
                .as_ref()
                .is_none_or(|c| !c.matches(generation, colours, vision));
        if complete {
            self.cache = None;
        }
        if complete || self.generation != generation {
            self.visible.clear();
            self.generation = generation;
        }
        while let Ok(tile) = self.rx.try_recv() {
            self.pending.fetch_sub(1, Ordering::Relaxed);
            if complete || tile.generation != generation {
                continue;
            }
            let bottom = tile.top + tile.pixels.resolution()[1];
            let tex = ui
                .ctx()
                .load_texture("Sharp tile", tile.pixels, TextureOptions::LINEAR);
            self.visible.push((
                tile.top as f32 / tile.height as f32,
                bottom as f32 / tile.height as f32,
                tex,
            ));
        }
        for (start, end, tex) in &self.visible {
            let area = egui::Rect::from_x_y_ranges(
                rect.x_range(),
                egui::lerp(rect.y_range(), *start)..=egui::lerp(rect.y_range(), *end),
            );
            ui.painter().with_clip_rect(rect).image(
                tex.id(),
                area,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }
}
impl Plan {
    pub fn render(
        &self,
        backend: Backend,
        request: &RenderRequest,
        current: &AtomicU64,
    ) -> Option<Rendered> {
        // Every strip contributes once to the final exportable RGBA buffer.
        // When the UI falls behind, skip the extra display conversion entirely.
        let mut whole = vec![0; 4 * request.width * request.height];
        let image = fractal::RowRenderer::new(backend, request, current).prioritised(
            &self.rows,
            |top, part| {
                if current.load(Ordering::Relaxed) != request.generation {
                    return;
                }
                let rgba = fractal::colourise_rows(part, &self.cache.colours, top, request.height);
                let offset = 4 * top * part.width;
                whole[offset..offset + rgba.len()].copy_from_slice(&rgba);
                if self.pending.load(Ordering::Relaxed) >= 3 {
                    return;
                }
                self.pending.fetch_add(1, Ordering::Relaxed);
                let pixels = self.cache.vision.display([part.width, part.height], &rgba);
                if self
                    .tx
                    .try_send(Tile {
                        generation: request.generation,
                        top,
                        height: request.height,
                        pixels,
                    })
                    .is_ok()
                {
                    self.ctx.request_repaint();
                } else {
                    self.pending.fetch_sub(1, Ordering::Relaxed);
                }
            },
        )?;
        if let Ok(mut cache) = self.cache.pixels.lock() {
            *cache = Some(whole);
        }
        Some(image)
    }
}

#[test]
fn sharp_tiles_prioritise_detail_and_reassemble_exactly() {
    let mut frame = colour_worker::Frame {
        generation: 1,
        preview: false,
        time: None,
        size: [80, 60],
        rgba: vec![0; 80 * 60 * 4],
        colours: Default::default(),
        first_colours: None,
    };
    for y in 40..50 {
        for x in (1..80).step_by(2) {
            frame.rgba[4 * (y * 80 + x)] = 255;
        }
    }
    let tiles = order(60, 10, Some(&frame));
    assert_eq!(tiles[0], 40..50);
    let req = RenderRequest {
        generation: 1,
        view: View::default(),
        formula: None,
        width: 80,
        height: 60,
        max_iterations: 64,
        samples: 2,
        camera_aspect: None,
    };
    let g = AtomicU64::new(1);
    let renderer = fractal::RowRenderer::new(Backend::Cpu, &req, &g);
    let full = renderer.render(0..60, false).unwrap();
    let mut rendered = vec![];
    let tiled = renderer
        .prioritised(&tiles, |y, _| rendered.push(y))
        .unwrap();
    assert_eq!(rendered[0], 40);
    assert_eq!(full.values, tiled.values);
    assert!(
        renderer
            .prioritised(&tiles, |_, _| g.store(2, Ordering::Relaxed))
            .is_none()
    );
}

#[test]
fn cached_full_frame_is_exact_even_when_the_ui_queue_fills() {
    let ctx = egui::Context::default();
    let mut tiles = CanvasTiles::new(&ctx);
    let r = RenderRequest {
        generation: 1,
        width: 180,
        height: 98,
        samples: 2,
        max_iterations: 80,
        view: Default::default(),
        camera_aspect: None,
        formula: None,
    };
    let mut colours = ColourSettings::default();
    colours.effects.enabled = true;
    colours.effects.levels[2] = 0.42;
    let plan = tiles.plan(&r, None, colours.clone(), library::Vision::Normal);
    let full = plan.render(Backend::Cpu, &r, &AtomicU64::new(1)).unwrap();
    assert!(
        tiles
            .take_rgba(1, &colours, library::Vision::Grey)
            .is_none()
    );
    assert!(
        tiles
            .take_rgba(2, &colours, library::Vision::Normal)
            .is_none()
    );
    assert_eq!(
        tiles
            .take_rgba(1, &colours, library::Vision::Normal)
            .unwrap(),
        fractal::colourise(&full, &colours)
    );
}
