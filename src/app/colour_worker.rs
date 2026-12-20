use super::{ColourSettings, Rendered, fractal};
use eframe::egui;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

type BlendSource = Option<(Arc<Rendered>, f32, ColourSettings)>;
struct Job {
    cached: Option<Vec<u8>>,
    vision: super::library::Vision,
    fade: BlendSource,
    image: Arc<Rendered>,
    colours: ColourSettings,
    time: Option<f64>,
}

pub(super) struct Frame {
    pub generation: u64,
    pub time: Option<f64>,
    pub preview: bool,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    pub colours: ColourSettings,
    pub first_colours: Option<ColourSettings>,
}

impl Frame {
    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        crate::encode_png(
            std::fs::File::create(path)?,
            &self.rgba,
            self.size[0] as u32,
            self.size[1] as u32,
        )
    }
}

pub(super) struct ColourWorker {
    send: mpsc::Sender<Job>,
    receive: mpsc::Receiver<(Frame, egui::ColorImage, Duration, super::library::Vision)>,
    pub busy: bool,
}

impl ColourWorker {
    pub fn new(context: &egui::Context) -> Self {
        let (send, jobs) = mpsc::channel::<Job>();
        let (results, receive) = mpsc::channel();
        let context = context.clone();
        std::thread::Builder::new()
            .name("fractal-colour".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    let start = Instant::now();
                    let image = job.image;
                    let mut rgba = job
                        .cached
                        .unwrap_or_else(|| fractal::colourise(&image, &job.colours));
                    let first_colours = job.fade.map(|(first, weight, colours)| {
                        let pixels = fractal::colourise(&first, &colours);
                        crate::video::blend(&mut rgba, &pixels, weight);
                        colours
                    });
                    let pixels = job.vision.display([image.width, image.height], &rgba);
                    let frame = Frame {
                        colours: job.colours,
                        first_colours,
                        time: job.time,
                        generation: image.generation,
                        preview: image.preview,
                        size: [image.width, image.height],
                        rgba,
                    };
                    if results
                        .send((frame, pixels, image.elapsed + start.elapsed(), job.vision))
                        .is_err()
                    {
                        break;
                    }
                    context.request_repaint();
                }
            })
            .expect("could not start the colour worker");
        Self {
            send,
            receive,
            busy: false,
        }
    }

    // One in-flight job. Studio keeps only the latest pending palette and geometry.
    pub fn submit(
        &mut self,
        image: Arc<Rendered>,
        colours: ColourSettings,
        vision: super::library::Vision,
        time: Option<f64>,
        fade: BlendSource,
        cached: Option<Vec<u8>>,
    ) {
        self.busy = self
            .send
            .send(Job {
                cached,
                vision,
                fade,
                image,
                colours,
                time,
            })
            .is_ok();
    }

    pub fn poll(&mut self) -> Option<(Frame, egui::ColorImage, Duration, super::library::Vision)> {
        let result = self.receive.try_recv().ok()?;
        self.busy = false;
        Some(result)
    }
}
