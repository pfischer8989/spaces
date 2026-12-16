//! The wet path: pre-delay → the selected machine → Tone. The plugin mixes
//! its output with the untouched dry guitar.
//!
//! - **Machine** picks Atrium, Steel, Nebula or Slag. A change crossfades the old
//!   machine's output into the new one over [`CROSSFADE_SECONDS`], so it
//!   never clicks; a machine that starts again starts from silence.
//! - **Decay** (0–1) maps per machine to an RT60 range
//!   ([`Machine::decay_range`]), exponentially, so equal knob turns are
//!   equal ratios of time. Slag's tank is set longer than that, to make up
//!   for what its drive takes ([`Machine::tank_seconds`]).
//! - **Pre-Delay** delays the wet signal only, 0 to [`MAX_PRE_DELAY_MS`].
//! - **Tone** (−1 to 1) is a first-order high shelf on the wet signal at
//!   [`TONE_HZ`], ±[`TONE_DB`] dB; 0 is flat.
//! - **Mod** (0–1) is each machine's modulation depth; 0 is static.

use aura::prelude::*;

use crate::dsp::fdn::{Fdn, FdnDesign, Grit, Motion};
use crate::dsp::parts::{Line, flush, one_pole_coefficient};
use crate::dsp::plate::Plate;

/// The reverb machines, in the Machine parameter's (ID 2) choice order.
/// AURA saves a choice as its index, so new machines are only ever appended
/// and existing entries never move.
#[derive(Debug, ParamEnum)]
pub enum Machine {
    Atrium,
    Steel,
    Nebula,
    Slag,
}

/// How many machines there are.
pub const MACHINES: usize = 4;

impl Machine {
    /// Every machine, in choice order.
    pub const ALL: [Machine; MACHINES] = [Machine::Atrium, Machine::Steel, Machine::Nebula, Machine::Slag];

    /// The RT60 range, in seconds, that Decay 0 % to 100 % covers.
    #[must_use]
    pub const fn decay_range(self) -> (f32, f32) {
        match self {
            Machine::Atrium => (0.3, 6.0),
            Machine::Steel => (0.4, 8.0),
            Machine::Nebula => (2.0, 60.0),
            Machine::Slag => (2.0, 60.0),
        }
    }

    /// The RT60, in seconds, for Decay `decay` (0 to 1).
    #[must_use]
    pub fn decay_seconds(self, decay: f32) -> f32 {
        let (lo, hi) = self.decay_range();
        lo * (hi / lo).powf(decay.clamp(0.0, 1.0))
    }

    /// The RT60, in seconds, the machine's tank is set to for Decay `decay`:
    /// [`decay_seconds`](Self::decay_seconds), except on Slag, whose drive
    /// shortens the tail. Slag's tank runs the same curve
    /// [`SLAG_TANK_STRETCH`] times as far, so it rings 2 s at Decay 0 and
    /// still about 60 s at 100 % with the drive (its tank set to 103 s).
    #[must_use]
    pub fn tank_seconds(self, decay: f32) -> f32 {
        match self {
            Machine::Atrium | Machine::Steel | Machine::Nebula => self.decay_seconds(decay),
            Machine::Slag => {
                let (lo, hi) = self.decay_range();
                lo * (hi / lo).powf(SLAG_TANK_STRETCH * decay.clamp(0.0, 1.0))
            }
        }
    }
}

/// How much further along its curve Slag's tank is set than Decay says:
/// the drive turns part of each pass into overtones that the damping takes
/// sooner, so without this the tail would ring only about two thirds as
/// long at the top of the range. Fitted to the measured low-frequency RT60
/// (see `slag_keeps_its_longest_decays`).
pub const SLAG_TANK_STRETCH: f32 = 1.16;

/// The longest pre-delay, in milliseconds.
pub const MAX_PRE_DELAY_MS: f32 = 500.0;
/// How long a machine change crossfades.
pub const CROSSFADE_SECONDS: f32 = 0.03;
/// Tone's shelf corner.
pub const TONE_HZ: f32 = 1_500.0;
/// Tone's shelf gain at either end.
pub const TONE_DB: f32 = 12.0;
/// Decay changes reach the machines' feedback gains every this many samples.
const REFRESH_SAMPLES: u32 = 32;
/// The reported tail: the pre-delay, this many RT60s (240 dB, past the
/// point where every machine has flushed to exact zero at
/// [`FLUSH`](crate::dsp::parts::FLUSH), −160 dBFS) and a margin that covers
/// the machines' fixed allpasses, which ring for up to about 1.6 s on their
/// own at the shortest decays.
const TAIL_RT60S: f32 = 4.0;
const TAIL_MARGIN_SECONDS: f32 = 1.0;

/// A big, smooth hall: 8 lines of 30–73 ms, gentle LFO movement.
const ATRIUM: FdnDesign = FdnDesign {
    lines_ms: &[29.7, 37.1, 41.1, 43.7, 53.9, 59.3, 67.1, 73.3],
    diffuser_left: &[(4.7, 0.7), (3.6, 0.7), (12.7, 0.62), (9.3, 0.62)],
    diffuser_right: &[(5.1, 0.7), (3.3, 0.7), (13.9, 0.62), (8.7, 0.62)],
    hf_ratio: 0.45,
    mod_depth_ms: 0.6,
    motion: Motion::Lfo(0.31, 0.97),
    output_gain: 1.0,
    grit: None,
};

/// Nebula's 16 line lengths, 61–191 ms; Slag's tank too.
const NEBULA_LINES_MS: &[f32] = &[
    61.3, 67.9, 73.1, 79.7, 86.3, 93.1, 101.9, 109.3, 117.7, 127.1, 136.9, 145.3, 156.7, 167.9, 178.3, 191.1,
];
/// Nebula's long input diffusers, left and right; Slag's too.
const NEBULA_DIFFUSER_LEFT: &[(f32, f32)] = &[
    (5.3, 0.75),
    (7.9, 0.75),
    (11.3, 0.75),
    (14.9, 0.75),
    (19.7, 0.72),
    (25.1, 0.72),
    (31.3, 0.7),
    (39.7, 0.7),
];
const NEBULA_DIFFUSER_RIGHT: &[(f32, f32)] = &[
    (5.9, 0.75),
    (7.1, 0.75),
    (12.1, 0.75),
    (15.7, 0.75),
    (18.9, 0.72),
    (26.3, 0.72),
    (29.9, 0.7),
    (41.3, 0.7),
];

/// A huge, dark, slowly drifting wash: 16 lines of 61–191 ms behind a long
/// diffuser chain, with slow random line movement.
const NEBULA: FdnDesign = FdnDesign {
    lines_ms: NEBULA_LINES_MS,
    diffuser_left: NEBULA_DIFFUSER_LEFT,
    diffuser_right: NEBULA_DIFFUSER_RIGHT,
    hf_ratio: 0.3,
    mod_depth_ms: 2.0,
    motion: Motion::Drift(2.3, 5.1),
    output_gain: 1.0,
    grit: None,
};

/// Nebula's wash, overdriven: the same lines, diffusers and drift, with
/// darker damping (the high end dies twice as fast as Nebula's) and a drive
/// in the loop. Every pass pushes the lines into a saturator against their
/// own level, so a quiet note growls as much as a loud one and the tail
/// stays dirty as it fades; the overtones and the chord's intermodulation
/// pile up pass after pass, so a held chord thickens and breaks up. A soft
/// clip at 0.25 on every line also compresses a loud or long cloud. The
/// drive shortens the tail, so the tank is set longer than Decay says
/// ([`Machine::tank_seconds`]), and every line's loop gain still stays
/// below the cap.
const SLAG: FdnDesign = FdnDesign {
    lines_ms: NEBULA_LINES_MS,
    diffuser_left: NEBULA_DIFFUSER_LEFT,
    diffuser_right: NEBULA_DIFFUSER_RIGHT,
    hf_ratio: 0.15,
    mod_depth_ms: 2.0,
    motion: Motion::Drift(2.3, 5.1),
    output_gain: 1.0,
    grit: Some(Grit { drive: 0.75, ceiling: 0.25 }),
};

/// The shared controls, as the plugin reads them for one sample.
#[derive(Clone, Copy, Debug)]
pub struct Controls {
    pub machine: Machine,
    /// 0 to 1.
    pub decay: f32,
    pub pre_delay_ms: f32,
    /// −1 (dark) to 1 (bright), 0 flat.
    pub tone: f32,
    /// 0 to 1.
    pub modulation: f32,
}

pub struct Engine {
    sample_rate: f32,
    pre_delay: [Line; 2],
    atrium: Fdn<8>,
    steel: Plate,
    nebula: Fdn<16>,
    slag: Fdn<16>,
    /// Each machine's crossfade gain, 0 to 1, by choice index.
    fade: [f32; MACHINES],
    /// Whether each machine is running (selected, or still fading out).
    running: [bool; MACHINES],
    fade_step: f32,
    tone_low: [f32; 2],
    tone_c: f32,
    /// Samples until the next Decay refresh.
    refresh_in: u32,
    tail_seconds: f32,
}

impl Engine {
    /// Builds every machine for `sample_rate` (this allocates), with
    /// `controls.machine` running.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(sample_rate: f32, controls: &Controls) -> Self {
        let pre_max = (MAX_PRE_DELAY_MS * 0.001 * sample_rate).ceil() as usize + 2;
        let mut engine = Self {
            sample_rate,
            pre_delay: [Line::new(pre_max), Line::new(pre_max)],
            atrium: Fdn::new(&ATRIUM, sample_rate),
            steel: Plate::new(sample_rate),
            nebula: Fdn::new(&NEBULA, sample_rate),
            slag: Fdn::new(&SLAG, sample_rate),
            fade: [0.0; MACHINES],
            running: [false; MACHINES],
            fade_step: 1.0 / (CROSSFADE_SECONDS * sample_rate).max(1.0),
            tone_low: [0.0; 2],
            tone_c: one_pole_coefficient(TONE_HZ, sample_rate),
            refresh_in: 0,
            tail_seconds: 0.0,
        };
        engine.reset(controls);
        engine
    }

    /// The sample rate the machines are built for.
    #[must_use]
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Back to silence, with only `controls.machine` running, fully in.
    pub fn reset(&mut self, controls: &Controls) {
        for line in &mut self.pre_delay {
            line.clear();
        }
        for m in 0..MACHINES {
            self.clear_machine(m);
        }
        let selected = controls.machine.to_index();
        self.fade = [0.0; MACHINES];
        self.running = [false; MACHINES];
        self.fade[selected] = 1.0;
        self.running[selected] = true;
        self.tone_low = [0.0; 2];
        self.refresh(controls);
    }

    /// The tail after the input stops, in samples, at the last settings
    /// `process` (or `reset`) saw.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn tail_samples(&self) -> u32 {
        (self.tail_seconds * self.sample_rate).ceil() as u32
    }

    fn clear_machine(&mut self, m: usize) {
        match Machine::ALL[m] {
            Machine::Atrium => self.atrium.clear(),
            Machine::Steel => self.steel.clear(),
            Machine::Nebula => self.nebula.clear(),
            Machine::Slag => self.slag.clear(),
        }
    }

    fn set_machine_decay(&mut self, m: usize, decay: f32) {
        let machine = Machine::ALL[m];
        let seconds = machine.tank_seconds(decay);
        match machine {
            Machine::Atrium => self.atrium.set_decay(seconds),
            Machine::Steel => self.steel.set_decay(seconds),
            Machine::Nebula => self.nebula.set_decay(seconds),
            Machine::Slag => self.slag.set_decay(seconds),
        }
    }

    /// Brings every running machine's decay, and the reported tail, up to
    /// `controls`.
    fn refresh(&mut self, controls: &Controls) {
        for m in 0..MACHINES {
            if self.running[m] {
                self.set_machine_decay(m, controls.decay);
            }
        }
        self.tail_seconds = controls.pre_delay_ms.clamp(0.0, MAX_PRE_DELAY_MS) * 0.001
            + TAIL_RT60S * controls.machine.tank_seconds(controls.decay)
            + TAIL_MARGIN_SECONDS;
        self.refresh_in = REFRESH_SAMPLES;
    }

    /// One stereo sample of guitar in, one stereo sample of wet signal out.
    #[inline]
    pub fn process(&mut self, left: f32, right: f32, controls: &Controls) -> [f32; 2] {
        if self.refresh_in == 0 {
            self.refresh(controls);
        }
        self.refresh_in -= 1;

        // Pre-delay: write, then read back `delay` samples ago (0 = now).
        self.pre_delay[0].write(left);
        self.pre_delay[1].write(right);
        let delay = controls.pre_delay_ms.clamp(0.0, MAX_PRE_DELAY_MS) * 0.001 * self.sample_rate + 1.0;
        let in_left = self.pre_delay[0].read(delay);
        let in_right = self.pre_delay[1].read(delay);

        let selected = controls.machine.to_index();
        let mut wet = [0.0f32; 2];
        for m in 0..MACHINES {
            let is_selected = m == selected;
            if !is_selected && !self.running[m] {
                continue;
            }
            if !self.running[m] {
                // Starting again: from silence, at the current decay.
                self.clear_machine(m);
                self.set_machine_decay(m, controls.decay);
                self.running[m] = true;
            }
            self.fade[m] = if is_selected {
                (self.fade[m] + self.fade_step).min(1.0)
            } else {
                (self.fade[m] - self.fade_step).max(0.0)
            };
            let out = match Machine::ALL[m] {
                Machine::Atrium => self.atrium.process(in_left, in_right, controls.modulation),
                Machine::Steel => self.steel.process(in_left, in_right, controls.modulation),
                Machine::Nebula => self.nebula.process(in_left, in_right, controls.modulation),
                Machine::Slag => self.slag.process(in_left, in_right, controls.modulation),
            };
            wet[0] += out[0] * self.fade[m];
            wet[1] += out[1] * self.fade[m];
            if !is_selected && self.fade[m] == 0.0 {
                self.running[m] = false;
            }
        }

        // Tone: a high shelf, split as low + high and the high scaled.
        let shelf = (controls.tone.clamp(-1.0, 1.0) * TONE_DB * (std::f32::consts::LN_10 / 20.0)).exp();
        for (w, low) in wet.iter_mut().zip(&mut self.tone_low) {
            *low = flush(*low + self.tone_c * (*w - *low));
            *w = *low + (*w - *low) * shelf;
        }
        wet
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aura::prelude::ParamEnum;

    #[test]
    fn machine_choice_order_is_fixed() {
        // The saved-project contract: new machines are appended only.
        assert_eq!(Machine::variant_names(), ["Atrium", "Steel", "Nebula", "Slag"].as_slice());
        for (i, m) in Machine::ALL.into_iter().enumerate() {
            assert_eq!(m.to_index(), i);
            assert_eq!(Machine::from_index(i), m);
        }
    }

    #[test]
    fn decay_maps_each_machine_to_its_range_monotonically() {
        for m in Machine::ALL {
            let (lo, hi) = m.decay_range();
            assert!((m.decay_seconds(0.0) - lo).abs() < 1e-4 * lo, "{m:?} at 0");
            assert!((m.decay_seconds(1.0) - hi).abs() < 1e-4 * hi, "{m:?} at 1");
            let mut last = 0.0;
            for i in 0..=20 {
                #[allow(clippy::cast_precision_loss)]
                let t = m.decay_seconds(i as f32 / 20.0);
                assert!(t > last, "{m:?}: decay is not monotonic");
                last = t;
            }
        }
    }

    /// Every choice index runs its own machine: an impulse through each one
    /// comes out different from every other's, so no machine falls through
    /// to another.
    #[test]
    fn every_machine_index_runs_its_own_machine() {
        let sr = 48_000.0;
        let outputs: Vec<Vec<f32>> = Machine::ALL
            .into_iter()
            .map(|machine| {
                let controls = Controls { machine, decay: 0.5, pre_delay_ms: 0.0, tone: 0.0, modulation: 0.0 };
                let mut engine = Engine::new(sr, &controls);
                (0..9_600)
                    .map(|n| {
                        let x = if n == 0 { 1.0 } else { 0.0 };
                        engine.process(x, x, &controls)[0]
                    })
                    .collect()
            })
            .collect();
        for (i, a) in outputs.iter().enumerate() {
            assert!(a.iter().any(|&s| s != 0.0), "{:?} is silent", Machine::ALL[i]);
            for (j, b) in outputs.iter().enumerate().skip(i + 1) {
                assert!(a != b, "{:?} and {:?} sound the same", Machine::ALL[i], Machine::ALL[j]);
            }
        }
    }

    /// Slag's loop is a contraction at every Decay and sample rate: every
    /// line's loop gain is exactly its decay gain for the tank's RT60 (60 dB
    /// over that time, spread over the line's length), so the cap never
    /// binds, and it stays below 1, so (the grit never adding energy) the
    /// tail always dies away. Even at the tank's longest setting, 103 s, the
    /// shortest line's gain is about 0.996.
    #[test]
    fn slag_loop_gain_stays_below_one() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fdn: Fdn<16> = Fdn::new(&SLAG, sr);
            for i in 0..=20 {
                #[allow(clippy::cast_precision_loss)]
                let decay = i as f32 / 20.0;
                let rt60 = Machine::Slag.tank_seconds(decay);
                fdn.set_decay(rt60);
                for (line, g) in fdn.loop_gains().into_iter().enumerate() {
                    assert!(g > 0.0 && g < 0.997, "sr={sr} decay {decay} line {line}: loop gain {g}");
                    #[allow(clippy::cast_precision_loss)]
                    let samples = crate::dsp::parts::ms_to_samples(NEBULA_LINES_MS[line], sr) as f32;
                    let want = 10f32.powf(-3.0 * samples / (rt60 * sr));
                    assert!(
                        (g / want - 1.0).abs() < 1e-5,
                        "sr={sr} decay {decay} line {line}: loop gain {g}, want {want}"
                    );
                }
            }
        }
    }

    /// Slag's tank follows Decay's curve further, so its tail still covers
    /// 2–60 s with the drive; every other machine's tank is set to exactly
    /// the Decay time.
    #[test]
    fn tank_times_follow_decay() {
        for m in Machine::ALL {
            for i in 0..=10 {
                #[allow(clippy::cast_precision_loss)]
                let decay = i as f32 / 10.0;
                let (tank, nominal) = (m.tank_seconds(decay), m.decay_seconds(decay));
                if matches!(m, Machine::Slag) {
                    assert!(tank >= nominal, "{m:?} at {decay}: tank {tank} s, Decay {nominal} s");
                } else {
                    assert_eq!(tank.to_bits(), nominal.to_bits(), "{m:?} at {decay}");
                }
            }
        }
        assert!((Machine::Slag.tank_seconds(0.0) - 2.0).abs() < 1e-4);
        let top = Machine::Slag.tank_seconds(1.0);
        assert!(top > 100.0 && top < 106.0, "Slag's longest tank time {top} s");
    }
}
