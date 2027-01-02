"""Makes the store's pictures of the plug-ins that put a window of their own into the panel (`docs/store.md`): what the
graphics card drew of it, in FinalTools' window. Nothing comes to the screen. Needs Pillow and NumPy.

    FT_LOOK=<folder> cargo test -p homeassistant --lib -- --ignored pictures
    CURRENCY_LOOK=<folder> cargo test -p currency --lib -- --ignored look
    FT_LOOK=<folder> cargo test -p localsend --lib -- --ignored pictures
    python tools/shots/hosted.py <glass_gallery.exe> <homeassistant | currency | localsend> <that folder> [zh | en]

In English (`<name>-en.png`): `FT_PLUGIN_LANGUAGE=en` for the tests, and `en` for this.

The gallery is the example of that name in a FinalTools checkout. Its glass does not show on a desktop that nobody sees,
so the glass, what is behind it and the edges are those of the pictures that are in the store.
"""
from __future__ import annotations

import ctypes
import json
import sys
import tempfile
import time
from pathlib import Path

import numpy as np
from PIL import Image

from window import Hidden, NoWindow, user
from window import drawn as picture_of
from window import language

PLUGINS = Path(__file__).parents[2] / "plugins"
# The picture in the store, that of the test, its colours, and what is typed.
SCENES = {
    "homeassistant": ("Home Assistant", "Home Assistant", "{}-light.png {}-dark.png", [
        ("window", "room", "light", "", ""),
        ("find", "find", "light", "灯", "light"),
        ("one", "light", "dark", "", ""),
        ("all", "all", "light", "", ""),
    ]),
    "currency": ("汇率换算", "Currency", "look-{}.png look-{}.png", [
        ("today", "first", "light", "", ""),
        ("amount", "amount", "light", "100 usd", "100 usd"),
        ("trend", "trend", "light", "500 eur", "500 eur"),
        ("coins", "coin", "dark", "0.5 btc", "0.5 btc"),
        ("common", "edit", "light", "", ""),
    ]),
    "localsend": ("LocalSend 互传", "LocalSend Transfer", "{}.png {}.png", [
        ("window", "window", "light", "", ""),
        ("moving", "moving", "dark", "", ""),
        ("ask", "ask", "light", "", ""),
    ]),
}
# Where the window is in the picture, how high the input row is, and what PrintWindow adds at its left.
LEFT, TOP, WIDE, HIGH, HEAD, EDGE = 105, 40, 1470, 960, 72, 11
# In the window: where nothing but glass is, in the picture that is named.
BARE = {
    "light": ("homeassistant", "window", [(420, 4, 1440, 68), (335, 500, 1440, 880), (330, 395, 340, 885), (24, 640, 310, 890),
                                          (2, 20, 15, 940), (1445, 80, 1467, 940), (20, 945, 1440, 957)]),
    "dark": ("currency", "coins", [(420, 4, 1440, 68), (503, 80, 518, 940), (2, 20, 20, 940), (1450, 80, 1467, 940),
                                   (500, 942, 1440, 957)]),
}
# The same row with the chip of Home Assistant, whose ends are those of any other.
CHIP = {"light": "window", "dark": "one"}

def drawn(gallery: str, what: str) -> Image.Image:
    """The window of the gallery with its edge, without its backdrop."""
    # Now and then it does not begin.
    for _ in range(3):
        try:
            with Hidden(f'"{gallery}" {what} 20', "ft-hosted-shots", windows=2) as shown:
                time.sleep(1.5)
                if len(all_ := shown.all()) == 2:
                    # The other one is the backdrop.
                    return min(map(picture_of, all_), key=lambda p: p.size)
        except NoWindow:
            pass
    raise SystemExit("the gallery shows no window")


def store(plugin: str, name: str) -> np.ndarray:
    with Image.open(PLUGINS / plugin / "store" / f"{name}.png") as picture:
        return np.asarray(picture.convert("RGB")).astype(float)


def glass(theme: str) -> np.ndarray:
    """All of the window as it is with nothing on it. It is smooth, so what is told of some of it tells the rest."""
    plugin, name, bare = BARE[theme]
    window = store(plugin, name)[TOP:TOP + HIGH, LEFT:LEFT + WIDE]
    y, x = np.mgrid[0:HIGH, 0:WIDE]
    x, y = x / WIDE * 2 - 1, y / HIGH * 2 - 1
    terms = np.stack([x**i * y**k for i in range(5) for k in range(5 - i)], -1)
    known = np.zeros((HIGH, WIDE), bool)
    for left, top, right, bottom in bare:
        known[top:bottom, left:right] = True
    out = np.empty_like(window)
    for c in range(3):
        keep = known
        for _ in range(4):
            way = np.linalg.lstsq(terms[keep][::7], window[..., c][keep][::7], rcond=None)[0]
            out[..., c] = terms @ way
            keep = known & (abs(window[..., c] - out[..., c]) < 2.5)
    return out


def ink(on: np.ndarray, seen: np.ndarray, bare: np.ndarray, dark: bool) -> np.ndarray:
    """The text of `seen`, which is on `bare`, put on `on`."""
    full = seen.max((0, 1)) if dark else seen.min((0, 1))
    # Where there is no text, nothing is darker or lighter than what it would be on.
    most = np.broadcast_to(bare - full, seen.shape)
    part = np.divide(bare - seen, most, out=np.zeros_like(seen), where=most != 0).clip(0, 1)
    return on * (1 - part) + full * part


def head(gallery: str, chip: str, typed: str, theme: str, clear: np.ndarray) -> np.ndarray:
    """The input row of the window."""
    row = store("homeassistant", CHIP[theme])[TOP:TOP + HEAD, LEFT:LEFT + WIDE]
    with tempfile.TemporaryDirectory() as folder:
        panel = Path(folder, "panel.json")
        tree = {"root": {"id": "one", "kind": "row", "children": []}}
        panel.write_text(json.dumps({"chip": chip, "large": True, "lines": False, "typed": typed, "tree": tree, "pictures": []}))
        seen = drawn(gallery, f'shown {theme} "tree={panel}"')
    seen = np.asarray(seen).astype(float)[:HEAD, EDGE:EDGE + WIDE]
    # The chip of the store's picture is from 78 to 263. Another ends where there is glass again.
    first, last = 78, 263
    bare = np.median(seen[30:42, 700:900], (0, 1))
    middle = seen[36, first + 3:]
    end = first + 3 + next(i for i in range(60, WIDE) if (abs(middle[i:i + 8] - bare) < 2.5).all())
    new = row.copy()
    new[4:68, first - 2:560] = clear[4:68, first - 2:560]
    ends, line = 20, row[:, 232:233]
    shape = np.repeat(line, end - first, 1)
    shape[:, :ends], shape[:, -ends:] = row[:, first:first + ends], row[:, last - ends:last]
    # What is written in it begins within its round ends.
    shape[20:52, 8:ends] = line[20:52]
    shape[20:52, -ends:-8] = line[20:52]
    flat = np.repeat(seen[:, end - 31:end - 30], end - first - 16, 1)
    new[:, first:end] = shape
    inside = (slice(20, 52), slice(first + 8, end - 8))
    new[inside] = ink(shape[20:52, 8:-8], seen[inside], flat[20:52], theme == "dark")
    rest = (slice(8, 64), slice(end + 2, end + 400))
    new[rest] = ink(new[rest], seen[rest], bare, theme == "dark")
    return new


def main() -> None:
    gallery, plugin, folder = sys.argv[1], sys.argv[2], Path(sys.argv[3])
    english = language(sys.argv[4] if len(sys.argv) > 4 else None) == "en"
    user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    *chips, files, scenes = SCENES[plugin]
    clear = {theme: glass(theme) for theme in BARE}
    for name, look, theme, *typed in scenes:
        shot = store(*BARE[theme][:2])
        window = shot[TOP:TOP + HIGH, LEFT:LEFT + WIDE]
        edges = window.copy()
        window[HEAD:] = clear[theme][HEAD:]
        window[:HEAD] = head(gallery, chips[english], typed[english], theme, clear[theme])
        with Image.open(folder / files.split()[theme == "dark"].format(look)) as own:
            own = np.asarray(own.convert("RGBA")).astype(float)
        assert own.shape[:2] == (HIGH - HEAD, WIDE), own.shape
        # Its points are already as light as they are to be seen.
        window[HEAD:] = own[..., :3] + window[HEAD:] * (1 - own[..., 3:] / 255)
        for side in (slice(0, 2), slice(WIDE - 2, WIDE)):
            window[HEAD:, side] = edges[HEAD:, side]
        window[HIGH - 2:] = edges[HIGH - 2:]
        for side in (slice(0, 12), slice(WIDE - 12, WIDE)):
            window[HIGH - 12:, side] = edges[HIGH - 12:, side]
        into = PLUGINS / plugin / "store" / f"{name}{'-en' if english else ''}.png"
        Image.fromarray(shot.round().clip(0, 255).astype("uint8")).save(into, optimize=True)
        print(into, into.stat().st_size)


if __name__ == "__main__":
    main()
