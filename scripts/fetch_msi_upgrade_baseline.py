"""Fetch the explicitly supported alpha.4 upgrade baseline for newer MSI builds."""
import hashlib
from pathlib import Path
import sys
import tomllib
import urllib.request

VERSION = "0.1.0-alpha.4"
PRODUCT_VERSION = (0, 1, 4)
SHA256 = "1cb3906824ed2d0868237ab569567f9f5bc0e3c8ea908d07a6430a2d7513e6ad"
URL = "https://github.com/goeo1066/db-workbench/releases/download/v0.1.0-alpha.4/db-workbench-windows-x86_64.msi"


def fetch(destination):
    workspace = tomllib.loads((Path(__file__).resolve().parents[1] / "Cargo.toml").read_text())["workspace"]
    current = tuple(map(int, workspace["metadata"]["windows-installer"]["product-version"].split(".")))
    if current <= PRODUCT_VERSION:
        print("Released alpha.4 upgrade baseline applies only to MSI versions after 0.1.4")
        return False
    destination = Path(destination)
    if destination.exists():
        data = destination.read_bytes()
    else:
        with urllib.request.urlopen(URL, timeout=60) as response:
            data = response.read(128 * 1024 * 1024 + 1)
    if len(data) > 128 * 1024 * 1024 or hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError("Published alpha.4 installer checksum mismatch")
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(data)
    print(f"Verified supported upgrade baseline {VERSION} sha256={SHA256}")
    return True


if __name__ == "__main__":
    fetch(Path(sys.argv[1]))
