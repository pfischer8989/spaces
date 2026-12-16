# Spaces — Vision

> Agents: read this before every change. If a change doesn't serve the purpose below, or crosses a line under "Escalate to Paul", stop and escalate instead of shipping it.

## Purpose

Spaces is Paul's **ambient reverb guitar pedal**. It is an audio-input effect, built as a CLAP plugin on [AURA](https://github.com/LX-Audiolabs/aura) with a Slint UI. Paul plays guitar through it in a DAW.

It is about reverb and big ambient spaces: a handful of reverb "machines" behind simple pedal-style controls (decay, pre-delay, mix, tone, mod, plus a few per-machine controls), in stereo, with presets. Paul asked for it on 2026-11-30 as a sibling of Sustainer, his guitar sustainer pedal, with the same tech stack and packaging. A well-known hardware multi-reverb pedal is the inspiration; Spaces is its own instrument (see "Inspiration, not imitation" below).

It is a personal instrument. Its sound is Paul's call.

The work is carried out as the small PRs in `docs/spaces-plan.md`. The plan's open questions (which machines come after the first ones, the faceplate's look, any latency budget) are Paul's to answer.

**Today (PRs 1–3 of the plan: scaffold, faceplate and the MVP machines; status in the README):** Spaces has its three MVP reverb machines (Atrium, Steel and Nebula) and a fourth, Slag, behind the shared controls Machine, Decay, Pre-Delay, Mix, Tone and Mod, all on the stompbox faceplate; see "Parameters" below. The dry guitar passes through untouched with no latency. The release workflow (PR 4) is in place; no release has been published yet.

Signal flow: audio in (mono or stereo) → the dry guitar, untouched, and the wet path (pre-delay → the selected machine, with its modulation → Tone) → dry/wet mix → output.

## Inspiration, not imitation

- Spaces takes ideas from a class of hardware multi-reverb pedals: several reverb machines, shared pedal-style controls, stereo, presets, hold/freeze and trails. The plan's clearly labelled "Inspiration" section names the reference pedal; nothing else in the repo does.
- **No third-party trademarks or product names** in the plugin name, the UI, preset names, docs outside that section, or marketing copy. Machines and presets get our own names.
- **No copied algorithms, presets or wording.** Spaces' reverbs are written here from public, textbook techniques (diffusion networks, feedback delay networks, allpass loops, published plate and spring models) and tuned by Paul's ears.

## Principles

- **The sound is Paul's.** Agents never change how Spaces sounds or responds unless Paul asked for that change. That includes:
  - "improving" DSP;
  - retuning defaults or ranges;
  - swapping a machine's algorithm, the mix law, the tone filter or the modulation.

  Tests can prove a change is safe; only Paul's ears can prove it sounds right.
- **The dry guitar is never late.** The dry path has no latency today, and `latency()` reports 0. Pre-delay and every other delay in Spaces are on the wet signal only. Paul has accepted no dry latency budget; anything that would add dry latency (a look-ahead, a block-based process on the dry path) is Paul's call. The plan proposes a budget for him to accept or reject.
- **Saved projects keep working.** These are a contract with every saved project and automation lane:
  - parameter IDs, names, ranges, defaults, units and the order of choice lists (including the order of the machine list);
  - the plugin's identity: `bundle_id`, `clap_id`, crate and plugin name, category, vendor and bus layouts (see "Identity").

  They don't change without Paul's say. **A retired parameter ID is never reused**, so an old project can never set a new control to a stale value. The scaffold's placeholder Mix was the one exception, until the first reverb machines landed (see "Parameters").
- **Real-time safe audio thread.** No allocation, locks, blocking I/O or logging in `process`. Output is always finite (no NaN or inf) and bounded, whatever the input, parameters, sample rate or block size. Size buffers (reverb delay lines included, for the longest decay and pre-delay at the highest sample rate) in `init`/`reset`, never in `process`.
  - AURA helpers that break this rule if copied: the `smoke-gain` example copies its input with `to_vec()` inside `process`, and `aura::dsp`'s FDN reverb allocates its delay buffers when it is reconfigured. Neither belongs on Spaces' audio thread as is.
- **Stay on AURA's happy path.** CLAP first, Slint UI only, AURA's `cargo aura` tooling. Don't fork AURA's behaviour into this repo or work around it. If AURA is the problem, escalate.
- **Small and boring beats clever.** Keep dependencies few; the AURA and Slint versions are pinned (the same pins as Sustainer) and move only on purpose. Reverb DSP is small enough to write and test here, so it doesn't pull in new crates.
- **Every change is tested.** CI builds the plugin, runs clippy, runs `cargo test`, and validates the built `.clap` on Linux and macOS. Clippy warnings are allowed for now (no `-D warnings`); making them errors is a later step. A behaviour change comes with a test for it.

## Testing plan

1. **Offline DSP unit tests (CI, every PR).** `cargo test` with no audio device, DAW or network.
   - **Inputs.** Test signals are generated in code and deterministic: impulses, sine tones and bursts, seeded plucked-string tones across the guitar range, chords, silence and a noise floor. There are no audio fixture files.
   - **Every machine and the full chain.**
     - Output is finite and bounded, also at the longest decay and with hold/freeze on.
     - Silence stays silent (a machine may ring out a tail, then returns to silence).
     - The dry path is the input, bit for bit, at zero latency; Mix at fully dry passes the guitar through unchanged.
     - Mono and stereo layouts both work.
     - Nothing breaks across sample rates (44.1k–192k) or block sizes (1 to 4096), including parameter extremes and fast automation (no clicks or zipper noise on Decay, Mix, Tone, Mod or a machine change).
     - `process` makes no heap allocations; a counting allocator in the test asserts this.
     - `tail_length()` covers the actual tail (measured from an impulse), and reports the tail as open-ended while hold/freeze is on.
   - **Reverb properties, not exact samples.**
     - The measured decay time (RT60 from an impulse) follows the Decay control within a tolerance, and grows monotonically with it.
     - Pre-delay delays the wet onset by the set time; the dry path does not move.
     - Tone darkens or brightens the wet signal measurably; it never touches the dry path.
     - Mod moves the wet signal's spectrum over time (and is exactly static at 0).
     - Stereo machines decorrelate left and right; a mono input still gives a stereo tail on the stereo layout.
     - Machine-specific checks come with each machine's PR (for example, a pitch-shifted tail lands on its interval within a few cents).
   - **Plugin contract.**
     - State round-trip and corrupt-state handling via `aura-test`.
     - No duplicate parameter IDs.
     - A parameter-ID contract test: kept IDs keep their name, range, default and choice order, and retired IDs stay absent.
     - Identity and plugin info: name, vendor, CLAP ID, bundle ID, category audio effect, no MIDI input, stereo and mono layouts.
2. **Plugin validation (CI).**
   - pluginval does not validate CLAP plugins, so Spaces uses the CLAP equivalent, `clap-validator`.
   - It runs on the built `.clap` on Linux and on macOS (both architectures of the universal bundle), headless.
   - If a check can't run headless, it is skipped explicitly and listed, never silently.
3. **Manual listening checks (Paul only).** Paul plays guitar through Spaces in his DAW before a release, and after a sound change he asked for has merged. He listens for each machine's character, the Decay range, pre-delay, tone and mod, how the tail sits behind single notes and chords, hold/freeze, trails after bypass, no clicks or zipper noise when automating or switching machines, CPU use, the UI look and feel, and saved projects reloading and sounding the same.

   Agents never claim a listening check passed; they list what Paul should listen for in the PR.

## In scope

- `src/` (reverb machines, params, editor glue), `ui/*.slint`, `build.rs`, `tools/`, tests, CI and release workflows under `.github/workflows/`, and the docs.
- Build setup that keeps the plugin building in CI and on Paul's machines.
- The PRs in `docs/spaces-plan.md`, as Paul approves them.

## Out of scope

- Building or shipping other plugin formats (VST3, LV2) or supporting hosts beyond what Paul asks for. Spaces is built, tested and shipped as CLAP only; the off-by-default `vst3` and `lv2` Cargo features and their exports are kept only for parity with Sustainer, and CI does not build them.
- Changes to AURA itself (a separate upstream project).
- Installing plugins, pushing release tags, publishing releases, or touching Paul's DAW setups or machines.
- MIDI input, tempo sync and delay effects beyond what a reverb machine needs, unless Paul asks.
- Third-party trademarks, product or machine names, copied algorithms or presets (see "Inspiration, not imitation").

## Shipping rules (autonomous)

- Agents work on `fm/` branches and open PRs; they do not push to `main`.
- A PR may auto-merge when CI is green, the automated review passes, and nothing under "Escalate to Paul" applies.
- **Merging is not releasing.** Paul builds, installs and plays it himself. Agents never install the plugin or touch his DAW or machines.
- **macOS build.** CI builds a universal (arm64 + x86_64) macOS `Spaces.clap` with `tools/package-macos.sh` and keeps it as the `Spaces-macos-universal` CI artifact for Paul to install himself. The release workflow, `.github/workflows/release.yml`, builds Linux x86_64 and universal macOS `Spaces.clap` zips plus `SHA256SUMS` and keeps them as a workflow artifact when **Paul** pushes a `v*` tag, with a notes-only GitHub Release (compiled builds are sold on Gumroad; no files are attached); agents never push the tag, create a Release or run the workflow against a release. A manual run, or a PR that changes the workflow or `tools/package-macos.sh`, builds the same files as a workflow artifact only. The macOS bundle is ad-hoc signed and not notarized; install and Gatekeeper steps are in the README.

## Escalate to Paul (never auto-merge)

- **Sound or algorithm changes Paul didn't explicitly ask for.** That covers any change to how Spaces sounds or responds: a machine's algorithm or tuning, the mix law, the tone filter, the modulation, and which machines exist. (Sound changes Paul explicitly asked for may auto-merge once tests pass; he does the listening check after merge.)
- **Anything that could break saved projects or automation.** That means:
  - changes to parameter IDs, names, ranges, defaults, units or the order of a choice list (the machine list included);
  - reusing a retired parameter ID;
  - changes to the plugin's identity (`bundle_id`, `clap_id`, names, category, vendor, bus layouts).
- **Adding dry latency** beyond a budget Paul has accepted. None is accepted yet: the plan proposes one, and Paul decides. Do not silently pick a budget and ship it.
- AURA or Slint version bumps, switching framework or plugin format, or new dependencies beyond small, well-known crates.
- Changes to how the plugin is built or installed (`Cargo.toml` dependency sources, `aura.toml`, `agal.toml`, `build.rs`) beyond what CI needs or what `docs/spaces-plan.md` lists.
- License changes (the combined work is GPL-3.0-or-later, the same as Sustainer).
- **Anything that releases, publishes or distributes a build.** The release workflow file and install docs are in scope because Paul asked for them; pushing a tag or publishing a Release is not.
- **Signing with an Apple Developer ID and notarizing the macOS build.** It needs a paid Apple Developer account, so it is Paul's call; until then the macOS bundle is ad-hoc signed and unnotarized.
- The design calls the plan leaves open: machines and algorithms beyond the MVP proposal, the faceplate look sign-off, and the latency budget.
- A change that conflicts with this vision, or an agent that's stuck.

## Identity

The plugin's identity. It is part of the saved-project contract above and changes only with Paul's say.

- Plugin name "Spaces"; the installed bundle is `Spaces.clap`.
- `clap_id` `net.clisten4.spaces`: reverse-DNS under `clisten4.net`, the vendor's domain. The macOS bundle's `CFBundleIdentifier` is set to the same string by `tools/package-macos.sh`.
- `bundle_id` and crate name `spaces-aura`.
- Vendor "cListen4" (`aura.toml` vendor id `clisten4`; Cargo `authors`).
- Category audio effect; bus layouts stereo in/out (the host default) plus mono in/out.
- GitHub repository `pfischer8989/spaces`. The repo is public. Releases, tags, announcements and making other repos public still escalate to Paul.

## Parameters

The parameter-ID register. New controls take the next free ID.

| ID | Name | Range | Default | Notes |
|---|---|---|---|---|
| 1 | Mix | 0–100 % | 50 % | Dry/wet. The dry stays at unity up to 50 % while the wet rises to unity; above 50 % the dry falls to silence at 100 %. Mix 0 % is the dry guitar, bit for bit. |
| 2 | Machine | Atrium, Steel, Nebula, Slag | Atrium | A choice, saved as its index (Atrium 0, Steel 1, Nebula 2, Slag 3). New machines are only ever appended. A change crossfades over 30 ms. |
| 3 | Decay | 0–100 % | 50 % | Mapped per machine, exponentially, to its low-frequency RT60: Atrium 0.3–6 s, Steel 0.4–8 s, Nebula 2–60 s, Slag 2–60 s. |
| 4 | Pre-Delay | 0–500 ms | 20 ms | On the wet signal only; not latency. |
| 5 | Tone | −100 % to +100 % | 0 % (flat) | A first-order high shelf on the wet signal at 1.5 kHz, ±12 dB at the ends. |
| 6 | Mod | 0–100 % | 25 % | The machine's own modulation depth; 0 % is exactly static. |

Next free ID: 7. No IDs are retired yet.

PR 3 of the plan replaced the scaffold's placeholder Mix with the real one (same ID, range and default) and added IDs 2–6. From here on the contract above applies in full.

## Near-term direction

The PR order in `docs/spaces-plan.md`:

1. Repo scaffold: these docs, the license, the AURA/Cargo/Slint/CI skeleton, the identity, and a passthrough that builds and passes clap-validator.
2. Faceplate (rusted-metal cListen4 stompbox, its own colour and patina), host-driven resize and the Linux first-frame guard. The look waits for Paul's sign-off.
3. The MVP reverb machines and the core controls (Decay, Pre-Delay, Mix, Tone, Mod), with tests.
4. The release workflow and install docs (no tag is pushed).

Later machines and features (hold/freeze, trails, kill-dry, presets and favorites) follow in the order Paul picks.
