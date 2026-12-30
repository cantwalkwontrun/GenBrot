//! The camera operates on the sample plane before iteration. Effects operate
//! after sub-sample averaging, in global image coordinates even for strip exports.
use crate::timeline::{Position, Timing};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

pub fn unchanged<T: Default + PartialEq>(v: &T) -> bool {
    v == &T::default()
}
pub const MAX_KEYS: usize = 128;
pub type Keys<const N: usize> = Vec<(Position, [f32; N])>;
fn valid_keys<const N: usize>(keys: &Keys<N>, valid: impl Fn(&[f32; N]) -> bool) -> bool {
    keys.len() <= MAX_KEYS
        && keys.windows(2).all(|w| w[0].0 < w[1].0)
        && keys.iter().all(|(p, v)| *p <= Position::END && valid(v))
}
pub fn sample<const N: usize>(keys: &Keys<N>, p: Position, base: [f32; N]) -> [f32; N] {
    let i = keys.partition_point(|k| k.0 <= p);
    match (keys.get(..i).and_then(|s| s.last()), keys.get(i)) {
        (Some((a, x)), Some((b, y))) => {
            let t = p.offset_from(*a) as f64 / b.offset_from(*a) as f64;
            let t = t * t * (3. - 2. * t);
            std::array::from_fn(|i| {
                let (a, b) = (f64::from(x[i]), f64::from(y[i]));
                (a + (b - a) * t).clamp(a.min(b), a.max(b)) as f32
            })
        }
        (Some(k), _) | (_, Some(k)) => k.1,
        _ => base,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens(pub [f64; 4]);
impl Default for Lens {
    fn default() -> Self {
        Self([1., 0., 0., 1.])
    }
}
impl Lens {
    #[inline]
    pub fn map(self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d] = self.0;
        [a * x + b * y, c * x + d * y]
    }
    pub fn inverse(self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d] = self.0;
        let det = a * d - b * c;
        [(d * x - b * y) / det, (a * y - c * x) / det]
    }
    // Conservative lower bound on spacing after rotation and magnification.
    pub fn spacing(self) -> f64 {
        let [a, b, c, d] = self.0;
        // Smaller singular value of the two-dimensional screen transform.
        let largest = ((a + d).hypot(b - c) + (a - d).hypot(b + c)) * 0.5;
        ((a * d - b * c).abs() / largest).min(1.)
    }
}
pub const AXES: [(&str, f32, f32); 8] = [
    ("Rotation °", -180., 180.),
    ("Tilt °", -65., 65.),
    ("Lens zoom ×", 0.5, 3.),
    ("Sweep °", 0., 180.),
    ("Tilt swing °", 0., 45.),
    ("Push", 0., 0.75),
    ("Cycles", 1., 8.),
    ("Full turns", -4., 4.),
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    pub axes: [f32; 8],
    pub animate: bool,
    pub recorded: bool,
    pub shortest: bool,
    pub keys: Keys<3>,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            axes: [0., 0., 1., 30., 12., 0.15, 1., 0.],
            shortest: false,
            animate: false,
            recorded: false,
            keys: vec![],
        }
    }
}
impl Camera {
    pub fn valid(&self) -> bool {
        let valid =
            |i: usize, v: f32| (AXES[i].1..=AXES[i].2).contains(&v) && (i < 6 || v.fract() == 0.);
        self.axes.iter().enumerate().all(|(i, v)| valid(i, *v))
            && valid_keys(&self.keys, |a| {
                a.iter().enumerate().all(|(i, v)| valid(i, *v))
            })
    }
    pub fn base(&self) -> [f32; 3] {
        [self.axes[0], self.axes[1], self.axes[2]]
    }
    pub fn pose(&self, at: Option<Position>) -> [f32; 3] {
        let Some(p) = at else { return self.base() };
        self.pose_at(
            p,
            if p == Position::END {
                0.
            } else {
                p.fraction() as f32
            },
        )
    }
    pub fn minimum_frames(&self, ping_pong: bool) -> u32 {
        if !self.animate {
            return 1;
        }
        let cyclic = if self.axes[3..6].iter().any(|v| *v != 0.) {
            self.axes[6].abs()
        } else {
            0.
        };
        let cycles = self.axes[7].abs().max(cyclic).ceil() as u32;
        (4 * cycles + u32::from(ping_pong)).max(1)
    }
    pub fn timed_pose(&self, at: Position, timing: Timing, ping_pong: bool) -> [f32; 3] {
        // Recorded keys keep both endpoints. Only periodic motion excludes the
        // final endpoint on a forward pass, so repeats have no duplicate frame.
        let phase = if ping_pong {
            at.fraction()
        } else {
            at.fraction() * timing.last_frame() as f64 / timing.frames() as f64
        };
        self.pose_at(at, phase as f32)
    }
    pub fn key_pose(&self, at: Position) -> [f32; 3] {
        let [mut r, t, z] = if self.recorded {
            sample(&self.keys, at, self.base())
        } else {
            self.base()
        };
        if self.recorded && self.shortest {
            let i = self.keys.partition_point(|k| k.0 <= at);
            if i > 0 && i < self.keys.len() {
                let (a, x) = self.keys[i - 1];
                let (b, y) = self.keys[i];
                let raw = y[0] - x[0];
                let delta = if raw > 180. {
                    raw - 360.
                } else if raw < -180. {
                    raw + 360.
                } else {
                    raw
                };
                let u = at.offset_from(a) as f32 / b.offset_from(a) as f32;
                r = x[0] + delta * u * u * (3. - 2. * u);
            }
        }
        [r, t, z]
    }
    fn pose_at(&self, at: Position, f: f32) -> [f32; 3] {
        let [r, t, z] = self.key_pose(at);
        if !self.animate {
            return [r, t, z];
        }
        let [_, _, _, sweep, swing, push, cycles, turns] = self.axes;
        let (s, c) = (f * std::f32::consts::TAU * cycles).sin_cos();
        [
            r + sweep * s + 360. * turns * f,
            (t + swing * (1. - c) * 0.5).clamp(-75., 75.),
            z * (1. + push * (1. - c) * 0.5),
        ]
    }
    pub fn lens(&self, at: Option<Position>) -> Lens {
        Self::projection(self.pose(at))
    }
    pub fn projection(pose: [f32; 3]) -> Lens {
        let [angle, tilt, zoom] = pose.map(f64::from);
        let (s, c) = angle.rem_euclid(360.).to_radians().sin_cos();
        let stretch = 1. / tilt.to_radians().cos();
        // Orthographic tilt with a horizontal shear gives the two directions distinct views.
        let shear = tilt.to_radians().tan() * 0.35;
        Lens([c, c * shear - s * stretch, s, s * shear + c * stretch].map(|x| x / zoom))
    }
    pub fn moving(&self) -> bool {
        self.animate || (self.recorded && self.keys.len() > 1)
    }
}

pub const CHANNELS: [&str; 15] = [
    "Scanlines",
    "Phosphor mask",
    "RGB separation",
    "Light streaks",
    "Halation",
    "Film grain",
    "Edge falloff",
    "Dot matrix",
    "Rolling scan",
    "Tape jitter",
    "Signal echo",
    "Diffusion",
    "Monochrome",
    "Split tone",
    "Posterise",
];
// Sparse recipes use channel indices in the order above. Looks combine
// multiplicatively in the remaining headroom so reordering is harmless.
pub const LOOKS: [(&str, &[(usize, f32)]); 12] = [
    ("CRT monitor", &[(0, 0.65), (1, 0.55), (2, 0.24), (6, 0.45)]),
    ("Scan display", &[(0, 0.88), (4, 0.2), (8, 0.22)]),
    ("Anamorphic", &[(2, 0.12), (3, 0.92), (6, 0.42)]),
    ("Soft film", &[(4, 0.48), (5, 0.27), (11, 0.36)]),
    ("Prism", &[(2, 0.95), (3, 0.32), (13, 0.21)]),
    (
        "VHS",
        &[(0, 0.24), (2, 0.4), (5, 0.32), (9, 0.68), (10, 0.55)],
    ),
    ("Arcade", &[(1, 0.42), (7, 0.82), (14, 0.52)]),
    ("Radar", &[(6, 0.56), (7, 0.3), (8, 0.98), (10, 0.29)]),
    ("Silver print", &[(5, 0.34), (6, 0.28), (12, 1.)]),
    ("Dream glow", &[(3, 0.28), (4, 0.65), (11, 0.78)]),
    ("Cine colour", &[(4, 0.25), (6, 0.38), (13, 0.89)]),
    (
        "Screen print",
        &[(7, 0.36), (12, 0.5), (13, 0.52), (14, 0.96)],
    ),
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub enabled: bool,
    pub mix: f32,
    pub hold: u32,
    pub levels: [f32; 15],
    pub weights: [f32; 12],
    pub manual: u16,
    // Group rolls can change a look underneath a locked channel. Keep the
    // displayed value without converting that channel to a manual edit.
    #[serde(skip_serializing_if = "unchanged")]
    pub held: [Option<f32>; 15],
    pub recorded: bool,
    pub keys: Keys<16>,
    #[serde(skip)]
    pub frame: u32,
}
impl Default for Effects {
    fn default() -> Self {
        Self {
            enabled: false,
            mix: 1.,
            hold: 1,
            levels: [0.; 15],
            weights: [0.; 12],
            manual: 0,
            held: [None; 15],
            recorded: false,
            keys: vec![],
            frame: 0,
        }
    }
}
impl Effects {
    pub fn valid(&self) -> bool {
        let unit = |v: &f32| (0.0..=1.0).contains(v);
        unit(&self.mix)
            && (1..=60).contains(&self.hold)
            && self.manual < 32768
            && self.held.iter().flatten().all(unit)
            && self.levels.iter().all(unit)
            && self.weights.iter().all(unit)
            && valid_keys(&self.keys, |v| v.iter().all(unit))
    }
    pub fn base(&self) -> [f32; 16] {
        let mut v = [0.; 16];
        v[..15].copy_from_slice(&self.levels);
        v[15] = self.mix;
        for (&weight, (_, recipe)) in self.weights.iter().zip(LOOKS) {
            if weight == 0. {
                continue;
            }
            for &(i, a) in recipe {
                if self.manual & (1 << i) == 0 {
                    v[i] += (1. - v[i]) * weight * a;
                }
            }
        }
        for (i, hold) in self.held.iter().enumerate() {
            if let Some(level) = hold {
                v[i] = *level;
            }
        }
        v
    }
    pub fn at(&mut self, at: Position, frame: u32) {
        self.frame = frame;
        if self.recorded && !self.keys.is_empty() {
            let v = sample(&self.keys, at, self.base());
            self.levels.copy_from_slice(&v[..15]);
            self.mix = v[15];
            self.manual = 32767;
            self.held.fill(None);
        }
    }
}

fn noise(mut n: u32) -> f32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846ca68b);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32 - 0.5
}
impl Effects {
    pub fn apply(&self, pixels: &mut [u8], w: usize, h: usize, top: usize) {
        if !self.enabled || self.mix == 0. || w == 0 {
            return;
        }
        let levels = self.base();
        if levels[..15].iter().all(|v| *v == 0.) {
            return;
        }
        let [
            lines,
            mask,
            split,
            streak,
            halo,
            grain,
            edge,
            dots,
            scan,
            jitter,
            echo,
            blur,
            mono,
            tone,
            poster,
            mix,
        ] = levels;
        let scale = (h as f32 / 1080.).max(0.5);
        let period = (3. * scale).round().max(3.) as usize;
        let stripe_width = scale.round().max(1.) as usize;
        let offset = |v: f32| (v * scale).round() as isize;
        let rgb = 8. * split * h as f32 / 1080.;
        let seed = (self.frame / self.hold.max(1)).wrapping_mul(0x9e3779b9);
        let trail = offset(32.).max(2);
        let steps = 2.0_f32.powf(7. - poster * 5.4);
        // Only displaced or neighbouring samples need the unmodified source row.
        let buffer_row = [split, jitter, echo, blur, halo, streak]
            .iter()
            .any(|&level| level != 0.);
        pixels.par_chunks_mut(w * 4).enumerate().for_each_init(
            Vec::<u8>::new,
            |source, (row, dst)| {
                if buffer_row {
                    source.clear();
                    source.extend_from_slice(dst);
                }
                let y = top + row;
                let fy = (y as f32 + 0.5) / h as f32;
                let shift = offset(
                    16. * jitter * noise((y / period) as u32 ^ self.frame.wrapping_mul(7159)),
                );
                let read =
                    |x: isize, c: usize| source[x.clamp(0, w as isize - 1) as usize * 4 + c] as f32;
                let band = ((fy - self.frame as f32 / 90. + 0.5).rem_euclid(1.) - 0.5).abs();
                let gain = (1. - lines * 0.76 * f32::from(y.is_multiple_of(period)))
                    * (1. + scan * ((1. - band * 12.).max(0.) * 0.95 - 0.16));
                for (x, pixel) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let u = x as isize + shift;
                    let vignette = ((2. * (x as f32 + 0.5) / w as f32 - 1.).powi(2)
                        + (2. * fy - 1.).powi(2))
                        * 0.55;
                    let dot = |p: usize| ((p % period) as f32 + 0.5) / period as f32 - 0.5;
                    let grid = 1. - dots * ((dot(x).powi(2) + dot(y).powi(2)) * 3.4).min(1.);
                    let light = grid * gain * (1. - edge * vignette.min(1.));
                    let speck = grain * 78. * noise((y * w + x) as u32 ^ seed);
                    let mut col = [0.; 3];
                    for (i, value) in col.iter_mut().enumerate() {
                        if !buffer_row {
                            *value = pixel[i] as f32;
                            continue;
                        }
                        let dir = 1 - i as isize;
                        let ix = u + rgb.floor() as isize * dir;
                        let mut a = read(ix, i);
                        if dir != 0 && rgb.fract() != 0. {
                            a += (read(ix + dir, i) - a) * rgb.fract();
                        }
                        if echo > 0. {
                            a += (read(u - trail, i) - a) * echo * 0.42;
                        }
                        if blur + halo + streak > 0. {
                            let near = offset(2.).max(1);
                            let mid = (read(u - near, i) + read(u + near, i)) * 0.5;
                            let far = (read(u - near * 3, i) + read(u + near * 3, i)) * 0.5;
                            let soft = mid * 0.68 + far * 0.32;
                            a += (soft - a) * blur * 0.78 + soft * halo * [0.54, 0.28, 0.18][i];
                            if streak > 0. {
                                let mut shine = 0.;
                                for j in 1..=6 {
                                    let d = trail * j / 3;
                                    shine += (read(u - d, i).max(read(u + d, i)) - 65.).max(0.)
                                        / (j + 1) as f32;
                                }
                                a += shine * streak * 0.46;
                            }
                        }
                        *value = a;
                    }
                    let luma = col[0] * 0.2126 + col[1] * 0.7152 + col[2] * 0.0722;
                    for i in 0..3 {
                        let mut a = col[i] + (luma - col[i]) * mono;
                        a += tone
                            * ([6., 17., 53.][i] + [27., -4., -72.][i] * (luma / 255.).min(1.));
                        if poster > 0. {
                            let quantise = |n: f32| (a * n / 255.).round() * 255. / n;
                            let lo = quantise(steps.floor());
                            let target = lo + (quantise(steps.ceil()) - lo) * steps.fract();
                            a += (target - a) * poster.sqrt();
                        }
                        a = a
                            * light
                            * if (x / stripe_width) % 3 == i {
                                1.
                            } else {
                                1. - mask * 0.49
                            }
                            + speck;
                        let original = pixel[i] as f32;
                        pixel[i] = (original + (a.clamp(0., 255.) - original) * mix).round() as u8;
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fractal::ColourSettings;

    #[test]
    fn manual_lens_roundtrip_and_closed_motion() {
        let mut c = Camera::default();
        assert_eq!(c.lens(None), Lens::default());
        c.axes = [45., -18., 1.2, 67., 25., 0.32, 2., -1.];
        c.animate = true;
        assert_eq!(c.lens(Some(Position::START)), c.lens(Some(Position::END)));
        assert_ne!(c.lens(None), c.lens(Some(Position::from_fraction(0.125))));
        for frame in 0..100 {
            let lens = c.lens(Some(Position::from_fraction(frame as f64 / 100.)));
            let [x, y] = lens.map(0.97, -0.75);
            let [a, b] = lens.inverse(x, y);
            assert!((a - 0.97).abs() < 1e-12 && (b + 0.75).abs() < 1e-12);
        }
    }
    #[test]
    fn old_settings_and_new_tracks_round_trip_and_validate() {
        let old = serde_json::to_value(ColourSettings::default()).unwrap();
        assert!(old.get("camera").is_none() && old.get("effects").is_none());
        let mut settings: ColourSettings = serde_json::from_value(old).unwrap();
        let c = &mut settings.camera;
        c.keys = vec![
            (Position::START, [0., 0., 1.]),
            (Position::END, [120., 10., 2.]),
        ];
        c.recorded = true;
        assert!(c.valid() && c.moving());
        assert_eq!(c.pose(Some(Position::from_fraction(0.5))), [60., 5., 1.5]);
        let fx = &mut settings.effects;
        fx.weights[3] = 0.5;
        fx.enabled = true;
        fx.recorded = true;
        fx.keys = vec![(Position::START, [0.; 16]), (Position::END, [1.; 16])];
        let mut keyed = fx.clone();
        keyed.at(Position::from_fraction(0.5), 3);
        assert_eq!(keyed.base(), [0.5; 16]);
        let encoded = serde_json::to_vec(&settings).unwrap();
        assert_eq!(settings, serde_json::from_slice(&encoded).unwrap());
        settings.camera.keys.reverse();
        assert!(!settings.camera.valid());
        settings.effects.keys[0].1[5] = 1.1;
        assert!(!settings.effects.valid());
    }
    fn image(fx: &Effects) -> Vec<u8> {
        let mut data: Vec<u8> = (0..64 * 32)
            .flat_map(|i| [(i * 23) as u8, (i * 61) as u8, (i * 7) as u8, 255])
            .collect();
        fx.apply(&mut data, 64, 32, 0);
        data
    }
    #[test]
    fn each_look_and_each_slider_changes_pixels_and_bypass_is_exact() {
        let clean = image(&Effects::default());
        for i in 0..CHANNELS.len() + LOOKS.len() {
            let mut fx = Effects {
                enabled: true,
                ..Default::default()
            };
            if i < CHANNELS.len() {
                fx.levels[i] = 1.
            } else {
                fx.weights[i - CHANNELS.len()] = 1.
            }
            let data = image(&fx);
            assert!(data != clean, "No change from setting {i}");
            assert!(data.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            fx.mix = 0.;
            assert!(image(&fx) == clean);
            fx.mix = 1.;
            fx.enabled = false;
            assert!(image(&fx) == clean);
        }
    }
    #[test]
    fn local_effects_match_buffered_rows_byte_for_byte() {
        let mut fx = Effects {
            enabled: true,
            mix: 0.73,
            frame: 17,
            manual: 32767,
            ..Default::default()
        };
        for channel in [0, 1, 5, 6, 7, 8, 12, 13, 14] {
            fx.levels[channel] = 0.61;
            let local = image(&fx);
            // Nonzero jitter forces buffering but rounds to zero pixel displacement.
            fx.levels[9] = 0.0001;
            assert_eq!(local, image(&fx));
            fx.levels[9] = 0.;
        }
    }

    #[test]
    fn grain_is_stable_until_the_next_hold_period() {
        let mut fx = Effects {
            enabled: true,
            hold: 4,
            ..Default::default()
        };
        fx.levels[5] = 1.;
        let first = image(&fx);
        fx.frame = 3;
        assert!(first == image(&fx));
        fx.frame = 4;
        assert!(first != image(&fx));
    }
}

#[test]
fn mask_preserves_neutral_white_and_shortest_arc_crosses_the_seam() {
    let mut f = Effects {
        enabled: true,
        ..Default::default()
    };
    f.levels[1] = 1.;
    for h in [1080, 1440, 1800, 2160] {
        let mut data = vec![255; 60 * 4];
        f.apply(&mut data, 60, h, 0);
        let sum = |i: usize| {
            data.as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[i] as usize)
                .sum::<usize>()
        };
        assert_eq!((sum(0), sum(1)), (sum(1), sum(2)));
    }
    let mut c = Camera {
        recorded: true,
        keys: vec![
            (Position::START, [170., 0., 1.]),
            (Position::END, [-170., 0., 1.]),
        ],
        ..Default::default()
    };
    let half = Some(Position::from_fraction(0.5));
    assert_eq!(c.pose(half)[0], 0.);
    c.shortest = true;
    assert_eq!(c.pose(half)[0], 180.);
}

#[test]
fn posterise_is_continuous_at_palette_transitions_and_preserves_endpoints() {
    let mut fx = Effects {
        enabled: true,
        mix: 1.,
        ..Default::default()
    };
    let mut prev = 0;
    for i in 0..=1000 {
        fx.levels[14] = i as f32 / 1000.;
        let mut pixels = [0, 0, 0, 255, 255, 255, 255, 255, 143, 143, 143, 255];
        fx.apply(&mut pixels, 3, 1, 0);
        assert_eq!(pixels[0], 0);
        assert_eq!(pixels[4], 255);
        if i > 0 {
            assert!(pixels[8].abs_diff(prev) <= 2);
        }
        prev = pixels[8];
    }
}
#[test]
fn rgb_split_tracks_fractional_offsets() {
    let mut fx = Effects {
        enabled: true,
        mix: 1.,
        ..Default::default()
    };
    fx.levels[2] = 0.12;
    for h in [540, 1080, 2160] {
        let mut p = [0u8; 36];
        p[16] = 255;
        fx.apply(&mut p, 9, h, 0);
        let d = p
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .map(|(i, c)| (4. - i as f32) * f32::from(c[0]) / 255.)
            .sum::<f32>();
        assert!((d - 0.96 * h as f32 / 1080.).abs() < 0.01);
    }
}
