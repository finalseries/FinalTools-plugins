"""Makes the test images in this folder: the five every tool runs over, and `progressive.jpg` for the check that a
JPEG from the network is whole. They are generated here, so nobody's copyright is involved, and the
seed is fixed, so running the script again writes the same files. Needs Pillow only.

    python testdata/generate.py
"""
from __future__ import annotations

import math
import os
import random

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
rng = random.Random(20261219)


def smooth_noise(w: int, h: int, octaves: int = 5) -> Image.Image:
    """Band-limited grey noise, like clouds: random grids scaled up and blended."""
    acc = Image.new("L", (w, h), 0)
    weight = 1.0
    total = 0.0
    layers = []
    for o in range(octaves):
        cells = 2 ** (o + 2)
        grid = Image.new("L", (cells, cells))
        grid.putdata([rng.randrange(256) for _ in range(cells * cells)])
        layers.append((grid.resize((w, h), Image.BICUBIC), weight))
        total += weight
        weight *= 0.55
    for layer, wgt in layers:
        acc = ImageChops.add(acc, layer.point(lambda v, k=wgt / total: v * k))
    return acc


def gradient_band(w: int, h: int, top: tuple[int, int, int], bottom: tuple[int, int, int]) -> Image.Image:
    mask = Image.linear_gradient("L").resize((w, h))
    return Image.composite(Image.new("RGB", (w, h), bottom), Image.new("RGB", (w, h), top), mask)


def photo(w: int, h: int) -> Image.Image:
    """A landscape of sorts: a sky gradient, clouds, hills, textured ground, film grain. Many colours, soft and sharp edges."""
    sky = gradient_band(w, h, (90, 140, 242), (204, 230, 204))
    clouds = smooth_noise(w, h, 6).point(lambda v: int(255 * (v / 255) ** 2))
    sky = Image.composite(Image.new("RGB", (w, h), (245, 245, 250)), sky, clouds)
    ridge_noise = smooth_noise(w, 1, 4).load()
    ridge = [int(h * (0.55 + 0.12 * math.sin(x / w * 9) + 0.08 * ridge_noise[x, 0] / 255)) for x in range(w)]
    mask = Image.new("L", (w, h), 0)
    md = ImageDraw.Draw(mask)
    for x, r in enumerate(ridge):
        md.line([(x, r), (x, h)], fill=255)
    ground = Image.merge("RGB", [
        smooth_noise(w, h, 7).point(lambda v: 46 + v // 4),
        smooth_noise(w, h, 7).point(lambda v: 76 + v // 3),
        smooth_noise(w, h, 5).point(lambda v: 26 + v // 8),
    ])
    shade = Image.linear_gradient("L").resize((w, h)).point(lambda v: 150 + v * 105 // 255)
    ground = ImageChops.multiply(ground, Image.merge("RGB", [shade, shade, shade]))
    img = Image.composite(ground, sky, mask)
    grain = Image.effect_noise((w, h), 6).convert("RGB")
    img = ImageChops.add(img, grain, 1, -128)
    return img


def screenshot(w: int, h: int) -> Image.Image:
    """A window with a title bar, a sidebar, text lines and a table: flat colours, sharp edges, a few hundred colours."""
    img = Image.new("RGB", (w, h), (246, 247, 249))
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, w, 40], fill=(38, 50, 72))
    d.rectangle([0, 40, 220, h], fill=(232, 235, 240))
    try:
        font = ImageFont.truetype("arial.ttf", 15)
        bold = ImageFont.truetype("arialbd.ttf", 17)
    except OSError:
        font = bold = ImageFont.load_default()
    d.text((16, 11), "FinalTools - TinyImg", fill=(255, 255, 255), font=bold)
    for i in range(12):
        d.rounded_rectangle([12, 56 + i * 44, 208, 90 + i * 44], radius=6, fill=(255, 255, 255) if i != 3 else (66, 133, 244))
        d.text((24, 64 + i * 44), f"Item {i + 1}", fill=(40, 40, 40) if i != 3 else (255, 255, 255), font=font)
    words = "the quick brown fox jumps over the lazy dog while compressing pictures".split()
    yy = 60
    for _ in range(26):
        line = " ".join(rng.choice(words) for _ in range(rng.randint(6, 12)))
        d.text((244, yy), line, fill=(30, 30, 30), font=font)
        yy += 24
    d.rectangle([244, yy + 10, w - 24, yy + 160], outline=(200, 204, 210), fill=(255, 255, 255))
    for i in range(1, 6):
        d.line([244, yy + 10 + i * 30, w - 24, yy + 10 + i * 30], fill=(225, 228, 232))
    return img


def icon(size: int) -> Image.Image:
    """A rounded badge with a soft shadow and anti-aliased edges on a transparent background: alpha matters."""
    s = size * 4
    big = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(big)
    d.rounded_rectangle([s * 0.14, s * 0.18, s * 0.86, s * 0.90], radius=s * 0.18, fill=(0, 0, 0, 90))
    big = big.filter(ImageFilter.GaussianBlur(s * 0.02))
    d = ImageDraw.Draw(big)
    d.rounded_rectangle([s * 0.12, s * 0.12, s * 0.84, s * 0.84], radius=s * 0.18, fill=(52, 120, 246, 255))
    d.ellipse([s * 0.30, s * 0.30, s * 0.66, s * 0.66], fill=(255, 255, 255, 230))
    d.polygon([(s * 0.40, s * 0.62), (s * 0.58, s * 0.38), (s * 0.60, s * 0.62)], fill=(52, 120, 246, 255))
    return big.resize((size, size), Image.LANCZOS)


def gradient(w: int, h: int) -> Image.Image:
    """Smooth colour gradients with a few shapes: hundreds of thousands of colours, the hardest case for a palette."""
    px = []
    for y in range(h):
        fy = y / h
        for x in range(w):
            fx = x / w
            r = 0.5 + 0.5 * math.sin(2 * math.pi * (fx + 0.3 * fy))
            g = 0.5 + 0.5 * math.cos(2 * math.pi * (0.7 * fy - 0.2 * fx))
            b = fx * (1 - fy)
            px.append((round(r * 255), round(g * 255), round(b * 255)))
    im = Image.new("RGB", (w, h))
    im.putdata(px)
    d = ImageDraw.Draw(im)
    for _ in range(6):
        cx, cy = rng.randrange(w), rng.randrange(h)
        rad = rng.randint(40, 180)
        d.ellipse([cx - rad, cy - rad, cx + rad, cy + rad], outline=(255, 255, 255), width=3)
    return im


def main() -> None:
    photo(1600, 1200).save(os.path.join(HERE, "photo.jpg"), "JPEG", quality=92, subsampling=0)
    screenshot(1280, 800).save(os.path.join(HERE, "screenshot.png"), "PNG")
    icon(512).save(os.path.join(HERE, "icon.png"), "PNG")
    gradient(1024, 768).save(os.path.join(HERE, "gradient.png"), "PNG")
    photo(1024, 768).save(os.path.join(HERE, "photo.webp"), "WEBP", quality=90, method=4)
    # Progressive, chroma halved both ways (so a component's own blocks and its MCU-padded blocks differ), restart
    # markers every two MCU rows; Pillow's progression has DC and AC refinement scans. Last, so the others keep
    # their bytes.
    photo(480, 360).save(os.path.join(HERE, "progressive.jpg"), "JPEG", quality=85, progressive=True, subsampling=2, restart_marker_rows=2)


if __name__ == "__main__":
    main()
