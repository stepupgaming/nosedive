"""Makes the app icon: the jet (jet.png) over a molten tile.

python tools/art/icon.py && bun tauri icon src-tauri/icons/source.png   (needs numpy and pillow)
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
SIZE, EDGE = 1024, 40

jet = Image.open(HERE / "jet.png").convert("RGBA")
jet = jet.crop(jet.getchannel("A").point(lambda a: 255 * (a > 40)).getbbox())
jet = jet.resize((round(jet.width * 800 / jet.height), 800), Image.LANCZOS)

yy, xx = np.mgrid[:SIZE, :SIZE] / SIZE
near = np.clip(1 - np.hypot(xx - 0.5, yy - 0.86) / 0.95, 0, 1)[..., None]
stops = [np.array(c, float) for c in ((120, 18, 4), (255, 84, 10), (255, 196, 92))]
tile = np.where(near < 0.55, stops[0] + (stops[1] - stops[0]) * near / 0.55, stops[1] + (stops[2] - stops[1]) * (near - 0.55) / 0.45)
tile = Image.fromarray(tile.astype(np.uint8)).convert("RGBA")
mask = Image.new("L", (SIZE * 2, SIZE * 2))
ImageDraw.Draw(mask).rounded_rectangle([EDGE * 2, EDGE * 2, (SIZE - EDGE) * 2, (SIZE - EDGE) * 2], 420, fill=255)
tile.putalpha(mask.resize((SIZE, SIZE), Image.LANCZOS))
tile.alpha_composite(jet, ((SIZE - jet.width) // 2, (SIZE - jet.height) // 2))
tile.save(HERE.parents[1] / "src-tauri/icons/source.png")
