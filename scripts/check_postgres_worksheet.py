#!/usr/bin/env python3
"""Run the real GPUI PostgreSQL scenario on a disposable local TLS server."""
import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
SUCCESS = "PASS native PostgreSQL verify-full"


def run(runtime: Path, executable: Path | None, report: Path | None):
    env = dict(os.environ)
    for name in ("JDBC_TEST_URL", "JDBC_TEST_USER", "JDBC_TEST_PASSWORD", "JDBC_TEST_DRIVER_JAR", "JDBC_TEST_SSLROOTCERT"):
        if not env.get(name):
            raise ValueError(f"Missing fixture variable {name}")
    if not env["JDBC_TEST_URL"].startswith(("jdbc:postgresql://localhost:", "jdbc:postgresql://127.0.0.1:")):
        raise ValueError("Configure a disposable loopback PostgreSQL fixture")
    env["DB_WORKBENCH_JAVA"] = str(runtime.resolve() / "runtime" / "bin" / ("java.exe" if os.name == "nt" else "java"))
    env["DB_WORKBENCH_WORKER"] = str(runtime.resolve() / "worker" / "jdbc-worker.jar")
    with tempfile.TemporaryDirectory(prefix="db-workbench-pg-") as isolated:
        env["DB_WORKBENCH_STATE_DIR"] = isolated
        command = ([str(executable.resolve())] if executable else [
            "cargo", "test", "--locked", "-p", "db-gpui", "--features", "ui-integration-tests",
            "--test", "native_workflow", "--",
        ]) + ["--phase", "postgres"]
        started = time.monotonic()
        process = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, encoding="utf-8", errors="replace", timeout=1200)
        output = process.stdout.replace(env["JDBC_TEST_PASSWORD"], "[redacted]")
        print(output, flush=True)
        passed = process.returncode == 0 and SUCCESS in output and (Path(isolated) / "postgres.done").is_file()
        evidence = {"status": "pass" if passed else "fail", "platform": platform.platform(),
                    "arch": platform.machine(), "seconds": round(time.monotonic() - started, 2),
                    "source": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                    "checked": ["verify-full", "incorrect-then-valid-keyboard-login", "typed-values",
                                "two-backend-transaction-lock-visibility", "cancel-and-reuse", "disconnect"]}
        if report:
            report.parent.mkdir(parents=True, exist_ok=True)
            report.write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
        if not passed:
            raise RuntimeError("Native PostgreSQL worksheet did not pass")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", required=True, type=Path)
    parser.add_argument("--executable", type=Path, help="Use an already built native_workflow test binary")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    run(args.runtime, args.executable, args.report)
