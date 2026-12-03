"""Fetch the previous public upgrade baseline for newer MSI builds."""
import hashlib
from pathlib import Path
import sys
import tomllib
import urllib.request

VERSION = "0.1.0-alpha.6"
PRODUCT_VERSION = (0, 1, 6)
# Verified against the published release asset and SHA256SUMS on 2026-12-03.
SHA256 = "38580d28ff3ed87bd4dec7283a95ee45778907fac7d0b11ac8b174246450a500"
URL = f"https://github.com/goeo1066/db-workbench/releases/download/v{VERSION}/db-workbench-windows-x86_64.msi"


def fetch(destination):
    workspace = tomllib.loads((Path(__file__).resolve().parents[1] / "Cargo.toml").read_text())["workspace"]
    current = tuple(map(int, workspace["metadata"]["windows-installer"]["product-version"].split(".")))
    if current <= PRODUCT_VERSION:
        print(f"Skipping baseline {VERSION} for this MSI version")
        return False
    destination = Path(destination)
    if destination.exists():
        data = destination.read_bytes()
    else:
        with urllib.request.urlopen(URL, timeout=60) as response:
            data = response.read(128 * 1024 * 1024 + 1)
    if len(data) > 128 * 1024 * 1024 or hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError(f"Published {VERSION} installer checksum mismatch")
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(data)
    print(f"Verified supported upgrade baseline {VERSION} sha256={SHA256}")
    return True


if __name__ == "__main__":
    fetch(Path(sys.argv[1]))
