use super::VideoOptions;
use crate::timeline::MAX_SECONDS;

#[derive(Clone, Copy)]
pub struct FrameSample {
    pub source: u32,
    pub position: crate::timeline::Position,
    pub blend: f32,
}
impl FrameSample {
    pub fn transition(self) -> bool {
        self.blend > 0. && self.blend < 1.
    }
}
impl VideoOptions {
    pub fn sample(&self, index: u32) -> FrameSample {
        let timing = self.timing();
        let source = self.repeats().source(timing, index);
        let blend = self.blend_weight(source);
        let position = timing.position(if blend == 1. { 0 } else { source });
        FrameSample {
            source,
            position,
            blend,
        }
    }
    pub fn stretch_target(&self, seconds: f64) -> Self {
        let mut next = self.clone();
        if seconds > self.output_seconds() {
            next.fit_duration(seconds);
            if next.output_seconds() <= self.output_seconds() {
                next.set_forward_frames(self.timing().frames() + 1);
            }
        }
        next
    }
    pub fn set_forward_frames(&mut self, frames: u32) {
        let frames = frames.clamp(1, self.fps * MAX_SECONDS);
        self.seconds = f64::from(frames) / f64::from(self.fps);
        self.blend_frames = self.blend_frames.min(frames - 1);
    }

    pub fn fit_duration(&mut self, seconds: f64) {
        // Ping-pong cycles contain 1, 2, 4, 6, ... frames.
        let target = seconds * f64::from(self.fps) / f64::from(self.repeat_count);
        let frames = if !self.ping_pong {
            target.round()
        } else if target < 1.5 {
            1.
        } else {
            (target / 2.).round() + 1.
        };
        self.set_forward_frames(frames as u32);
    }

    pub fn active_blend(&self) -> u32 {
        if self.ping_pong {
            0
        } else {
            self.blend_frames.min(self.timing().last_frame())
        }
    }

    pub fn blend_summary(&self) -> Option<String> {
        let n = self.active_blend();
        let last = self.timing().frames();
        match n {
            0 => None,
            1 => Some(format!("Frame {last} is replaced by frame 1 on each play.")),
            _ => Some(format!(
                "Frames {}–{} fade towards frame 1. Frame {last} is replaced by frame 1 on each play.",
                last - n + 1,
                last - 1
            )),
        }
    }

    pub fn blend_weight(&self, source: u32) -> f32 {
        let n = self.active_blend();
        let left = self.timing().last_frame().saturating_sub(source);
        if left >= n {
            return 0.;
        }
        let t = (n - left) as f32 / n as f32;
        t * t * (3. - 2. * t)
    }
}

/// Mix opaque, display-referred pixels identically in the canvas, inspector and encoder.
pub fn blend(pixels: &mut [u8], first: &[u8], weight: f32) {
    assert_eq!(pixels.len(), first.len());
    for (a, b) in pixels.iter_mut().zip(first) {
        *a = (f32::from(*a) * (1. - weight) + f32::from(*b) * weight).round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_closest_realisable_duration_even_on_ping_pong_turns() {
        for ping_pong in [false, true] {
            let mut opts = VideoOptions {
                fps: 7,
                repeat_count: 3,
                ping_pong,
                ..Default::default()
            };
            for seconds in [0.05, 0.6, 1.1, 8.054, 300., 10000.] {
                opts.fit_duration(seconds);
                let error = (opts.output_seconds() - seconds).abs();
                let mut trial = opts.clone();
                for frames in 1..=MAX_SECONDS * 7 {
                    trial.set_forward_frames(frames);
                    assert!(error <= (trial.output_seconds() - seconds).abs() + 1e-9);
                }
            }
        }
    }

    #[test]
    fn blending_preserves_start_and_closes_every_forward_pass() {
        let mut options = VideoOptions {
            seconds: 1.,
            fps: 6,
            blend_frames: 2,
            ..Default::default()
        };
        assert_eq!(options.blend_weight(3), 0.);
        assert_eq!(options.blend_weight(4), 0.5);
        assert_eq!(options.blend_weight(5), 1.);
        let mut rgb = [20, 40, 80, 255];
        blend(&mut rgb, &[120, 20, 80, 255], 0.5);
        assert_eq!(rgb, [70, 30, 80, 255]);
        options.ping_pong = true;
        assert_eq!(options.blend_weight(5), 0.);
        options.set_forward_frames(1);
        assert_eq!(options.blend_frames, 0);
    }
}
