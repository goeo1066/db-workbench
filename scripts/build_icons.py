#!/usr/bin/env python3
"""Regenerate native icon files from the project's original artwork on macOS."""
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile

ASSETS = Path(__file__).resolve().parents[1] / "assets"


def build():
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        iconset = root / "Workbench.iconset"
        iconset.mkdir()
        sizes = (16, 24, 32, 48, 64, 128, 256, 512, 1024)
        for size in sizes:
            subprocess.run(["sips", "-z", str(size), str(size), str(ASSETS / "app-icon.png"),
                            "--out", str(root / f"{size}.png")], check=True, stdout=subprocess.DEVNULL)
        # A tiny embedded titlebar asset, decoded once by the native application.
        shutil.copyfile(root / "64.png", ASSETS / "app-icon-titlebar.png")
        for size in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                suffix = "" if scale == 1 else "@2x"
                shutil.copyfile(root / f"{size * scale}.png", iconset / f"icon_{size}x{size}{suffix}.png")
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(ASSETS / "app-icon.icns")], check=True)

        # ICO entries contain standalone RGBA PNGs. A zero dimension denotes 256px.
        images = [(size, (root / f"{size}.png").read_bytes()) for size in sizes if size <= 256]
        offset = 6 + 16 * len(images)
        with (ASSETS / "app-icon.ico").open("wb") as out:
            out.write(struct.pack("<HHH", 0, 1, len(images)))
            for size, data in images:
                out.write(struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset))
                offset += len(data)
            for _, data in images:
                out.write(data)


if __name__ == "__main__":
    build()
