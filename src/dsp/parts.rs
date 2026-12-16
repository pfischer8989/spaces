//! Small building blocks the machines share: a Schroeder allpass on AURA's
//! delay line, denormal flushing, slow modulators and a Hadamard mixer.

use aura::dsp::delay::DelayLine;

/// Anything quieter than this (−160 dBFS, below any audio interface's
/// noise floor) is set to exactly zero wherever a machine stores state, so
/// reverb tails never sink into the denormal range (slow on x86) and
/// silence returns to true silence in a bounded time.
pub const FLUSH: f32 = 1e-8;

/// `x`, or exactly zero when it is below [`FLUSH`].
#[inline]
#[must_use]
pub fn flush(x: f32) -> f32 {
    if x.abs() < FLUSH { 0.0 } else { x }
}

/// `ms` milliseconds in samples at `sample_rate`, at least 1.
#[inline]
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn ms_to_samples(ms: f32, sample_rate: f32) -> usize {
    ((ms * 0.001 * sample_rate).round() as usize).max(1)
}

/// The one-pole lowpass coefficient for a corner at `hz`.
#[inline]
#[must_use]
pub fn one_pole_coefficient(hz: f32, sample_rate: f32) -> f32 {
    let w = std::f32::consts::TAU * hz / sample_rate;
    (1.0 - (-w).exp()).clamp(0.0, 1.0)
}

/// The feedback gain that makes a signal recirculating through `samples` of
/// delay fall by 60 dB in `rt60` seconds.
#[inline]
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn decay_gain(samples: f32, rt60: f32, sample_rate: f32) -> f32 {
    10f32.powf(-3.0 * samples / (rt60.max(1e-3) * sample_rate))
}

/// A delay line read before it is written: `read(len)` is the sample
/// written `len` samples ago. Wraps AURA's [`DelayLine`], whose `read(d)`
/// (before this sample's write) is the sample written `d + 1` ago.
pub struct Line {
    line: DelayLine,
}

impl Line {
    /// A line that can delay by up to `max_samples`.
    #[must_use]
    pub fn new(max_samples: usize) -> Self {
        // Margin for the fractional read's second tap.
        Self { line: DelayLine::new(max_samples + 4) }
    }

    /// The sample written `delay` samples ago (`delay >= 1`, fractional
    /// delays interpolate linearly). An integer delay reads one sample
    /// exactly.
    #[inline]
    #[must_use]
    pub fn read(&self, delay: f32) -> f32 {
        self.line.read(delay - 1.0)
    }

    #[inline]
    pub fn write(&mut self, x: f32) {
        self.line.write(x);
    }

    pub fn clear(&mut self) {
        self.line.clear();
    }
}

/// A Schroeder allpass: `v = x − k·v[n−L]`, `y = k·v + v[n−L]`. Its delay
/// can be modulated around `len` (for the plate's tank).
pub struct Allpass {
    line: Line,
    len: f32,
}

impl Allpass {
    /// An allpass of `len` samples that can be modulated by up to
    /// `max_offset` samples either way.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn new(len: usize, max_offset: usize) -> Self {
        let len = len.max(max_offset + 2);
        Self { line: Line::new(len + max_offset + 1), len: len as f32 }
    }

    /// One sample through the allpass with coefficient `k`, its delay moved
    /// by `offset` samples (0 for a fixed allpass).
    #[inline]
    pub fn process(&mut self, x: f32, k: f32, offset: f32) -> f32 {
        let delayed = self.line.read(self.len + offset);
        let v = flush(x - k * delayed);
        self.line.write(v);
        k * v + delayed
    }

    /// The allpass's internal signal `delay` samples ago, for output taps.
    #[inline]
    #[must_use]
    pub fn tap(&self, delay: f32) -> f32 {
        self.line.read(delay)
    }

    pub fn clear(&mut self) {
        self.line.clear();
    }
}

/// A chain of fixed allpasses that smears the input into a dense wash
/// before it enters a machine's loop.
pub struct Diffuser {
    stages: Vec<Allpass>,
    gains: Vec<f32>,
}

impl Diffuser {
    /// One allpass per `(milliseconds, coefficient)`.
    #[must_use]
    pub fn new(stages: &[(f32, f32)], sample_rate: f32) -> Self {
        Self {
            stages: stages.iter().map(|&(ms, _)| Allpass::new(ms_to_samples(ms, sample_rate), 0)).collect(),
            gains: stages.iter().map(|&(_, k)| k).collect(),
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let mut y = x;
        for (stage, &k) in self.stages.iter_mut().zip(&self.gains) {
            y = stage.process(y, k, 0.0);
        }
        y
    }

    pub fn clear(&mut self) {
        for stage in &mut self.stages {
            stage.clear();
        }
    }
}

/// A sine-like LFO (a parabolic approximation, smooth through its wrap),
/// −1 to 1.
#[derive(Clone, Copy)]
pub struct Lfo {
    phase: f32,
    step: f32,
}

impl Lfo {
    #[must_use]
    pub fn new(hz: f32, phase: f32, sample_rate: f32) -> Self {
        Self { phase: phase.rem_euclid(1.0), step: hz / sample_rate }
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.phase += self.step;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        // sin(2πp) ≈ −4u(1 − |u|) with u = 2p − 1.
        let u = 2.0 * self.phase - 1.0;
        -4.0 * u * (1.0 - u.abs())
    }
}

/// A slow random wander, −1 to 1: it glides (smoothstep) from one random
/// point to the next once per period. Deterministic for a given seed.
#[derive(Clone, Copy)]
pub struct Drift {
    rng: u32,
    from: f32,
    to: f32,
    t: f32,
    step: f32,
}

impl Drift {
    #[must_use]
    pub fn new(period_seconds: f32, seed: u32, sample_rate: f32) -> Self {
        let mut drift = Self {
            rng: seed.max(1),
            from: 0.0,
            to: 0.0,
            t: 0.0,
            step: 1.0 / (period_seconds * sample_rate).max(1.0),
        };
        drift.from = drift.random();
        drift.to = drift.random();
        drift
    }

    #[allow(clippy::cast_precision_loss)]
    fn random(&mut self) -> f32 {
        // xorshift32, never zero.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.t += self.step;
        if self.t >= 1.0 {
            self.t -= 1.0;
            self.from = self.to;
            self.to = self.random();
        }
        let s = self.t * self.t * (3.0 - 2.0 * self.t);
        self.from + (self.to - self.from) * s
    }
}

/// The normalised (orthogonal) Hadamard transform of `x`, in place. `N`
/// must be a power of two.
#[inline]
#[allow(clippy::cast_precision_loss)]
pub fn hadamard<const N: usize>(x: &mut [f32; N]) {
    let mut h = 1;
    while h < N {
        let mut i = 0;
        while i < N {
            for j in i..i + h {
                let a = x[j];
                let b = x[j + h];
                x[j] = a + b;
                x[j + h] = a - b;
            }
            i += 2 * h;
        }
        h *= 2;
    }
    let scale = 1.0 / (N as f32).sqrt();
    for v in x.iter_mut() {
        *v *= scale;
    }
}

/// Entry `i` of row `row` of the (unnormalised) Hadamard matrix: ±1.
#[inline]
#[must_use]
pub fn hadamard_sign(row: usize, i: usize) -> f32 {
    if (row & i).count_ones() % 2 == 0 { 1.0 } else { -1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_reads_the_sample_written_that_long_ago() {
        let mut line = Line::new(16);
        for i in 1..=10u8 {
            line.write(f32::from(i));
        }
        // The last write was 10, one sample ago.
        assert_eq!(line.read(1.0), 10.0);
        assert_eq!(line.read(4.0), 7.0);
        assert!((line.read(1.5) - 9.5).abs() < 1e-6);
    }

    #[test]
    fn hadamard_is_orthogonal() {
        let mut x = [0.0f32; 8];
        x[3] = 1.0;
        hadamard(&mut x);
        let energy: f32 = x.iter().map(|v| v * v).sum();
        assert!((energy - 1.0).abs() < 1e-6);
        hadamard(&mut x);
        for (i, v) in x.iter().enumerate() {
            let want = if i == 3 { 1.0 } else { 0.0 };
            assert!((v - want).abs() < 1e-6, "H·H is not the identity at {i}: {v}");
        }
        for i in 0..8 {
            assert_eq!(hadamard_sign(0, i), 1.0);
        }
    }

    #[test]
    fn allpass_keeps_energy() {
        let mut ap = Allpass::new(37, 0);
        let mut energy = 0.0f64;
        for n in 0..20_000 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let y = ap.process(x, 0.7, 0.0);
            energy += f64::from(y * y);
        }
        assert!((energy - 1.0).abs() < 1e-3, "allpass energy {energy}");
    }

    #[test]
    fn modulators_stay_in_range() {
        let mut lfo = Lfo::new(3.0, 0.25, 1000.0);
        let mut drift = Drift::new(0.05, 7, 1000.0);
        for _ in 0..10_000 {
            assert!(lfo.next().abs() <= 1.0);
            assert!(drift.next().abs() <= 1.0);
        }
    }

    #[test]
    fn flush_zeroes_only_tiny_values() {
        assert_eq!(flush(1e-30), 0.0);
        assert_eq!(flush(-1e-9), 0.0);
        assert_eq!(flush(1e-6), 1e-6);
        assert_eq!(flush(-0.5), -0.5);
    }
}
