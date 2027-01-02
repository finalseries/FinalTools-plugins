"""Makes the covers and the programs' icons in `samples/`, which the store's pictures show (`docs/store.md`): drawn here, so
that nobody's copyright or trade mark is in them. `made-*.jpg` beside them were made with an image model for this
repository and are not made again. Needs Pillow only.

    python tools/shots/samples.py
"""
from __future__ import annotations

import math
import os

from PIL import Image, ImageDraw, ImageFilter

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "samples")
# How large all is drawn before it is made smaller. `preview.py` needs more, and sets it.
BIG = 1280


def sky(top: str, bottom: str) -> Image.Image:
    mask = Image.linear_gradient("L").resize((BIG, BIG))
    return Image.composite(Image.new("RGB", (BIG, BIG), bottom), Image.new("RGB", (BIG, BIG), top), mask)


def disc(picture: Image.Image, x: float, y: float, r: float, colour: str, soft: float = 0) -> None:
    mask = Image.new("L", picture.size, 0)
    ImageDraw.Draw(mask).ellipse([(x - r) * BIG, (y - r) * BIG, (x + r) * BIG, (y + r) * BIG], fill=255)
    if soft:
        mask = mask.filter(ImageFilter.GaussianBlur(soft * BIG))
    picture.paste(colour, (0, 0), mask)


def hill(picture: Image.Image, base: float, height: float, turns: float, shift: float, colour: str) -> None:
    line = [
        (x, (base - height * math.sin(x / BIG * turns * math.tau + shift)) * BIG) for x in range(0, BIG + 1, 4)
    ]
    ImageDraw.Draw(picture).polygon([*line, (BIG, BIG), (0, BIG)], fill=colour)


def night() -> Image.Image:
    p = sky("#141b3c", "#5b4b8a")
    disc(p, 0.68, 0.3, 0.2, "#8b7fd0", 0.06)
    disc(p, 0.68, 0.3, 0.12, "#f6ecd2")
    for of in [(0.66, 0.06, 0.7, 0.4, "#3c3a72"), (0.78, 0.07, 0.9, 2.2, "#272a57"), (0.9, 0.04, 1.3, 4.0, "#151838")]:
        hill(p, *of)
    return p


def pier() -> Image.Image:
    """As a video's picture is: only the middle of it is kept, 16:9."""
    p = sky("#0e1638", "#7a5fa8")
    disc(p, 0.72, 0.4, 0.16, "#a493dd", 0.06)
    disc(p, 0.72, 0.4, 0.075, "#f8eed6")
    hill(p, 0.6, 0.03, 0.8, 0.6, "#3a3873")
    draw = ImageDraw.Draw(p)
    draw.rectangle([0, 0.6 * BIG, BIG, BIG], fill="#1d2350")
    for step in range(9):
        y, wide = 0.612 + step * 0.019, 0.075 - step * 0.004 * (1 + step % 2)
        draw.rounded_rectangle(
            [(0.72 - wide) * BIG, y * BIG, (0.72 + wide) * BIG, (y + 0.006) * BIG], radius=BIG // 320, fill="#cdbfe6"
        )
    light = Image.new("L", p.size, 0)
    ImageDraw.Draw(light).polygon([(0.235 * BIG, 0.363 * BIG), (BIG, 0.2 * BIG), (BIG, 0.33 * BIG)], fill=70)
    p.paste("#ffe9b0", (0, 0), light.filter(ImageFilter.GaussianBlur(BIG // 128)))
    draw.polygon([(v * BIG, w * BIG) for v, w in [(0.205, 0.39), (0.265, 0.39), (0.285, 0.64), (0.185, 0.64)]], fill="#f1e6dc")
    draw.polygon([(v * BIG, w * BIG) for v, w in [(0.199, 0.46), (0.271, 0.46), (0.277, 0.53), (0.193, 0.53)]], fill="#d8604f")
    draw.rectangle([0.212 * BIG, 0.34 * BIG, 0.258 * BIG, 0.39 * BIG], fill="#ffe9b0")
    draw.polygon([(v * BIG, w * BIG) for v, w in [(0.2, 0.34), (0.27, 0.34), (0.235, 0.305)]], fill="#d8604f")
    hill(p, 0.67, 0.035, 0.75, 0.3, "#10142f")
    draw.rectangle([0, 0.7 * BIG, BIG, BIG], fill="#10142f")
    return p.crop((0, int(0.21875 * BIG), BIG, int(0.21875 * BIG) + BIG * 9 // 16))


def dawn() -> Image.Image:
    p = sky("#ffd9a0", "#f07f6a")
    disc(p, 0.5, 0.6, 0.24, "#fff1cf")
    for at in range(6):
        y = (0.62 + at * 0.055) * BIG
        ImageDraw.Draw(p).rectangle([0, y, BIG, y + (0.012 + at * 0.005) * BIG], fill="#d85c5c")
    hill(p, 0.97, 0.03, 0.8, 1.0, "#7a2f4a")
    return p


def rings() -> Image.Image:
    p = sky("#0f5e5a", "#0a3a44")
    for at, colour in enumerate(["#137a70", "#1c9a86", "#5cc0a0", "#f3e7c4", "#e8a33d"]):
        disc(p, 0.36 + at * 0.045, 0.62 - at * 0.035, 0.46 - at * 0.09, colour)
    return p


def paper() -> Image.Image:
    p = sky("#efe9dd", "#e2d8c6")
    draw = ImageDraw.Draw(p)
    for x, y, w, h, colour in [
        (0.16, 0.2, 0.2, 0.6, "#2f4a6b"),
        (0.4, 0.34, 0.2, 0.46, "#c8553d"),
        (0.64, 0.5, 0.2, 0.3, "#e3b04b"),
    ]:
        draw.rounded_rectangle([x * BIG, y * BIG, (x + w) * BIG, (y + h) * BIG], radius=0.1 * BIG, fill=colour)
    return p


def tile(top: str, bottom: str) -> tuple[Image.Image, ImageDraw.ImageDraw]:
    p = sky(top, bottom).convert("RGBA")
    mask = Image.new("L", p.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle([40, 40, BIG - 40, BIG - 40], radius=290, fill=255)
    p.putalpha(mask)
    return p, ImageDraw.Draw(p)


def at(*of: float) -> list[float]:
    return [v * BIG for v in of]


def music() -> Image.Image:
    p, d = tile("#ff7a8a", "#e0365e")
    d.ellipse(at(0.24, 0.58, 0.46, 0.76), fill="white")
    d.ellipse(at(0.55, 0.52, 0.77, 0.7), fill="white")
    d.rectangle(at(0.4, 0.27, 0.46, 0.67), fill="white")
    d.rectangle(at(0.71, 0.21, 0.77, 0.61), fill="white")
    d.polygon(at(0.4, 0.27, 0.77, 0.19, 0.77, 0.32, 0.4, 0.4), fill="white")
    return p


def web() -> Image.Image:
    p, d = tile("#53b4ff", "#1c6fe0")
    wide = int(0.045 * BIG)
    d.ellipse(at(0.22, 0.22, 0.78, 0.78), outline="white", width=wide)
    d.ellipse(at(0.37, 0.22, 0.63, 0.78), outline="white", width=wide)
    d.rectangle(at(0.24, 0.4775, 0.76, 0.5225), fill="white")
    return p


def compass() -> Image.Image:
    p, d = tile("#ffb257", "#ec6a2c")
    d.ellipse(at(0.22, 0.22, 0.78, 0.78), outline="white", width=int(0.045 * BIG))
    d.polygon(at(0.65, 0.35, 0.556, 0.556, 0.444, 0.444), fill="white")
    d.polygon(at(0.35, 0.65, 0.556, 0.556, 0.444, 0.444), fill="#ffd9b0")
    return p


def talk() -> Image.Image:
    p, d = tile("#4ed08c", "#149a62")
    d.rounded_rectangle(at(0.2, 0.26, 0.8, 0.66), radius=0.14 * BIG, fill="white")
    d.polygon(at(0.32, 0.6, 0.32, 0.82, 0.54, 0.62), fill="white")
    for x in (0.36, 0.5, 0.64):
        d.ellipse(at(x - 0.04, 0.42, x + 0.04, 0.5), fill="#1fa86c")
    return p


def game() -> Image.Image:
    p, d = tile("#9a7bff", "#5a3fd0")
    d.rounded_rectangle(at(0.17, 0.32, 0.83, 0.7), radius=0.19 * BIG, fill="white")
    d.rectangle(at(0.27, 0.48, 0.45, 0.54), fill="#6b50dc")
    d.rectangle(at(0.33, 0.42, 0.39, 0.6), fill="#6b50dc")
    d.ellipse(at(0.6, 0.51, 0.68, 0.59), fill="#6b50dc")
    d.ellipse(at(0.68, 0.42, 0.76, 0.5), fill="#6b50dc")
    return p


def speaker() -> Image.Image:
    p = Image.new("RGBA", (BIG, BIG), (0, 0, 0, 0))
    d = ImageDraw.Draw(p)
    d.rounded_rectangle(at(0.25, 0.06, 0.75, 0.94), radius=0.09 * BIG, fill="#4a5364")
    d.ellipse(at(0.41, 0.15, 0.59, 0.33), fill="#c9d1de")
    d.ellipse(at(0.32, 0.42, 0.68, 0.78), fill="#c9d1de")
    d.ellipse(at(0.41, 0.51, 0.59, 0.69), fill="#4a5364")
    return p


def main() -> None:
    for number, cover in enumerate([night, dawn, rings, paper], 1):
        cover().resize((360, 360), Image.LANCZOS).save(os.path.join(HERE, f"cover-{number}.jpg"), quality=90)
    pier().resize((960, 540), Image.LANCZOS).save(os.path.join(HERE, "cover-wide.jpg"), quality=88)
    for name in [music, web, compass, talk, game, speaker]:
        name().resize((64, 64), Image.LANCZOS).save(os.path.join(HERE, f"app-{name.__name__}.png"), optimize=True)


if __name__ == "__main__":
    main()
