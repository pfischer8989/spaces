#!/usr/bin/env bash
# Render the Spaces faceplate (ui/main.slint) to PNG screenshots, headless.
#
# Uses `slint-viewer --screenshot` from the Slint release that matches the
# pinned Slint version (1.18.1), with AURA's bundled fonts, so the images are
# real renders of the faceplate source. CI runs this and uploads the PNGs as
# the `faceplate-screenshots` artifact.
#
# Usage: tools/render-faceplate.sh <out-dir> [aura-dir]
#   aura-dir defaults to ../aura next to this repository.
#   SLINT_VIEWER overrides the viewer binary (default: slint-viewer on PATH).
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:?usage: tools/render-faceplate.sh <out-dir> [aura-dir]}"
# Absolute: slint resolves a relative -I against the importing .slint file.
aura="$(cd "${2:-$repo/../aura}" && pwd)"
fonts="$aura/crates/aura-build/fonts"
viewer="${SLINT_VIEWER:-slint-viewer}"

test -f "$fonts/NotoSans-Regular.ttf" || { echo "AURA fonts not found in $fonts" >&2; exit 1; }
mkdir -p "$out"
states="$(mktemp -d)"
trap 'rm -rf "$states"' EXIT

# A fresh instance: every control at its default (Atrium, Mix 50%).
echo '{}' > "$states/fresh.json"

# Mix turned up.
echo '{ "mix": 0.8 }' > "$states/mix.json"

# Steel selected: its machine button lit, the others dark.
echo '{ "machine": 1 }' > "$states/steel.json"

# Every reverb control turned: Nebula, long decay, pre-delay, dark, moving.
echo '{ "machine": 2, "decay": 0.9, "pre-delay": 120, "tone": -0.4, "modulation": 0.6, "mix": 0.7 }' > "$states/nebula.json"

# Slag selected: the fourth machine button lit, the other three dark.
echo '{ "machine": 3, "decay": 0.75, "mix": 0.6 }' > "$states/slag.json"

for state in fresh mix steel nebula slag; do
  for scale in 1 2; do
    suffix=""
    if [ "$scale" = 2 ]; then suffix="@2x"; fi
    SLINT_SCALE_FACTOR="$scale" "$viewer" -I "$fonts" --style fluent \
      --load-data "$states/$state.json" \
      --screenshot "$out/faceplate-$state$suffix.png" \
      "$repo/ui/main.slint"
  done
done

# Resized editors. A host may set any size from 300x400 to 1200x1600
# (src/editor.rs): 50%, 150% and 200% of the 600x800 design size, and a
# window of another shape, where the faceplate keeps its own shape with the
# chassis colour around it.
for size in 300x400 900x1200 1200x1600 1000x800; do
  "$viewer" -I "$fonts" --style fluent --size "$size" \
    --load-data "$states/fresh.json" \
    --screenshot "$out/faceplate-$size.png" \
    "$repo/ui/main.slint"
done

# The smallest size again with Slag lit, so all four buttons are checked
# where they are smallest.
"$viewer" -I "$fonts" --style fluent --size 300x400 \
  --load-data "$states/slag.json" \
  --screenshot "$out/faceplate-slag-300x400.png" \
  "$repo/ui/main.slint"

ls -l "$out"
