#!/usr/bin/env python3
"""Generate ui/enclosure.jpg, the dark blue metal hull behind the Spaces faceplate.

The texture is procedural and original: seeded value noise built with Pillow,
no photos or third-party art. Rerunning the script gives the same image.

    python3 tools/enclosure_texture.py            # writes ui/enclosure.jpg

It needs only Pillow (`pip install pillow`). The faceplate is 600 x 800
logical pixels; the texture is drawn at 1.5x so it stays crisp on HiDPI
screens without growing the plugin by much.

The look: a dark blue spaceship chassis. Deep navy brushed metal, laid out as
three hull plates (the nameplate, the controls and the Mix strip) joined by
engraved panel seams with rows of domed rivets, a soft metallic sheen across
the plate, and a few vent slots in the side margins. The orange LED accents
are drawn by the faceplate itself (ui/widgets.slint), not baked in here.
"""

import os
import random
import sys

from PIL import Image, ImageChops, ImageDraw, ImageFilter

S = 1.5  # texture pixels per logical faceplate pixel
W, H = int(600 * S), int(800 * S)
SEED = 4  # cListen4
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "ui", "enclosure.jpg")

# Panel seams, in logical pixels. They sit in the plate's empty bands, clear of
# the controls laid out by ui/main.slint: just under the nameplate, and midway
# between the Decay row and the Mix strip.
SEAMS = (98, 567)


def noise(rng, cells_x, cells_y, blur=0.0):
    """Value noise: random grey cells scaled up smoothly to W x H (mode L)."""
    small = Image.new("L", (cells_x, cells_y))
    small.putdata([rng.randrange(256) for _ in range(cells_x * cells_y)])
    img = small.resize((W, H), Image.BICUBIC)
    return img.filter(ImageFilter.GaussianBlur(blur)) if blur else img


def fbm(rng, base, octaves):
    """Sum octaves of value noise, each finer octave at half the weight."""
    out = noise(rng, base, int(base * H / W) + 1)
    weight = 0.5
    for i in range(1, octaves):
        cells = base * (2 ** i)
        layer = noise(rng, cells, int(cells * H / W) + 1)
        out = Image.blend(out, layer, weight / (1.0 + weight))
        weight *= 0.5
    return out.point(_stretch(out))


def _stretch(img):
    lo, hi = img.getextrema()
    span = max(hi - lo, 1)
    return lambda v: int((v - lo) * 255 / span)


def brushing(rng, cols, blur):
    """Horizontal brush streaks: every row random, smooth along it."""
    small = Image.new("L", (cols, H))
    small.putdata([rng.randrange(256) for _ in range(cols * H)])
    return small.resize((W, H), Image.BICUBIC).filter(ImageFilter.GaussianBlur(blur))


def sheen():
    """A broad diagonal highlight band, as on a brushed metal plate under light."""
    small_w, small_h = 60, 80
    data = []
    for y in range(small_h):
        for x in range(small_w):
            # Distance from a band running from the upper left to the lower right.
            t = (x / (small_w - 1)) * 0.75 - (y / (small_h - 1)) * 0.9 + 0.35
            band = max(0.0, 1.0 - abs(t) / 0.55) ** 2
            # A second, fainter band lower down.
            t2 = (x / (small_w - 1)) * 0.75 - (y / (small_h - 1)) * 0.9 + 0.95
            band += 0.45 * max(0.0, 1.0 - abs(t2) / 0.35) ** 2
            data.append(int(min(band, 1.0) * 255))
    small = Image.new("L", (small_w, small_h))
    small.putdata(data)
    return small.resize((W, H), Image.BICUBIC).filter(ImageFilter.GaussianBlur(30))


def edge_bias():
    """0 in the middle, rising toward the edges and corners (for the vignette)."""
    small_w, small_h = 60, 80
    data = []
    for y in range(small_h):
        for x in range(small_w):
            dx = abs(x - (small_w - 1) / 2) / ((small_w - 1) / 2)
            dy = abs(y - (small_h - 1) / 2) / ((small_h - 1) / 2)
            d = max(dx, dy) ** 3 * 0.75 + (dx * dy) ** 2 * 0.6
            data.append(int(min(d, 1.0) * 255))
    small = Image.new("L", (small_w, small_h))
    small.putdata(data)
    return small.resize((W, H), Image.BICUBIC).filter(ImageFilter.GaussianBlur(20))


def colorize(gray, dark, light):
    """Map a grey image onto a two-colour ramp."""
    return Image.merge(
        "RGB",
        [gray.point(lambda v, a=a, b=b: int(a + (b - a) * v / 255)) for a, b in zip(dark, light)],
    )


def rivet(draw, cx, cy, r):
    """A small domed rivet: a dark seat, a steel-blue dome and a highlight."""
    draw.ellipse((cx - r - 1.5, cy - r - 0.5, cx + r + 1.5, cy + r + 2.5), fill=(4, 7, 14))
    draw.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(52, 70, 98))
    draw.ellipse((cx - r * 0.75, cy - r * 0.8, cx + r * 0.55, cy + r * 0.5), fill=(84, 106, 140))
    hr = r * 0.32
    hx, hy = cx - r * 0.35, cy - r * 0.4
    draw.ellipse((hx - hr, hy - hr, hx + hr, hy + hr), fill=(170, 190, 220))


def main():
    rng = random.Random(SEED)

    # Deep navy metal, faintly mottled.
    mottle = fbm(rng, 6, 5)
    plate = colorize(mottle, (13, 22, 41), (25, 38, 64))

    # Brushing: coarse and fine horizontal streaks.
    coarse = brushing(rng, 10, 0.8)
    fine = brushing(rng, W // 6, 0.4)
    streaks = Image.blend(coarse, fine, 0.5)
    plate = Image.blend(plate, colorize(streaks, (6, 12, 26), (58, 80, 120)), 0.42)

    # Each hull plate gets its own slight tone, so the seams read as joins.
    bands = [0] + [int(y * S) for y in SEAMS] + [H]
    tones = (1.06, 0.94, 1.0)
    tone_mask = Image.new("L", (W, H))
    tdraw = ImageDraw.Draw(tone_mask)
    for (top, bottom), tone in zip(zip(bands, bands[1:]), tones):
        tdraw.rectangle((0, top, W, bottom), fill=int(128 * tone))
    plate = ImageChops.multiply(plate, Image.merge("RGB", [tone_mask.point(lambda v: min(255, v * 2))] * 3))

    # Metallic sheen: a cool blue highlight band across the plate.
    glint = sheen()
    plate = ImageChops.add(plate, colorize(glint, (0, 0, 0), (30, 46, 74)))

    # Faint tooling marks: darker smudges in broad, low-contrast clouds.
    smudge = fbm(rng, 4, 4).point(lambda v: 0 if v < 150 else min(70, int((v - 150) * 70 / 80)))
    plate = Image.composite(Image.new("RGB", (W, H), (6, 10, 20)), plate, smudge)

    draw = ImageDraw.Draw(plate)

    # Engraved panel seams: a dark groove with a light lip under it.
    for y in SEAMS:
        gy = int(y * S)
        draw.rectangle((0, gy - 2, W, gy + 1), fill=(3, 6, 12))
        draw.line((0, gy + 2, W, gy + 2), fill=(70, 94, 132), width=1)
        draw.line((0, gy - 3, W, gy - 3), fill=(20, 30, 50), width=1)

    # Rows of rivets just above and below each seam.
    step = 40 * S
    for y in SEAMS:
        for row_y in (y - 7, y + 8):
            x = 20 * S
            while x < W - 19 * S:
                rivet(draw, x, row_y * S, 2.2 * S)
                x += step

    # Vent slots in the side margins, in the controls plate.
    for x0 in (11, 581):
        for i in range(8):
            vy = (296 + i * 12) * S
            draw.rounded_rectangle((x0 * S, vy, (x0 + 8) * S, vy + 3 * S), radius=1.5 * S, fill=(3, 6, 13))
            draw.line((x0 * S + 2, vy + 3 * S + 1, (x0 + 8) * S - 2, vy + 3 * S + 1), fill=(64, 86, 124), width=1)

    # Fine grain over everything, then a soft vignette.
    grain_small = Image.new("L", (W, H))
    grain_small.putdata([rng.randrange(256) for _ in range(W * H)])
    grain = colorize(grain_small.filter(ImageFilter.GaussianBlur(0.5)), (0, 0, 0), (255, 255, 255))
    plate = ImageChops.overlay(plate, Image.blend(Image.new("RGB", (W, H), (128, 128, 128)), grain, 0.12))
    vignette = edge_bias().point(lambda v: 255 - int(v * 0.45))
    plate = ImageChops.multiply(plate, Image.merge("RGB", [vignette] * 3))

    plate.save(OUT, "JPEG", quality=82, optimize=True, progressive=True)
    print(f"wrote {os.path.normpath(OUT)} ({os.path.getsize(OUT) // 1024} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
