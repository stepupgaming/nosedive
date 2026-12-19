"""Packs the turbine renders into two sprite sheets, the metal and its fire, the light of the lamp, and a still for the other windows.

Rows: how far the blades are open. Columns: steps from one blade to the next. The fire is stored as light to add.

python tools/art/turbine/pack.py <folder with the renders>   (needs numpy, pillow and scipy)
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter

FOLDER, OUT = Path(sys.argv[1]), Path(__file__).parents[3] / "src/lib/assets"
ROWS, COLS, CELL = 20, 12, 192


def read(name):
    return np.asarray(Image.open(FOLDER / f"{name}.png").convert("RGBA")).astype(np.float32) / 255


def picture(x):
    return Image.fromarray((np.clip(x, 0, 1) * 255 + 0.5).astype(np.uint8))


def light(name):
    """The fire with its glow."""
    x = read(name)
    x = x[..., :3] * x[..., 3:]
    soft = [gaussian_filter(x, (len(x) / s, len(x) / s, 0)) * k for s, k in ((55, 0.25), (16, 0.4))]
    x = np.clip(x + sum(soft), 0, 1)
    return x * (x.max(-1, keepdims=True) > 0.012)


metal, fire = (Image.new("RGBA", (COLS * CELL, ROWS * CELL)) for _ in range(2))
for p in range(ROWS):
    for a in range(COLS):
        name, at = f"s{p:02}_{a:02}", (a * CELL, p * CELL)
        metal.paste(picture(read(f"{name}_metal")).resize((CELL, CELL), Image.LANCZOS), at)
        glow = light(f"{name}_fire")
        strength = glow.max(-1, keepdims=True)
        cell = np.concatenate([np.where(strength > 0, glow / np.maximum(strength, 1 / 255), (1, 0.3, 0.05)), strength], -1)
        fire.paste(picture(cell).resize((CELL, CELL), Image.LANCZOS), at)
metal.save(OUT / "turbine.webp", quality=92, method=6)
fire.save(OUT / "turbine-fire.webp", quality=80, alpha_quality=80, method=6)

# the lamp in the ring, with its glow: white, for the app to colour
lamp = np.mean([read(f"lamp{a:02}_lamp")[..., :3].max(-1) * read(f"lamp{a:02}_lamp")[..., 3] for a in range(COLS)], 0)
lamp = np.clip(lamp + gaussian_filter(lamp, len(lamp) / 45) * 0.35 + gaussian_filter(lamp, len(lamp) / 20) * 0.2, 0, 1)
lamp = np.concatenate([np.ones((*lamp.shape, 3)), lamp[..., None] * (lamp[..., None] > 0.006)], -1)
picture(lamp).resize((288, 288), Image.LANCZOS).save(OUT / "turbine-lamp.webp", quality=90, alpha_quality=95, method=6)

body, glow = read("large1_metal"), light("large1_fire")
cover = np.maximum(body[..., 3:], glow.max(-1, keepdims=True) * (1 - body[..., 3:]))
whole = np.concatenate([(body[..., :3] * body[..., 3:] + glow) / np.maximum(cover, 1 / 255), cover], -1)
picture(whole).resize((384, 384), Image.LANCZOS).save(OUT / "core.webp", quality=92, method=6)
