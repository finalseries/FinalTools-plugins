"""The store's pictures of 图片与视频编辑: its window with a made-up order and a made-up photo, on a desktop nobody sees. Needs
Pillow, and Edge to draw the order.

    cargo build -p media-editor --bin media-editor-plugin
    python tools/shots/media_editor.py <zh | en> <folder of pictures> [cover crop export]

Or anything else of it, in points of the window:

    python tools/shots/media_editor.py en <folder> "photo; click 782 774; shot size"
"""
from __future__ import annotations

import ctypes
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

from window import Hidden, built, drawn, language, point, user

HERE = Path(__file__).parent
PROGRAM = built("media-editor-plugin")
EDGE = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)"), "Microsoft/Edge/Application/msedge.exe")
TEXTS = {
    "zh": {
        "order": "截图 2027-01-01.png", "photo": "湖边小屋.jpg", "says": "这笔已经付过了", "mosaic": "550 721", "address": 808,
        "page": ("订单详情", "示例商店", "林间小屋 · 两晚", "1 月 16 日入住，1 月 18 日退房", "¥ 1,280", "入住人", "张小明", "手机",
                 "000 1234 5678", "证件号码", "0000 0000 0000 1234", "地址", "示例路 88 号", "确认付款"),
    },
    "en": {
        "order": "Screenshot 2027-01-01.png", "photo": "Lakeside Cabin.jpg", "says": "Already paid", "mosaic": "427 721",
        "address": 850,
        "page": ("Order Details", "Example Store", "Lakeside Cabin · 2 Nights", "Check-in Jan 16, check-out Jan 18", "$386.00",
                 "Guest", "Alex Morgan", "Phone", "000 555 0100", "ID number", "0000 0000 0000 1234", "Address",
                 "88 Sample Street", "Confirm Payment"),
    },
}
CROP = "click 397 774; click 579 721; drag 121 109 330 226; drag 700 450 700 355; move 60 700"
SHOTS = {
    "cover": "order; click 717 774; drag 703 281 832 303; drag 703 399 {address} 424; click {mosaic}; drag 703 340 888 364;"
             "click 525 774; drag 440 575 320 540; click 653 774; click 452 582; type {says}; key 13; click 653 774; wait 0.3;"
             "click 717 774; move 960 640; shot cover",
    "crop": "photo; " + CROP + "; shot crop",
    "export": "photo; " + CROP + "; key 13; wait 0.5; click 1136 23; wait 0.5; move 60 700; shot export",
}
PAGE = """<meta charset=utf-8><style>*{box-sizing:border-box;margin:0}body{width:1280px;height:800px;background:#f4f5f7;
font-family:"Microsoft YaHei UI";color:#1c1c1e}header{background:#fff;height:76px;padding:22px 48px;font-size:26px;
font-weight:600;display:flex;justify-content:space-between}header small{font-size:20px;color:#6c6c73;font-weight:400}
.c{position:absolute;top:112px;height:640px;background:#fff;border-radius:18px}.a{left:48px;width:700px;padding:32px}
.b{left:780px;width:452px;padding:36px}img{width:636px;height:340px;object-fit:cover;border-radius:12px}
h1{font-size:30px;margin:26px 0 8px}p{font-size:21px;color:#6c6c73}.p{font-size:36px;font-weight:700;color:#e8552d;
margin-top:26px}.b i{display:block;font-style:normal;color:#6c6c73;font-size:18px}.b b{display:block;font-size:24px;
margin:6px 0 30px}.btn{position:absolute;left:36px;right:36px;bottom:32px;height:60px;border-radius:12px;background:#e8552d;
color:#fff;font-size:24px;font-weight:600;text-align:center;line-height:60px}</style>
<header>{}<small>{}</small></header><div class="c a"><img src="%s"><h1>{}</h1><p>{}</p><div class=p>{}</div></div>
<div class="c b"><i>{}</i><b>{}</b><i>{}</i><b>{}</b><i>{}</i><b>{}</b><i>{}</i><b>{}</b><div class=btn>{}</div></div>"""

class Window(Hidden):
    """With this picture open."""

    def __init__(self, picture: Path) -> None:
        super().__init__(f'"{PROGRAM}" --alone "{picture}"', "ft-media-editor-shots")

    def begin(self) -> None:
        self.scale = user.GetDpiForWindow(self.window) / 96
        time.sleep(2)

    def send(self, message: int, key: int, place: int) -> None:
        user.PostMessageW(self.window, message, key, place)
        time.sleep(0.015)

    def at(self, x: float, y: float) -> int:
        return point(round(x * self.scale), round(y * self.scale))

    def shot(self, file: Path) -> None:
        whole, client, at = self.inside()
        x, y = at.x - whole.left, at.y - whole.top
        # With its title, and without the edges beside and below it that are only there to be taken hold of.
        picture = drawn(self.window).crop((x, 0, x + client.right, y + client.bottom))
        picture.save(file, optimize=True)
        if file.stat().st_size > 2 << 20:
            # The store takes no larger ones.
            picture.quantize(256, dither=Image.Dither.FLOYDSTEINBERG).save(file, optimize=True)
        print(file, *picture.size, file.stat().st_size)

    def do(self, steps: list[str], out: Path) -> None:
        for step in filter(None, steps):
            what, _, more = step.partition(" ")
            if what == "click":
                self.drag([*map(float, more.split())] * 2, 12, 0.6)
            elif what == "drag":
                self.drag([*map(float, more.split())], 12, 0.2)
            elif what == "move":
                self.send(0x200, 0, self.at(*map(float, more.split())))
            elif what == "key":
                self.send(0x100, int(more), 1)
                self.send(0x101, int(more), 0xC0000001)
                time.sleep(0.3)
            elif what == "type":
                for c in more:
                    self.send(0x102, ord(c), 1)
                time.sleep(0.3)
            elif what == "wait":
                time.sleep(float(more))
            elif what == "shot":
                time.sleep(0.8)
                self.shot(out / f"{more}.png")
            else:
                raise SystemExit(f"what is {what}?")


def samples(folder: Path, texts: dict) -> None:
    photo = HERE / "samples/made-5.jpg"
    Path(folder, texts["photo"]).write_bytes(photo.read_bytes())
    page = folder / "order.html"
    # Python's own braces are those of the styles.
    html = PAGE.replace("%s", photo.as_uri())
    for text in texts["page"]:
        html = html.replace("{}", text, 1)
    page.write_text(html, encoding="utf-8")
    subprocess.run([EDGE, "--headless", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
                    "--window-size=1280,800", f"--user-data-dir={folder / 'edge'}", f"--screenshot={folder / 'order.png'}",
                    page.as_uri()], check=True, capture_output=True, timeout=120)
    (folder / "order.png").rename(folder / texts["order"])


def main() -> None:
    os.environ["FT_PLUGIN_LANGUAGE"] = language(sys.argv[1])
    texts, out, which = TEXTS[sys.argv[1]], Path(sys.argv[2]), sys.argv[3:]
    out.mkdir(parents=True, exist_ok=True)
    user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        samples(Path(folder), texts)
        for steps in which or SHOTS:
            steps = SHOTS.get(steps, steps).replace("{says}", texts["says"])
            steps = steps.replace("{mosaic}", texts["mosaic"]).replace("{address}", str(texts["address"]))
            picture, *steps = [step.strip() for step in steps.split(";")]
            with Window(Path(folder, texts[picture])) as window:
                window.do(steps, out)


if __name__ == "__main__":
    main()
