mod budget;
use crate::fixed::Fixed;
use crate::formula::{Formula, Scratch};
pub use budget::{SAMPLE_BYTES, STRIP_BYTES, sample_usage};
use num_complex::Complex64 as Complex;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const BASE_SPAN: f64 = 3.2;
pub const MAX_ZOOM: f64 = 200.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backend {
    #[default]
    Cpu,
    Gpu,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub lens: crate::cinema::Lens,
    pub re: Fixed,
    pub im: Fixed,
    /// log10 of the magnification relative to the initial viewport height.
    pub zoom: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            lens: Default::default(),
            re: Fixed::parse("-0.5").unwrap(),
            im: Fixed::zero(),
            zoom: 0.0,
        }
    }
}

impl View {
    pub fn with_camera(mut self, camera: &crate::cinema::Camera) -> Self {
        self.lens = camera.lens(None);
        self
    }
    pub fn span(&self) -> f64 {
        BASE_SPAN * 10_f64.powf(-self.zoom)
    }

    pub fn translate(&mut self, re: f64, im: f64) -> bool {
        if !re.is_finite() || !im.is_finite() {
            return false;
        }
        self.shift(&Fixed::from_f64(re), &Fixed::from_f64(im))
    }

    pub fn shift(&mut self, dx: &Fixed, dy: &Fixed) -> bool {
        let re = self.re.add(dx);
        let im = self.im.add(dy);
        if re.to_f64().abs() >= 1_000_000. || im.to_f64().abs() >= 1_000_000. {
            return false;
        }
        self.re = re;
        self.im = im;
        true
    }

    pub fn zoom_at(&mut self, new_zoom: f64, x_from_center: f64, y_from_center: f64) {
        let old_span = self.span();
        if ![new_zoom, x_from_center, y_from_center]
            .iter()
            .all(|v| v.is_finite())
        {
            return;
        }
        let next = new_zoom.clamp(0., MAX_ZOOM);
        let span = BASE_SPAN * 10_f64.powf(-next);
        let shift = |x: f64| Fixed::from_f64(x * old_span).sub(&Fixed::from_f64(x * span));
        if self.shift(&shift(x_from_center), &shift(y_from_center)) {
            self.zoom = next;
        }
    }

    pub fn interpolate(&self, other: &Self, amount: f64) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        Self {
            lens: self.lens,
            re: self.re.interpolate(&other.re, amount),
            im: self.im.interpolate(&other.im, amount),
            zoom: self.zoom + (other.zoom - self.zoom) * amount,
        }
    }
}

#[derive(Clone)]
pub struct RenderRequest {
    /// Keep the camera independent of rounded timeline preview dimensions.
    pub camera_aspect: Option<f64>,
    pub generation: u64,
    pub view: View,
    pub formula: Option<Formula>,
    pub width: usize,
    pub height: usize,
    pub max_iterations: u32,
    /// Samples per axis. The total is `samples * samples`.
    pub samples: usize,
}

pub const PRECISION_ERROR: &str = "Adjacent pixels overlap in this formula even at CPU precision. Reduce zoom, remove large intermediate offsets or use a camera-relative expression such as (c - 999999).";

impl RenderRequest {
    pub fn x_scale(&self) -> f64 {
        self.camera_aspect.map_or(1., |aspect| {
            aspect * self.height as f64 / self.width.max(1) as f64
        })
    }
    pub(crate) fn sample_spacing(&self) -> f64 {
        self.view.span() * self.view.lens.spacing() * self.x_scale().min(1.)
            / (self.height.max(1) * self.samples.max(1)) as f64
    }
    fn needs_relative(&self) -> bool {
        let extent = self.view.re.to_f64().abs().max(self.view.im.to_f64().abs());
        self.formula.as_ref().is_some_and(|f| {
            (!f.spatially_constant() && self.sample_spacing() < 2. * f64::EPSILON * extent)
                || f.loses_offset_at(
                    &self.view,
                    self.sample_spacing(),
                    f64::EPSILON,
                    self.max_iterations,
                )
        })
    }

    pub fn check_precision(&self) -> Result<(), String> {
        if self
            .formula
            .as_ref()
            .is_some_and(|f| f.spatially_constant() && self.needs_relative())
        {
            return Err("A large intermediate offset hides the recurrence at CPU precision. Rescale the formula.".into());
        }
        if self.needs_relative()
            && self
                .formula
                .as_ref()
                .and_then(|f| f.relative_to(&self.view, self.sample_spacing()))
                .is_none_or(|f| {
                    f.loses_offset(self.sample_spacing(), f64::EPSILON, self.max_iterations)
                })
        {
            return Err(PRECISION_ERROR.into());
        }
        Ok(())
    }
}

pub struct Rendered {
    pub generation: u64,
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub values: Vec<f32>,
    pub(crate) allocation: Option<budget::Permit<'static>>,
    pub preview: bool,
    pub elapsed: Duration,
    pub renderer: String,
}

pub fn render_on(
    backend: Backend,
    request: &RenderRequest,
    current: &AtomicU64,
    preview: bool,
) -> Option<Rendered> {
    RowRenderer::new(backend, request, current).render(0..request.height.max(1), preview)
}

// A request borrows one immutable view. Its reference cannot leak into
// another frame, animation key, camera or crossfade source.
pub struct RowRenderer<'a> {
    backend: Backend,
    request: &'a RenderRequest,
    current: &'a AtomicU64,
    orbit: std::sync::OnceLock<Option<Vec<Complex>>>,
}

pub fn strip_height(width: usize, samples: usize) -> usize {
    (STRIP_BYTES / (4 * width.max(1) * samples.max(1).pow(2))).clamp(1, 256)
}

impl<'a> RowRenderer<'a> {
    pub fn new(backend: Backend, request: &'a RenderRequest, current: &'a AtomicU64) -> Self {
        Self {
            backend,
            request,
            current,
            orbit: std::sync::OnceLock::new(),
        }
    }

    pub fn render(&self, rows: std::ops::Range<usize>, preview: bool) -> Option<Rendered> {
        let request = self.request;
        if rows.is_empty() || rows.end > request.height.max(1) {
            return None;
        }
        let bytes = rows
            .len()
            .checked_mul(request.width.max(1))?
            .checked_mul(request.samples.max(1).checked_pow(2)?)?
            .checked_mul(4)?;
        let permit = budget::acquire(bytes, self.current, request.generation)?;
        let mut image = self.rows(rows, preview)?;
        image.allocation = Some(permit);
        Some(image)
    }

    // One permit covers the assembled sample field and one scratch tile.
    // Keep a single orbit and global coordinates across all out-of-order tiles.
    pub(crate) fn prioritised(
        &self,
        tiles: &[std::ops::Range<usize>],
        mut ready: impl FnMut(usize, &Rendered),
    ) -> Option<Rendered> {
        let r = self.request;
        let stride = r.width * r.samples * r.samples;
        let max = tiles.iter().map(|t| t.len()).max()?;
        let permit = budget::acquire((r.height + max) * stride * 4, self.current, r.generation)?;
        let start = Instant::now();
        let mut values = vec![0.; r.height * stride];
        let mut renderer = String::new();
        for tile in tiles {
            if self.current.load(Ordering::Relaxed) != r.generation {
                return None;
            }
            let part = self.rows(tile.clone(), false)?;
            if renderer.is_empty() || part.renderer.starts_with("CPU") {
                renderer.clone_from(&part.renderer);
            }
            values[tile.start * stride..tile.end * stride].copy_from_slice(&part.values);
            ready(tile.start, &part);
        }
        Some(Rendered {
            generation: r.generation,
            width: r.width,
            height: r.height,
            samples: r.samples,
            values,
            allocation: Some(permit),
            preview: false,
            elapsed: start.elapsed(),
            renderer,
        })
    }
    fn rows(&self, rows: std::ops::Range<usize>, preview: bool) -> Option<Rendered> {
        let request = self.request;
        let cpu = || cpu_rows(request, self.current, preview, rows.clone(), &self.orbit);
        // A uniform recurrence needs one scalar evaluation per strip.
        if request
            .formula
            .as_ref()
            .is_some_and(Formula::spatially_constant)
        {
            return cpu();
        }
        let image = if self.backend == Backend::Gpu {
            match crate::gpu::render_rows(request, self.current, preview, rows.clone()) {
                Ok(image) => image?,
                Err(reason) => {
                    let mut image = cpu()?;
                    image.renderer = format!("{} ({reason})", image.renderer);
                    image
                }
            }
        } else {
            cpu()?
        };
        Some(image)
    }
}

fn reference_orbit(
    view: &View,
    max_iterations: u32,
    generation: u64,
    current: &AtomicU64,
) -> Option<Vec<Complex>> {
    let mut re = Fixed::zero();
    let mut im = Fixed::zero();
    let mut orbit = Vec::with_capacity(max_iterations as usize + 1);
    orbit.push(Complex::default());
    for n in 0..max_iterations {
        if n & 63 == 0 && current.load(Ordering::Relaxed) != generation {
            return None;
        }
        let next_re = re.mul(&re).sub(&im.mul(&im)).add(&view.re);
        let next_im = re.mul(&im).twice().add(&view.im);
        re = next_re;
        im = next_im;
        let point = Complex {
            re: re.to_f64(),
            im: im.to_f64(),
        };
        orbit.push(point);
        // Keep a little orbit beyond the usual escape circle; pixels that are
        // still bounded can then rebase to the beginning if necessary.
        if point.re * point.re + point.im * point.im > 256.0 {
            break;
        }
    }
    Some(orbit)
}

fn smooth_escape(n: u32, magnitude_squared: f64) -> f32 {
    let magnitude = magnitude_squared.sqrt();
    (n as f64 + 1.0 - magnitude.ln().log2()).max(0.0) as f32
}

fn direct(re: f64, im: f64, max: u32, generation: u64, current: &AtomicU64) -> f32 {
    // Exact analytic rejection for the main cardioid and period-two bulb.
    let q = (re - 0.25) * (re - 0.25) + im * im;
    if q * (q + re - 0.25) <= 0.25 * im * im || (re + 1.0).powi(2) + im * im <= 0.0625 {
        return -1.0;
    }
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    for n in 0..max {
        if n & 255 == 0 && current.load(Ordering::Relaxed) != generation {
            return -1.0;
        }
        let next_x = x * x - y * y + re;
        y = 2.0 * x * y + im;
        x = next_x;
        let squared = x * x + y * y;
        if squared > 256.0 {
            return smooth_escape(n + 1, squared);
        }
    }
    -1.0
}

fn perturb(dc: Complex, orbit: &[Complex], max: u32, generation: u64, current: &AtomicU64) -> f32 {
    let mut delta = Complex::default();
    let mut index = 0_usize;
    for n in 0..=max {
        if n & 255 == 0 && current.load(Ordering::Relaxed) != generation {
            return -1.0;
        }
        let mut reference = orbit[index];
        let z = Complex {
            re: reference.re + delta.re,
            im: reference.im + delta.im,
        };
        let squared = z.re * z.re + z.im * z.im;
        if squared > 256.0 {
            return smooth_escape(n, squared);
        }

        if n == max {
            break;
        }

        // `hypot` avoids underflow when offsets are around 1e-178, where
        // comparing their squared magnitudes would silently compare zeros.
        if index + 1 >= orbit.len() || z.re.hypot(z.im) < delta.re.hypot(delta.im) {
            delta = z;
            index = 0;
            reference = orbit[0];
        }
        let next_re = (2.0 * reference.re + delta.re) * delta.re
            - (2.0 * reference.im + delta.im) * delta.im
            + dc.re;
        let next_im = (2.0 * reference.re + delta.re) * delta.im
            + (2.0 * reference.im + delta.im) * delta.re
            + dc.im;
        delta = Complex {
            re: next_re,
            im: next_im,
        };
        index += 1;
    }
    -1.0
}

#[cfg(test)]
pub fn render(request: &RenderRequest, current: &AtomicU64, preview: bool) -> Option<Rendered> {
    render_on(Backend::Cpu, request, current, preview)
}

// Bound the entire transformed viewport, including every sub-sample. Use
// independent upper bounds in the cardioid inequality and leave a margin
// for floating point conversion. Uncertain views take the normal path.
fn interior_view(request: &RenderRequest) -> bool {
    let view = &request.view;
    let [a, b, c, d] = view.lens.0.map(f64::abs);
    let half = view.span() * 0.5;
    let aspect = request
        .camera_aspect
        .unwrap_or(request.width as f64 / request.height.max(1) as f64);
    let dx = half * (a * aspect + b) + 1e-12;
    let dy = half * (c * aspect + d) + 1e-12;
    let x = view.re.to_f64();
    let y = view.im.to_f64().abs();
    let ymax2 = (y + dy).powi(2);
    if ((x + 1.).abs() + dx).powi(2) + ymax2 < 0.0625 - 1e-12 {
        return true;
    }
    let qmax = ((x - 0.25).abs() + dx).powi(2) + ymax2;
    let kmax = qmax + x + dx - 0.25;
    kmax < -1e-12 || qmax * kmax.max(0.) + 1e-12 < 0.25 * (y - dy).max(0.).powi(2)
}

fn cpu_rows(
    request: &RenderRequest,
    current: &AtomicU64,
    preview: bool,
    rows: std::ops::Range<usize>,
    cache: &std::sync::OnceLock<Option<Vec<Complex>>>,
) -> Option<Rendered> {
    if current.load(Ordering::Relaxed) != request.generation {
        return None;
    }
    let start = Instant::now();
    let width = request.width.max(1);
    let height = request.height.max(1);
    let samples = request.samples.max(1);
    let per_pixel = samples * samples;
    let sample_count = width * rows.len() * per_pixel;
    if let Some(f) = request.formula.as_ref().filter(|f| f.spatially_constant()) {
        let value = f.escape(
            Complex::ZERO,
            request.max_iterations,
            request.generation,
            current,
            &mut Scratch::default(),
        );
        if current.load(Ordering::Relaxed) != request.generation {
            return None;
        }
        let values = vec![value; sample_count];
        return (current.load(Ordering::Relaxed) == request.generation).then(|| Rendered {
            allocation: None,
            generation: request.generation,
            width,
            height: rows.len(),
            samples,
            values,
            preview,
            elapsed: start.elapsed(),
            renderer: "CPU · uniform formula · double precision".into(),
        });
    }
    let x_scale = request.x_scale();
    let span = request.view.span();
    let deep = request.formula.is_none() && request.view.zoom >= 9.0;
    let mut values = vec![-1.0_f32; sample_count];
    if deep && interior_view(request) {
        return (current.load(Ordering::Relaxed) == request.generation).then(|| Rendered {
            allocation: None,
            generation: request.generation,
            width,
            height: rows.len(),
            samples,
            values,
            preview,
            elapsed: start.elapsed(),
            renderer: "CPU · analytic interior".into(),
        });
    }
    let orbit = if deep {
        Some(
            cache
                .get_or_init(|| {
                    reference_orbit(
                        &request.view,
                        request.max_iterations,
                        request.generation,
                        current,
                    )
                })
                .as_deref()?,
        )
    } else {
        None
    };
    let relative = if request.needs_relative() {
        Some(
            request
                .formula
                .as_ref()?
                .relative_to(&request.view, request.sample_spacing())
                .filter(|f| {
                    !f.loses_offset(
                        request.sample_spacing(),
                        f64::EPSILON,
                        request.max_iterations,
                    )
                })?,
        )
    } else {
        None
    };
    let formula = relative.as_ref().or(request.formula.as_ref());
    let (center_re, center_im) = if relative.is_some() {
        (0., 0.)
    } else {
        (request.view.re.to_f64(), request.view.im.to_f64())
    };
    values
        .par_chunks_mut(width * per_pixel)
        .enumerate()
        .for_each_init(Scratch::default, |scratch, (y, row)| {
            if current.load(Ordering::Relaxed) != request.generation {
                return;
            }
            for x in 0..width {
                if x & 31 == 0 && current.load(Ordering::Relaxed) != request.generation {
                    return;
                }
                for sy in 0..samples {
                    for sx in 0..samples {
                        let px = x as f64 + (sx as f64 + 0.5) / samples as f64;
                        let py = (rows.start + y) as f64 + (sy as f64 + 0.5) / samples as f64;
                        let dc = Complex {
                            re: (px - width as f64 * 0.5) / height as f64 * span * x_scale,
                            im: (height as f64 * 0.5 - py) / height as f64 * span,
                        };
                        let [a, b] = request.view.lens.map(dc.re, dc.im);
                        let dc = Complex::new(a, b);
                        row[x * per_pixel + sy * samples + sx] = match (formula, orbit) {
                            (Some(formula), _) => formula.escape(
                                Complex::new(center_re + dc.re, center_im + dc.im),
                                request.max_iterations,
                                request.generation,
                                current,
                                scratch,
                            ),
                            (None, Some(reference)) => perturb(
                                dc,
                                reference,
                                request.max_iterations,
                                request.generation,
                                current,
                            ),
                            (None, None) => direct(
                                center_re + dc.re,
                                center_im + dc.im,
                                request.max_iterations,
                                request.generation,
                                current,
                            ),
                        };
                    }
                }
            }
        });
    if current.load(Ordering::Relaxed) != request.generation {
        return None;
    }
    Some(Rendered {
        allocation: None,
        generation: request.generation,
        width,
        height: rows.len(),
        samples,
        values,
        preview,
        elapsed: start.elapsed(),
        renderer: if relative.is_some() {
            "CPU · camera-relative double precision"
        } else if deep {
            "CPU · fixed-point reference"
        } else {
            "CPU · double precision"
        }
        .into(),
    })
}

mod palettes;
pub use palettes::Palette;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColourSettings {
    #[serde(default, skip_serializing_if = "crate::cinema::unchanged")]
    pub camera: crate::cinema::Camera,
    #[serde(default, skip_serializing_if = "crate::cinema::unchanged")]
    pub effects: crate::cinema::Effects,
    pub palette: Palette,
    pub phase: f32,
    pub density: f32,
    pub brightness: f32,
    pub interior: [u8; 3],
    pub custom: Vec<[u8; 3]>,
}

impl ColourSettings {
    pub fn has_motion(&self) -> bool {
        self.camera.animate
            || !self.camera.keys.is_empty()
            || !self.effects.keys.is_empty()
            || (self.effects.enabled && [5, 8, 9].iter().any(|&i| self.effects.base()[i] > 0.))
    }
}
impl Default for ColourSettings {
    fn default() -> Self {
        Self {
            camera: Default::default(),
            effects: Default::default(),
            palette: Palette::Ember,
            phase: 0.0,
            density: 1.0,
            brightness: 1.0,
            interior: [5, 6, 14],
            custom: Palette::Ember.preset_stops().to_vec(),
        }
    }
}

/// Map every sub-sample to colour before averaging, so edges remain accurate.
pub fn colourise(rendered: &Rendered, colours: &ColourSettings) -> Vec<u8> {
    colourise_rows(rendered, colours, 0, rendered.height)
}
pub fn colourise_rows(
    rendered: &Rendered,
    colours: &ColourSettings,
    top: usize,
    height: usize,
) -> Vec<u8> {
    let n = rendered.samples * rendered.samples;
    let stops = colours.palette.stops(&colours.custom);
    let mut rgba = vec![0_u8; rendered.width * rendered.height * 4];
    rgba.par_chunks_mut(4)
        .zip(rendered.values.par_chunks(n))
        .for_each(|(pixel, values)| {
            let mut sum = [0.0_f32; 3];
            for &value in values {
                let rgb = if value < 0.0 || !value.is_finite() {
                    colours.interior.map(|channel| channel as f32)
                } else {
                    let t = value * colours.density * 0.025 + colours.phase;
                    palettes::sample(stops, t)
                };
                for channel in 0..3 {
                    sum[channel] += (rgb[channel] * colours.brightness).clamp(0.0, 255.0);
                }
            }
            for channel in 0..3 {
                pixel[channel] = (sum[channel] / n as f32).round() as u8;
            }
            pixel[3] = 255;
        });
    colours
        .effects
        .apply(&mut rgba, rendered.width, height, top);
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_deep_iteration_and_immediate_escape_are_coloured() {
        let generation = AtomicU64::new(1);
        let view = View {
            re: Fixed::parse("0.25961").unwrap(),
            zoom: 9.0,
            ..Default::default()
        };
        let orbit = reference_orbit(&view, 32, 1, &generation).unwrap();
        let score = perturb(Complex::ZERO, &orbit, 32, 1, &generation);
        assert!(score > 0.0);
        assert_eq!(score, direct(view.re.to_f64(), 0.0, 32, 1, &generation));
        assert!(direct(100.0, 0.0, 32, 1, &generation) >= 0.0);
    }

    fn fixed_escape(re: Fixed, im: Fixed, max: u32) -> Option<u32> {
        let (mut x, mut y) = (Fixed::zero(), Fixed::zero());
        for n in 1..=max {
            let nx = x.mul(&x).sub(&y.mul(&y)).add(&re);
            let ny = x.mul(&y).twice().add(&im);
            x = nx;
            y = ny;
            if x.to_f64().hypot(y.to_f64()) > 16.0 {
                return Some(n);
            }
        }
        None
    }

    #[test]
    fn perturbation_agrees_with_fixed_point_far_beyond_f64_precision() {
        let current = AtomicU64::new(1);
        let view = View {
            lens: Default::default(),
            re: Fixed::parse("-2").unwrap(),
            im: Fixed::zero(),
            zoom: 180.0,
        };
        let orbit = reference_orbit(&view, 400, 1, &current).unwrap();
        for offset in [-1e-100, 1e-100, -1e-180, 1e-180] {
            let exact = fixed_escape(view.re.add(&Fixed::from_f64(offset)), view.im.clone(), 400);
            let got = perturb(
                Complex {
                    re: offset,
                    im: 0.0,
                },
                &orbit,
                400,
                1,
                &current,
            );
            assert_eq!(
                got >= 0.0,
                exact.is_some(),
                "offset {offset:e}, value {got}"
            );
            if let Some(n) = exact {
                assert!(
                    (got - n as f32).abs() < 2.0,
                    "offset {offset:e}: {got} vs {n}"
                );
            }
        }
    }

    #[test]
    fn cursor_zoom_preserves_the_point_beneath_the_pointer() {
        let mut view = View::default();
        let (x, y) = (0.37, -0.21);
        let before_re = view.re.to_f64() + x * view.span();
        let before_im = view.im.to_f64() + y * view.span();
        view.zoom_at(3.5, x, y);
        assert!((view.re.to_f64() + x * view.span() - before_re).abs() < 1e-14);
        assert!((view.im.to_f64() + y * view.span() - before_im).abs() < 1e-14);
    }

    #[test]
    fn cancelled_render_does_not_publish() {
        let request = RenderRequest {
            camera_aspect: None,
            generation: 1,
            view: View::default(),
            formula: None,
            width: 32,
            height: 32,
            max_iterations: 100,
            samples: 1,
        };
        assert!(render(&request, &AtomicU64::new(2), false).is_none());
    }

    #[test]
    fn upstream_deep_sample_produces_non_uniform_detail() {
        let request = RenderRequest {
            camera_aspect: None,
            generation: 1,
            view: crate::app::deep_preset(),
            formula: None,
            width: 32,
            height: 24,
            max_iterations: 30_000,
            samples: 1,
        };
        let image = render(&request, &AtomicU64::new(1), false).unwrap();
        let escaped: Vec<f32> = image.values.into_iter().filter(|v| *v >= 0.0).collect();
        assert!(
            escaped.len() > 500,
            "deep preset should not be a blank image"
        );
        let min = escaped.iter().copied().reduce(f32::min).unwrap();
        let max = escaped.iter().copied().reduce(f32::max).unwrap();
        assert!(
            max - min > 100.0,
            "deep preset should contain visible variation"
        );
    }

    #[test]
    fn supersampling_averages_colours_not_iteration_counts() {
        let frame = Rendered {
            allocation: None,
            generation: 1,
            width: 1,
            height: 1,
            samples: 2,
            values: vec![2.0, 8.0, 22.0, -1.0],
            preview: false,
            elapsed: Duration::ZERO,
            renderer: "CPU".into(),
        };
        let colours = ColourSettings::default();
        let actual = colourise(&frame, &colours);
        let mut totals = [0_u32; 3];
        for value in &frame.values {
            let single = Rendered {
                samples: 1,
                values: vec![*value],
                ..frame_for_test()
            };
            let rgb = colourise(&single, &colours);
            for i in 0..3 {
                totals[i] += rgb[i] as u32;
            }
        }
        for i in 0..3 {
            assert!((actual[i] as i32 - (totals[i] as f32 / 4.0).round() as i32).abs() <= 1);
        }
    }

    #[test]
    fn custom_palette_and_interior_colour_reach_the_output() {
        let frame = Rendered {
            allocation: None,
            generation: 1,
            width: 2,
            height: 1,
            samples: 1,
            values: vec![0.0, -1.0],
            preview: false,
            elapsed: Duration::ZERO,
            renderer: "CPU".into(),
        };
        let colours = ColourSettings {
            palette: Palette::Custom,
            phase: 0.25,
            brightness: 0.5,
            interior: [20, 40, 60],
            custom: vec![[200, 0, 0], [0, 0, 200]],
            ..Default::default()
        };
        let pixels = colourise(&frame, &colours);
        assert_eq!(&pixels[..4], &[50, 0, 50, 255]);
        assert_eq!(&pixels[4..], &[10, 20, 30, 255]);
    }

    #[test]
    fn deep_strips_share_one_reference_and_respect_cancellation() {
        let generation = AtomicU64::new(1);
        let req = RenderRequest {
            camera_aspect: None,
            width: 12,
            height: 15,
            samples: 1,
            generation: 1,
            view: View {
                // A boundary point forces a reference orbit even when a
                // wholly interior frame can now be returned immediately.
                re: Fixed::parse("-0.75").unwrap(),
                zoom: 80.,
                ..View::default()
            },
            formula: None,
            max_iterations: 200,
        };
        let renderer = RowRenderer::new(Backend::Cpu, &req, &generation);
        let mut parts = renderer.render(0..7, false).unwrap().values;
        let first = renderer.orbit.get().unwrap().as_ref().unwrap().as_ptr();
        parts.extend(renderer.render(7..15, false).unwrap().values);
        assert_eq!(
            first,
            renderer.orbit.get().unwrap().as_ref().unwrap().as_ptr()
        );
        assert_eq!(parts, render(&req, &generation, false).unwrap().values);
        generation.store(2, Ordering::Relaxed);
        assert!(renderer.render(7..15, false).is_none());
    }

    fn frame_for_test() -> Rendered {
        Rendered {
            allocation: None,
            generation: 1,
            width: 1,
            height: 1,
            samples: 1,
            values: vec![],
            preview: false,
            elapsed: Duration::ZERO,
            renderer: "CPU".into(),
        }
    }
}

#[test]
fn deep_interior_culling_keeps_boundary_and_rotated_wide_views() {
    let mut request = RenderRequest {
        generation: 1,
        width: 128,
        height: 72,
        samples: 2,
        max_iterations: 100,
        formula: None,
        view: View {
            zoom: 9.,
            ..Default::default()
        },
        camera_aspect: None,
    };
    for re in ["-0.5", "-1.0"] {
        request.view.re = Fixed::parse(re).unwrap();
        assert!(interior_view(&request));
        let r = render(&request, &AtomicU64::new(1), false).unwrap();
        assert!(r.renderer.contains("analytic interior"));
        assert!(r.values.iter().all(|v| *v == -1.));
    }
    for re in ["-1.25", "-0.75", "0.25", "0.251"] {
        request.view.re = Fixed::parse(re).unwrap();
        assert!(!interior_view(&request));
    }
    request.view.re = Fixed::parse("-1.249999").unwrap();
    assert!(interior_view(&request));
    request.view.lens = crate::cinema::Camera::projection([40., 35., 0.5]);
    request.camera_aspect = Some(4000.);
    assert!(!interior_view(&request));
}
