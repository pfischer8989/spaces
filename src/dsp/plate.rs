//! Steel: a plate-type reverb built on the published "figure-eight tank"
//! topology (an input bandwidth filter and allpass diffusers feeding two
//! cross-coupled tank halves, each a modulated allpass, a delay, damping,
//! a second allpass and a second delay). The lengths, coefficients and
//! output taps are our own.
//!
//! The onset is immediate (no early-reflection gap) and the tail is dense
//! and bright. Decay is the low-frequency RT60: each half multiplies its
//! signal by the decay gain twice, and the gain is set from the whole
//! loop's length. Mod moves the two tank allpasses' delays with sine LFOs;
//! at Mod 0 every delay is fixed and the plate is exactly time-invariant.

use crate::dsp::parts::{Allpass, Diffuser, Lfo, Line, decay_gain, flush, ms_to_samples, one_pole_coefficient};

/// Input diffusers: `(milliseconds, coefficient)`.
const DIFFUSERS: [(f32, f32); 4] = [(1.37, 0.72), (1.03, 0.72), (3.71, 0.62), (2.71, 0.62)];
/// The input's bandwidth (a one-pole lowpass), in Hz.
const BANDWIDTH_HZ: f32 = 9_000.0;
/// The damping inside the tank (a one-pole lowpass), in Hz.
const DAMPING_HZ: f32 = 7_500.0;
/// The tank's modulated allpasses' coefficient.
const TANK_DIFFUSION_1: f32 = -0.68;
/// The tank's second allpasses' coefficient.
const TANK_DIFFUSION_2: f32 = 0.5;
/// Modulation depth at Mod 100 %, in milliseconds.
const MOD_DEPTH_MS: f32 = 0.45;
/// The wet output's level, set so Steel sits at about the same level as
/// Atrium and Nebula at the same Decay.
const OUTPUT_GAIN: f32 = 0.35;

/// One tank half's lengths in milliseconds: modulated allpass, first delay,
/// second allpass, second delay; and its LFO rate in Hz.
struct HalfDesign {
    ap1: f32,
    d1: f32,
    ap2: f32,
    d2: f32,
    lfo_hz: f32,
    lfo_phase: f32,
}

const HALF_A: HalfDesign = HalfDesign { ap1: 21.3, d1: 93.7, ap2: 61.3, d2: 79.1, lfo_hz: 0.83, lfo_phase: 0.0 };
const HALF_B: HalfDesign = HalfDesign { ap1: 29.9, d1: 89.3, ap2: 43.1, d2: 67.9, lfo_hz: 0.71, lfo_phase: 0.25 };

/// Output taps: which half, which part of it, how far back (ms), and sign.
#[derive(Clone, Copy)]
enum Part {
    D1,
    Ap2,
    D2,
}
const LEFT_TAPS: [(usize, Part, f32, f32); 7] = [
    (1, Part::D1, 8.9, 1.0),
    (1, Part::D1, 66.7, 1.0),
    (1, Part::Ap2, 21.7, -1.0),
    (1, Part::D2, 41.9, 1.0),
    (0, Part::D1, 47.3, -1.0),
    (0, Part::Ap2, 6.7, -1.0),
    (0, Part::D2, 23.9, -1.0),
];
const RIGHT_TAPS: [(usize, Part, f32, f32); 7] = [
    (0, Part::D1, 11.3, 1.0),
    (0, Part::D1, 71.9, 1.0),
    (0, Part::Ap2, 23.3, -1.0),
    (0, Part::D2, 49.1, 1.0),
    (1, Part::D1, 43.7, -1.0),
    (1, Part::Ap2, 9.1, -1.0),
    (1, Part::D2, 3.7, -1.0),
];

struct Half {
    ap1: Allpass,
    d1: Line,
    d1_len: f32,
    damp: f32,
    ap2: Allpass,
    d2: Line,
    d2_len: f32,
    lfo: Lfo,
}

impl Half {
    #[allow(clippy::cast_precision_loss)]
    fn new(design: &HalfDesign, mod_depth: usize, sample_rate: f32) -> Self {
        let d1 = ms_to_samples(design.d1, sample_rate);
        let d2 = ms_to_samples(design.d2, sample_rate);
        Self {
            ap1: Allpass::new(ms_to_samples(design.ap1, sample_rate), mod_depth),
            d1: Line::new(d1),
            d1_len: d1 as f32,
            damp: 0.0,
            ap2: Allpass::new(ms_to_samples(design.ap2, sample_rate), 0),
            d2: Line::new(d2),
            d2_len: d2 as f32,
            lfo: Lfo::new(design.lfo_hz, design.lfo_phase, sample_rate),
        }
    }

    fn clear(&mut self) {
        self.ap1.clear();
        self.d1.clear();
        self.damp = 0.0;
        self.ap2.clear();
        self.d2.clear();
    }

    /// The half's output: its second delay's oldest sample.
    #[inline]
    fn output(&self) -> f32 {
        self.d2.read(self.d2_len)
    }

    /// One sample into the half. `mod_offset` moves the first allpass.
    #[inline]
    fn process(&mut self, x: f32, gain: f32, damping: f32, mod_offset: f32) {
        let a = self.ap1.process(x, TANK_DIFFUSION_1, mod_offset);
        let delayed = self.d1.read(self.d1_len);
        self.d1.write(flush(a));
        self.damp = flush(self.damp + damping * (delayed - self.damp));
        let b = self.ap2.process(self.damp * gain, TANK_DIFFUSION_2, 0.0);
        self.d2.write(flush(b));
    }

    #[inline]
    fn tap(&self, part: Part, samples: f32) -> f32 {
        match part {
            Part::D1 => self.d1.read(samples),
            Part::Ap2 => self.ap2.tap(samples),
            Part::D2 => self.d2.read(samples),
        }
    }
}

pub struct Plate {
    bandwidth: f32,
    bandwidth_c: f32,
    diffuser: Diffuser,
    halves: [Half; 2],
    damping: f32,
    /// The decay gain, applied twice per half.
    gain: f32,
    /// The whole loop's length in samples, for the decay gain.
    loop_len: f32,
    /// Modulation depth at Mod 100 %, in samples.
    mod_depth: f32,
    /// Output taps in samples, per side.
    left_taps: [(usize, Part, f32, f32); 7],
    right_taps: [(usize, Part, f32, f32); 7],
    sample_rate: f32,
}

impl Plate {
    #[must_use]
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(sample_rate: f32) -> Self {
        let mod_depth = MOD_DEPTH_MS * 0.001 * sample_rate;
        let margin = mod_depth.ceil() as usize + 2;
        let halves = [Half::new(&HALF_A, margin, sample_rate), Half::new(&HALF_B, margin, sample_rate)];
        let loop_len: f32 = [HALF_A, HALF_B]
            .iter()
            .map(|h| [h.ap1, h.d1, h.ap2, h.d2].iter().map(|&ms| ms_to_samples(ms, sample_rate) as f32).sum::<f32>())
            .sum();
        let to_samples = |taps: [(usize, Part, f32, f32); 7]| {
            taps.map(|(half, part, ms, sign)| (half, part, ms_to_samples(ms, sample_rate) as f32, sign))
        };
        let mut plate = Self {
            bandwidth: 0.0,
            bandwidth_c: one_pole_coefficient(BANDWIDTH_HZ, sample_rate),
            diffuser: Diffuser::new(&DIFFUSERS, sample_rate),
            halves,
            damping: one_pole_coefficient(DAMPING_HZ, sample_rate),
            gain: 0.5,
            loop_len,
            mod_depth,
            left_taps: to_samples(LEFT_TAPS),
            right_taps: to_samples(RIGHT_TAPS),
            sample_rate,
        };
        plate.set_decay(1.0);
        plate
    }

    /// Sets the low-frequency RT60 to `seconds`.
    pub fn set_decay(&mut self, seconds: f32) {
        // Four gain stages per trip round the whole loop.
        self.gain = decay_gain(self.loop_len * 0.25, seconds, self.sample_rate);
    }

    /// Back to silence.
    pub fn clear(&mut self) {
        self.bandwidth = 0.0;
        self.diffuser.clear();
        for half in &mut self.halves {
            half.clear();
        }
    }

    /// One stereo sample in (summed to mono, as a plate is driven), one
    /// stereo sample out. `modulation` is the Mod control, 0 to 1.
    #[inline]
    pub fn process(&mut self, left: f32, right: f32, modulation: f32) -> [f32; 2] {
        let x = 0.5 * (left + right);
        self.bandwidth = flush(self.bandwidth + self.bandwidth_c * (x - self.bandwidth));
        let diffused = self.diffuser.process(self.bandwidth);

        let mut out = [0.0f32; 2];
        for (side, taps) in [&self.left_taps, &self.right_taps].into_iter().enumerate() {
            for &(half, part, samples, sign) in taps {
                out[side] += sign * self.halves[half].tap(part, samples);
            }
        }

        // Each half hears the other's output from the last trip round.
        let feedback = [self.halves[1].output() * self.gain, self.halves[0].output() * self.gain];
        let depth = self.mod_depth * modulation;
        for (half, fb) in self.halves.iter_mut().zip(feedback) {
            let offset = depth * half.lfo.next();
            half.process(diffused + fb, self.gain, self.damping, offset);
        }

        [out[0] * OUTPUT_GAIN, out[1] * OUTPUT_GAIN]
    }
}
