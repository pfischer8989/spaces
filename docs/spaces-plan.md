# Spaces: plan

Written 2026-11-30 from Paul's request of 2026-11-30 (about 11:44 AM PT): build another guitar pedal CLAP plugin like Sustainer, focused on reverb and big ambient spaces, inspired by a hardware multi-reverb pedal but as a CLAP plugin, with the same tech specs as Sustainer.

**Status: proposal.** PR 1 (the repo scaffold) commits this plan with `vision.md`. The open questions in section 9 are Paul's; nothing here that the vision lists under "Escalate to Paul" is decided until he answers.

## Summary

- **Spaces is a stereo ambient reverb pedal for guitar**, a CLAP audio effect on AURA with a Slint stompbox faceplate. It has several reverb **machines** behind one set of pedal-style controls: **Decay, Pre-Delay, Mix, Tone, Mod**, plus a few controls per machine.
- **Eight machines are proposed** (section 3), with our own names: Atrium, Parlor, Steel, Coil, Halo, Tide, Nebula and Drift. They are starting suggestions, not locked names.
- **MVP: three machines** (section 6): **Atrium** (a big, smooth hall-type space), **Steel** (a bright, dense plate-type reverb) and **Nebula** (a huge, slowly evolving ambient wash), so the first playable build already feels like "big spaces". The rest follow in the order Paul picks.
- **Fourth machine: Slag** (chosen by Paul on 2026-12-01; section 3): as huge and ambient as Nebula, but overdriven: a drive inside the tank makes it audibly dirty at any playing level.
- **The dry guitar is never late.** Pre-delay and every other delay act on the wet signal only. Proposed dry-latency budget: **zero** (section 7). Paul decides.
- **Same tech specs as Sustainer** (section 5): Rust on AURA pinned at `1e7a78a`, Slint `=1.18.1`, `cargo aura build --clap --release`, Linux and universal macOS builds in CI, clap-validator, GPL-3.0-or-later, vendor cListen4.
- **Four PRs to a playable pedal** (section 8): the scaffold, the faceplate with resize and the Linux first-frame guard, the MVP machines with the core controls, and the release workflow. Later machines and features (hold/freeze, trails, kill-dry, presets and favorites) come after, as Paul picks them.

## 1. Inspiration (reference only, not a spec)

> This section is the only place in the repository that names the reference product. Nothing from it goes into the plugin name, the UI, preset names or marketing copy, and Spaces copies none of its algorithms, presets or wording.

Paul named the **Strymon BigSky** as the inspiration: <https://www.strymon.net/product/bigsky/#specifications>. It is a hardware multi-reverb pedal with twelve reverb machines and simple pedal-style controls. What it suggests for Spaces, in our words:

- **Machine families.** Room, hall, plate, spring, swell, bloom, cloud/ambient, choir-like, shimmer (pitch-shifted tails), multi-head echo into reverb, nonlinear/gated/reverse, and small-space reflections.
- **Shared front-panel controls.** Decay (the reverb time; its range can depend on the machine), Pre-Delay (the gap between the dry note and the reverb's onset; on some machines this knob is a feedback control instead), Mix (dry/wet), Tone (the high end of the reverb), Mod (modulation of the wet signal), plus a couple of assignable per-machine parameters.
- **Other features of this class of pedal.** Stereo in and out, namable presets and favorites, an infinite sustain or freeze (hold), spillover or trails after bypass, and an optional kill-dry for a parallel effects loop.

Spaces takes the *shape* of that product (machines, pedal controls, stereo, presets, hold and trails) and builds its own sounds from public techniques.

## 2. What Spaces is

- **An audio-input effect.** Stereo in/out (the host default) plus mono in/out, the same bus layouts as Sustainer. A mono guitar into the stereo layout still gets a stereo tail.
- **One machine at a time.** A Machine control picks the reverb; the shared controls act on whichever machine is selected.
- **Pedal-style controls** (section 4), laid out on a stompbox faceplate.
- **Presets and favorites** (section 4.4).
- **Real-time safe and testable**, like Sustainer: no allocation in `process`, every machine tested offline (see "Testing plan" in `vision.md`).

## 3. Proposed machines

Names are our own and are proposals for Paul to keep or change. The "family" column uses generic reverb terminology to say what kind of sound each machine aims at; the UI shows only the machine names. The algorithm sketches are public, textbook techniques; the tuning is ours and Paul's ears decide it.

| Machine | Family | Character | Machine controls (proposal) | Algorithm sketch | Phase |
|---|---|---|---|---|---|
| **Atrium** | large hall | Big, smooth, even decay; a concert-hall size space behind the guitar | Size, Low End (bass decay multiplier) | 8-line feedback delay network (FDN) with a Hadamard or Householder matrix, input diffusion allpasses, per-line damping filters for frequency-dependent decay, gentle delay-line modulation | MVP |
| **Parlor** | room | Small to medium room; short, natural early reflections and a short tail | Size, Early/Late balance | Tapped early-reflection delay feeding a small FDN | Later |
| **Steel** | plate | Bright, dense, immediate onset with no early-reflection gap; a sparkling, airy top end | Low Cut, Density | Allpass diffusion loop in the style of published plate-reverb topologies (input diffusers into a figure-eight tank with modulated allpasses and damping) | MVP |
| **Coil** | spring | Drippy, boingy spring tank; surf and twang | Springs (1–3), Drip | Dispersive allpass chain (stretched allpass cascade) per spring, fed back through a short delay; a little saturation on the "pan" | Later |
| **Halo** | pitch-shifted tail | A reverb whose tail climbs an octave (or a fifth) as it builds; choir-like and huge | Interval (+12, +7, −12, +19), Amount | Granular or two-tap delay-line pitch shifter inside the reverb's feedback loop, with a limiter so the feedback cannot run away | Later (first after MVP, proposed) |
| **Tide** | volume swell | The note's attack is removed and the reverb swells in behind it, like a volume pedal into reverb | Rise (swell time), Mode (wet only / wet and dry) | Envelope follower driving a gain ramp ahead of a hall machine | Later |
| **Nebula** | ambient wash | An enormous, slowly evolving wash; long decays, heavy diffusion, notes blur into a cloud | Diffusion, Drift (slow random modulation depth) | Long FDN (16 lines) behind a heavy allpass diffusion chain, with slow random modulation of the line lengths; optional soft high-shelf in the loop to keep it dark | MVP |
| **Slag** | overdriven ambient wash | As huge and slowly evolving as Nebula, but dirty: a held chord or a lot of playing growls, thickens and breaks up as it hangs instead of staying glassy, and even a quiet note comes back distorted | None yet (it shares the controls) | Nebula's 16-line FDN, diffusers and drift with the high end decaying 0.15 times as long (Nebula: 0.3), and a drive in the loop. On every pass the 16 values written back into the lines are pushed into a cubic saturator (flat at 1.5) relative to their own combined level (their RMS sits at 0.75 on its input), then scaled back to exactly the energy they came in with, so the distortion is as strong for a quiet note as for a loud one and the tail stays dirty to the end; then each line is soft-clipped (a cubic, flat at 0.25), so a loud or long cloud also compresses. Neither stage adds energy and every line's loop gain stays below 1, so the tail always dies away. The drive turns part of every pass into overtones the damping takes sooner, which would cut the top of the range to about 40 s, so the tank is set further along Decay's curve (2–103 s) and the measured RT60 still covers about 2–60 s | Fourth (2026-12-01) |
| **Drift** | modulated | A chorused, detuned, seasick tail; lo-fi tape-ish wobble | Rate, Depth (wet-only pitch wobble) | Modulated delay network with per-line LFOs at decorrelated rates and an optional filtered wobble on the wet output | Later |

The remaining families in section 1 (echo into reverb, gated and reverse effects, early reflections on their own) can follow once Paul has played the first ones. Which come next, and in what order, is open question 1.

## 4. Controls

### 4.1 Shared controls

| Control | What it does | Proposal |
|---|---|---|
| **Machine** | Picks the reverb machine. | A choice list. **Its order is part of the saved-project contract**: new machines are only ever appended. A machine change crossfades the old tail into the new machine over about 20–50 ms, so it never clicks. |
| **Decay** | The reverb time. | A 0–100 % control mapped per machine to that machine's time range (for example about 0.3–6 s on Atrium and 2–60 s on Nebula), as the knob does on hardware. The host shows the percentage; the faceplate can show seconds. Alternative: a seconds parameter with one global range that each machine clamps. **PR 3 takes the first proposal** (0–100 %, mapped exponentially to the low-frequency RT60: Atrium 0.3–6 s, Steel 0.4–8 s, Nebula 2–60 s); Paul confirms (open question 5). Slag, the fourth machine, also maps 2–60 s (measured; its tank is set longer to make up for its drive). |
| **Pre-Delay** | The gap between the dry note and the reverb's onset. | 0–500 ms on the wet path only (not reported as latency; it is part of the sound). PR 3: default 20 ms; a change glides over 50 ms. |
| **Mix** | Dry/wet balance. | Parameter ID 1, already declared by the scaffold as a placeholder. Proposed law: the dry signal stays at unity up to 50 % while the wet rises to unity; above 50 % the dry falls to silence at 100 %. That keeps the guitar's level when reverb is added, the usual pedal behaviour. **PR 3 implements this law and keeps the 50 % default**; Paul confirms (open question 5). |
| **Tone** | The high end of the reverb. | A tilt or high-shelf on the wet signal only, centred at flat. PR 3: a first-order high shelf at 1.5 kHz, −12 dB at −100 % to +12 dB at +100 %, default flat. |
| **Mod** | Modulation of the wet signal. | Depth of the machine's own modulation (line-length modulation on the FDN machines, allpass modulation on Steel); 0 is exactly static. PR 3: default 25 %; at 100 % Atrium's lines move ±0.6 ms (sine LFOs, 0.3–1 Hz), Steel's tank allpasses ±0.45 ms (sine LFOs, about 0.7–0.8 Hz) and Nebula's and Slag's lines ±2 ms (slow random drift, a new point every 2.3–5.1 s). |

### 4.2 Machine controls

Each machine has up to two of its own controls (section 3). Two ways to expose them:

1. **Dedicated parameters per machine** (recommended). Each machine control has its own ID; the faceplate shows only the selected machine's. Automation on one machine's control never changes meaning when the machine changes, and presets store every machine's settings.
2. **Two generic slots** ("Param 1", "Param 2") whose meaning depends on the machine, as on hardware. Fewer host parameters, but an automation lane means different things on different machines.

The recommendation is option 1; PR 3 confirms with Paul. **PR 3 ships the shared controls only**: each machine's own controls are fixed inside it for now (Atrium's size and low end, Steel's low cut and density, Nebula's diffusion and drift, and Slag's drive) and become parameters once Paul picks option 1 or 2.

### 4.3 Hold, trails and kill-dry (later)

- **Hold / Freeze.** Holds the current tail indefinitely (feedback to unity, input muted into the tail) so Paul can play over a pad. `tail_length()` reports the tail as open-ended while hold is on.
- **Trails.** A plugin footswitch (an "On" parameter), not the host's bypass: when the host bypasses a CLAP plugin it may stop calling `process`, which cuts the tail. With the plugin's own footswitch off, the input stops feeding the reverb while the tail rings out, and the dry passes through.
- **Kill Dry.** Mutes the dry signal for use in a parallel effects loop or an aux send. It is a separate switch, not a Mix setting, so Mix keeps its law.

### 4.4 Presets and favorites

- **Factory presets** through AURA's `factory_presets()` (`FactoryPreset`), which CLAP hosts list via preset discovery. Preset names are our own.
- **User presets** through the host's own preset system (every parameter is saved with the project and in host presets).
- **Favorites:** a small bank of slots on the faceplate that recall a preset, stored in the plugin's state. This needs AURA state beyond parameters, so it comes after the MVP and starts by checking what the pinned AURA offers.

### 4.5 Parameter IDs

The scaffold uses ID 1 (Mix). The other controls take the next free IDs when their PR lands, in the order that PR lists, and the register in `vision.md` ("Parameters") is updated with them. No ID is assigned in advance by this plan. PR 3 assigned, in its listed order: Machine 2, Decay 3, Pre-Delay 4, Tone 5, Mod 6. The next free ID is 7.

## 5. Tech specs (the same as Sustainer)

- Rust CLAP plugin on AURA, pinned at `1e7a78a1ebf50d24b0af4c91398d0c1aa4b42948` (`LX-Audiolabs/aura`). Cargo finds AURA at `../aura`, beside this checkout.
- Slint `=1.18.1`, the same pin as Sustainer.
- Build: `cargo aura build --clap --release`. Install (for Paul; agents never run it on his machines): `CLAPINS="$HOME/.clap" cargo aura install --clap --release` with `../aura` beside the checkout.
- Identity: name "Spaces", bundle `Spaces.clap`, CLAP ID `net.clisten4.spaces`, crate and `bundle_id` `spaces-aura`, vendor cListen4 (`aura.toml` vendor id `clisten4`), category audio effect, stereo in/out plus mono in/out.
- `tools/package-macos.sh` builds a universal (arm64 + x86_64) `Spaces.clap`, sets `CFBundleIdentifier` to `net.clisten4.spaces` (AURA's template would write `com.lx-audiolabs.Spaces`) and signs it ad hoc. CI uploads it as the `Spaces-macos-universal` artifact.
- CI (`.github/workflows/ci.yml`) mirrors Sustainer's: the pinned AURA checked out to `../aura`, `cargo build`, `cargo clippy`, `cargo test`, `cargo aura build --clap --release`, clap-validator on Linux and on both macOS slices.
- License GPL-3.0-or-later (the same text as Sustainer's).
- Faceplate in Sustainer's rusted-metal cListen4 stompbox style, with its own colour and patina; uniform host-driven resize like Sustainer's; the Linux-only first-frame guard from Sustainer (`src/first_frame.rs`, for the grey editor on first open in REAPER on Linux with baseview 0.3.4).

### What the pinned AURA offers a reverb

Read from the pinned commit's source while writing this plan.

| Need | AURA support | Notes for Spaces |
|---|---|---|
| Stereo and mono in/out | `BusLayout::stereo_and_mono()` | Used by the scaffold. |
| Latency | `PluginLogic::latency`, default 0 | Spaces keeps 0 (section 7). |
| Tail | `PluginLogic::tail_length`, default 0 | Each machine reports its tail; open-ended while hold is on. |
| Factory presets | `PluginLogic::factory_presets()`, `FactoryPreset` | For section 4.4. |
| Reverb DSP | `aura::dsp::reverb::Reverb`: a Schroeder reverb (4 combs, 2 allpasses, pre-delay, damping, width). `aura::dsp` acoustics: an FDN reverb wrapping the `goonj` crate. Chorus, flanger and phaser in `effects.rs`. `DelayLine`, `hermite_interpolate`, biquad and SVF filters, `ParamSmoother`. | The Schroeder reverb is too sparse and metallic for the MVP machines and takes decay as a feedback amount, not a time. The FDN reallocates its delay buffers when reconfigured, so it cannot follow a Decay knob inside `process`. Spaces writes its own small machines in `src/dsp/`, reusing AURA's delay lines and filters where they fit and allocate nothing in `process`. |
| Playing without a DAW | `cargo aura run` opens an audio input for effects | For Paul's quick checks. |

## 6. MVP recommendation

**Atrium, Steel and Nebula**, with Machine, Decay, Pre-Delay, Mix, Tone and Mod, in PR 3.

- **Atrium** is the solid, everyday hall: the reference for "does Spaces sound good".
- **Steel** is the other classic studio reverb, with a different topology from the FDN machines, so the shared controls are proven on two kinds of engine.
- **Nebula** is the "big spaces" machine Paul asked for: long, lush and ambient from day one. It shares Atrium's FDN core at a larger scale, so it adds little risk.
- **Halo** (the pitch-shifted tail) is the obvious fourth and is proposed as the first machine after the MVP. It needs a pitch shifter in the feedback loop with a limiter, which is more risk than the MVP should carry. Paul picked **Slag** as the fourth instead (2026-12-01, section 8); Halo stays proposed.

## 7. Latency budget (proposal for Paul)

- **Proposed budget: zero samples on the dry path.** The dry guitar stays bit-exact and on time at every setting, and `latency()` reports 0. That is what the scaffold does today, and every proposed machine fits it.
- Pre-delay, pitch-shifter grain delays, swell envelopes and other delays are **on the wet path only** and are part of the sound. They are not reported to the host as latency.
- If a later machine would need the dry path delayed (for example a look-ahead for a swell that removes the attack from the dry as well), that PR stops and asks Paul with the exact figure, as Sustainer did for its 2 ms look-ahead.
- Paul has accepted no budget yet. Until he answers open question 3, agents treat any dry latency above zero as an escalation.

## 8. Phased PR plan

### PR 1: Repo scaffold (this PR)

`vision.md`, this plan, README, LICENSE (GPL-3.0-or-later), `Cargo.toml` / `Cargo.lock` / `aura.toml` / `agal.toml` / `build.rs` mirroring Sustainer's with the Spaces identity, a passthrough effect with only the placeholder Mix parameter, a minimal Slint placeholder panel, `tools/package-macos.sh`, and CI for Linux and universal macOS. Tests pin the identity, the bus layouts, the parameter contract, a bit-exact zero-latency passthrough, silence, sample rates and block sizes, and no allocation in `process`.

### PR 2: Faceplate, host-driven resize and the Linux first-frame guard

- A rusted-metal cListen4 stompbox faceplate in Sustainer's style with its own colour and patina (open question 2), with the controls PR 3 will wire laid out as placeholders or added in PR 3.
- Uniform host-driven resize like Sustainer's (half to double the design size, the faceplate scales as one piece).
- The Linux first-frame guard from Sustainer (`src/first_frame.rs`, its Xvfb tests in CI, the Linux-only `x11rb` dependency and the `baseview 0.3.4` dev-dependency, as in Sustainer's `Cargo.toml`).
- The faceplate screenshot CI job (`slint-viewer --screenshot`) so Paul can review the look without building.
- If the faceplate is a strong visual design, it waits for Paul's sign-off; otherwise it ships as a first pass flagged for him.

### PR 3: MVP reverb machines and core controls

Atrium, Steel and Nebula; Machine, Decay, Pre-Delay, Tone and Mod; Mix's final range, default and law; the tail reported per machine; tests per `vision.md`'s testing plan (RT60 against Decay, pre-delay onset, tone and mod properties, stereo decorrelation, no clicks on machine changes, no allocation, bounded output at the extremes). This is a sound change Paul asked for in his request; the machine list, names, control set and Mix law go to him with the PR (open questions 1, 4 and 5).

How PR 3 builds them (`src/dsp/`):

- **Atrium**: an 8-line FDN (lines of 30–73 ms) with a normalised Hadamard matrix, a 4-allpass input diffuser per side, a one-pole absorption filter per line (low-frequency decay from Decay, the high end decaying 0.45 times as long) and sine-LFO line modulation.
- **Steel**: a figure-eight plate tank (input bandwidth filter at 9 kHz and four allpass diffusers into two cross-coupled halves, each a modulated allpass, a delay, damping at 7.5 kHz, a second allpass and a second delay) with seven output taps per side. Our own lengths, coefficients and taps.
- **Nebula**: a 16-line FDN (lines of 61–191 ms) behind an 8-allpass diffuser per side, the high end decaying 0.3 times as long, with slow random line drift.
- The delay lines are AURA's `aura::dsp::delay::DelayLine`; the allpasses, filters and modulators are small types of our own in `src/dsp/parts.rs`. Everything is allocated in `init`/`reset`; `process` allocates nothing.
- A machine change crossfades the old machine out and the new one in over 30 ms; a machine that starts again starts from silence.
- State below −160 dBFS is flushed to exact zero, so tails never go denormal and silence returns to true silence. `tail_length()` reports the pre-delay plus four RT60s plus one second (the machines' fixed allpasses ring for up to about 1.6 s on their own).
- The dry path is untouched and `latency()` is 0; pre-delay and every machine act on the wet signal only.
- The faceplate from PR 2 carries the new controls in the middle it kept clear: Machine as a large stepped rotary showing the machine's name, then a row of Decay, Pre-Delay, Tone and Mod knobs, above the Mix knob.

### PR 4: Release workflow and install docs

`.github/workflows/release.yml` like Sustainer's: on a `v*` tag that **Paul** pushes, build Linux x86_64 and universal macOS `Spaces.clap` zips plus `SHA256SUMS`, validate them, and attach them to a GitHub Release; a manual run or a PR that changes the workflow builds the same files as an artifact without releasing. The README's Install section is completed (Linux and macOS steps, checksums, the Gatekeeper quarantine note). Agents never push the tag.

### After the MVP: Slag, the fourth machine

Paul chose Slag on 2026-12-01: as ambient as Nebula, but grittier. It is appended to the Machine list (index 3, after Nebula), with a fourth machine button on the faceplate, and shares every control; it adds no parameters. Its design is in section 3.

Its first grit (a gentle soft clip and a mantissa crunch) only bit on loud, long clouds, and next to Nebula the two were hard to tell apart, so the same day it became a drive that works at every level (section 3), with no new control. Tests hold it to its Decay times like the other machines and check that:

- a clean sine comes back distorted through Slag (at least 13 dB more energy away from the sine than through Nebula), at Decay 50 % and 90 %, for a quiet note as much as a loud one;
- a strummed chord through Slag carries at least 8 times Nebula's energy on the chord's intermodulation (the sums and differences of its notes, the growl an octave below included), at the same Decays and levels, with its wet level within 3 dB of Nebula's;
- Atrium, Steel and Nebula stay exactly linear (no drive), while Slag does not, and a golden test checks that they render bit for bit as before the drive (hashes captured on the previous main in CI, checked on Linux, where they were captured);
- its decay at Decay 90 % and 100 % is within 30 % of the nominal 42.6 s and 60 s (no plateau past 70 %);
- a +12 dBFS input into its longest decay stays bounded (its wet signal never passes 1) at every sample rate and dies away once the input stops;
- the drive never adds energy, and every line's loop gain stays below 1 at every Decay and rate.

### Later, in the order Paul picks

- Halo (pitch-shifted tail), then the other machines in section 3.
- Hold/Freeze, Trails (plugin footswitch), Kill Dry (section 4.3).
- Factory presets, then favorites (section 4.4).

## 9. Open questions for Paul

1. **Machines.** Are Atrium, Steel and Nebula the right MVP? Which machines come after it, and in what order (proposed: Halo first)? Are any of the proposed families unwanted, or missing? On 2026-12-01 Paul picked Slag as the fourth machine (section 3); the order after it is still open.
2. **Faceplate look sign-off.** The same rusted-metal cListen4 stompbox style as Sustainer, with its own look. Proposal: an oxidised copper enclosure with a blue-green verdigris patina (a "deep space" colour against Sustainer's rusted steel), cream stamped lettering, and the machine selector as a large rotary. PR 2 shows screenshots; Paul signs off or asks for changes. Paul asked for a change on 2026-11-30: a dark blue metallic look, like a dark blue spaceship with orange LED lights. On 2026-12-01 he asked for buttons instead of the Machine knob, one per machine with an orange LED on the selected one. The faceplate now follows both and waits for his sign-off.
3. **Latency budget.** Proposed: zero dry latency (section 7). Accept, or name a budget.
4. **Names.** Keep or rename the machine names in section 3.
5. **Mix law and Mix default.** Proposed: dry at unity up to 50 %, then falling; the placeholder default of 50 % is kept or changed in PR 3. Also: Decay as a per-machine 0–100 % mapping, or a seconds parameter (section 4.1); dedicated machine controls or two generic slots (section 4.2). PR 3 took the first proposal for each (the Mix law with a 50 % default, Decay as a per-machine percentage) and left the machine controls out until Paul answers; Paul confirms or changes them, together with PR 3's other picks: the Decay ranges, Pre-Delay's 20 ms default, Tone's ±12 dB shelf at 1.5 kHz and Mod's 25 % default.

## 10. Risks and notes

- **CPU.** A 16-line FDN with modulation at 192 kHz is the heaviest case. Each machine's PR measures its cost per sample and keeps it well inside one real-time core; long delay lines scale with the sample rate but stay a few megabytes.
- **Denormals.** Reverb tails decay into the denormal range, which can cost a lot of CPU on x86. Machines flush tiny values (or add an inaudible offset) so the tail decays to true silence.
- **Runaway feedback.** Hold, long decays and the pitch-shifted tail all push feedback toward unity. A gentle limiter in the loop and the "bounded output" tests keep them safe.
- **Machine changes.** Switching machines mid-tail must not click; the crossfade in section 4.1 is tested.
- **Tail reporting.** Hosts use `tail_length()` to decide when to stop calling `process`; a short report would cut the tail. Each machine's tail is measured in tests against what it reports.
- **AURA limits.** Favorites (state beyond parameters) and a seconds display for a percentage Decay depend on what the pinned AURA offers; the PR that needs each checks first and escalates if AURA is the obstacle.
