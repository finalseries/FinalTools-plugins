"""Makes the store's pictures of 文件预览 (`docs/store.md`): made-up files in the real windows of the plug-in, on a desktop of
their own that nobody sees, so that nothing comes to the screen. Needs Pillow, ffmpeg and Edge.

    cargo build --release -p preview
    python tools/shots/preview.py target/release/preview-plugin.exe <folder> [zh | en]

The path of a file is in each picture, so the files are in `C:\\旅行`, or in `C:\\Trip` for the English ones. It must not be
there before, and is gone afterwards. The pictures are named as in `plugins/preview/store`, the English ones with `-en`.
"""
from __future__ import annotations

import contextlib
import ctypes as C
import hashlib
import json
import msvcrt
import os
import random
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
from ctypes import wintypes as w
from pathlib import Path

import samples
from window import Process, Startup, drawn
from window import language as language_of

RIGHT, DOWN, NEXT = 0x27, 0x28, 0x22

STYLE = """<meta charset=utf8><style>@page{size:A4;margin:0}body{margin:0;font-family:FONT;color:#22264a}
section{height:297mm;box-sizing:border-box;padding:20mm;page-break-after:always;overflow:hidden}
h1{font-size:40pt;margin:0 0 4mm}h2{font-size:24pt;margin:0 0 6mm;color:#d8604f}p,li{font-size:13pt;line-height:1.9}
img{width:100%;border-radius:4mm;display:block;margin:6mm 0}.c{background:#1d2350;color:#fff;padding:0}
.c div{padding:14mm 20mm}.c img{border-radius:0;margin:0}table{width:100%;border-collapse:collapse;font-size:13pt}
td,th{padding:4mm;border-bottom:.3mm solid #c9cbe0;text-align:left}</style>"""

ZH = {
    "folder": "C:/旅行",
    "font": '"Microsoft YaHei"',
    "image": "日落.jpg",
    "markdown": "海边周末.md",
    "pdf": "旅行手册.pdf",
    "film": "靠岸.mp4",
    "zip": "照片备份.zip",
    "photo": "照片/灯塔.jpg",
    "text": """# 海边周末

周五晚上出发，住在**灯塔**旁边的小屋，周日傍晚回来。

![灯塔和月亮](照片/灯塔.jpg)

## 行程

| 时间 | 安排 | 花费 |
| :-- | :-- | --: |
| 周五 19:30 | 坐渡轮，看日落 | 60 元 |
| 周六 09:00 | 沿海边步道走到灯塔 | 免费 |
| 周六 18:00 | 码头边吃晚饭 | 180 元 |
| 周日 10:00 | 旧书店、面包店 | 90 元 |

## 出发前

- [x] 订船票
- [x] 借三脚架
- [ ] 带厚外套，晚上风大
- [ ] 下载离线地图

## 拍灯塔

> 日落后二十分钟，天空还有颜色，灯也亮了。

快门 2 秒，光圈 f/8。更多写在 [船班时间](#船班时间) 后面。

## 船班时间

最后一班是 21:10。
""",
    "guide": """<section class=c><img src="pier.jpg"><div><h1>海边周末</h1><p style="font-size:18pt">两天一夜的灯塔小旅行</p>
<p style="margin-top:50mm">路线　·　船班　·　吃什么　·　怎么拍</p></div></section>
<section><h2>第一天：坐船过去</h2><p>渡轮每小时一班，上层甲板的左边看得到整片海湾。日落前四十分钟上船，靠岸时天正好暗下来。</p>
<img src="dawn.jpg"><table><tr><th>船班</th><th>开船</th><th>靠岸</th></tr><tr><td>傍晚</td><td>18:10</td><td>18:55</td></tr>
<tr><td>日落</td><td>19:10</td><td>19:55</td></tr><tr><td>末班</td><td>21:10</td><td>21:55</td></tr></table></section>
<section><h2>第二天：走到灯塔</h2><p>步道全长四公里，一路平坦。半路有一家只在周末开门的面包店，门口的长椅正对着海。</p>
<img src="night.jpg"><ul><li>带一件厚外套，晚上风大</li><li>步道没有路灯，带上手电</li><li>灯塔每十二秒转一圈</li></ul></section>
<section><h2>怎么拍灯塔</h2><p>日落后二十分钟，天空还有颜色，灯也亮了，是最好的时候。</p><img src="pier.jpg">
<p>快门 2 秒，光圈 f/8，感光度 100。用三脚架，拍三张再挑。</p></section>""",
    "first": "第一天 渡轮/日落",
    "second": "第二天 灯塔/灯塔",
    "raw": "第二天 灯塔/原片/灯塔 03.dng",
    "clip": "影片/靠岸.mp4",
    "route": "路线.gpx",
    # The folder with the film is the first one.
    "keys": [RIGHT, DOWN, DOWN, RIGHT, *[DOWN] * 5, RIGHT, DOWN, DOWN],
}

EN = {
    "folder": "C:/Trip",
    "font": '"Segoe UI"',
    "image": "Sunset.jpg",
    "markdown": "Weekend by the Sea.md",
    "pdf": "Travel Guide.pdf",
    "film": "Arrival.mp4",
    "zip": "Photo Backup.zip",
    "photo": "Photos/Lighthouse.jpg",
    "text": """# Weekend by the Sea

Leave on Friday evening, stay in the cottage by the **lighthouse**, and come back on Sunday.

![The lighthouse and the moon](Photos/Lighthouse.jpg)

## Plan

| Time | What | Cost |
| :-- | :-- | --: |
| Fri 7:30 PM | Ferry at sunset | $12 |
| Sat 9:00 AM | Coast path to the lighthouse | Free |
| Sat 6:00 PM | Dinner by the pier | $45 |
| Sun 10:00 AM | Old bookstore, bakery | $20 |

## Before We Go

- [x] Book the ferry
- [x] Borrow a tripod
- [ ] Pack warm coats for the evening
- [ ] Download offline maps

## Lighthouse Photos

> Twenty minutes after sunset there’s still color in the sky, and the light is on.

Shutter 2 seconds, aperture f/8. For the way back, see [Ferry Times](#ferry-times).

## Ferry Times

The last one leaves at 9:10 PM.
""",
    "guide": """<section class=c><img src="pier.jpg"><div><h1>Weekend by the Sea</h1><p style="font-size:18pt">Two days at the lighthouse</p>
<p style="margin-top:50mm">Route &nbsp;·&nbsp; Ferries &nbsp;·&nbsp; Food &nbsp;·&nbsp; Photos</p></div></section>
<section><h2>Day 1: Take the Ferry</h2><p>There’s a ferry every hour. From the left of the upper deck you can see the whole bay.
Board forty minutes before sunset, and it’s just getting dark when you arrive.</p>
<img src="dawn.jpg"><table><tr><th>Ferry</th><th>Leaves</th><th>Arrives</th></tr><tr><td>Evening</td><td>6:10 PM</td><td>6:55 PM</td></tr>
<tr><td>Sunset</td><td>7:10 PM</td><td>7:55 PM</td></tr><tr><td>Last</td><td>9:10 PM</td><td>9:55 PM</td></tr></table></section>
<section><h2>Day 2: Walk to the Lighthouse</h2><p>The path is two and a half miles long and flat all the way. Halfway there’s a bakery that only opens on
weekends, with a bench that faces the sea.</p>
<img src="night.jpg"><ul><li>Bring a warm coat for the evening</li><li>The path isn’t lit, so take a flashlight</li><li>The light turns once every twelve seconds</li></ul></section>
<section><h2>How to Photograph It</h2><p>Twenty minutes after sunset there’s still color in the sky and the light is on. That’s the best time.</p><img src="pier.jpg">
<p>Shutter 2 seconds, aperture f/8, ISO 100. Use a tripod, take three, and keep the best.</p></section>""",
    "first": "Day 1 Ferry/Sunset",
    "second": "Day 2 Lighthouse/Lighthouse",
    "raw": "Day 2 Lighthouse/Originals/Lighthouse 03.dng",
    "clip": "Videos/Arrival.mp4",
    "route": "Route.gpx",
    "keys": [RIGHT, *[DOWN] * 5, RIGHT, DOWN, DOWN],
}


def files(of: dict, scratch: str, folder: str) -> None:
    """Writes them all into that folder."""
    # They are seen larger here than in a list of songs.
    samples.BIG = 3840
    pier, dawn, night = samples.pier(), samples.dawn(), samples.night()
    dawn.crop((0, 1100, 3840, 3660)).save(f"{folder}/{of['image']}", quality=92)
    os.makedirs(os.path.dirname(f"{folder}/{of['photo']}"))
    pier.resize((1600, 900)).crop((0, 130, 1600, 690)).save(f"{folder}/{of['photo']}", quality=90)
    pier.resize((1280, 720)).save(f"{scratch}/pier.jpg", quality=90)
    dawn.resize((900, 900)).crop((0, 250, 900, 850)).save(f"{scratch}/dawn.jpg", quality=90)
    night.resize((900, 900)).crop((0, 150, 900, 750)).save(f"{scratch}/night.jpg", quality=90)
    with open(f"{folder}/{of['markdown']}", "w", encoding="utf8", newline="\n") as to:
        to.write(of["text"])

    with open(f"{scratch}/guide.html", "w", encoding="utf8") as to:
        to.write(STYLE.replace("FONT", of["font"]) + of["guide"])
    edge = os.path.join(os.environ["ProgramFiles(x86)"], "Microsoft", "Edge", "Application", "msedge.exe")
    pdf = os.path.normpath(f"{folder}/{of['pdf']}")
    page = Path(scratch, "guide.html").resolve().as_uri()
    printing = subprocess.Popen(
        [edge, "--headless", "--disable-gpu", "--no-first-run", f"--user-data-dir={os.path.join(scratch, 'edge')}"]
        + ["--no-pdf-header-footer", f"--print-to-pdf={pdf}", page],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    # It may stay for long after the file is there.
    try:
        for _ in range(300):
            time.sleep(0.2)
            if os.path.exists(pdf) and open(pdf, "rb").read().rstrip().endswith(b"%%EOF"):
                break
        else:
            raise RuntimeError("no PDF")
    finally:
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(printing.pid)], capture_output=True)

    # The sound in it is silence.
    film = "scale=2560:1440,zoompan=z='1+0.0002*on':x='0':y='(ih-ih/zoom)/2':d=1:s=1920x1080:fps=30,format=yuv420p"
    subprocess.run(
        ["ffmpeg", "-hide_banner", "-loglevel", "error", "-loop", "1", "-i", f"{scratch}/pier.jpg"]
        + ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t", "48", "-vf", film]
        + ["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-c:a", "aac", f"{folder}/{of['film']}"],
        check=True,
    )

    r = random.Random(5)
    with zipfile.ZipFile(f"{folder}/{of['zip']}", "w", zipfile.ZIP_DEFLATED) as to:
        def add(name: str, size: int, day: int, hour: int) -> None:
            one = zipfile.ZipInfo(name, (2026, 10, day, hour, r.randrange(60), r.randrange(30) * 2))
            one.compress_type = zipfile.ZIP_DEFLATED
            some = r.randbytes(int(size * 0.9))
            to.writestr(one, some + bytes(size - len(some)))

        for n in range(1, 5):
            add(f"{of['first']} {n:02}.jpg", r.randrange(2_400_000, 4_800_000), 16, 19)
        for n in range(1, 6):
            add(f"{of['second']} {n:02}.jpg", r.randrange(2_400_000, 4_800_000), 17, 20)
        add(of["raw"], 9_400_000, 17, 20)
        add(of["clip"], 12_600_000, 16, 20)
        add(of["markdown"], 1_180, 18, 22)
        add(of["route"], 86_400, 17, 9)


def plan(of: dict) -> list[dict]:
    """What is shown, how large, and what is pressed there."""
    end = "-en" if of is EN else ""
    low, high = {"w": 1500, "h": 1040}, {"w": 1500, "h": 1160}
    return [
        {"name": "image" + end, "file": of["image"], **low},
        {"name": "markdown" + end, "file": of["markdown"], **high},
        {"name": "pdf" + end, "file": of["pdf"], **high, "wait": 3, "keys": [NEXT], "after": 2},
        {"name": "film" + end, "file": of["film"], **low, "wait": 11.5},
        {"name": "zip" + end, "file": of["zip"], **low, "keys": of["keys"]},
    ]


class Shown:
    """The process with the windows, told what to show as the plug-in tells it. Only on a desktop that is not the person's."""

    def __init__(self, program: str, language: str) -> None:
        self.user = C.WinDLL("user32")
        self.user.SetProcessDpiAwarenessContext(C.c_void_p(-4))
        self.user.FindWindowExW.restype = C.c_void_p
        self.user.FindWindowExW.argtypes = [C.c_void_p, C.c_void_p, w.LPCWSTR, w.LPCWSTR]
        for send in (self.user.SendMessageW, self.user.PostMessageW):
            send.argtypes = [C.c_void_p, w.UINT, C.c_void_p, C.c_void_p]
        environment = {**os.environ, "FT_PLUGIN_LANGUAGE": language}
        pipe = subprocess.PIPE
        self.process = subprocess.Popen([program, "--show"], stdin=pipe, stdout=pipe, env=environment)
        threading.Thread(target=self.process.stdout.read, daemon=True).start()
        rules = {"skip": [], "leave": False, "likings": {}, "language": language}
        try:
            self.tell({"Rules": rules})
        except BaseException:
            self.end()
            raise

    def tell(self, told: dict | str, more: bytes = b"") -> None:
        text = json.dumps(told, ensure_ascii=False).encode()
        frame = struct.pack("<I", len(text)) + text + more
        self.process.stdin.write(struct.pack("<I", len(frame)) + frame)
        self.process.stdin.flush()

    def show(self, path: str, folder: bool = False) -> None:
        path = os.path.normpath(path)
        name, size = os.path.basename(path), os.stat(path).st_size
        about = {"folder": folder, "path": len(path), "name": len(name), "title": name, "size": size, "modified": None}
        # Only a key that was pressed opens a window, when there is none.
        pressed = C.WinDLL("kernel32").GetTickCount() & 0xFFFFFFFF
        about = {"about": about, "total": 1, "window": 0, "spot": None, "pressed": pressed}
        self.tell({"Show": about}, (path + name).encode("utf-16le"))

    def every(self, parent: int | None, kind: str) -> list[int]:
        found, last = [], None
        while last := self.user.FindWindowExW(parent, last, kind, None):
            found.append(last)
        return found

    def window(self) -> int:
        for _ in range(200):
            time.sleep(0.05)
            for window in self.every(None, "FinalTools.Preview"):
                of = w.DWORD()
                self.user.GetWindowThreadProcessId(C.c_void_p(window), C.byref(of))
                if of.value == self.process.pid and self.user.IsWindowVisible(C.c_void_p(window)):
                    return window
        raise RuntimeError("no window")

    def failed(self) -> bool:
        """Whether it offers to try again."""
        name = C.create_unicode_buffer(64)
        for button in self.every(self.window(), "Button"):
            self.user.SendMessageW(button, 0xD, 64, C.addressof(name))
            if name.value in ("重试", "Try Again") and self.user.IsWindowVisible(C.c_void_p(button)):
                return True
        return False

    def size(self, wide: int, high: int) -> None:
        self.user.SetWindowPos(C.c_void_p(self.window()), None, 60, 60, wide, high, 0x14)

    def front(self) -> None:
        """Keys are for the window that is active, and this desktop makes none so by itself. The second time it is the mouse that
        did it, which draws no frame around what has the keys."""
        for _ in range(2):
            self.user.SendMessageW(self.window(), 0x6, 2, None)

    def key(self, key: int) -> None:
        content = self.every(self.window(), "FinalTools.Preview.Content")[0]
        for message in (0x100, 0x101):
            self.user.PostMessageW(content, message, key, None)
        time.sleep(0.25)

    def keep(self, file: str, window: int | None = None) -> None:
        # With all that is drawn by the graphics card.
        picture = drawn(window or self.window(), inside=True)
        picture.save(file, optimize=True)
        print(file, *picture.size, flush=True)

    def end(self) -> None:
        """However it is: one that does not listen any more is ended too."""
        try:
            self.tell("Close")
            self.process.stdin.close()
        except OSError as why:
            print(f"it was not told to close: {why}")
        finally:
            try:
                self.process.wait(5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


def shoot(program: str, out: str, language: str, one: dict) -> bool:
    """Whether the file was read."""
    shown = Shown(program, language)
    try:
        shown.show(f"{(EN if language == 'en' else ZH)['folder']}/{one['file']}")
        shown.window()
        time.sleep(1)
        shown.size(one["w"], one["h"])
        shown.front()
        time.sleep(one.get("wait", 1.5))
        if shown.failed():
            return False
        for key in one.get("keys", []):
            shown.key(key)
        time.sleep(one.get("after", 0.8))
        shown.keep(os.path.join(out, one["name"] + ".png"))
        return True
    finally:
        shown.end()


def take(program: str, out: str, language: str) -> None:
    # On a PC that is busy it may take longer than the plug-in waits.
    all_ = plan(EN if language == "en" else ZH)
    missing = [one["file"] for one in all_ if not any(shoot(program, out, language, one) for _ in range(5))]
    if missing:
        raise SystemExit(f"not read: {missing}")


def aside(arguments: list[str], log: str, seconds: int = 120) -> None:
    """Runs that on a desktop nobody sees, and fails where that does."""

    kernel, user = C.WinDLL("kernel32", use_last_error=True), C.WinDLL("user32", use_last_error=True)
    user.CreateDesktopW.restype = w.HANDLE
    name = f"ft-preview-shots-{os.getpid()}"
    if not user.CreateDesktopW(name, None, None, 0, 0x10000000, None):
        raise C.WinError(C.get_last_error())
    with open(log, "wb") as to:
        handle = msvcrt.get_osfhandle(to.fileno())
        os.set_handle_inheritable(handle, True)
        start = Startup(cb=C.sizeof(Startup), desktop="winsta0\\" + name, flags=0x100, out=handle, error=handle)
        line, started = C.create_unicode_buffer(subprocess.list2cmdline(arguments)), Process()
        made = kernel.CreateProcessW(None, line, None, None, True, 0, None, None, C.byref(start), C.byref(started))
        if not made:
            raise C.WinError(C.get_last_error())
        process, ended = w.HANDLE(started.process), w.DWORD()
        late = kernel.WaitForSingleObject(process, seconds * 1000)
        if late:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(started.pid)], capture_output=True)
        known = kernel.GetExitCodeProcess(process, C.byref(ended))
    print(open(log, encoding="utf8", errors="replace").read())
    if late or not known or ended.value:
        raise SystemExit("it took too long" if late else f"the pictures were not all taken: {ended.value}")


def opened(path: Path, access: int, others: int) -> int:
    """That file or folder, or the link itself where it is one, and what others may do with it for as long."""
    kernel = C.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.restype = w.HANDLE
    kernel.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, C.c_void_p, w.DWORD, w.DWORD, w.HANDLE]
    handle = kernel.CreateFileW(str(path), access, others, None, 3, 0x2200000, None)
    if handle == w.HANDLE(-1).value:
        raise C.WinError(C.get_last_error())
    return msvcrt.open_osfhandle(handle, 0)


def told(file: int | Path) -> bytes:
    """What is in it, in short."""
    with open(file, "rb", closefd=not isinstance(file, int)) as of:
        return hashlib.file_digest(of, "sha256").digest()


def hold(file: Path, inside: bytes) -> int:
    """Until it is closed the file can be read only, so that nothing of anybody's comes into a picture."""
    held = opened(file, 0x80000000, 1)
    try:
        if told(held) != inside:
            raise SystemExit(f"{file} is another one by now")
    except BaseException:
        os.close(held)
        raise
    return held


def remove(path: Path, was: os.stat_result, inside: bytes | None) -> None:
    """Deletes the file or the empty folder if it is still what was made: nobody's is in its place, or written into it. One
    that cannot be looked at or deleted stays, and the others are not kept by it."""
    try:
        # To read and to delete it. Nobody writes into it meanwhile.
        held = opened(path, 0x10000 | 0x80000000, 1 | 4)
        try:
            # What was looked at is what is deleted, whatever its path is by then.
            if os.path.samestat(os.fstat(held), was) and (inside is None or told(held) == inside):
                kernel = C.WinDLL("kernel32", use_last_error=True)
                kernel.SetFileInformationByHandle.argtypes = [w.HANDLE, C.c_int, C.c_void_p, w.DWORD]
                if not kernel.SetFileInformationByHandle(msvcrt.get_osfhandle(held), 4, C.byref(w.BOOL(True)), 4):
                    raise C.WinError(C.get_last_error())
        finally:
            os.close(held)
    except OSError as why:
        print(f"{path} is not deleted: {why}")


@contextlib.contextmanager
def placed(ready: Path, folder: Path):
    """What is in `ready`, which is on the same disk, as `folder` for as long as the `with` is. Nobody can change it then."""
    made = [(one.relative_to(ready), one.stat(), None if one.is_dir() else told(one)) for one in [ready, *ready.rglob("*")]]
    held: list[int] = []
    # All of it at once, and never where there is something: what is there is ours or it is not there.
    ready.rename(folder)
    try:
        for name, _, inside in made:
            if inside:
                held.append(hold(folder / name, inside))
        yield
    finally:
        for one in held:
            os.close(one)
        # What is in a folder goes before it.
        for name, was, inside in reversed(made):
            remove(folder / name, was, inside)


def main() -> None:
    arguments = sys.argv[1:]
    if arguments[0] == "--take":
        return take(*arguments[1:])
    program, out = map(os.path.abspath, arguments[:2])
    language = language_of(arguments[2] if len(arguments) > 2 else "zh")
    of = EN if language == "en" else ZH
    os.makedirs(out, exist_ok=True)
    folder = Path(of["folder"])
    if folder.exists():
        raise SystemExit(f"{folder} is there already")
    with (
        tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as scratch,
        tempfile.TemporaryDirectory(prefix="ft-shots-", dir=folder.parent) as near,
    ):
        ready = Path(near, "made")
        ready.mkdir()
        files(of, scratch, str(ready))
        with placed(ready, folder):
            again = [sys.executable, "-X", "utf8", os.path.abspath(__file__), "--take", program, out, language]
            aside(again, os.path.join(scratch, "log.txt"))


if __name__ == "__main__":
    main()
