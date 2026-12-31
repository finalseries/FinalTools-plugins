"""Takes a picture of a program's window, which may be on another desktop or behind others. Needs Pillow.

    python tools/shots/window.py <process> <picture.png> [<width> <height>]

The size is what it would be on a screen that enlarges nothing: the picture has more points where Windows does.
"""
from __future__ import annotations

import ctypes
import struct
import sys
import time
from ctypes import wintypes

from PIL import Image

user, gdi, dwm = ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32"), ctypes.WinDLL("dwmapi")
EACH = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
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
    wide, high = whole.right - whole.left, whole.bottom - whole.top
    # Without the edge that is there to be taken hold of and not to be seen.
    dwm.DwmGetWindowAttribute(window, 9, ctypes.byref(seen), ctypes.sizeof(seen))
    memory = gdi.CreateCompatibleDC(user.GetDC(None))
    bitmap = gdi.CreateCompatibleBitmap(user.GetDC(None), wide, high)
    before = gdi.SelectObject(memory, bitmap)
    if not before or not user.PrintWindow(window, memory, 2):
        raise SystemExit("the window did not draw itself")
    # Its points can be read only once nothing draws on it.
    gdi.SelectObject(memory, before)
    head = ctypes.create_string_buffer(struct.pack("IiiHHIIiiII", 40, wide, -high, 1, 32, 0, 0, 0, 0, 0, 0))
    points = ctypes.create_string_buffer(wide * high * 4)
    if gdi.GetDIBits(memory, bitmap, 0, high, points, head, 0) != high:
        raise SystemExit("the picture could not be read")
    whole_picture = Image.frombuffer("RGB", (wide, high), points.raw, "raw", "BGRX", 0, 1)
    # Nor the line around it, which is black in what the window says of itself.
    inner = [seen.left - whole.left + 2, seen.top - whole.top, seen.right - whole.left - 2, seen.bottom - whole.top - 2]
    whole_picture.crop(inner).save(picture, optimize=True)


main()
