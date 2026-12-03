#!/usr/bin/env python3
"""Hosted-only fixture capture. Never captures a desktop or another process."""
import ctypes
import json
import os
from pathlib import Path
import platform
import struct
import subprocess
import sys
import zlib


def mac_capture(pid, output):
    source = r'''
import Foundation
import CoreGraphics
let pid = Int(ProcessInfo.processInfo.environment["DB_CAPTURE_PID"]!)!
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let ids = windows.filter { ($0[kCGWindowOwnerPID as String] as? Int) == pid && ($0[kCGWindowLayer as String] as? Int) == 0 }.compactMap { $0[kCGWindowNumber as String] as? Int }
print(String(data: try! JSONSerialization.data(withJSONObject: ids), encoding: .utf8)!)
'''
    environment = os.environ.copy()
    environment['DB_CAPTURE_PID'] = str(pid)
    windows = json.loads(subprocess.check_output(['swift', '-e', source], env=environment, text=True, timeout=35))
    if len(windows) != 1:
        raise RuntimeError(f'Expected one onscreen fixture window for own PID; found {len(windows)}')
    subprocess.run(['/usr/sbin/screencapture', '-x', '-o', '-l', str(windows[0]), str(output)], check=True, timeout=10)
    return {'method': 'screencapture window ID', 'window_id': windows[0]}


def windows_capture(pid, output):
    from ctypes import wintypes as w
    user = ctypes.WinDLL('user32', use_last_error=True)
    gdi = ctypes.WinDLL('gdi32', use_last_error=True)
    user.GetWindowThreadProcessId.argtypes = [w.HWND, ctypes.POINTER(w.DWORD)]
    user.IsWindowVisible.argtypes = [w.HWND]
    user.GetWindowRect.argtypes = [w.HWND, ctypes.POINTER(w.RECT)]
    user.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, ctypes.c_int]
    user.GetWindowDC.argtypes = [w.HWND]
    user.GetWindowDC.restype = w.HDC
    user.ReleaseDC.argtypes = [w.HWND, w.HDC]
    user.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
    gdi.CreateCompatibleDC.argtypes = [w.HDC]
    gdi.CreateCompatibleDC.restype = w.HDC
    gdi.CreateCompatibleBitmap.argtypes = [w.HDC, ctypes.c_int, ctypes.c_int]
    gdi.CreateCompatibleBitmap.restype = w.HBITMAP
    gdi.SelectObject.argtypes = [w.HDC, w.HGDIOBJ]
    gdi.SelectObject.restype = w.HGDIOBJ
    gdi.DeleteObject.argtypes = [w.HGDIOBJ]
    gdi.DeleteDC.argtypes = [w.HDC]
    callback_type = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    found = []

    @callback_type
    def visit(hwnd, _):
        owner = w.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(512)
            user.GetWindowTextW(hwnd, title, len(title))
            if title.value.startswith('DB Workbench'):
                found.append(hwnd)
        return True

    user.EnumWindows.argtypes = [callback_type, w.LPARAM]
    user.EnumWindows(visit, 0)
    if len(found) != 1:
        raise RuntimeError(f'Expected one visible fixture window for own PID; found {len(found)}')
    hwnd = found[0]
    rect = w.RECT()
    if not user.GetWindowRect(hwnd, ctypes.byref(rect)):
        raise ctypes.WinError(ctypes.get_last_error())
    width, height = rect.right - rect.left, rect.bottom - rect.top
    if not (100 <= width <= 4096 and 100 <= height <= 4096):
        raise RuntimeError('Unexpected fixture window size')

    class Header(ctypes.Structure):
        _fields_ = [('size', w.DWORD), ('width', w.LONG), ('height', w.LONG), ('planes', w.WORD), ('bits', w.WORD), ('compression', w.DWORD), ('image_size', w.DWORD), ('xppm', w.LONG), ('yppm', w.LONG), ('used', w.DWORD), ('important', w.DWORD)]

    source = user.GetWindowDC(hwnd)
    memory = gdi.CreateCompatibleDC(source)
    bitmap = gdi.CreateCompatibleBitmap(source, width, height)
    old = gdi.SelectObject(memory, bitmap)
    try:
        if not user.PrintWindow(hwnd, memory, 2):
            raise RuntimeError('PrintWindow did not capture the own-process window')
        gdi.SelectObject(memory, old)
        old = None
        header = Header(ctypes.sizeof(Header), width, -height, 1, 32, 0, width * height * 4, 0, 0, 0, 0)
        data = ctypes.create_string_buffer(width * height * 4)
        gdi.GetDIBits.argtypes = [w.HDC, w.HBITMAP, w.UINT, w.UINT, ctypes.c_void_p, ctypes.c_void_p, w.UINT]
        if gdi.GetDIBits(source, bitmap, 0, height, data, ctypes.byref(header), 0) != height:
            raise RuntimeError('GetDIBits did not return all fixture rows')
        bgra = data.raw
        rgb = bytearray(width * height * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = bgra[2::4], bgra[1::4], bgra[0::4]
        rows = b''.join(b'\0' + rgb[y * width * 3:(y + 1) * width * 3] for y in range(height))
        def chunk(tag, body):
            return struct.pack('!I', len(body)) + tag + body + struct.pack('!I', zlib.crc32(tag + body) & 0xffffffff)
        output.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('!IIBBBBB', width, height, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b''))
        return {'method': 'PrintWindow own HWND', 'window_id': int(hwnd), 'width': width, 'height': height}
    finally:
        if old:
            gdi.SelectObject(memory, old)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(memory)
        user.ReleaseDC(hwnd, source)


def main():
    if os.environ.get('GITHUB_ACTIONS') != 'true' or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise RuntimeError('Capture is restricted to GitHub-hosted fixture runners')
    worker = sys.argv[1] == '--worker'
    args = sys.argv[2:] if worker else sys.argv[1:]
    pid, output = int(args[0]), Path(args[1]).resolve()
    if not output.parent.name.startswith('db-workbench-native-e2e-') or output.name not in ('light.png', 'dark.png', 'dark-narrow.png', 'layout-diagnostic.png'):
        raise RuntimeError('Capture destination must be the isolated fixture workspace')
    metadata = output.with_suffix('.capture.json')
    if worker:
        detail = mac_capture(pid, output) if platform.system() == 'Darwin' else windows_capture(pid, output)
        if not output.is_file() or output.stat().st_size < 100:
            raise RuntimeError('No usable image file was written')
        metadata.write_text(json.dumps({'status': 'CAPTURED_UNREVIEWED', 'pid': pid, **detail}, indent=2), encoding='utf-8')
        return
    if os.getppid() != pid:
        raise RuntimeError('Caller PID must own the fixture application')
    try:
        child = subprocess.run([sys.executable, __file__, '--worker', str(pid), str(output)], capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=50)
        if child.returncode:
            raise RuntimeError(child.stderr[-1500:] or 'Window capture failed')
    except Exception as error:
        metadata.write_text(json.dumps({'status': 'UNAVAILABLE', 'pid': pid, 'reason': str(error)}, indent=2), encoding='utf-8')
    print(metadata.read_text(encoding='utf-8'))


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    sys.stderr.reconfigure(encoding='utf-8')
    main()
