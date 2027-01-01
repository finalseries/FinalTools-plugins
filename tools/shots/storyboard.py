"""The store's pictures of 分镜速写板: its window with the film that comes with it, on a desktop nobody sees. Needs Pillow.

    cargo build -p storyboard
    python tools/shots/storyboard.py <zh | en> <folder of pictures> [draw sound all paper ai]

Or anything else of it, in points of the window, where less than 0 is from the far edge:

    python tools/shots/storyboard.py en <folder> "size 1000 640; key 0; click 300 -40; shot bar"
"""
from __future__ import annotations

import ctypes
import json
import os
import sys
import tempfile
import time
from pathlib import Path

from window import Hidden, built, drawn, language, point, user

PROGRAM = built("storyboard-plugin")
WIDE, HIGH = 1265, 853
# It begins with all shots. With `down;` first the row of them is down, so that the picture is large.
SHOTS = {
    "all": "move 210 745; shot all",
    "draw": "down; key 0; key right; move 700 20; shot draw",
    "sound": "key 0; key end; key left; key left; key left; key n; move 700 20; shot sound",
    "paper": "click -50 30; click 674 825; move 500 20; shot paper",
    "ai": "click -50 30; click 672 30; move 500 90; shot ai",
}
KEYS = {"left": 37, "right": 39, "home": 36, "end": 35, "escape": 27, "tab": 9, "enter": 13}

class Window(Hidden):
    """Its steps are those of `SHOTS`."""

    def scale(self) -> float:
        return user.GetDpiForWindow(self.window) / 96

    def size(self, wide: float, high: float) -> None:
        """Of what is inside of its edges."""
        whole, client, _ = self.inside()
        k = self.scale()
        w = round(wide * k) + whole.right - whole.left - client.right
        h = round(high * k) + whole.bottom - whole.top - client.bottom
        user.SetWindowPos(self.window, None, 0, 0, w, h, 0x16)
        time.sleep(1)

    def at(self, x: float, y: float) -> int:
        _, client, _ = self.inside()
        k = self.scale()
        x, y = (round(v * k + (far if v < 0 else 0)) for v, far in ((x, client.right), (y, client.bottom)))
        return point(x, y)

    def send(self, message: int, key: int, place: int) -> None:
        user.PostMessageW(self.window, message, key, place)
        time.sleep(0.06)

    def shot(self, file: Path) -> None:
        whole, client, at = self.inside()
        x, y = at.x - whole.left, at.y - whole.top
        drawn(self.window).crop((x, y, x + client.right, y + client.bottom)).save(file, optimize=True)
        print(file, client.right, client.bottom, file.stat().st_size)

    def do(self, steps: str, out: Path) -> None:
        for step in steps.split(";"):
            what, *more = step.split()
            if what == "size":
                self.size(*map(float, more))
            elif what in ("click", "right", "move"):
                place = self.at(*map(float, more))
                self.send(0x200, 0, place)
                if what != "move":
                    down, held = (0x201, 1) if what == "click" else (0x204, 2)
                    self.send(down, held, place)
                    self.send(down + 1, 0, place)
                time.sleep(0.8)
            elif what == "key":
                key = KEYS.get(more[0], ord(more[0][0].upper()))
                self.send(0x100, key, 1)
                self.send(0x101, key, 0xC0000001)
                time.sleep(0.5)
            elif what == "wait":
                time.sleep(float(more[0]))
            elif what == "shot":
                time.sleep(1.5)
                self.shot(out / f"{more[0]}.png")
            else:
                raise SystemExit(f"what is {what}?")


class Board(Window):
    """In a folder that is gone afterwards."""

    def __init__(self, folder: str, row: bool) -> None:
        settings = {"folder": str(Path(folder, "boards")), "knows": True, "open": row}
        Path(folder, "settings.json").write_text(json.dumps(settings))
        super().__init__(f'"{PROGRAM}" --data "{folder}"', "ft-storyboard-shots")

    def begin(self) -> None:
        # The small pictures are drawn one after the other.
        time.sleep(3)
        self.size(WIDE, HIGH)
        time.sleep(2)


def main() -> None:
    os.environ["FT_PLUGIN_LANGUAGE"] = language(sys.argv[1])
    out, which = Path(sys.argv[2]), sys.argv[3:]
    out.mkdir(parents=True, exist_ok=True)
    user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    for steps in which or SHOTS:
        steps = SHOTS.get(steps, steps)
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
            with Board(folder, not steps.startswith("down;")) as window:
                window.do(steps.removeprefix("down;"), out)


if __name__ == "__main__":
    main()
