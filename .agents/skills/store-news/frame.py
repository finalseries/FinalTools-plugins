"""把截图的一块放到底色上，做成封面或段落的图。要有 Pillow。

  python frame.py <截图.png> <左,上,右,下> <底色 #RRGGBB> <结果.png> [--part] [--flush]

默认是封面，1224×888，截图放在宽度的 20% 到 96%。--part 是段落的图，1116×630，放在中间。--flush 让截图贴到右边和
下边，用在它本来就比画面大、只看得到一角时。只会缩小，不会放大：太小时四周的底色就多一些。
"""
import sys

from PIL import Image, ImageDraw, ImageFilter


def frame(shot, box, ground, out, part=False, flush=False):
    size = (1116, 630) if part else (1224, 888)
    w, h = size
    left, top, right, bottom = (0.05, 0.06, 0.95, 0.94) if part else (0.2, 0.07, 0.96, 0.93)
    if flush:
        right = bottom = 1
    room = (round(w * (right - left)), round(h * (bottom - top)))
    piece = Image.open(shot).convert("RGBA").crop(box)
    # What is see-through there shows the ground here.
    piece = Image.alpha_composite(Image.new("RGBA", piece.size, ground), piece).convert("RGB")
    k = min(1, (max if flush else min)(room[0] / piece.width, room[1] / piece.height))
    piece = piece.resize((round(piece.width * k), round(piece.height * k)), Image.LANCZOS)
    if flush:
        piece = piece.crop((0, 0, min(piece.width, room[0]), min(piece.height, room[1])))
    x = round(w * left) + (room[0] - piece.width if flush else (room[0] - piece.width) // 2)
    y = round(h * top) + (room[1] - piece.height if flush else (room[1] - piece.height) // 2)
    # The corners that are out of the picture are out of it whole.
    inner = (piece.width + 40, piece.height + 40) if flush else piece.size
    page = Image.new("RGB", size, ground)
    shade = _rounded(size, (x, y), inner, 110).filter(ImageFilter.GaussianBlur(24))
    page.paste(Image.new("RGB", size, "#000000"), (0, 14), shade)
    whole = Image.new("RGB", size, ground)
    whole.paste(piece, (x, y))
    page.paste(whole, (0, 0), _rounded(size, (x, y), inner, 255))
    page.save(out, optimize=True)


def _rounded(size, at, inner, fill, k=4):
    big = Image.new("L", (size[0] * k, size[1] * k), 0)
    box = [at[0] * k, at[1] * k, (at[0] + inner[0]) * k - 1, (at[1] + inner[1]) * k - 1]
    ImageDraw.Draw(big).rounded_rectangle(box, 20 * k, fill=fill)
    return big.resize(size, Image.LANCZOS)


if __name__ == "__main__":
    words = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(words) != 4:
        sys.exit(__doc__)
    frame(words[0], tuple(map(int, words[1].split(","))), words[2], words[3], "--part" in sys.argv, "--flush" in sys.argv)
