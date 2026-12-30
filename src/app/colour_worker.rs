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

type Output = (Frame, egui::ColorImage, Duration, super::library::Vision);

pub(super) struct ColourWorker {
    context: egui::Context,
    send: mpsc::Sender<Job>,
    receive: mpsc::Receiver<Output>,
    pub busy: bool,
}

impl ColourWorker {
    pub fn new(context: &egui::Context) -> Self {
        Self::start(context).expect("could not start the colour worker")
    }

    fn start(context: &egui::Context) -> std::io::Result<Self> {
        let (send, jobs) = mpsc::channel::<Job>();
        let (results, receive) = mpsc::channel();
        let repaint = context.clone();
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
                    repaint.request_repaint();
                }
            })?;
        Ok(Self {
            context: context.clone(),
            send,
            receive,
            busy: false,
        })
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
    ) -> std::io::Result<()> {
        let job = Job {
            cached,
            vision,
            fade,
            image,
            colours,
            time,
        };
        if let Err(mpsc::SendError(job)) = self.send.send(job) {
            // A failed send returns the unconsumed job. Retry it exactly once.
            *self = Self::start(&self.context)?;
            self.send
                .send(job)
                .map_err(|_| std::io::Error::other("colour worker stopped"))?;
        }
        self.busy = true;
        Ok(())
    }

    pub fn poll(&mut self) -> Result<Option<Output>, mpsc::TryRecvError> {
        if !self.busy {
            return Ok(None);
        }
        match self.receive.try_recv() {
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            result => {
                self.busy = false;
                result.map(Some)
            }
        }
    }
}

#[test]
fn disconnected_worker_releases_busy_and_accepts_next_frame() {
    let (send, jobs) = mpsc::channel();
    let (results, receive) = mpsc::channel();
    let mut worker = ColourWorker {
        context: egui::Context::default(),
        send,
        receive,
        busy: true,
    };
    assert!(matches!(worker.poll(), Ok(None)));
    assert!(worker.busy);
    drop(jobs);
    drop(results);
    assert!(matches!(
        worker.poll(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    assert!(!worker.busy);

    let image = Arc::new(Rendered {
        generation: 42,
        width: 1,
        height: 1,
        samples: 1,
        values: vec![0.],
        allocation: None,
        preview: false,
        elapsed: Duration::ZERO,
        renderer: String::new(),
    });
    worker
        .submit(
            image,
            ColourSettings::default(),
            Default::default(),
            None,
            None,
            Some(vec![0, 0, 0, 255]),
        )
        .unwrap();
    let (frame, ..) = worker.receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(frame.generation, 42);
}
