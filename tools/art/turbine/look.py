"""Puts test renders next to each other, large and at real size, on a light and a dark ground."""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

folder = Path(sys.argv[1])
BACKS, GLOWS = ((24, 26, 31), (236, 234, 228)), (0.12, 0.6, 0.85, 1.0)


def mix(i, back, size):
    m, f = (
        np.asarray(Image.open(folder / f"t{i}_{n}.png").convert("RGBA").resize((size, size), Image.LANCZOS)) / 255.0
        for n in ("metal", "fire")
    )
    a = m[..., 3:]
    light = f[..., :3] * f[..., 3:] * GLOWS[i]
    soft = Image.fromarray((np.clip(light, 0, 1) * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(size / 18))
    light = light + np.asarray(soft) / 255 * 0.45
    out = m[..., :3] * a + np.array(back) / 255 * (1 - a) + light
    return Image.fromarray((np.clip(out, 0, 1) * 255).astype(np.uint8))


sheet = Image.new("RGB", (4 * 480, 2 * 600))
for y, back in enumerate(BACKS):
    sheet.paste(back, (0, y * 600, 1920, y * 600 + 600))
    for i in range(4):
        sheet.paste(mix(i, back, 480), (i * 480, y * 600))
        sheet.paste(mix(i, back, 105), (i * 480 + 187, y * 600 + 485))
sheet.save(folder / "look.png")
