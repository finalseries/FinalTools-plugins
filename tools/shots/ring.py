"""Makes the store's pictures of 格式转换's ring (`docs/store.md`): the ring as the program draws it, over a window of files that
is drawn here from `samples/`, so that nobody's files are in them. Needs Pillow and Windows' own fonts.

    cargo run --release -p drag-ring --example looks -- <folder>
    python tools/shots/ring.py <folder>
"""
from __future__ import annotations

import os
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SAMPLES = os.path.join(ROOT, "tools", "shots", "samples")
STORE = os.path.join(ROOT, "plugins", "convert", "store")
WIDE, HIGH = 1680, 1050
WINDOW = (150, 78, WIDE - 150, HIGH - 78)
ACROSS, EACH, TALL = 4, 306, 392
FILES = [
    ("夜色", "cover-1.jpg"), ("日落", "cover-2.jpg"), ("山谷", "cover-3.jpg"), ("海报", "cover-4.jpg"),
    ("灯塔", "cover-wide.jpg"), ("旋钮", "made-1.jpg"), ("唱片", "made-2.jpg"), ("星光", "made-3.jpg"),
]


def font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(os.path.join(os.environ["WINDIR"], "Fonts", "msyhbd.ttc" if bold else "msyh.ttc"), size)


def rounded(size: tuple[int, int], radius: int) -> Image.Image:
    big = Image.new("L", (size[0] * 4, size[1] * 4), 0)
    ImageDraw.Draw(big).rounded_rectangle([0, 0, size[0] * 4 - 1, size[1] * 4 - 1], radius * 4, fill=255)
    return big.resize(size, Image.Resampling.LANCZOS)


def shadow(on: Image.Image, box: tuple[int, int, int, int], radius: int, soft: int, dark: int) -> None:
    mask = Image.new("L", on.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle([box[0], box[1] + soft // 2, box[2], box[3] + soft // 2], radius, fill=dark)
    on.paste("#1c2333", (0, 0), mask.filter(ImageFilter.GaussianBlur(soft)))


def backdrop() -> Image.Image:
    across = Image.linear_gradient("L").rotate(90).resize((WIDE, HIGH))
    return Image.composite(Image.new("RGB", (WIDE, HIGH), "#f4e3da"), Image.new("RGB", (WIDE, HIGH), "#cddff7"), across)


def files(kind: str) -> Image.Image:
    """The window: files of `kind`, all of them selected."""
    page = backdrop()
    shadow(page, WINDOW, 16, 34, 110)
    size = (WINDOW[2] - WINDOW[0], WINDOW[3] - WINDOW[1])
    page.paste("#fbfbfc", WINDOW[:2], rounded(size, 16))
    draw = ImageDraw.Draw(page)
    left, top = WINDOW[0] + 36, WINDOW[1]
    draw.text((left, top + 24), "素材", font=font(27, True), fill="#1d1d1f")
    draw.text((WINDOW[2] - 36, top + 30), f"已选择 {len(FILES)} 个项目", font=font(21), fill="#6e6e73", anchor="ra")
    draw.line([WINDOW[0], top + 78, WINDOW[2], top + 78], fill="#e6e6ea", width=1)
    gap = (size[0] - 72 - ACROSS * EACH) // (ACROSS - 1)
    for n, (name, file) in enumerate(FILES):
        x, y = left + (n % ACROSS) * (EACH + gap), top + 98 + (n // ACROSS) * TALL
        page.paste("#dcebfd", (x, y), rounded((EACH, TALL - 14), 10))
        # The lighthouse is at the left of its picture.
        at = 0.2 if "wide" in file else 0.5
        picture = Image.open(os.path.join(SAMPLES, file)).convert("RGB")
        picture = ImageOps.fit(picture, (EACH - 36, TALL - 84), Image.Resampling.LANCZOS, centering=(at, 0.5))
        page.paste(picture, (x + 18, y + 16), rounded(picture.size, 6))
        draw.text((x + EACH // 2, y + TALL - 56), f"{name}.{kind}", font=font(20), fill="#1d1d1f", anchor="ma")
    return page


def pointer(on: Image.Image, x: int, y: int) -> None:
    """An arrow whose tip is there."""
    line = [(0, 0), (0, 17), (4, 13.2), (6.6, 19.2), (9.3, 18), (6.8, 12.2), (12.2, 12.2)]
    big = 8
    size = (20, 26)
    picture = Image.new("RGBA", (size[0] * big, size[1] * big))
    ImageDraw.Draw(picture).polygon([((a + 1.5) * big, (b + 1.5) * big) for a, b in line], fill="white", outline="black", width=big)
    picture = picture.resize((size[0] * 2, size[1] * 2), Image.Resampling.LANCZOS)
    on.paste(picture, (x - 3, y - 3), picture)


def main() -> None:
    drawn = sys.argv[1]
    os.makedirs(STORE, exist_ok=True)
    middle = (WIDE // 2, HIGH // 2 + 39)
    for name, kind, ring, tip in [
        ("ring", "heic", "2-light-01.png", (38, -138)),
        ("done", "heic", "2-light-09.png", None),
        ("film", "mov", "2-light-12.png", (38, -138)),
    ]:
        page = files(kind)
        picture = Image.open(os.path.join(drawn, ring)).convert("RGBA")
        page.paste(picture, (middle[0] - picture.width // 2, middle[1] - picture.height // 2), picture)
        if tip:
            pointer(page, middle[0] + tip[0], middle[1] + tip[1])
        page.save(os.path.join(STORE, f"{name}.png"), optimize=True)


if __name__ == "__main__":
    main()
