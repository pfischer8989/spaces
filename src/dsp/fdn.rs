//! A feedback delay network (FDN), the core of Atrium (8 lines), Nebula and
//! Slag (16 lines each): textbook Jot/Stautner–Puckette structure.
//!
//! - Each input channel is smeared by its own chain of allpasses, then fed
//!   into every line with its own ± pattern.
//! - `N` delay lines of different lengths recirculate through a normalised
//!   Hadamard matrix (orthogonal, so the loop itself neither gains nor loses
//!   energy).
//! - Each line's output passes a one-pole "absorption" filter: its DC gain
//!   sets the decay time from the line's length (RT60 at low frequencies is
//!   the Decay control's time), and its Nyquist gain makes the high end die
//!   `hf_ratio` times as fast, so the tail darkens as it decays.
//! - Line lengths are modulated by the Mod control: sine LFOs at
//!   decorrelated rates, or slow random drift. At Mod 0 every read is at
//!   its fixed integer length, so the network is exactly time-invariant.
//! - Left and right outputs are two orthogonal ± sums over the lines, so a
//!   mono guitar still gives a decorrelated stereo tail.
//! - An optional [`Grit`] stage (Slag's) overdrives everything written back
//!   into the lines. First a drive: each line is pushed into a cubic
//!   saturator relative to the lines' combined level, then the lines are
//!   scaled back to exactly the energy they came in with. It distorts a
//!   quiet note as hard as a loud one, and the tail keeps its grit all the
//!   way down. Then a soft clip with a fixed ceiling, so a loud or long
//!   cloud also compresses and breaks up instead of piling up. Neither
//!   stage adds energy, and the absorption filters' loop gain stays below
//!   [`MAX_GRIT_LOOP_GAIN`], so the loop can only lose energy: the tail
//!   stays bounded and always dies away. The drive's overtones fall to the
//!   damping faster than the notes they came from, so a gritty tank rings
//!   shorter than its decay gains alone say; the engine sets Slag's tank
//!   longer to make up for it.

use crate::dsp::parts::{Diffuser, Drift, Lfo, Line, decay_gain, flush, hadamard, hadamard_sign, ms_to_samples};

/// With a [`Grit`] stage, no line's loop gain (its absorption filter's gain
/// at DC, the filter's largest) goes above this, so the whole loop is a
/// contraction: the Hadamard matrix and the delays keep energy, the filters
/// lose some and the grit never adds any.
pub const MAX_GRIT_LOOP_GAIN: f32 = 0.999;

/// How the lines' lengths move.
#[derive(Clone, Copy)]
pub enum Motion {
    /// Sine LFOs, one per line, at rates spread from `.0` to `.1` Hz.
    Lfo(f32, f32),
    /// Slow random drift, one per line, gliding to a new point every `.0`
    /// to `.1` seconds.
    Drift(f32, f32),
}

/// Everything that makes one FDN machine sound like itself.
pub struct FdnDesign {
    /// Each line's length in milliseconds (`N` of them).
    pub lines_ms: &'static [f32],
    /// Left input diffuser: `(milliseconds, coefficient)` per allpass.
    pub diffuser_left: &'static [(f32, f32)],
    /// Right input diffuser.
    pub diffuser_right: &'static [(f32, f32)],
    /// High-frequency decay time as a fraction of the low-frequency one.
    pub hf_ratio: f32,
    /// The lines' modulation depth at Mod 100 %, in milliseconds.
    pub mod_depth_ms: f32,
    pub motion: Motion,
    /// The wet output's level.
    pub output_gain: f32,
    /// Drive and saturation inside the loop, or `None` for a clean tank.
    pub grit: Option<Grit>,
}

/// Drive and saturation on everything written back into the lines.
#[derive(Clone, Copy)]
pub struct Grit {
    /// How hard the lines are driven into the saturator, relative to their
    /// own combined level: they are scaled so their RMS sits at `drive` on
    /// the saturator's input, which flattens out at 1.5. It does not depend
    /// on how loud the signal is.
    pub drive: f32,
    /// The soft clip's ceiling: a line never holds more than this. Signals
    /// far below it pass almost untouched; it flattens out at 1.5 times it.
    pub ceiling: f32,
}

/// A cubic soft clip, `u − 4u³/27`: slope 1 at 0, flat at its peak 1 at
/// `u = ±1.5` and held there beyond. Odd, monotonic and never above `|u|`.
#[inline]
fn cubic(u: f32) -> f32 {
    if u.abs() < 1.5 { u - (4.0 / 27.0) * u * u * u } else { 1.0f32.copysign(u) }
}

impl Grit {
    /// Drives and then clips `v`, the values about to be written into the
    /// lines, in place. The result is never louder than `v` (as a whole, to
    /// rounding), no value is past the ceiling, and it is odd:
    /// `−v` gives exactly the negated result.
    #[inline]
    #[allow(clippy::cast_precision_loss)]
    pub fn apply<const N: usize>(&self, v: &mut [f32; N]) {
        // The drive: saturate every line against the lines' own level, then
        // put the energy back exactly where it was.
        let energy: f32 = v.iter().map(|x| x * x).sum();
        if energy > 1e-30 && energy.is_finite() {
            let level = energy.sqrt();
            let k = self.drive * (N as f32).sqrt() / level;
            let mut driven = [0.0f32; N];
            let mut driven_energy = 0.0f32;
            for (d, &x) in driven.iter_mut().zip(v.iter()) {
                *d = cubic(k * x);
                driven_energy += *d * *d;
            }
            if driven_energy > 1e-30 {
                let back = level / driven_energy.sqrt();
                for (x, d) in v.iter_mut().zip(driven) {
                    *x = d * back;
                }
            }
        }
        // The ceiling: c·(u − 4u³/27), u = x/c, written as x minus a
        // same-signed part of x, so rounding can never make it bigger than x.
        for x in v.iter_mut() {
            let u = *x / self.ceiling;
            *x = if u.abs() < 1.5 { *x - (4.0 / 27.0) * *x * u * u } else { self.ceiling.copysign(*x) };
        }
    }
}

enum Modulator {
    Lfo(Lfo),
    Drift(Drift),
}

impl Modulator {
    #[inline]
    fn next(&mut self) -> f32 {
        match self {
            Modulator::Lfo(lfo) => lfo.next(),
            Modulator::Drift(drift) => drift.next(),
        }
    }
}

pub struct Fdn<const N: usize> {
    lines: Vec<Line>,
    /// Each line's length in samples.
    lengths: [f32; N],
    /// Each line's absorption filter: `y = b·x + p·y[n−1]`, and its state.
    b: [f32; N],
    p: [f32; N],
    filter: [f32; N],
    modulators: Vec<Modulator>,
    /// Modulation depth at Mod 100 %, in samples.
    mod_depth: f32,
    diffuse_left: Diffuser,
    diffuse_right: Diffuser,
    hf_ratio: f32,
    output_gain: f32,
    grit: Option<Grit>,
    sample_rate: f32,
}

impl<const N: usize> Fdn<N> {
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn new(design: &FdnDesign, sample_rate: f32) -> Self {
        assert_eq!(design.lines_ms.len(), N, "an FDN design needs one length per line");
        assert!(N.is_power_of_two() && N >= 8, "the Hadamard mixer needs a power of two of at least 8 lines");
        let mod_depth = design.mod_depth_ms * 0.001 * sample_rate;
        let margin = mod_depth.ceil() as usize + 2;
        let mut lengths = [0.0f32; N];
        let mut lines = Vec::with_capacity(N);
        for (i, &ms) in design.lines_ms.iter().enumerate() {
            let len = ms_to_samples(ms, sample_rate).max(margin + 1);
            lengths[i] = len as f32;
            lines.push(Line::new(len + margin));
        }
        let modulators = (0..N)
            .map(|i| {
                let spread = i as f32 / (N - 1) as f32;
                match design.motion {
                    Motion::Lfo(lo, hi) => {
                        // Decorrelated rates and phases.
                        let hz = lo + (hi - lo) * ((i * 5) % N) as f32 / (N - 1) as f32;
                        Modulator::Lfo(Lfo::new(hz, spread * 0.618, sample_rate))
                    }
                    Motion::Drift(lo, hi) => {
                        let period = lo + (hi - lo) * ((i * 7) % N) as f32 / (N - 1) as f32;
                        #[allow(clippy::cast_possible_truncation)]
                        let seed = 0x9E37_79B9u32.wrapping_mul(i as u32 + 1);
                        Modulator::Drift(Drift::new(period, seed, sample_rate))
                    }
                }
            })
            .collect();
        let mut fdn = Self {
            lines,
            lengths,
            b: [0.0; N],
            p: [0.0; N],
            filter: [0.0; N],
            modulators,
            mod_depth,
            diffuse_left: Diffuser::new(design.diffuser_left, sample_rate),
            diffuse_right: Diffuser::new(design.diffuser_right, sample_rate),
            hf_ratio: design.hf_ratio,
            output_gain: design.output_gain,
            grit: design.grit,
            sample_rate,
        };
        fdn.set_decay(1.0);
        fdn
    }

    /// Sets the low-frequency RT60 to `seconds`.
    pub fn set_decay(&mut self, seconds: f32) {
        for i in 0..N {
            let dc = decay_gain(self.lengths[i], seconds, self.sample_rate);
            let nyquist = decay_gain(self.lengths[i], seconds * self.hf_ratio, self.sample_rate);
            // A one-pole with gain `dc` at DC and `nyquist` at Nyquist.
            let r = (nyquist / dc).clamp(0.0, 1.0);
            let p = (1.0 - r) / (1.0 + r);
            self.p[i] = p;
            let mut gain = dc;
            if self.grit.is_some() {
                // Never past the cap that keeps the gritty loop a
                // contraction (Slag's longest tank time stays well short of
                // it).
                gain = gain.min(MAX_GRIT_LOOP_GAIN);
            }
            self.b[i] = gain * (1.0 - p);
        }
    }

    /// Each line's loop gain: its absorption filter's gain at DC.
    #[cfg(test)]
    pub fn loop_gains(&self) -> [f32; N] {
        std::array::from_fn(|i| self.b[i] / (1.0 - self.p[i]))
    }

    /// Back to silence.
    pub fn clear(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        self.filter = [0.0; N];
        self.diffuse_left.clear();
        self.diffuse_right.clear();
    }

    /// One stereo sample in, one stereo sample out. `modulation` is the Mod
    /// control, 0 to 1.
    #[inline]
    pub fn process(&mut self, left: f32, right: f32, modulation: f32) -> [f32; 2] {
        let in_left = self.diffuse_left.process(left);
        let in_right = self.diffuse_right.process(right);
        let depth = self.mod_depth * modulation;

        let mut y = [0.0f32; N];
        for i in 0..N {
            // Keep every modulator running, so its phase does not depend
            // on the Mod setting's history.
            let offset = depth * self.modulators[i].next();
            y[i] = self.lines[i].read(self.lengths[i] + offset);
        }

        let mut out = [0.0f32; 2];
        for (i, &v) in y.iter().enumerate() {
            out[0] += v * hadamard_sign(5, i);
            out[1] += v * hadamard_sign(6, i);
        }

        for i in 0..N {
            self.filter[i] = flush(self.b[i] * y[i] + self.p[i] * self.filter[i]);
            y[i] = self.filter[i];
        }
        hadamard(&mut y);

        #[allow(clippy::cast_precision_loss)]
        let in_scale = 1.0 / (N as f32).sqrt();
        for (i, v) in y.iter_mut().enumerate() {
            *v += (in_left * hadamard_sign(1, i) + in_right * hadamard_sign(2, i)) * in_scale;
        }
        if let Some(grit) = &self.grit {
            grit.apply(&mut y);
        }
        for (line, &v) in self.lines.iter_mut().zip(&y) {
            line.write(flush(v));
        }

        let gain = self.output_gain * in_scale;
        [out[0] * gain, out[1] * gain]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRIT: Grit = Grit { drive: 0.75, ceiling: 0.25 };

    /// A seeded vector of 16 values, uniform in −1 to 1.
    #[allow(clippy::cast_precision_loss)]
    fn vector(seed: u32) -> [f32; 16] {
        let mut state = seed.max(1);
        std::array::from_fn(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
    }

    fn energy(v: &[f32; 16]) -> f32 {
        v.iter().map(|x| x * x).sum()
    }

    /// The grit never makes the lines louder as a whole (to rounding),
    /// never goes past its ceiling and is odd, at every level from far
    /// below the flush threshold to far above full scale, and it comes out
    /// finite for any finite input.
    #[test]
    fn grit_never_adds_energy() {
        for seed in 1..=64u32 {
            let shape = vector(seed);
            for i in -100_i32..=100 {
                // 1e-10 to 1e10, logarithmically.
                #[allow(clippy::cast_precision_loss)]
                let scale = 10f32.powf(i as f32 / 10.0);
                let v = shape.map(|x| x * scale);
                let mut out = v;
                GRIT.apply(&mut out);
                assert!(out.iter().all(|y| y.is_finite()), "seed {seed} scale {scale}: {out:?}");
                assert!(
                    energy(&out) <= energy(&v) * (1.0 + 1e-5),
                    "seed {seed} scale {scale}: energy {} grew from {}",
                    energy(&out),
                    energy(&v)
                );
                assert!(out.iter().all(|y| y.abs() <= GRIT.ceiling), "seed {seed} scale {scale}: past the ceiling");
                let mut negated = v.map(|x| -x);
                GRIT.apply(&mut negated);
                assert_eq!(negated, out.map(|y| -y), "seed {seed} scale {scale}: not odd");
            }
        }
        // Silence stays silence, and an infinite input still comes out
        // finite, at the ceiling.
        let mut zero = [0.0f32; 16];
        GRIT.apply(&mut zero);
        assert_eq!(zero, [0.0; 16]);
        let mut wild = vector(3);
        wild[5] = f32::INFINITY;
        GRIT.apply(&mut wild);
        assert!(wild.iter().all(|y| y.is_finite() && y.abs() <= GRIT.ceiling), "{wild:?}");
    }

    /// Below the ceiling, the drive distorts a quiet signal exactly as hard
    /// as a loud one: scaling the lines scales the result by the same
    /// amount. The result keeps the lines' energy but is not the lines
    /// merely scaled: on every pass the drive bends part of it (at least
    /// 0.1 % of the energy, for these evenly spread lines) into a new shape,
    /// and the loop runs it through again and again.
    #[test]
    fn grit_drives_quiet_and_loud_alike() {
        for seed in 1..=16u32 {
            let shape = vector(seed).map(|x| x * 1e-3);
            let mut reference = shape;
            GRIT.apply(&mut reference);
            assert!((energy(&reference) / energy(&shape) - 1.0).abs() < 1e-4, "seed {seed}: the drive lost energy");
            let cos = reference.iter().zip(&shape).map(|(a, b)| a * b).sum::<f32>()
                / (energy(&reference) * energy(&shape)).sqrt();
            assert!(1.0 - cos * cos > 1e-3, "seed {seed}: the drive left the lines untouched (cos {cos})");
            for scale in [1e-6f32, 1e-3, 1e-1] {
                let mut out = shape.map(|x| x * scale);
                GRIT.apply(&mut out);
                for (o, r) in out.iter().zip(&reference) {
                    assert!((o - r * scale).abs() <= 1e-4 * r.abs() * scale + 1e-12, "seed {seed} scale {scale}");
                }
            }
        }
    }
}
