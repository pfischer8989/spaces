# Spaces

Spaces is an ambient reverb guitar pedal by cListen4: a CLAP audio effect
built on [AURA](https://github.com/LX-Audiolabs/aura) with a Slint UI. It is
meant for playing guitar through it in a DAW, with several reverb machines
behind simple pedal-style controls (Decay, Pre-Delay, Mix, Tone, Mod), in
stereo, with presets. It is a sibling of Sustainer and uses the same stack
and packaging.

![Spaces faceplate](docs/faceplate.png)

Agents: read [vision.md](vision.md) before any autonomous work. It sets what
may change, how changes are tested, and what must be escalated to Paul. The
plan is [docs/spaces-plan.md](docs/spaces-plan.md).

## Status

- **Four reverb machines:** **Atrium** (a big, smooth hall), **Steel** (a
  bright, dense plate), **Nebula** (a huge, slowly drifting ambient wash) and
  **Slag** (Nebula's wash overdriven: a drive inside the tank distorts
  quiet and loud playing alike, so held chords growl and break up as they
  hang), behind the shared controls **Machine,
  Decay, Pre-Delay, Mix, Tone and Mod** (the register is under "Parameters" in [vision.md](vision.md)).
- Stereo in/out and mono in/out. The dry guitar is never delayed (no
  latency); pre-delay and the reverb act on the wet signal only.
- The editor is the stompbox faceplate (see [Faceplate](#faceplate)), a first
  pass whose look waits for Paul's sign-off. It carries every control. The
  host can resize it, and on Linux it has the first-frame guard.
- The release build workflow is in place; no build has been published yet. Later
  machines and features (hold/freeze, trails, kill-dry, presets) follow as
  Paul picks them.

## Identity

| | |
|---|---|
| Plugin name | Spaces |
| Installed bundle | `Spaces.clap` |
| CLAP ID | `net.clisten4.spaces` |
| Crate / `bundle_id` | `spaces-aura` |
| Vendor | cListen4 (`aura.toml` vendor id `clisten4`) |
| Category | audio effect |
| Bus layouts | stereo in/out, mono in/out |

These are part of every saved project; they change only with Paul's say (see
"Identity" in [vision.md](vision.md)).

## Faceplate

The faceplate is a cListen4 stompbox drawn as a dark blue metal spaceship
lit by orange LEDs (`ui/main.slint`, widgets in `ui/widgets.slint`): brushed
navy hull plates joined by riveted panel seams, steel hex screws and maker's
badge, gunmetal knobs with orange LED value arcs, pointers and readouts, and
navy metal machine buttons with orange LEDs.
The enclosure texture `ui/enclosure.jpg` is original and procedural:
`tools/enclosure_texture.py` (Pillow) regenerates it. Everything else is
drawn in Slint.

Under the nameplate it carries every control: a row of machine buttons
(Atrium, Steel, Nebula and Slag, each with an orange LED that lights on the
selected machine), a row of Decay, Pre-Delay, Tone and Mod knobs, and the Mix
knob at the bottom. Each one is the plugin parameter itself, so host automation and
preset loads move it too.

CI renders the faceplate headless with the official `slint-viewer`
`--screenshot` of the pinned Slint version and uploads the PNGs as the
`faceplate-screenshots` artifact of each run. To render locally:

```bash
tools/render-faceplate.sh /tmp/faceplate   # needs slint-viewer 1.18.1 on PATH and ../aura
```

### Resizing

The editor opens at 600 x 800. Drag the plugin window's edge in the host and
the faceplate scales with it, from half size (300 x 400) to double size
(1200 x 1600). The whole faceplate scales as one piece, so it keeps its
proportions and its metal texture. Its scale moves in 1/16 steps, the steps
the renderer draws text at pixel for pixel, so the labels stay sharp.

The controls respond where they are drawn at every size, because Slint maps
pointer input back through the faceplate's scale.

The pinned AURA does not ask the host to keep the window's shape (CLAP resize
hints), so a host may let the window take any shape within those sizes. The
faceplate then fills the window's width or height, whichever it reaches first,
and the chassis colour shows around it.

The size lasts while the plugin instance is open in the host, including when
the editor is closed and opened again. It is not saved with the project, so a
new instance or a reloaded project opens at 600 x 800. The plugin's state
format is unchanged.

`cargo test` checks the sizes the editor reports to a CLAP host (`src/editor.rs`).
The CI screenshots include the faceplate at 50%, 150% and 200% and in a window
of another shape.

## Build

`Cargo.toml` finds AURA by relative path, so AURA must be checked out next to
this repo at `../aura`, at the commit CI pins in
`.github/workflows/ci.yml` (`1e7a78a`, the same as Sustainer, so both
checkouts can share one `../aura`).

```bash
# one-time: clone AURA at the pinned commit + install the CLI
git clone https://github.com/LX-Audiolabs/aura.git ../aura
git -C ../aura checkout 1e7a78a1ebf50d24b0af4c91398d0c1aa4b42948
cargo install --path ../aura/tools/cargo-aura --locked
export AURA_PATH="$(cd ../aura && pwd)"

# build / test
cargo aura build --clap --release
cargo test --features clap
```

CI also renders impulse responses and a played chord through Nebula and Slag
at Decay 50 %, 90 % and 100 % (WAV files plus a `summary.txt` comparing their
decay times, brightness, dirt and level) and uploads them as the
`machine-evidence` artifact, for listening without a build. To render them
locally:

```bash
SPACES_EVIDENCE_DIR=/tmp/machine-evidence \
  cargo test --features clap render_machine_evidence -- --ignored --nocapture
```

## Install

Pre-compiled builds are available on [Gumroad](https://clisten4.gumroad.com)
once Paul publishes one (none yet); the source stays here under
GPL-3.0-or-later. Each build has:

- `Spaces-<version>-linux-x86_64.zip`: Linux, x86_64.
- `Spaces-<version>-macos-universal.zip`: macOS, Apple Silicon and Intel.
- `SHA256SUMS`: checksums of both zips (`sha256sum -c SHA256SUMS
  --ignore-missing` on Linux, `shasum -a 256 -c SHA256SUMS --ignore-missing`
  on macOS).

Each zip holds `Spaces.clap`. Spaces is a CLAP plugin only, so it loads in
CLAP hosts such as REAPER and Bitwig. After installing, rescan plugins in the
host.

**Linux.** Unzip `Spaces.clap` into `~/.clap` (just for you) or
`/usr/lib/clap` (all users):

```bash
mkdir -p ~/.clap
unzip Spaces-<version>-linux-x86_64.zip -d ~/.clap
```

**macOS.** Unzip `Spaces.clap` into `~/Library/Audio/Plug-Ins/CLAP` (Safari
may already have unzipped it into Downloads; then move the bundle there
instead):

```bash
mkdir -p ~/Library/Audio/Plug-Ins/CLAP
ditto -x -k Spaces-<version>-macos-universal.zip ~/Library/Audio/Plug-Ins/CLAP/
```

**macOS Gatekeeper.** The macOS build is ad-hoc signed and not notarized by
Apple (that needs a paid Apple Developer ID; see "Escalate to Paul" in
[vision.md](vision.md)), so macOS quarantines a downloaded copy and may block
it the first time a host loads it. Clear the quarantine flag once after
installing:

```bash
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/CLAP/Spaces.clap
```

or allow it under System Settings → Privacy & Security, or right-click → Open
on it in Finder.

**From source.** See [Build](#build) and [macOS](#macos). `cargo aura
install` packages the plugin as `Spaces.clap`. `aura.toml` has a Windows
install directory, so on Linux point the install at `~/.clap`:

```bash
CLAPINS="$HOME/.clap" cargo aura install --clap --release
```

**Release builds** come from `.github/workflows/release.yml`: pushing a `v*`
tag builds both zips, validates them with clap-validator and keeps them with
`SHA256SUMS` as a workflow artifact for 90 days. Compiled builds are published
on [Gumroad](https://clisten4.gumroad.com) only; the source is here under
GPL-3.0-or-later. Only Paul pushes release tags. A manual run of the workflow,
or a pull request that changes it or `tools/package-macos.sh`, builds the same
files.

## Linux editor: the first-frame guard

On Linux the editor is wrapped in a small guard (`src/first_frame.rs`, the
same guard as Sustainer's). The baseview version under the pinned AURA can
miss the moment the host shows its window, and then never draws: REAPER on
Linux shows a blank grey editor the first time a new instance opens, and a
normal one after close and reopen. The guard watches a newly opened editor
until its first frame. If the X server says the window is visible but nothing
has drawn for 300 ms, it reparents the editor window to the parent it already
has, which makes baseview re-read the window tree and start drawing. Remove it
when Spaces moves to an AURA with baseview 0.4 or newer.

A resize changes only the window's size, not whether baseview thinks it is
shown, so it cannot bring the grey box back. An X11 test resizes an editor
before its first frame and again while it draws.

`cargo test` lists its X11 tests as ignored, because they need an X server. CI
runs them under Xvfb; locally:

```bash
xvfb-run -a cargo test --features clap first_frame -- --ignored
```

## macOS

CI builds `Spaces.clap` for macOS on every run. It is a universal binary
(Apple Silicon and Intel) and comes as the `Spaces-macos-universal` artifact
of the `macos` job. GitHub wraps the artifact in a zip of its own; inside it
is `Spaces.clap.zip`, which holds the bundle with its permissions and
signature intact. Released builds are available on Gumroad; see
[Install](#install).

To build it on a Mac instead (Rust with both Apple targets, cargo-aura and
AURA at `../aura` as above, plus the Xcode command line tools):

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
tools/package-macos.sh /tmp/spaces-mac   # writes /tmp/spaces-mac/Spaces.clap
```

`tools/package-macos.sh` lets `cargo aura install` lay out the bundle, merges
both architectures into one binary, sets the bundle's `CFBundleIdentifier` to
the CLAP ID `net.clisten4.spaces` (AURA's template would write
`com.lx-audiolabs.Spaces`), and signs it ad hoc.

To install it, copy the bundle to `~/Library/Audio/Plug-Ins/CLAP/Spaces.clap`
and rescan plugins in the DAW. From the CI artifact:

```bash
mkdir -p ~/Library/Audio/Plug-Ins/CLAP
ditto -x -k Spaces.clap.zip ~/Library/Audio/Plug-Ins/CLAP/
```

A copy downloaded through a browser is quarantined; clear the flag as
described in [Install](#install).

## License

GPL-3.0-or-later (whole combined work with AURA). See [LICENSE](LICENSE).
