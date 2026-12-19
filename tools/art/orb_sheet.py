"""Makes the orb's sprite sheet from three Ideogram 4.6 pictures: the core asleep, the same core awake, and lava.

The core is cut along its eight seams into plates, which slide outwards over the lava. Rows: how far it is open, asleep at
the top. Columns: one loop of the lava moving.

python tools/art/orb_sheet.py   (needs numpy, pillow and scipy)
"""

from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates, shift

HERE = Path(__file__).parent
OUT = HERE.parents[1] / "src/lib/assets/orb.webp"
ROWS, COLS, CELL = 8, 16, 176
CENTRE, HUB, RIM = 511.0, 94, 384  # in the 1024 px picture
SLIDE = 62  # how far the plates move
SIZE = 512

scale = SIZE / 1024


def load(name, mode):
    picture = Image.open(HERE / name).convert(mode).resize((SIZE, SIZE), Image.LANCZOS)
    return np.asarray(picture).astype(np.float32) / 255


asleep, awake, lava = load("asleep.png", "RGBA"), load("awake.png", "RGBA"), load("lava.webp", "RGB")
alpha = asleep[..., 3]
asleep, awake = asleep[..., :3] * alpha[..., None], awake[..., :3] * alpha[..., None]
yy, xx = np.mgrid[:SIZE, :SIZE].astype(np.float32)
dx, dy = xx - CENTRE * scale, yy - CENTRE * scale
r, angle = np.hypot(dx, dy), np.degrees(np.arctan2(dy, dx))
hub = np.clip(HUB * scale - r + 0.5, 0, 1)

# where the core lights up when it wakes: the seams and the lens
warm = np.clip((awake[..., 0] - awake[..., 2] - 0.18) * 3, 0, 1)
lens = np.clip(60 * scale - r, 0, 1)
lit = gaussian_filter(np.maximum(warm, lens), 0.6)[..., None]


def noise(x, y, seed, octaves=4):
    """Soft fractal noise from a few random waves."""
    rng = np.random.default_rng(seed)
    out = np.zeros_like(x)
    for o in range(octaves):
        for _ in range(5):
            a, f, p = rng.uniform(0, 2 * np.pi), 0.018 * 2**o * rng.uniform(0.7, 1.3), rng.uniform(0, 2 * np.pi)
            out += np.sin((x * np.cos(a) + y * np.sin(a)) * f * 2 * np.pi + p) / 2**o
    return out / 6


def molten(phase):
    """The lava at one moment of the loop. Going round a circle in the noise brings it back to where it began."""
    u, v = 16 * np.cos(phase), 16 * np.sin(phase)
    x = xx + noise(dx + u, dy + v, 1, 2) * 34
    y = yy + noise(dx - v, dy + u, 3, 2) * 34
    # zoomed out a little, so the dark rim of the pool stays outside the core
    x, y = ((c - SIZE / 2) * 0.96 + SIZE / 2 for c in (x, y))
    picture = np.stack([map_coordinates(lava[..., i], [y, x], order=1, mode="nearest") for i in range(3)], -1)
    heat = np.clip(0.78 + 0.5 * noise(dx - v, dy + u, 2), 0.25, 1.2)[..., None]
    return picture * heat


def frame(opened, phase):
    flicker = 1 + 0.07 * np.sin(phase * 2) + 0.04 * np.sin(phase * 3 + 1)
    power = min(opened * 1.5, 1) * flicker
    inside = np.clip((RIM * 0.93 + SLIDE * opened * 0.45) * scale - r, 0, 1)
    # cooler lava is redder
    fire = np.clip(molten(phase) * power, 0, 1) ** np.array([0.8, 1.35, 2.2])
    out, cover = fire * inside[..., None], inside.copy()
    now = asleep + (awake - asleep) * lit * min(opened * 4, 1)
    for k in range(8):
        off = np.abs((angle - 45 * k + 180) % 360 - 180)
        plate = np.clip((22.5 - off) * np.radians(1) * r + 0.5, 0, 1) * (1 - hub)
        move = SLIDE * scale * opened
        by = (move * np.sin(np.radians(45 * k)), move * np.cos(np.radians(45 * k)))
        a = shift(plate * alpha, by, order=1)
        c = np.stack([shift(plate * now[..., i], by, order=1) for i in range(3)], -1)
        out = c + out * (1 - a[..., None])
        cover = a + cover * (1 - a)
    centre = asleep + (awake - asleep) * lit * min(opened * 7, 1)
    out = centre * hub[..., None] + out * (1 - hub[..., None])
    cover = np.maximum(cover, hub)
    # light spills over the edges
    light = np.clip(out - 0.45, 0, None) * np.array([1, 0.75, 0.5])
    spill = sum(np.stack([gaussian_filter(light[..., i], s) for i in range(3)], -1) * w for s, w in ((5, 0.5), (20, 0.7)))
    spill *= opened
    # a thin cool rim keeps the dark plates visible on a dark screen
    edge = np.clip(cover - gaussian_filter(cover, 2.2), 0, 1) * (cover > 0.5)
    out = out * 1.12 + spill + edge[..., None] * np.array([0.38, 0.4, 0.46])
    cover = np.maximum(cover, np.clip(spill.max(-1) * 1.1, 0, 1))
    out = np.where(cover[..., None] > 1e-3, out / np.maximum(cover[..., None], 1e-3), 0)
    whole = np.concatenate([np.clip(out, 0, 1), np.clip(cover, 0, 1)[..., None]], -1)
    side, c = int((RIM + SLIDE + 30) * scale), int(CENTRE * scale)
    whole = whole[c - side : c + side, c - side : c + side]
    return Image.fromarray((whole * 255).astype(np.uint8)).resize((CELL, CELL), Image.LANCZOS)


sheet = Image.new("RGBA", (COLS * CELL, ROWS * CELL))
for row in range(ROWS):
    for col in range(COLS):
        sheet.paste(frame(row / (ROWS - 1), 2 * np.pi * col / COLS), (col * CELL, row * CELL))
OUT.parent.mkdir(parents=True, exist_ok=True)
sheet.save(OUT, quality=90, method=6)
print(OUT, sheet.size, OUT.stat().st_size // 1024, "KB")
