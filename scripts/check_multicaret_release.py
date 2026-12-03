#!/usr/bin/env python3
"""Isolated release-only native editor performance audit; no clipboard or database."""
import importlib.util
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EVIDENCE = ROOT / "target" / "multicaret-release-evidence"


def main():
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    for name in ["native.log", "provenance.json", "multicaret-release-performance.json", "multicaret-reference.json"]:
        (EVIDENCE / name).unlink(missing_ok=True)
    spec = importlib.util.spec_from_file_location(
        "ci_native", ROOT / "crates/db-gpui/tests/support/ci_native.py"
    )
    native = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(native)
    os.environ["DB_WORKBENCH_GUI_RELEASE"] = "1"
    native.build()
    executable = json.loads(native.STATE.read_text(encoding="utf-8"))["executable"]
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    provenance = {
        "revision": revision, "production_base": "f1e55bf", "platform": platform.platform(),
        "machine": platform.machine(), "cargo_profile": "release",
        "rustc": subprocess.check_output(["rustc", "-vV"], text=True),
        "phase": "multicaret-release-performance", "database": "none", "clipboard": "untouched",
    }
    with tempfile.TemporaryDirectory(prefix="mc-release-") as directory:
        env = dict(os.environ, DB_WORKBENCH_STATE_DIR=directory)
        log_path = EVIDENCE / "native.log"
        with log_path.open("w", encoding="utf-8") as log:
            try:
                result = subprocess.run(
                    [executable, "--phase", "multicaret-release-performance"],
                    cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=180,
                )
                code = result.returncode
            except subprocess.TimeoutExpired:
                code = 124
        output = log_path.read_text(encoding="utf-8", errors="replace")
        print(output, flush=True)
        for name in ["multicaret-release-performance.json", "multicaret-reference.json"]:
            source = Path(directory) / name
            if source.exists():
                (EVIDENCE / name).write_bytes(source.read_bytes())
        provenance["returncode"] = code
        provenance["status"] = "PASS" if code == 0 and all(
            (Path(directory) / name).exists()
            for name in ["multicaret-release-performance.json", "multicaret-reference.json"]
        ) else "FAIL"
        (EVIDENCE / "provenance.json").write_text(
            json.dumps(provenance, indent=2) + "\n", encoding="utf-8"
        )
        return 0 if provenance["status"] == "PASS" else (code or 1)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    raise SystemExit(main())
