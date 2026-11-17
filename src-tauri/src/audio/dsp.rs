//! Winamp-style equalizer: preamp, ten bands (low shelf, eight peaking
//! filters, high shelf) and stereo balance. The filter shapes match the Web
//! Audio BiquadFilterNodes Webamp uses, so sliders sound like Webamp/Winamp.
//!
//! Everything here is lock-free: the UI writes [`Params`] through atomics and
//! the real-time audio thread picks changes up via a version counter.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

pub const BANDS: [f32; 10] = [
    60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0,
];

/// Slider value (0..=100, 50 = 0 dB) to decibels (-12..=+12), as in Webamp.
pub fn slider_db(value: f32) -> f32 {
    (value.clamp(0.0, 100.0) / 100.0) * 24.0 - 12.0
}

fn f32_atomic(v: f32) -> AtomicU32 {
    AtomicU32::new(v.to_bits())
}

/// Equalizer settings shared between the UI and the audio thread.
pub struct Params {
    on: AtomicBool,
    preamp: AtomicU32,
    bands: [AtomicU32; 10],
    balance: AtomicU32,
    version: AtomicU32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            on: AtomicBool::new(true),
            preamp: f32_atomic(50.0),
            bands: std::array::from_fn(|_| f32_atomic(50.0)),
            balance: f32_atomic(0.0),
            version: AtomicU32::new(1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    pub on: bool,
    pub preamp: f32,
    pub bands: [f32; 10],
    /// -100 (left) ..= 100 (right)
    pub balance: f32,
}

impl Params {
    pub fn set(&self, on: bool, preamp: f32, bands: &[f32], balance: f32) {
        self.on.store(on, Ordering::Relaxed);
        self.preamp.store(preamp.to_bits(), Ordering::Relaxed);
        for (slot, v) in self.bands.iter().zip(bands) {
            slot.store(v.to_bits(), Ordering::Relaxed);
        }
        self.balance.store(balance.clamp(-100.0, 100.0).to_bits(), Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn version(&self) -> u32 {
        self.version.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> Snapshot {
        let load = |a: &AtomicU32| f32::from_bits(a.load(Ordering::Relaxed));
        Snapshot {
            on: self.on.load(Ordering::Relaxed),
            preamp: load(&self.preamp),
            bands: std::array::from_fn(|i| load(&self.bands[i])),
            balance: load(&self.balance),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    const IDENTITY: Biquad = Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// RBJ cookbook filters, as specified for Web Audio's BiquadFilterNode
    /// (peaking Q = 1; shelves with slope 1).
    fn design(kind: usize, freq: f32, gain_db: f32, sample_rate: f32) -> Biquad {
        if gain_db.abs() < 1e-4 {
            return Biquad::IDENTITY;
        }
        let freq = freq.min(sample_rate * 0.45) as f64;
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate as f64;
        let (sin, cos) = w0.sin_cos();
        let (b0, b1, b2, a0, a1, a2);
        match kind {
            0 => {
                // low shelf
                let alpha = sin / 2.0 * 2f64.sqrt();
                let k = 2.0 * a.sqrt() * alpha;
                b0 = a * ((a + 1.0) - (a - 1.0) * cos + k);
                b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos);
                b2 = a * ((a + 1.0) - (a - 1.0) * cos - k);
                a0 = (a + 1.0) + (a - 1.0) * cos + k;
                a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos);
                a2 = (a + 1.0) + (a - 1.0) * cos - k;
            }
            9 => {
                // high shelf
                let alpha = sin / 2.0 * 2f64.sqrt();
                let k = 2.0 * a.sqrt() * alpha;
                b0 = a * ((a + 1.0) + (a - 1.0) * cos + k);
                b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos);
                b2 = a * ((a + 1.0) + (a - 1.0) * cos - k);
                a0 = (a + 1.0) - (a - 1.0) * cos + k;
                a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos);
                a2 = (a + 1.0) - (a - 1.0) * cos - k;
            }
            _ => {
                // peaking, Q = 1
                let alpha = sin / 2.0;
                b0 = 1.0 + alpha * a;
                b1 = -2.0 * cos;
                b2 = 1.0 - alpha * a;
                a0 = 1.0 + alpha / a;
                a1 = -2.0 * cos;
                a2 = 1.0 - alpha / a;
            }
        }
        Biquad {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    z1: f32,
    z2: f32,
}

impl State {
    #[inline]
    fn run(&mut self, f: &Biquad, x: f32) -> f32 {
        // Transposed direct form II.
        let y = f.b0 * x + self.z1;
        self.z1 = f.b1 * x - f.a1 * y + self.z2;
        self.z2 = f.b2 * x - f.a2 * y;
        y
    }
}

/// Per-stream equalizer state. Owned by the audio thread.
pub struct Equalizer {
    version: u32,
    sample_rate: f32,
    on: bool,
    pre_gain: f32,
    left_gain: f32,
    right_gain: f32,
    filters: [Biquad; 10],
    state: [[State; 10]; 2],
}

impl Equalizer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            version: 0,
            sample_rate,
            on: false,
            pre_gain: 1.0,
            left_gain: 1.0,
            right_gain: 1.0,
            filters: [Biquad::IDENTITY; 10],
            state: [[State::default(); 10]; 2],
        }
    }

    /// Pick up new settings if the UI changed them. Cheap when unchanged.
    #[inline]
    pub fn sync(&mut self, params: &Params) {
        let version = params.version();
        if version != self.version {
            self.version = version;
            self.apply(&params.snapshot());
        }
    }

    pub fn apply(&mut self, s: &Snapshot) {
        self.on = s.on;
        self.pre_gain = 10f32.powf(slider_db(s.preamp) / 20.0);
        for (i, freq) in BANDS.iter().enumerate() {
            self.filters[i] = Biquad::design(i, *freq, slider_db(s.bands[i]), self.sample_rate);
        }
        // Winamp's balance turns the opposite channel down.
        let b = s.balance / 100.0;
        self.left_gain = if b > 0.0 { 1.0 - b } else { 1.0 };
        self.right_gain = if b < 0.0 { 1.0 + b } else { 1.0 };
    }

    /// Process one stereo frame in place.
    #[inline]
    pub fn process(&mut self, left: &mut f32, right: &mut f32) {
        if self.on {
            let mut l = *left * self.pre_gain;
            let mut r = *right * self.pre_gain;
            for i in 0..10 {
                let f = &self.filters[i];
                l = self.state[0][i].run(f, l);
                r = self.state[1][i].run(f, r);
            }
            *left = l;
            *right = r;
        }
        *left = (*left * self.left_gain).clamp(-1.0, 1.0);
        *right = (*right * self.right_gain).clamp(-1.0, 1.0);
    }
}

/// The last few thousand output samples (mono), for the visualizer.
pub struct VisRing {
    samples: Vec<AtomicU32>,
    write: AtomicUsize,
}

impl Default for VisRing {
    fn default() -> Self {
        Self { samples: (0..4096).map(|_| AtomicU32::new(0)).collect(), write: AtomicUsize::new(0) }
    }
}

impl VisRing {
    #[inline]
    pub fn push(&self, sample: f32) {
        let i = self.write.fetch_add(1, Ordering::Relaxed);
        self.samples[i % self.samples.len()].store(sample.to_bits(), Ordering::Relaxed);
    }

    /// The most recent `out.len()` samples as unsigned bytes (128 = silence),
    /// the format of AnalyserNode.getByteTimeDomainData.
    pub fn latest_bytes(&self, out: &mut [u8]) {
        let len = self.samples.len();
        let end = self.write.load(Ordering::Relaxed);
        let n = out.len().min(len);
        for (k, byte) in out.iter_mut().take(n).enumerate() {
            let idx = (end + len - n + k) % len;
            let s = f32::from_bits(self.samples[idx].load(Ordering::Relaxed));
            *byte = (128.0 + s.clamp(-1.0, 1.0) * 127.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_at(eq: &mut Equalizer, freq: f32) -> f32 {
        let sr = eq.sample_rate;
        let mut peak = 0f32;
        for n in 0..(sr as usize) {
            let x = (2.0 * std::f32::consts::PI * freq * n as f32 / sr).sin() * 0.1;
            let (mut l, mut r) = (x, x);
            eq.process(&mut l, &mut r);
            if n > sr as usize / 2 {
                peak = peak.max(l.abs());
            }
        }
        peak / 0.1
    }

    fn eq_with(bands: [f32; 10], preamp: f32) -> Equalizer {
        let mut eq = Equalizer::new(48_000.0);
        eq.apply(&Snapshot { on: true, preamp, bands, balance: 0.0 });
        eq
    }

    #[test]
    fn flat_eq_is_transparent() {
        let mut eq = eq_with([50.0; 10], 50.0);
        for f in [50.0, 1000.0, 10000.0] {
            assert!((gain_at(&mut eq, f) - 1.0).abs() < 0.01, "{f} Hz");
        }
    }

    #[test]
    fn band_boost_and_cut() {
        let mut bands = [50.0; 10];
        bands[4] = 100.0; // 1 kHz +12 dB
        let g = gain_at(&mut eq_with(bands, 50.0), 1000.0);
        assert!((g - 3.98).abs() < 0.15, "+12 dB at 1 kHz gave {g}");
        bands[4] = 0.0; // -12 dB
        let g = gain_at(&mut eq_with(bands, 50.0), 1000.0);
        assert!((g - 0.251).abs() < 0.02, "-12 dB at 1 kHz gave {g}");
        // Far away from the band, nothing changes much.
        let g = gain_at(&mut eq_with(bands, 50.0), 60.0);
        assert!((g - 1.0).abs() < 0.08, "60 Hz moved to {g}");
    }

    #[test]
    fn low_shelf_lifts_bass() {
        let mut bands = [50.0; 10];
        bands[0] = 100.0;
        let g = gain_at(&mut eq_with(bands, 50.0), 25.0);
        assert!(g > 3.0, "bass shelf gain {g}");
    }

    #[test]
    fn preamp_and_eq_off() {
        let g = gain_at(&mut eq_with([50.0; 10], 25.0), 1000.0); // -6 dB
        assert!((g - 0.5).abs() < 0.02, "preamp gave {g}");
        let mut eq = Equalizer::new(48_000.0);
        eq.apply(&Snapshot { on: false, preamp: 0.0, bands: [100.0; 10], balance: 0.0 });
        assert!((gain_at(&mut eq, 1000.0) - 1.0).abs() < 0.01, "EQ off must bypass");
    }

    #[test]
    fn balance_turns_down_the_other_side() {
        let mut eq = Equalizer::new(48_000.0);
        eq.apply(&Snapshot { on: false, preamp: 50.0, bands: [50.0; 10], balance: 100.0 });
        let (mut l, mut r) = (0.5, 0.5);
        eq.process(&mut l, &mut r);
        assert_eq!((l, r), (0.0, 0.5));
    }

    #[test]
    fn params_reach_the_audio_thread() {
        let params = Params::default();
        let mut eq = Equalizer::new(48_000.0);
        eq.sync(&params);
        params.set(true, 50.0, &[100.0; 10], 0.0);
        eq.sync(&params);
        assert!(gain_at(&mut eq, 1000.0) > 2.0);
    }

    #[test]
    fn vis_ring_reports_latest_samples() {
        let ring = VisRing::default();
        for i in 0..5000 {
            ring.push(if i >= 5000 - 4 { 1.0 } else { 0.0 });
        }
        let mut out = [0u8; 8];
        ring.latest_bytes(&mut out);
        assert_eq!(out, [128, 128, 128, 128, 255, 255, 255, 255]);
    }
}
