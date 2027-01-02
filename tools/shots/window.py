"""Takes a picture of a program's window, which may be on another desktop or behind others. Needs Pillow.

    python tools/shots/window.py <process> <picture.png> [<width> <height>]

The size is what it would be on a screen that enlarges nothing: the picture has more points where Windows does.
"""
from __future__ import annotations

import ctypes
import os
import struct
import sys
import threading
import time
from ctypes import wintypes
from pathlib import Path

from PIL import Image

user, gdi, dwm = ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32"), ctypes.WinDLL("dwmapi")
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
EACH = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user.GetDC.argtypes = [wintypes.HWND]
user.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
gdi.DeleteDC.argtypes = [wintypes.HDC]
gdi.DeleteObject.argtypes = [wintypes.HGDIOBJ]
user.GetDC.restype = gdi.CreateCompatibleDC.restype = wintypes.HDC
gdi.CreateCompatibleBitmap.restype = wintypes.HBITMAP
gdi.CreateCompatibleDC.argtypes = [wintypes.HDC]
gdi.CreateCompatibleBitmap.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int]
gdi.SelectObject.restype = wintypes.HGDIOBJ
gdi.SelectObject.argtypes = [wintypes.HDC, wintypes.HGDIOBJ]
gdi.GetDIBits.argtypes = [wintypes.HDC, wintypes.HBITMAP, wintypes.UINT, wintypes.UINT, ctypes.c_void_p, ctypes.c_void_p,
                          wintypes.UINT]
user.PrintWindow.argtypes = [wintypes.HWND, wintypes.HDC, wintypes.UINT]
user.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND] + [ctypes.c_int] * 4 + [wintypes.UINT]
user.CreateDesktopW.restype = wintypes.HANDLE
user.CreateDesktopW.argtypes = [wintypes.LPCWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD,
                                ctypes.c_void_p]
user.SetThreadDesktop.argtypes = user.CloseDesktop.argtypes = [wintypes.HANDLE]
user.GetThreadDesktop.argtypes = [wintypes.DWORD]
user.GetThreadDesktop.restype = wintypes.HANDLE
user.EnumDesktopWindows.argtypes = [wintypes.HANDLE, EACH, wintypes.LPARAM]
user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
kernel.CloseHandle.argtypes = [wintypes.HANDLE]
user.EnumWindows.argtypes = [EACH, wintypes.LPARAM]
dwm.DwmGetWindowAttribute.argtypes = [wintypes.HWND, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD]


def window_of(process: int) -> int:
    found: list[int] = []

    @EACH
    def each(window: int, _: int) -> bool:
        of = wintypes.DWORD()
        user.GetWindowThreadProcessId(wintypes.HWND(window), ctypes.byref(of))
        if of.value == process and user.IsWindowVisible(wintypes.HWND(window)):
            found.append(window)
        return True

    user.EnumWindows(each, 0)
    return found[0]


class Startup(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("_1", wintypes.LPWSTR), ("desktop", wintypes.LPWSTR), ("title", wintypes.LPWSTR)]
    _fields_ += [(name, wintypes.DWORD) for name in "x y wide high columns rows fill flags".split()]
    _fields_ += [("show", wintypes.WORD), ("_2", wintypes.WORD), ("_3", ctypes.c_void_p)]
    _fields_ += [(name, wintypes.HANDLE) for name in ("into", "out", "error")]


class Process(ctypes.Structure):
    _fields_ = [("process", wintypes.HANDLE), ("thread", wintypes.HANDLE), ("pid", wintypes.DWORD), ("tid", wintypes.DWORD)]


class NoWindow(SystemExit):
    """The program runs and shows none."""


class Hidden:
    """A program of ours on a desktop nobody sees, for as long as the `with` is: whatever happens there, it ends, and so
    it does after these seconds: a window that hangs is waited for without end by what takes its picture."""

    def __init__(self, line: str, name: str, windows: int = 1, seconds: float = 180) -> None:
        self.line, self.name, self.windows, self.late = line, name, windows, False
        self.timer = threading.Timer(seconds, self.stop)
        self.timer.daemon = True

    def __enter__(self):
        self.made, self.before = Process(), user.GetThreadDesktop(kernel.GetCurrentThreadId())
        self.desktop = user.CreateDesktopW(self.name, None, None, 0, 0x10000000, None)
        if not self.desktop:
            raise SystemExit("no desktop")
        try:
            self.start()
        except BaseException:
            self.end()
            raise
        return self

    def start(self) -> None:
        if not user.SetThreadDesktop(self.desktop):
            raise SystemExit("no desktop")
        about = Startup()
        about.cb, about.desktop = ctypes.sizeof(about), self.name
        line = ctypes.create_unicode_buffer(self.line)
        # Without a console, which would be seen.
        how = ctypes.byref(about), ctypes.byref(self.made)
        if not kernel.CreateProcessW(None, line, None, None, False, 0x08000000, None, None, *how):
            raise SystemExit(f"the program did not start: {ctypes.get_last_error()}")
        self.timer.start()
        for _ in range(200):
            time.sleep(0.1)
            if len(all_ := self.all()) == self.windows:
                self.window = all_[0]
                break
        else:
            raise NoWindow("no window")
        self.begin()

    def __exit__(self, *_: object) -> None:
        self.end()
        if self.late:
            raise SystemExit("it took too long")

    def stop(self) -> None:
        self.late = True
        kernel.TerminateProcess(self.made.process, 1)

    def begin(self) -> None:
        """What is done before anything else, once it has its window."""

    def inside(self) -> tuple[wintypes.RECT, wintypes.RECT, wintypes.POINT]:
        """The window on the screen, how large what is inside of its edges is, and where that begins."""
        whole, client, at = wintypes.RECT(), wintypes.RECT(), wintypes.POINT()
        user.GetWindowRect(self.window, ctypes.byref(whole))
        user.GetClientRect(self.window, ctypes.byref(client))
        user.ClientToScreen(self.window, ctypes.byref(at))
        return whole, client, at

    def drag(self, place: list[float], steps: int, rest: float) -> None:
        """From there to there, with the `send` and `at` of whose window it is."""
        x, y, to_x, to_y = place
        self.send(0x200, 0, self.at(x, y))
        self.send(0x201, 1, self.at(x, y))
        for n in range(1, steps + 1):
            self.send(0x200, 1, self.at(x + (to_x - x) * n / steps, y + (to_y - y) * n / steps))
        self.send(0x202, 0, self.at(to_x, to_y))
        time.sleep(rest)

    def all(self) -> list[wintypes.HWND]:
        found: list[wintypes.HWND] = []

        @EACH
        def each(window: int, _: int) -> bool:
            of, kind, window = wintypes.DWORD(), ctypes.create_unicode_buffer(99), wintypes.HWND(window)
            user.GetWindowThreadProcessId(window, ctypes.byref(of))
            user.GetClassNameW(window, kind, 99)
            if of.value == self.made.pid and kind.value == "Zed::Window" and user.IsWindowVisible(window):
                found.append(window)
            return True

        user.EnumDesktopWindows(self.desktop, each, 0)
        return found

    def end(self) -> None:
        if self.made.process:
            # Nor does it stop what has the same number later.
            self.timer.cancel()
            if self.timer.ident:
                self.timer.join()
            kernel.TerminateProcess(self.made.process, 0)
            kernel.WaitForSingleObject(self.made.process, 5000)
            kernel.CloseHandle(self.made.thread)
            kernel.CloseHandle(self.made.process)
        # It can be closed only once this thread is not on it any more.
        user.SetThreadDesktop(self.before)
        user.CloseDesktop(self.desktop)


def built(name: str) -> Path:
    """The program as `cargo build` has made it."""
    return Path(os.environ.get("CARGO_TARGET_DIR") or Path(__file__).parents[2] / "target", "debug", name + ".exe")


def point(x: int, y: int) -> int:
    """As a message of the mouse has it. Either is less than 0 on a screen that is left of the first one, or above it."""
    return (y & 0xFFFF) << 16 | x & 0xFFFF


def language(said: str | None = None) -> str:
    """That of the pictures, as said or else as the plug-ins have it. One that is not known would write over the others'."""
    said = os.environ.get("FT_PLUGIN_LANGUAGE", "zh") if said is None else said
    if said not in ("zh", "en"):
        raise SystemExit(f"zh or en, and not {said!r}")
    return said


def drawn(window: int | wintypes.HWND, inside: bool = False) -> Image.Image:
    """What the window draws of itself, with its edges or only what is inside of them."""
    window, whole = wintypes.HWND(getattr(window, "value", window)), wintypes.RECT()
    (user.GetClientRect if inside else user.GetWindowRect)(window, ctypes.byref(whole))
    wide, high = whole.right - whole.left, whole.bottom - whole.top
    screen = user.GetDC(None)
    memory = gdi.CreateCompatibleDC(screen)
    bitmap = gdi.CreateCompatibleBitmap(screen, wide, high)
    before = gdi.SelectObject(memory, bitmap)
    try:
        if not before or not user.PrintWindow(window, memory, 3 if inside else 2):
            raise SystemExit("the window did not draw itself")
        # Its points can be read only once nothing draws on it.
        gdi.SelectObject(memory, before)
        head = ctypes.create_string_buffer(struct.pack("IiiHHIIiiII", 40, wide, -high, 1, 32, 0, 0, 0, 0, 0, 0))
        points = ctypes.create_string_buffer(wide * high * 4)
        if gdi.GetDIBits(memory, bitmap, 0, high, points, head, 0) != high:
            raise SystemExit("the picture could not be read")
        return Image.frombuffer("RGB", (wide, high), points.raw, "raw", "BGRX", 0, 1)
    finally:
        gdi.DeleteDC(memory)
        gdi.DeleteObject(bitmap)
        user.ReleaseDC(None, screen)


def main() -> None:
    process, picture, size = int(sys.argv[1]), sys.argv[2], [int(n) for n in sys.argv[3:]]
    user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    window = window_of(process)
    if size:
        dots = user.GetDpiForWindow(wintypes.HWND(window))
        user.SetWindowPos(window, None, 0, 0, size[0] * dots // 96, size[1] * dots // 96, 0x16)
        time.sleep(0.6)
    whole, seen = wintypes.RECT(), wintypes.RECT()
    user.GetWindowRect(wintypes.HWND(window), ctypes.byref(whole))
    # Without the edge that is there to be taken hold of and not to be seen.
    dwm.DwmGetWindowAttribute(window, 9, ctypes.byref(seen), ctypes.sizeof(seen))
    # Nor the line around it, which is black in what the window says of itself.
    inner = [seen.left - whole.left + 2, seen.top - whole.top, seen.right - whole.left - 2, seen.bottom - whole.top - 2]
    drawn(window).crop(inner).save(picture, optimize=True)


if __name__ == "__main__":
    main()
