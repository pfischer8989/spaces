//! Spaces — ambient reverb guitar pedal: an audio-input effect on AURA
//! (CLAP).
//!
//! Four reverb machines (Atrium, a big hall; Steel, a bright plate; Nebula,
//! a huge ambient wash; Slag, Nebula's wash overdriven) behind
//! one set of pedal-style controls: Machine, Decay, Pre-Delay, Mix, Tone and
//! Mod (`docs/spaces-plan.md`, sections 3, 4 and 6).
//!
//! Signal flow: audio in (mono or stereo) → the dry guitar, untouched, and
//! the wet path (pre-delay → the selected machine → Tone) → dry/wet mix →
//! output. The dry path adds no latency: `latency()` is 0 and every delay
//! (pre-delay included) is on the wet signal only.
//!
//! ```bash
//! cargo aura build --clap --release
//! cargo aura install --clap --release
//! ```

use std::sync::Arc;

use aura::prelude::*;

mod dsp;
mod editor;
mod first_frame;
#[cfg(test)]
mod test_support;

use crate::dsp::engine::{Controls, Engine, Machine};

// ---------------------------------------------------------------------------
// Params
// ---------------------------------------------------------------------------

/// The parameter register is in `vision.md` ("Parameters"). New controls
/// take the next free ID, starting at 7; no ID is retired yet.
#[derive(Params)]
pub struct SpacesParams {
    /// Dry/wet balance (see [`mix_gains`] for the law).
    #[param(
        id = 1,
        name = "Mix",
        range = "linear(0, 1)",
        default = 0.5,
        unit = "%",
        smooth = "linear(10)"
    )]
    pub mix: FloatParam,
    /// The reverb machine. Saved as the choice index; new machines are only
    /// ever appended.
    #[param(id = 2, name = "Machine", default = 0)]
    pub machine: EnumParam<Machine>,
    /// The reverb time, 0–100 % mapped per machine to its own range
    /// ([`Machine::decay_range`]).
    #[param(
        id = 3,
        name = "Decay",
        range = "linear(0, 1)",
        default = 0.5,
        unit = "%",
        smooth = "linear(10)"
    )]
    pub decay: FloatParam,
    /// The gap before the reverb's onset, on the wet signal only.
    #[param(
        id = 4,
        name = "Pre-Delay",
        range = "linear(0, 500)",
        default = 20.0,
        unit = "ms",
        smooth = "linear(50)"
    )]
    pub pre_delay: FloatParam,
    /// The reverb's high end: −100 % dark, 0 flat, +100 % bright.
    #[param(
        id = 5,
        name = "Tone",
        range = "linear(-1, 1)",
        default = 0.0,
        unit = "%",
        smooth = "linear(10)"
    )]
    pub tone: FloatParam,
    /// The machine's modulation depth; 0 is exactly static.
    #[param(
        id = 6,
        name = "Mod",
        range = "linear(0, 1)",
        default = 0.25,
        unit = "%",
        smooth = "linear(10)"
    )]
    pub modulation: FloatParam,
}

impl SpacesParams {
    /// The wet path's controls at their targets (no smoothing), for `init`
    /// and `reset`.
    fn targets(&self) -> Controls {
        Controls {
            machine: self.machine.value(),
            decay: self.decay.value(),
            pre_delay_ms: self.pre_delay.value(),
            tone: self.tone.value(),
            modulation: self.modulation.value(),
        }
    }
}

/// The Mix law (plan section 4.1): the dry guitar stays at unity up to 50 %
/// while the wet rises to unity; above 50 % the dry falls to silence at
/// 100 %. Returns `(dry gain, wet gain)`. Mix 0 is exactly `(1, 0)`.
#[must_use]
pub fn mix_gains(mix: f32) -> (f32, f32) {
    let mix = mix.clamp(0.0, 1.0);
    ((2.0 * (1.0 - mix)).min(1.0), (2.0 * mix).min(1.0))
}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct Spaces;

pub struct DspState {
    engine: Engine,
}

impl PluginLogic for Spaces {
    type Params = SpacesParams;
    type DspState = DspState;

    fn info() -> PluginInfo {
        let mut info = PluginInfo::new("Spaces", "cListen4", env!("CARGO_PKG_VERSION"), "spaces-aura");
        info.clap_id = "net.clisten4.spaces";
        info.category = PluginCategory::Effect;
        info
    }

    fn bus_layouts() -> Vec<BusLayout> {
        BusLayout::stereo_and_mono()
    }

    fn init(params: &Self::Params, sample_rate: f64) -> Self::DspState {
        #[allow(clippy::cast_possible_truncation)]
        let sr = sample_rate as f32;
        DspState { engine: Engine::new(sr, &params.targets()) }
    }

    fn reset(state: &mut Self::DspState, params: &Self::Params, config: &AudioConfig) {
        #[allow(clippy::cast_possible_truncation)]
        let sr = config.sample_rate as f32;
        let controls = params.targets();
        if (sr - state.engine.sample_rate()).abs() < 0.5 {
            state.engine.reset(&controls);
        } else {
            // A new rate resizes every delay line: allowed here, never in
            // `process`.
            state.engine = Engine::new(sr, &controls);
        }
    }

    fn process(
        state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        _context: &mut ProcessContext,
    ) -> ProcessStatus {
        let machine = params.machine.value();
        let n = buffer.num_samples();
        let ins = buffer.num_inputs();
        let outs = buffer.num_outputs();
        let channels = outs.min(2);
        // Any output beyond the two the effect handles stays silent.
        for c in channels..outs {
            buffer.output(c).fill(0.0);
        }

        for s in 0..n {
            // Read every input sample before writing any output, so an
            // in-place host buffer is safe.
            let mut dry = [0.0f32; 2];
            for (c, d) in dry.iter_mut().enumerate().take(ins.min(2)) {
                *d = buffer.input(c)[s];
            }
            // A mono input feeds both sides of the wet path.
            let (left, right) = if ins >= 2 { (dry[0], dry[1]) } else { (dry[0], dry[0]) };

            let (dry_gain, wet_gain) = mix_gains(params.mix.read());
            let controls = Controls {
                machine,
                decay: params.decay.read(),
                pre_delay_ms: params.pre_delay.read(),
                tone: params.tone.read(),
                modulation: params.modulation.read(),
            };
            let wet = state.engine.process(left, right, &controls);

            for (c, (&d, &w)) in dry.iter().zip(&wet).enumerate().take(channels) {
                buffer.output(c)[s] = d * dry_gain + w * wet_gain;
            }
        }
        ProcessStatus::Continue
    }

    fn latency(_state: &Self::DspState) -> u32 {
        // The dry guitar is never late (vision.md, "Principles").
        0
    }

    fn tail_length(state: &Self::DspState) -> u32 {
        state.engine.tail_samples()
    }

    fn editor(params: Arc<Self::Params>) -> Option<Box<dyn Editor>> {
        editor::create_editor(params)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::engine::{CROSSFADE_SECONDS, MACHINES};
    use crate::test_support::{
        assert_finite, brightness, correlation, count_allocations, impulse, max_step, noise, off_band_share, peak,
        render_plugin, render_plugin_with, rms, rt60, share_near, sine, slope_rt60, test_signal, write_wav,
    };

    /// The layouts the plugin declares, by index: 0 = stereo, 1 = mono.
    const STEREO: usize = 0;
    const MONO: usize = 1;
    const SR: f64 = 48_000.0;
    /// "Bounded": no runaway. Loud noise into the longest decay with Tone
    /// fully bright peaks at a few times full scale; this is far above that
    /// and far below a feedback blow-up.
    const PEAK_LIMIT: f32 = 16.0;

    fn channels_of(layout: usize) -> usize {
        Spaces::bus_layouts()[layout].main_input_channels() as usize
    }

    /// A distinct, deterministic test signal per input channel.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn guitar_input(channels: usize, sample_rate: f32, seconds: f32) -> Vec<Vec<f32>> {
        (0..channels)
            .map(|c| test_signal(110.0 * (c + 1) as f32, sample_rate, seconds, 11 + c as u32))
            .collect()
    }

    /// Params on `machine` at `decay` and `mix`, Mod 0 and Pre-Delay 0
    /// (so properties are exact), the rest at their defaults.
    fn params_for(machine: Machine, decay: f64, mix: f64) -> SpacesParams {
        let params = SpacesParams::default();
        params.machine.set_value(machine);
        params.decay.set_value(decay);
        params.mix.set_value(mix);
        params.modulation.set_value(0.0);
        params.pre_delay.set_value(0.0);
        params
    }

    /// Seconds to frames at `sr`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn frames(seconds: f32, sr: f64) -> usize {
        (f64::from(seconds) * sr).round() as usize
    }

    /// The reported tail, in samples, for these params at `sr`.
    fn tail_at(params: &SpacesParams, sr: f64) -> usize {
        let state = Spaces::init(params, sr);
        Spaces::tail_length(&state) as usize
    }

    fn first_nonzero(x: &[f32]) -> Option<usize> {
        x.iter().position(|&s| s != 0.0)
    }

    // ── Identity and effect contract ───────────────────────────────

    #[test]
    fn identity_is_spaces_by_clisten4() {
        aura_test::assert_valid_info::<Spaces>();
        let info = Spaces::info();
        assert_eq!(info.name, "Spaces");
        assert_eq!(info.vendor, "cListen4");
        assert_eq!(info.clap_id, "net.clisten4.spaces");
        assert_eq!(info.bundle_id, "spaces-aura");
        assert_eq!(env!("CARGO_PKG_NAME"), "spaces-aura");
    }

    #[test]
    fn info_is_audio_effect_without_midi() {
        let info = Spaces::info();
        assert_eq!(info.category, PluginCategory::Effect);
        assert!(!info.accepts_midi_in, "an audio effect takes no MIDI in");
        assert!(!info.emits_midi);
        assert_eq!(info.voice_count, 0, "an audio effect advertises no voices");
        assert_eq!(info.voice_capacity, 0);
        // Stereo in/out (the host default) plus mono in/out.
        assert_eq!(Spaces::bus_layouts(), BusLayout::stereo_and_mono());
        assert_eq!(channels_of(STEREO), 2);
        assert_eq!(channels_of(MONO), 1);
    }

    // ── Parameters and state ───────────────────────────────────────

    #[test]
    fn params_and_state_follow_the_aura_contract() {
        aura_test::assert_no_duplicate_param_ids::<Spaces>();
        aura_test::assert_param_count_matches::<Spaces>();
        aura_test::assert_param_defaults_match::<Spaces>();
        aura_test::assert_state_round_trip::<Spaces>();
        aura_test::assert_corrupt_state_no_crash::<Spaces>();
        aura_test::assert_empty_state_no_crash::<Spaces>();
    }

    /// The parameter register in `vision.md` ("Parameters"): every ID keeps
    /// its name, range, default and unit, and the next free ID is 7.
    #[test]
    fn parameters_match_the_register() {
        use aura::params::ParamUnit;
        let params = SpacesParams::default();
        assert_eq!(SpacesParamsParamId::Mix.id(), 1);
        let infos = params.param_infos();
        assert_eq!(infos.len(), 6);
        let expect = |id: u32, name: &str, min: f64, max: f64, default: f64| {
            let info = infos.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("param {id} is missing"));
            assert_eq!(info.name, name, "param {id}'s name");
            assert_eq!(info.range.min(), min, "{name}'s minimum");
            assert_eq!(info.range.max(), max, "{name}'s maximum");
            assert_eq!(info.default_plain, default, "{name}'s default");
            assert_eq!(params.get_plain(id), Some(default), "{name} does not start at its default");
            *info
        };
        assert!(matches!(expect(1, "Mix", 0.0, 1.0, 0.5).unit, ParamUnit::Percent));
        expect(2, "Machine", 0.0, 3.0, 0.0);
        assert!(matches!(expect(3, "Decay", 0.0, 1.0, 0.5).unit, ParamUnit::Percent));
        assert!(matches!(expect(4, "Pre-Delay", 0.0, 500.0, 20.0).unit, ParamUnit::Milliseconds));
        assert!(matches!(expect(5, "Tone", -1.0, 1.0, 0.0).unit, ParamUnit::Percent));
        assert!(matches!(expect(6, "Mod", 0.0, 1.0, 0.25).unit, ParamUnit::Percent));
        assert!(params.get_plain(7).is_none(), "ID 7 is the next free ID");
        assert_eq!(params.machine.value(), Machine::Atrium);
    }

    /// AURA saves a choice as its index, so the machine order is part of
    /// every saved project: Atrium 0, Steel 1, Nebula 2, Slag 3.
    #[test]
    fn machine_saves_as_its_choice_index() {
        for (i, machine) in Machine::ALL.into_iter().enumerate() {
            let params = SpacesParams::default();
            params.machine.set_value(machine);
            #[allow(clippy::cast_precision_loss)]
            let index = i as f64;
            assert_eq!(params.get_plain(2), Some(index), "{machine:?} is not saved as {i}");
            let restored = SpacesParams::default();
            restored.set_plain(2, index);
            assert_eq!(restored.machine.value(), machine);
        }
    }

    #[test]
    fn mix_law_keeps_the_dry_at_unity_up_to_half() {
        assert_eq!(mix_gains(0.0), (1.0, 0.0));
        assert_eq!(mix_gains(0.25), (1.0, 0.5));
        assert_eq!(mix_gains(0.5), (1.0, 1.0));
        assert_eq!(mix_gains(0.75), (0.5, 1.0));
        assert_eq!(mix_gains(1.0), (0.0, 1.0));
        let mut last = (1.0, 0.0);
        for i in 0..=100 {
            #[allow(clippy::cast_precision_loss)]
            let (dry, wet) = mix_gains(i as f32 / 100.0);
            assert!(dry <= last.0 && wet >= last.1, "the mix law is not monotonic at {i} %");
            last = (dry, wet);
        }
    }

    // ── The dry path ───────────────────────────────────────────────

    /// Mix 0 is the guitar, bit for bit, whatever the machine and the other
    /// controls: the wet path never touches the dry.
    #[test]
    fn mix_zero_passes_the_guitar_through_bit_exact() {
        for layout in [STEREO, MONO] {
            for block in [1usize, 64, 512, 4096] {
                for (k, machine) in Machine::ALL.into_iter().enumerate() {
                    let params = params_for(machine, if k == 1 { 1.0 } else { 0.0 }, 0.0);
                    params.tone.set_value(if k == 0 { -1.0 } else { 1.0 });
                    params.modulation.set_value(1.0);
                    params.pre_delay.set_value(if k == 2 { 500.0 } else { 0.0 });
                    let input = guitar_input(channels_of(layout), 48_000.0, 0.25);
                    let n = input[0].len();
                    let out = render_plugin::<Spaces>(&params, SR, block, layout, &input, n);
                    assert_eq!(out.len(), input.len());
                    for (c, (o, i)) in out.iter().zip(&input).enumerate() {
                        assert!(o == i, "layout {layout} block {block} {machine:?} ch {c}: output is not the bit-exact input");
                    }
                }
            }
        }
    }

    /// No dry latency: `latency()` is 0 at every rate, and with the reverb
    /// in (Mix 50 %, no pre-delay) an impulse still comes out on its own
    /// sample, at unity, with nothing before it.
    #[test]
    fn the_dry_guitar_is_never_late() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let state = Spaces::init(&SpacesParams::default(), sr);
            assert_eq!(Spaces::latency(&state), 0, "sr={sr}");
        }
        let at = 300;
        for layout in [STEREO, MONO] {
            for machine in Machine::ALL {
                let params = params_for(machine, 0.5, 0.5);
                let input = vec![impulse(2_048, at); channels_of(layout)];
                let out = render_plugin::<Spaces>(&params, SR, 64, layout, &input, 2_048);
                for (c, ch) in out.iter().enumerate() {
                    assert_eq!(first_nonzero(ch), Some(at), "layout {layout} {machine:?} ch {c}: output before the input");
                    assert_eq!(ch[at], 1.0, "layout {layout} {machine:?} ch {c}: the dry impulse is not on time at unity");
                }
            }
        }
    }

    // ── Robustness ─────────────────────────────────────────────────

    #[test]
    fn silence_in_silence_out() {
        for layout in [STEREO, MONO] {
            for machine in Machine::ALL {
                let params = params_for(machine, 1.0, 1.0);
                params.modulation.set_value(1.0);
                let out = render_plugin::<Spaces>(&params, 44_100.0, 256, layout, &[], 22_050);
                assert!(
                    out.iter().flatten().all(|&s| s == 0.0),
                    "layout {layout} {machine:?}: silence in did not give silence out"
                );
            }
        }
    }

    #[test]
    fn renders_across_sample_rates_and_block_sizes() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for block in [1usize, 64, 512, 4096] {
                for layout in [STEREO, MONO] {
                    for machine in Machine::ALL {
                        let params = params_for(machine, 1.0, 1.0);
                        params.modulation.set_value(1.0);
                        params.tone.set_value(1.0);
                        #[allow(clippy::cast_possible_truncation)]
                        let input = guitar_input(channels_of(layout), sr as f32, 0.1);
                        let n = input[0].len();
                        let out = render_plugin::<Spaces>(&params, sr, block, layout, &input, n);
                        let what = format!("sr={sr} block={block} layout={layout} {machine:?}");
                        assert_finite(&out, &what);
                        assert!(peak(&out) < PEAK_LIMIT, "{what}: peak {}", peak(&out));
                    }
                }
            }
        }
    }

    /// The longest decay, full modulation and either Tone extreme, fed loud
    /// noise and then an impulse: the output stays finite and bounded.
    #[test]
    fn output_stays_bounded_at_the_longest_decay() {
        for machine in Machine::ALL {
            for tone in [-1.0, 1.0] {
                let params = params_for(machine, 1.0, 1.0);
                params.modulation.set_value(1.0);
                params.tone.set_value(tone);
                let n = frames(3.0, SR);
                let mut x = noise(n, 0.5, 17);
                for s in &mut x[frames(2.0, SR)..] {
                    *s = 0.0;
                }
                x[frames(2.5, SR)] = 1.0;
                let input = vec![x.clone(), x];
                let out = render_plugin::<Spaces>(&params, SR, 512, STEREO, &input, n);
                let what = format!("{machine:?} tone {tone}");
                assert_finite(&out, &what);
                assert!(peak(&out) < PEAK_LIMIT, "{what}: peak {}", peak(&out));
            }
        }
    }

    /// Subnormal input never reaches the machines' state: the wet path
    /// flushes it, so the output is exact silence (and never NaN or slow).
    #[test]
    fn denormal_input_is_flushed() {
        for machine in Machine::ALL {
            let params = params_for(machine, 1.0, 1.0);
            let x: Vec<f32> = noise(24_000, 1.0, 9).iter().map(|s| s * 1e-39).collect();
            assert!(x.iter().any(|s| s.is_subnormal()));
            let input = vec![x.clone(), x];
            let out = render_plugin::<Spaces>(&params, SR, 256, STEREO, &input, 24_000);
            assert!(out.iter().flatten().all(|&s| s == 0.0), "{machine:?}: subnormal input reached the output");
        }
    }

    /// An impulse rings out and then returns to exact silence before the
    /// reported tail ends, so a host that stops after `tail_length()` cuts
    /// nothing.
    #[test]
    fn the_tail_returns_to_silence_within_tail_length() {
        for machine in Machine::ALL {
            let params = params_for(machine, 0.0, 1.0);
            params.modulation.set_value(0.25);
            params.pre_delay.set_value(20.0);
            let tail = tail_at(&params, SR);
            let n = tail + 4_096;
            let input = vec![impulse(n, 0); 2];
            let out = render_plugin::<Spaces>(&params, SR, 512, STEREO, &input, n);
            for (c, ch) in out.iter().enumerate() {
                assert!(ch[..tail].iter().any(|&s| s != 0.0), "{machine:?} ch {c}: no tail at all");
                let last = ch.iter().rposition(|&s| s != 0.0).unwrap_or(0);
                assert!(last < tail, "{machine:?} ch {c}: sound at {last}, after the reported tail {tail}");
            }
        }
        // The tail follows Decay and Pre-Delay.
        for machine in Machine::ALL {
            let short = tail_at(&params_for(machine, 0.0, 0.5), SR);
            let long = tail_at(&params_for(machine, 1.0, 0.5), SR);
            assert!(long > short, "{machine:?}: the tail does not grow with Decay");
            let late = params_for(machine, 0.0, 0.5);
            late.pre_delay.set_value(500.0);
            // 500 ms at 48 kHz, give or take the rounding of the sum.
            let with_pre_delay = tail_at(&late, SR);
            assert!(
                with_pre_delay.abs_diff(short + 24_000) <= 1,
                "{machine:?}: the tail {with_pre_delay} does not include the pre-delay (without it: {short})"
            );
        }
    }

    // ── Reverb properties ──────────────────────────────────────────

    /// The low-frequency RT60, measured from an impulse, is the Decay
    /// control's time for the machine within 30 %, and grows with Decay.
    #[test]
    fn decay_time_follows_the_decay_control() {
        let sr = 44_100.0;
        for machine in Machine::ALL {
            // The long-range machines (Nebula and Slag, 2–60 s) are measured
            // at the short end, to keep the renders short.
            let settings: [f32; 3] = if machine.decay_range().1 > 30.0 { [0.0, 0.15, 0.3] } else { [0.2, 0.5, 0.8] };
            let mut last = 0.0;
            for decay in settings {
                let nominal = machine.decay_seconds(decay);
                let params = params_for(machine, f64::from(decay), 1.0);
                let n = frames(nominal + 0.3, sr);
                let input = vec![impulse(n, 0); 2];
                let out = render_plugin::<Spaces>(&params, sr, 512, STEREO, &input, n);
                #[allow(clippy::cast_possible_truncation)]
                let measured = rt60(&out[0], sr as f32);
                assert!(
                    (measured / nominal - 1.0).abs() < 0.3,
                    "{machine:?} decay {decay}: RT60 {measured:.2} s, want {nominal:.2} s"
                );
                assert!(measured > last, "{machine:?}: RT60 does not grow with Decay at {decay}");
                last = measured;
            }
        }
    }

    /// Pre-Delay moves the wet onset by exactly its time; nothing comes out
    /// of the wet path before it.
    #[test]
    fn pre_delay_moves_the_wet_onset() {
        let at = 1_000;
        let n = 24_000;
        for machine in Machine::ALL {
            let onset = |ms: f64| {
                let params = params_for(machine, 0.5, 1.0);
                params.pre_delay.set_value(ms);
                let input = vec![impulse(n, at); 2];
                let out = render_plugin::<Spaces>(&params, SR, 256, STEREO, &input, n);
                first_nonzero(&out[0]).unwrap_or_else(|| panic!("{machine:?} pre-delay {ms}: no wet signal"))
            };
            let base = onset(0.0);
            assert!(base > at && base < at + 4_800, "{machine:?}: wet onset {base} with no pre-delay");
            assert_eq!(onset(100.0), base + 4_800, "{machine:?}: 100 ms pre-delay");
            assert_eq!(onset(250.0), base + 12_000, "{machine:?}: 250 ms pre-delay");
        }
    }

    /// Tone darkens or brightens the wet signal (the dry is untouched: see
    /// `mix_zero_passes_the_guitar_through_bit_exact`).
    ///
    /// The ±12 dB shelf at 1.5 kHz moves everything above 3 kHz by at
    /// least ±6.8 dB (±4.8× in energy), so the high-end energy moves by
    /// more than 3× each way. The high-end share must move the same way
    /// too, so a plain level change (no tilt) fails. The share alone is a
    /// ratio capped below 1, and the one-pole split counts mids as "high",
    /// so it only moves by about 10 % even at full Tone.
    #[test]
    fn tone_tilts_the_wet_signal() {
        let n = frames(0.5, SR);
        for machine in Machine::ALL {
            let measure = |tone: f64| {
                let params = params_for(machine, 0.5, 1.0);
                params.tone.set_value(tone);
                let x = noise(n, 0.5, 23);
                let out = render_plugin::<Spaces>(&params, SR, 256, STEREO, &[x.clone(), x], n);
                #[allow(clippy::cast_possible_truncation)]
                let share = brightness(&out[0], 3_000.0, SR as f32);
                let energy: f32 = out[0].iter().map(|s| s * s).sum();
                (share, share * energy)
            };
            let ((dark, dark_high), (flat, flat_high), (bright, bright_high)) =
                (measure(-1.0), measure(0.0), measure(1.0));
            assert!(
                dark < flat && flat < bright,
                "{machine:?}: high-end share dark {dark}, flat {flat}, bright {bright}"
            );
            assert!(
                dark_high < flat_high / 3.0 && bright_high > 3.0 * flat_high,
                "{machine:?}: high-end energy dark {dark_high}, flat {flat_high}, bright {bright_high}"
            );
        }
    }

    /// Mod 0 is exactly static (the reverb is time-invariant: a later
    /// impulse gives the same response, later); Mod moves the tail over
    /// time, so the same impulse later sounds different.
    #[test]
    fn mod_moves_the_tail_and_zero_is_static() {
        let n = 24_000;
        let shift = 1_500;
        for machine in Machine::ALL {
            let render = |modulation: f64, at: usize| {
                let params = params_for(machine, 0.5, 1.0);
                params.modulation.set_value(modulation);
                let input = vec![impulse(n + shift, at); 2];
                render_plugin::<Spaces>(&params, SR, 256, STEREO, &input, n + shift)
            };
            let (early, late) = (render(0.0, 0), render(0.0, shift));
            for c in 0..2 {
                assert!(early[c][..n] == late[c][shift..], "{machine:?} ch {c}: Mod 0 is not time-invariant");
            }
            let (early, late) = (render(1.0, 0), render(1.0, shift));
            let diff: Vec<f32> = early[0][..n].iter().zip(&late[0][shift..]).map(|(a, b)| a - b).collect();
            assert!(
                rms(&diff) > 0.1 * rms(&early[0][..n]),
                "{machine:?}: Mod 100 % hardly changes the tail over time"
            );
        }
    }

    /// A guitar on the left only, or the same on both sides, still gives a
    /// tail on both sides, and the two sides are decorrelated.
    #[test]
    fn the_tail_is_wide_stereo() {
        let n = frames(1.0, SR);
        for machine in Machine::ALL {
            for both in [false, true] {
                let params = params_for(machine, 0.5, 1.0);
                params.modulation.set_value(0.25);
                let left = impulse(n, 0);
                let right = if both { left.clone() } else { vec![0.0; n] };
                let out = render_plugin::<Spaces>(&params, SR, 256, STEREO, &[left, right], n);
                let (l, r) = (rms(&out[0]), rms(&out[1]));
                assert!(r > 0.5 * l && l > 0.5 * r, "{machine:?} both={both}: left {l}, right {r}");
                let corr = correlation(&out[0], &out[1]);
                assert!(corr.abs() < 0.3, "{machine:?} both={both}: left/right correlation {corr}");
            }
        }
    }

    // ── Clicks and zipper noise ────────────────────────────────────

    /// Renders a held 196 Hz tone through Atrium-by-default params, with
    /// `automate` called before every 64-sample block.
    fn tone_render(params: &SpacesParams, automate: impl FnMut(usize, usize, &SpacesParams)) -> Vec<Vec<f32>> {
        let x = sine(196.0, 0.5, 48_000.0, 1.5);
        let n = x.len();
        render_plugin_with::<Spaces>(params, SR, 64, STEREO, &[x.clone(), x], n, automate)
    }

    /// Changing machines mid-note (including back again mid-crossfade)
    /// makes no step bigger than the machines' own steps added together
    /// (the crossfade sums them); a hard switch would jump by the whole
    /// wet level.
    #[test]
    fn machine_changes_crossfade_without_clicks() {
        let from = frames(0.1, SR);
        let mut steady = 0.0f32;
        let mut alone = Vec::new();
        for machine in Machine::ALL {
            let out = tone_render(&params_for(machine, 0.6, 0.5), |_, _, _| {});
            steady += max_step(&out, from, usize::MAX);
            alone.push(out);
        }
        let switches = [
            (frames(0.5, SR), Machine::Nebula),
            (frames(1.0, SR), Machine::Steel),
            // Back again before Steel has fully faded in.
            (frames(1.0, SR) + frames(CROSSFADE_SECONDS * 0.5, SR), Machine::Atrium),
        ];
        let params = params_for(Machine::Atrium, 0.6, 0.5);
        let out = tone_render(&params, |_, start, p| {
            for &(at, machine) in &switches {
                if start == at - at % 64 {
                    p.machine.set_value(machine);
                }
            }
        });
        let switched = max_step(&out, from, usize::MAX);
        assert!(switched <= steady, "a machine change stepped by {switched}; the machines alone step up to {steady}");
        // The switch really happened.
        let after = frames(0.8, SR)..frames(1.0, SR);
        let diff: Vec<f32> = out[0][after.clone()].iter().zip(&alone[0][0][after]).map(|(a, b)| a - b).collect();
        assert!(rms(&diff) > 1e-3, "the machine never changed");
    }

    /// Jumping a control between its extremes every 43 ms makes no step
    /// bigger than the two settings make on their own (their sum, with
    /// margin: a smoothed Mix passes through dry plus wet).
    #[test]
    fn automation_has_no_zipper_noise() {
        type Set = fn(&SpacesParams, f64);
        let controls: [(&str, Set, f64, f64); 5] = [
            ("Decay", |p, v| p.decay.set_value(v), 0.0, 1.0),
            ("Mix", |p, v| p.mix.set_value(v), 0.0, 1.0),
            ("Tone", |p, v| p.tone.set_value(v), -1.0, 1.0),
            ("Mod", |p, v| p.modulation.set_value(v), 0.0, 1.0),
            ("Pre-Delay", |p, v| p.pre_delay.set_value(v), 20.0, 40.0),
        ];
        let from = frames(0.1, SR);
        for machine in Machine::ALL {
            for (name, set, a, b) in controls {
                let held = |v: f64| {
                    let params = params_for(machine, 0.6, 0.5);
                    set(&params, v);
                    max_step(&tone_render(&params, |_, _, _| {}), from, usize::MAX)
                };
                let limit = 1.25 * (held(a) + held(b));
                let params = params_for(machine, 0.6, 0.5);
                set(&params, a);
                let out = tone_render(&params, |index, _, p| {
                    if index % 32 == 0 {
                        set(p, if (index / 32) % 2 == 0 { a } else { b });
                    }
                });
                let automated = max_step(&out, from, usize::MAX);
                assert!(automated <= limit, "{machine:?} {name}: automation stepped by {automated}, limit {limit}");
            }
        }
    }

    // ── Slag: Nebula's wash, overdriven ────────────────────────────

    /// Three plucked strings (A2, E3, A3: a power chord with its octave),
    /// struck together at 0, 2 and 4 s, 12 s in all, scaled by `level`.
    fn strummed_chord(level: f32) -> Vec<f32> {
        #[allow(clippy::cast_possible_truncation)]
        let sr = SR as f32;
        let mut chord = vec![0.0f32; frames(12.0, SR)];
        for (k, strum) in [0.0f32, 2.0, 4.0].into_iter().enumerate() {
            let at = frames(strum, SR);
            for (string, freq) in [110.0f32, 164.8, 220.0].into_iter().enumerate() {
                #[allow(clippy::cast_possible_truncation)]
                let seed = (10 * k + string) as u32 + 1;
                for (i, s) in test_signal(freq, sr, 3.0, seed).into_iter().enumerate() {
                    chord[at + i] += level * s / 3.0;
                }
            }
        }
        chord
    }

    /// The share of `x`'s energy below 4 kHz that lies within 15 Hz of
    /// 55 Hz times 1, 5, 7, 11, 13 and so on: none of them is a partial of
    /// the strummed chord's strings (110 Hz and 165 Hz and their overtones),
    /// but all of them are sums and differences of those partials, so they
    /// are what a distortion adds to the chord. 55 Hz itself is the growl
    /// an octave below the chord's root.
    fn chord_intermodulation(x: &[f32]) -> f32 {
        let freqs: Vec<f32> = (1..73u16).filter(|h| h % 2 == 1 && h % 3 != 0).map(|h| 55.05 * f32::from(h)).collect();
        #[allow(clippy::cast_possible_truncation)]
        let share = share_near(x, &freqs, 15.0, 4_000.0, SR as f32);
        share
    }

    /// Atrium, Steel and Nebula stay clean: each is exactly linear, so two
    /// signals played together come out as the sum of each played alone (to
    /// rounding). Slag's drive is not: together they come out audibly
    /// different. The drive lives only in Slag's design (`grit: Some`), and
    /// this holds every other machine to a tank without it.
    #[test]
    fn only_slag_is_driven() {
        let n = frames(0.5, SR);
        #[allow(clippy::cast_possible_truncation)]
        let a = sine(220.0, 0.3, SR as f32, 0.5);
        #[allow(clippy::cast_possible_truncation)]
        let b = test_signal(110.0, SR as f32, 0.5, 11);
        let both: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        for machine in Machine::ALL {
            let params = params_for(machine, 0.5, 1.0);
            let render = |x: &Vec<f32>| render_plugin::<Spaces>(&params, SR, 512, STEREO, &[x.clone(), x.clone()], n);
            let (out_a, out_b, out_both) = (render(&a), render(&b), render(&both));
            let residual: Vec<f32> =
                out_both[0].iter().zip(&out_a[0]).zip(&out_b[0]).map(|((ab, a), b)| ab - a - b).collect();
            let off = rms(&residual) / rms(&out_both[0]);
            if matches!(machine, Machine::Slag) {
                assert!(off > 0.02, "Slag is nearly linear: residual {off}");
            } else {
                assert!(off < 1e-4, "{machine:?} is not linear: residual {off}");
            }
        }
    }

    /// Slag distorts a clean sine where Nebula leaves it clean, at Decay
    /// 50 % and 90 %, and as much for a quiet note (−26 dBFS) as for a loud
    /// one (−6 dBFS): the share of the output away from the sine's own
    /// frequency (its harmonics, intermodulation and grain) is at least
    /// 20 times (13 dB) Nebula's.
    #[test]
    fn slag_distorts_a_sine_that_nebula_leaves_clean() {
        let at = frames(2.0, SR);
        for decay in [0.5, 0.9] {
            for amp in [0.5f32, 0.05] {
                #[allow(clippy::cast_possible_truncation)]
                let x = sine(220.0, amp, SR as f32, 2.5);
                let n = x.len();
                let dirt = |machine: Machine| {
                    let params = params_for(machine, decay, 1.0);
                    let out = render_plugin::<Spaces>(&params, SR, 512, STEREO, &[x.clone(), x.clone()], n);
                    #[allow(clippy::cast_possible_truncation)]
                    let share = off_band_share(&out[0][at..at + 4_096], 220.0, 40.0, SR as f32);
                    share
                };
                let (nebula, slag) = (dirt(Machine::Nebula), dirt(Machine::Slag));
                assert!(
                    slag > 20.0 * nebula,
                    "decay {decay} amp {amp}: energy away from a 220 Hz sine: Slag {slag}, Nebula {nebula}"
                );
            }
        }
    }

    /// Slag growls on a strummed chord where Nebula does not, at Decay 50 %
    /// and 90 %, loud and quiet: at least 8 times Nebula's share of energy
    /// on the chord's intermodulation (see [`chord_intermodulation`]), a
    /// second after the last strum. Its wet level stays within 3 dB of
    /// Nebula's, so the difference is the dirt, not the loudness.
    #[test]
    fn slag_growls_on_a_strummed_chord() {
        let n = frames(6.0, SR);
        let at = frames(5.0, SR);
        for decay in [0.5, 0.9] {
            for level in [1.0f32, 0.1] {
                let chord = strummed_chord(level);
                let play = |machine: Machine| {
                    let params = params_for(machine, decay, 1.0);
                    let out = render_plugin::<Spaces>(&params, SR, 512, STEREO, &[chord.clone(), chord.clone()], n);
                    (chord_intermodulation(&out[0][at..at + 4_096]), rms(&out[0]))
                };
                let ((nebula, nebula_rms), (slag, slag_rms)) = (play(Machine::Nebula), play(Machine::Slag));
                let what = format!("decay {decay} level {level}");
                assert!(slag > 8.0 * nebula, "{what}: chord intermodulation Slag {slag}, Nebula {nebula}");
                let ratio = slag_rms / nebula_rms;
                assert!(ratio > 0.7 && ratio < 1.42, "{what}: wet RMS Slag {slag_rms}, Nebula {nebula_rms}");
            }
        }
    }

    /// Slag's longest Decay settings ring about as long as they say, drive
    /// and all: from an impulse (Mod 0, Tone 0, wet only), the low end's
    /// decay, fitted from 1 to 7 s, is its nominal 42.6 s at Decay 90 % and
    /// 60 s at 100 % within 30 %, and keeps growing past Decay 70 % (21.6 s).
    /// Without the longer tank ([`Machine::tank_seconds`]) the drive would
    /// cut the top of the range to about 40 s.
    #[test]
    fn slag_keeps_its_longest_decays() {
        let n = frames(8.0, SR);
        let measured = |decay: f32| {
            let params = params_for(Machine::Slag, f64::from(decay), 1.0);
            let ir = render_plugin::<Spaces>(&params, SR, 512, STEREO, &[impulse(n, 0), impulse(n, 0)], n);
            #[allow(clippy::cast_possible_truncation)]
            let t = slope_rt60(&ir[0], SR as f32, 1.0, 7.0);
            t
        };
        let (at70, at90, at100) = (measured(0.7), measured(0.9), measured(1.0));
        let times = format!("Decay 70 %: {at70:.1} s, 90 %: {at90:.1} s, 100 %: {at100:.1} s");
        assert!(at90 > 1.4 * at70 && at100 > 1.15 * at90, "{times}");
        for (decay, got) in [(0.9f32, at90), (1.0, at100)] {
            let nominal = Machine::Slag.decay_seconds(decay);
            assert!((got / nominal - 1.0).abs() < 0.3, "{times}: want {nominal:.1} s at {decay}");
        }
    }

    /// Slag's ceiling holds even a +12 dBFS signal into its longest decay,
    /// at full Mod and every sample rate. Every line is clipped to 0.25 and
    /// the output is a quarter of the sum of 16 lines, so the wet signal can
    /// never pass 1. Once the input stops, the tail only falls.
    #[test]
    fn slag_stays_bounded_and_dies_away_when_driven_hard() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let params = params_for(Machine::Slag, 1.0, 1.0);
            params.modulation.set_value(1.0);
            let stop = frames(1.5, sr);
            let window = frames(0.5, sr);
            let n = stop + 7 * window;
            let mut x = noise(n, 4.0, 29);
            for s in &mut x[stop..] {
                *s = 0.0;
            }
            let out = render_plugin::<Spaces>(&params, sr, 512, STEREO, &[x.clone(), x], n);
            let what = format!("sr={sr}");
            assert_finite(&out, &what);
            assert!(peak(&out) <= 1.0, "{what}: peak {}", peak(&out));
            let levels: Vec<f32> = (0..7)
                .map(|k| rms(&out[0][stop + k * window..stop + (k + 1) * window]))
                .collect();
            for k in 1..levels.len() {
                // Each half second no louder than the last, bar the drift's
                // wobble.
                assert!(levels[k] < 1.12 * levels[k - 1], "{what}: the tail grew after the input stopped: {levels:?}");
            }
            assert!(levels[6] < 0.7 * levels[0], "{what}: the tail is not dying away: {levels:?}");
        }
    }

    /// Review evidence, not a check: writes impulse responses and the
    /// strummed chord through Nebula and Slag at Decay 50 %, 90 % and 100 %
    /// as WAV files (wet only, Tone 0, no pre-delay) to
    /// `$SPACES_EVIDENCE_DIR`, with a summary of how they compare. CI runs
    /// it and uploads the files as the `machine-evidence` artifact.
    #[test]
    #[ignore = "writes review files; CI runs it with --ignored"]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn render_machine_evidence() {
        let dir = std::path::PathBuf::from(std::env::var("SPACES_EVIDENCE_DIR").expect("set SPACES_EVIDENCE_DIR"));
        std::fs::create_dir_all(&dir).expect("create the evidence directory");
        let sr = SR as f32;
        let chord = strummed_chord(1.0);
        let quiet_chord = strummed_chord(0.1);
        let chord_len = chord.len();
        let mut summary = String::from(
            "machine decay | nominal RT60 | measured low RT60 (1-7 s slope) | high-end share 2-4 s | \
             dirt on a 220 Hz sine, loud / quiet | chord intermodulation, loud / quiet | chord wet RMS / peak\n",
        );
        for decay in [0.5f64, 0.9, 1.0] {
            for machine in [Machine::Nebula, Machine::Slag] {
                let name = format!("{}-decay{}", format!("{machine:?}").to_lowercase(), (decay * 100.0).round() as u32);
                let params = params_for(machine, decay, 1.0);
                let n = frames(8.0, SR);
                let ir = render_plugin::<Spaces>(&params, SR, 512, STEREO, &[impulse(n, 0), impulse(n, 0)], n);
                write_wav(&dir.join(format!("ir-{name}.wav")), &ir, 48_000);
                let at = frames(2.0, SR);
                let sine_dirt = |amp: f32| {
                    let x = sine(220.0, amp, sr, 2.5);
                    let tone = render_plugin::<Spaces>(&params, SR, 512, STEREO, &[x.clone(), x.clone()], x.len());
                    10.0 * off_band_share(&tone[0][at..at + 4_096], 220.0, 40.0, sr).log10()
                };
                let (loud, quiet) = (sine_dirt(0.5), sine_dirt(0.05));
                let chord_at = frames(5.0, SR);
                params.modulation.set_value(0.25);
                let quiet_played =
                    render_plugin::<Spaces>(&params, SR, 512, STEREO, &[quiet_chord.clone(), quiet_chord.clone()], chord_len);
                let played = render_plugin::<Spaces>(&params, SR, 512, STEREO, &[chord.clone(), chord.clone()], chord_len);
                write_wav(&dir.join(format!("chord-{name}.wav")), &played, 48_000);
                let line = format!(
                    "{machine:?} {:.0} % | {:.1} s | {:.1} s | {:.3} | {loud:.1} dB / {quiet:.1} dB | {:.4} / {:.4} | {:.3} / {:.3}\n",
                    decay * 100.0,
                    machine.decay_seconds(decay as f32),
                    slope_rt60(&ir[0], sr, 1.0, 7.0),
                    brightness(&ir[0][frames(2.0, SR)..frames(4.0, SR)], 3_000.0, sr),
                    chord_intermodulation(&played[0][chord_at..chord_at + 4_096]),
                    chord_intermodulation(&quiet_played[0][chord_at..chord_at + 4_096]),
                    rms(&played[0][..frames(6.0, SR)]),
                    peak(&played),
                );
                summary.push_str(&line);
            }
        }
        print!("{summary}");
        std::fs::write(dir.join("summary.txt"), summary).expect("write the summary");
    }

    // ── Golden renders of the clean machines ───────────────────────

    /// Atrium, Steel and Nebula render bit for bit as they did before Slag's
    /// drive (commit 1c1272a): a fixed impulse and a fixed chord, through
    /// each machine at two settings and two sample rates, hash (FNV-1a over
    /// every output sample's bits) to the values that commit produced. The
    /// values were captured by running this test with `SPACES_PRINT_GOLDEN`
    /// set (which prints the hashes instead of checking them) on 1c1272a in
    /// CI.
    // Linux only: another platform's libm (`powf`, `exp`) may round an ULP
    // differently, which changes the hashes without any change to the DSP.
    #[cfg(target_os = "linux")]
    const GOLDEN: [u64; 24] = [
        0x6694_d0e3_eb83_5c24,
        0x2974_1d76_37f3_d776,
        0x01c5_6f80_a003_8929,
        0xe4e6_6fb8_0a5f_8b4a,
        0x936f_8557_8c24_d221,
        0xe4c1_9b5f_0fa1_8e7e,
        0xb092_0d8d_2396_134c,
        0x44e7_269c_316f_dcd7,
        0x4543_c67f_844c_a38b,
        0x1339_e5b5_11f5_b5a8,
        0x9ae9_bbec_3bb1_f033,
        0xf490_7af0_2b72_b8b4,
        0xb0c8_3dbe_f9e8_6e4c,
        0xe285_a48d_8330_9f04,
        0x2f6d_4c51_8fd3_fec0,
        0x1632_e6fe_5c7d_8fab,
        0x27d0_bc01_75b3_da17,
        0x0f1d_6b3e_1630_0fac,
        0x0a6d_c5a6_d7f0_eff6,
        0xe27c_20a2_6039_cb84,
        0xaced_ed98_b218_0825,
        0x0edf_8e1c_49ba_b13f,
        0x72d0_658d_d50f_9fd4,
        0x3b0e_fbf3_a8b4_00c3,
    ];

    #[cfg(target_os = "linux")]
    #[test]
    fn clean_machines_render_bit_exact() {
        let print = std::env::var("SPACES_PRINT_GOLDEN").is_ok();
        let mut hashes = Vec::new();
        for sr in [48_000.0f64, 96_000.0] {
            #[allow(clippy::cast_possible_truncation)]
            let srf = sr as f32;
            let n = frames(1.0, sr);
            let mut chord = vec![0.0f32; n];
            for (string, freq) in [110.0f32, 164.8, 220.0].into_iter().enumerate() {
                #[allow(clippy::cast_possible_truncation)]
                let seed = string as u32 + 1;
                for (i, s) in test_signal(freq, srf, 1.0, seed).into_iter().enumerate() {
                    chord[i] += s / 3.0;
                }
            }
            for machine in [Machine::Atrium, Machine::Steel, Machine::Nebula] {
                for (decay, tone, modulation, pre_delay, mix) in
                    [(0.5, 0.0, 0.0, 0.0, 1.0), (0.9, -0.6, 0.8, 20.0, 0.5)]
                {
                    for (signal, input) in [("impulse", impulse(n, 0)), ("chord", chord.clone())] {
                        let params = params_for(machine, decay, mix);
                        params.tone.set_value(tone);
                        params.modulation.set_value(modulation);
                        params.pre_delay.set_value(pre_delay);
                        let out = render_plugin::<Spaces>(&params, sr, 256, STEREO, &[input.clone(), input], n);
                        let mut hash = 0xcbf2_9ce4_8422_2325u64;
                        for s in out.iter().flatten() {
                            for byte in s.to_bits().to_le_bytes() {
                                hash ^= u64::from(byte);
                                hash = hash.wrapping_mul(0x0100_0000_01b3);
                            }
                        }
                        if print {
                            println!("GOLDEN {machine:?} sr={sr} decay={decay} {signal}: {hash:#018x}");
                        }
                        hashes.push(hash);
                    }
                }
            }
        }
        if print {
            let list: Vec<String> = hashes.iter().map(|h| format!("{h:#018x}")).collect();
            println!("GOLDEN_ARRAY [{}]", list.join(", "));
        } else {
            assert_eq!(hashes, GOLDEN, "Atrium, Steel or Nebula no longer renders bit for bit as on 1c1272a");
        }
    }

    // ── Real-time safety ───────────────────────────────────────────

    #[test]
    fn process_does_not_allocate() {
        for layout in [STEREO, MONO] {
            let channels = channels_of(layout);
            let block = 512;
            let params = SpacesParams::default();
            params.set_sample_rate(SR);
            let mut state = Spaces::init(&params, SR);
            #[allow(clippy::cast_possible_truncation)]
            let config = AudioConfig::new(SR, block).with_channels(channels as u32, channels as u32);
            Spaces::reset(&mut state, &params, &config);

            #[allow(clippy::cast_possible_truncation)]
            let input = guitar_input(channels, SR as f32, block as f32 / SR as f32);
            let in_refs: Vec<&[f32]> = input.iter().map(|c| &c[..block]).collect();
            let mut out = vec![vec![0.0f32; block]; channels];
            let mut out_refs: Vec<&mut [f32]> = out.iter_mut().map(Vec::as_mut_slice).collect();
            let mut buffer = AudioBuffer::from_slices_checked(&in_refs, &mut out_refs, block);
            let mut ctx = ProcessContext::new(SR, block);

            for i in 0..24 {
                // Every machine starts and stops, and every control moves.
                params.machine.set_value(Machine::from_index(i % MACHINES));
                params.mix.set_value(if i % 2 == 0 { 0.2 } else { 0.9 });
                params.decay.set_value(if i % 4 < 2 { 0.0 } else { 1.0 });
                params.pre_delay.set_value(if i % 5 == 0 { 500.0 } else { 0.0 });
                params.tone.set_value(if i % 2 == 0 { -1.0 } else { 1.0 });
                params.modulation.set_value(if i % 3 == 0 { 1.0 } else { 0.0 });
                let (_, allocations) = count_allocations(|| Spaces::process(&mut state, &params, &mut buffer, &mut ctx));
                assert_eq!(allocations, 0, "layout {layout} block {i}: process allocated");
            }
        }
    }
}

#[cfg(feature = "clap")]
aura::export!(Spaces);

#[cfg(feature = "vst3")]
aura::export_vst3!(Spaces);

#[cfg(feature = "lv2")]
aura::export_lv2!(Spaces);
