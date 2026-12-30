//! Single-precision compute renderer for ordinary zooms. The CPU owns deep zooms.

use crate::fractal::{RenderRequest, Rendered};
use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const WORKGROUP: u32 = 64;
const NATIVE_SHADER: &str = "
const NATIVE: bool = true;
fn initial(c: vec2<f32>, z: vec2<f32>, previous: vec2<f32>, iteration: u32) -> vec2<f32> {
    return vec2<f32>(0.0);
}
fn next_value(c: vec2<f32>, z: vec2<f32>, previous: vec2<f32>, iteration: u32) -> vec2<f32> {
    return cmul(z, z) + c;
}";

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Config {
    shape: [u32; 4],
    space: [f32; 4],
    lens: [f32; 4],
    chunk: [u32; 4],
    parameters: crate::formula::Uniforms,
}

struct ComputeDevice {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    failed: Arc<AtomicBool>,
    pipelines: Mutex<VecDeque<(String, wgpu::ComputePipeline)>>,
}

impl ComputeDevice {
    fn open() -> Result<Self, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|error| format!("GPU unavailable: {error}"))?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err("no hardware compute adapter".into());
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Fractal compute"),
            ..Default::default()
        }))
        .map_err(|error| format!("GPU device unavailable: {error}"))?;
        let failed = Arc::new(AtomicBool::new(false));
        let device_lost = Arc::clone(&failed);
        device.set_device_lost_callback(move |_, reason| {
            eprintln!("Fractal compute device lost: {reason}");
            device_lost.store(true, Ordering::Relaxed);
        });
        let device_failed = Arc::clone(&failed);
        device.on_uncaptured_error(Arc::new(move |error| {
            eprintln!("Fractal compute error: {error}");
            device_failed.store(true, Ordering::Relaxed);
        }));
        Ok(Self {
            device,
            queue,
            name: info.name,
            failed,
            pipelines: Mutex::new(VecDeque::new()),
        })
    }

    fn pipeline(&self, program: &str) -> Result<wgpu::ComputePipeline, String> {
        let mut pipelines = self.pipelines.lock().map_err(|e| e.to_string())?;
        if let Some((_, pipeline)) = pipelines.iter().find(|(source, _)| source == program) {
            return Ok(pipeline.clone());
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let source = format!("{}\n{program}", include_str!("fractal.wgsl"));
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Fractal iteration"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let pipeline = self
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Fractal iteration"),
                layout: None,
                module: &shader,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        if let Some(error) = pollster::block_on(scope.pop()) {
            eprintln!("Fractal shader validation: {error}");
            return Err("formula shader could not compile".into());
        }
        if pipelines.len() == 16 {
            pipelines.pop_front();
        }
        pipelines.push_back((program.to_owned(), pipeline.clone()));
        Ok(pipeline)
    }

    fn buffer(&self, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    }
}

static GPU: OnceLock<Result<ComputeDevice, String>> = OnceLock::new();

#[cfg(test)]
pub fn render(
    request: &RenderRequest,
    current: &AtomicU64,
    preview: bool,
) -> Result<Option<Rendered>, String> {
    render_rows(request, current, preview, 0..request.height.max(1))
}

pub fn render_rows(
    request: &RenderRequest,
    current: &AtomicU64,
    preview: bool,
    rows: std::ops::Range<usize>,
) -> Result<Option<Rendered>, String> {
    dispatch(request, current, preview, false, rows)
}

// Exercise one workgroup at the actual output scale. The samples are discarded.
pub fn probe(request: &RenderRequest, current: &AtomicU64) -> String {
    if request
        .formula
        .as_ref()
        .is_some_and(|f| f.spatially_constant())
    {
        return "CPU · uniform formula · double precision".into();
    }
    match dispatch(request, current, true, true, 0..1) {
        Ok(Some(tile)) => tile.renderer,
        Ok(None) => "Cancelled".into(),
        Err(reason) => format!("CPU fallback ({reason})"),
    }
}

pub const MAX_ITERATIONS: u32 = 8192;

// Solve the single-precision spacing guard for log10 zoom at this centre.
// The horizontal extent contributes to the largest representable coordinate.
pub fn zoom_limit(view: &crate::fractal::View, width: usize, height: usize, samples: usize) -> f64 {
    let largest = view.re.to_f64().abs().max(view.im.to_f64().abs()).max(1.);
    let margin = 2.0 * f64::from(f32::EPSILON) * samples.max(1) as f64;
    let [a, b, c, d] = view.lens.0;
    let extent = (a.abs().max(c.abs()) * width.max(1) as f64
        + b.abs().max(d.abs()) * height.max(1) as f64)
        * 0.5;
    let span = crate::fractal::BASE_SPAN
        * (view.lens.spacing() - margin * extent.max(width.max(1) as f64));
    (span.max(0.) / (margin * height.max(1) as f64 * largest)).log10()
}

fn sample_count(
    width: usize,
    height: usize,
    samples: usize,
    rows: &std::ops::Range<usize>,
) -> Result<u32, &'static str> {
    if rows.is_empty() || rows.end > height {
        return Err("invalid GPU row range");
    }
    if u32::try_from(height).is_err() {
        return Err("image height exceeds the GPU range");
    }
    width
        .checked_mul(rows.len())
        .and_then(|n| n.checked_mul(samples))
        .and_then(|n| n.checked_mul(samples))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("too many samples for GPU")
}

fn dispatch(
    request: &RenderRequest,
    current: &AtomicU64,
    preview: bool,
    probe: bool,
    rows: std::ops::Range<usize>,
) -> Result<Option<Rendered>, String> {
    let started = Instant::now();
    let cancelled = || current.load(Ordering::Relaxed) != request.generation;
    if cancelled() {
        return Ok(None);
    }
    let (width, height, samples) = (
        request.width.max(1),
        request.height.max(1),
        request.samples.max(1),
    );
    let total = sample_count(width, height, samples, &rows)?;
    let centre = [request.view.re.to_f64(), request.view.im.to_f64()];
    let span = request.view.span();
    if request.view.zoom > zoom_limit(&request.view, width, height, samples) {
        return Err("zoom needs higher precision".into());
    }
    if request.max_iterations > MAX_ITERATIONS {
        return Err("iteration limit exceeds the GPU range".into());
    }
    let (program, parameters, radius, ops) = match &request.formula {
        Some(formula)
            if formula.loses_offset_at(
                &request.view,
                request.sample_spacing(),
                f64::from(f32::EPSILON),
                request.max_iterations,
            ) =>
        {
            return Err("intermediate formula offset needs double precision".into());
        }
        Some(formula) => formula.gpu_program()?,
        None => (NATIVE_SHADER, [[0.0; 4]; 64], 256.0, 1),
    };
    let gpu = GPU
        .get_or_init(ComputeDevice::open)
        .as_ref()
        .map_err(Clone::clone)?;
    if cancelled() {
        return Ok(None);
    }
    if gpu.failed.load(Ordering::Relaxed) {
        return Err("compute device is unavailable".into());
    }
    let pipeline = gpu.pipeline(program)?;
    // Pipeline compilation or waiting on the shared cache may outlive a preview.
    if cancelled() {
        return Ok(None);
    }
    let total = if probe { total.min(WORKGROUP) } else { total };
    // Bound kernel work so cancellation can be checked between readbacks.
    let weight = 1 + ops as u32 / 6;
    let initial = (24_000_000 / request.max_iterations.max(1) / weight).clamp(512, 262_144);
    // Bound worst-case work separately for arbitrary shader programs.
    let capacity = (initial * if request.formula.is_some() { 2 } else { 8 })
        .min(262_144)
        .min(total);
    let mut batch = initial.min(capacity);
    let bytes = u64::from(capacity) * 4;
    let output = gpu.buffer(
        bytes,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let readbacks: [_; 2] = std::array::from_fn(|_| {
        gpu.buffer(
            bytes,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        )
    });
    let uniform = gpu.buffer(
        std::mem::size_of::<Config>() as u64,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let bindings = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut config = Config {
        shape: [
            width as u32,
            height as u32,
            samples as u32,
            request.max_iterations,
        ],
        space: [centre[0] as f32, centre[1] as f32, span as f32, radius],
        lens: request.view.lens.0.map(|v| v as f32),
        chunk: [0; 4],
        parameters,
    };
    if cancelled() {
        return Ok(None);
    }
    let mut values = Vec::with_capacity(total as usize);
    // Queue ordering guarantees uniform write -> dispatch -> staging copy.
    // Map one staging buffer while the next dispatch is running. Keep at
    // most two outstanding batches, including when a generation is cancelled.
    let mut pending = VecDeque::new();
    let mut first = 0;
    let mut slot = 0;
    while first < total || !pending.is_empty() {
        if first < total {
            let issued = Instant::now();
            let readback = &readbacks[slot];
            if cancelled() {
                return Ok(None);
            }
            let count = (total - first).min(batch);
            config.chunk = [
                first,
                count,
                rows.start as u32,
                (request.x_scale() as f32).to_bits(),
            ];
            gpu.queue
                .write_buffer(&uniform, 0, bytemuck::bytes_of(&config));
            let mut commands = gpu.device.create_command_encoder(&Default::default());
            {
                let mut pass = commands.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(count.div_ceil(WORKGROUP), 1, 1);
            }
            let used = u64::from(count) * 4;
            commands.copy_buffer_to_buffer(&output, 0, readback, 0, used);
            let submitted = gpu.queue.submit([commands.finish()]);
            let slice = readback.slice(..used);
            let (send, receive) = mpsc::sync_channel(1);
            slice.map_async(wgpu::MapMode::Read, move |status| {
                let _ = send.send(status);
            });
            pending.push_back((slot, used, submitted, receive, issued, count));
            first += count;
            slot = 1 - slot;
            if pending.len() < 2 && first < total {
                continue;
            }
        }
        let (index, used, submitted, receive, issued, count) = pending.pop_front().unwrap();
        let readback = &readbacks[index];
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submitted),
                timeout: Some(Duration::from_secs(10)),
            })
            .map_err(|e| format!("GPU readback failed: {e}"))?;
        receive
            .recv_timeout(Duration::from_secs(1))
            .map_err(|_| "GPU readback callback timed out".to_owned())?
            .map_err(|e| format!("GPU readback failed: {e}"))?;
        let mapped = readback
            .slice(..used)
            .get_mapped_range()
            .map_err(|e| format!("GPU mapping failed: {e}"))?;
        values.extend_from_slice(bytemuck::cast_slice(&mapped));
        drop(mapped);
        readback.unmap();
        if cancelled() {
            return Ok(None);
        }
        let latency = issued.elapsed();
        if latency > Duration::from_millis(18) {
            batch = (batch / 2).max(256).min(capacity);
        } else if latency < Duration::from_millis(6) && count == batch {
            batch = (batch * 2).min(capacity);
        }
    }
    if cancelled() {
        return Ok(None);
    }
    Ok(Some(Rendered {
        allocation: None,
        generation: request.generation,
        width: if probe { total as usize } else { width },
        height: if probe { 1 } else { rows.len() },
        samples: if probe { 1 } else { samples },
        values,
        preview,
        elapsed: started.elapsed(),
        renderer: format!("GPU · {} · single precision", gpu.name),
    }))
}

#[test]
fn gpu_sample_count_checks_row_bounds_and_overflow() {
    assert_eq!(sample_count(7680, 4320, 8, &(4318..4320)), Ok(983_040));
    assert!(sample_count(1, 1, 1, &(0..0)).is_err());
    assert!(sample_count(1, 1, 1, &(0..2)).is_err());
    assert!(sample_count(usize::MAX, 2, 1, &(0..2)).is_err());
    assert!(sample_count(1, 1, usize::MAX, &(0..1)).is_err());
    assert!(sample_count(65536, 65536, 1, &(0..65536)).is_err());
}

#[test]
fn cancelled_gpu_request_skips_validation_and_device_setup() {
    let request = RenderRequest {
        generation: 1,
        width: usize::MAX,
        height: 2,
        samples: 2,
        max_iterations: 20,
        view: Default::default(),
        camera_aspect: None,
        formula: None,
    };
    let stale = AtomicU64::new(2);
    assert!(render(&request, &stale, true).unwrap().is_none());
    assert_eq!(probe(&request, &stale), "Cancelled");
}

#[test]
fn zoom_warning_matches_float_spacing_at_each_sample_size() {
    let mut view = crate::fractal::View::default();
    for x in [0., 1.25, 1200.] {
        view.re = crate::fixed::Fixed::from_f64(x);
        for samples in [1, 2, 8] {
            let threshold = zoom_limit(&view, 1920, 1080, samples);
            for step in [-1e-7, 1e-7] {
                view.zoom = threshold + step;
                let span = view.span();
                let spacing = span / (1080. * samples as f64);
                let largest = x.max(1.) + span * 1920. / 1080.;
                assert_eq!(spacing < largest * f64::from(f32::EPSILON) * 2., step > 0.);
            }
        }
    }
}

#[test]
#[ignore = "requires compute hardware"]
fn pipelined_batches_match_independent_rows() {
    let current = AtomicU64::new(1);
    let mut custom = crate::formula::JULIA.settings();
    let program = custom.compile().unwrap();
    for formula in [None, Some(custom.snapshot(&program))] {
        let request = RenderRequest {
            generation: 1,
            width: 797,
            height: 401,
            samples: 1,
            max_iterations: 601,
            view: Default::default(),
            camera_aspect: None,
            formula,
        };
        let full = render(&request, &current, false).unwrap().unwrap();
        for range in [0..13, 197..211, 392..401] {
            let tile = render_rows(&request, &current, false, range.clone())
                .unwrap()
                .unwrap();
            assert_eq!(
                &full.values[range.start * request.width..range.end * request.width],
                tile.values.as_slice()
            );
        }
        assert!(
            render(&request, &AtomicU64::new(2), false)
                .unwrap()
                .is_none()
        );
    }
}
