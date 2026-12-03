#!/usr/bin/env python3
"""Run the real GPUI PostgreSQL scenario on a disposable local TLS server."""
import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import time

from check_driver_catalog import run_catalog
from check_catalog_upgrade import run_upgrade

ROOT = Path(__file__).resolve().parents[1]
SUCCESS = "PASS native PostgreSQL verify-full"


def run(runtime: Path, executable: Path | None, report: Path | None):
    env = dict(os.environ)
    for name in ("JDBC_TEST_URL", "JDBC_TEST_USER", "JDBC_TEST_PASSWORD", "JDBC_TEST_DRIVER_JAR", "JDBC_TEST_SQLITE_JAR", "JDBC_TEST_SSLROOTCERT"):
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
        evidence = {"status": "pending" if passed else "fail", "postgres_worksheet": "pass" if passed else "fail", "remembered_login": {"status": "not_run"}, "platform": platform.platform(),
                    "arch": platform.machine(), "seconds": round(time.monotonic() - started, 2),
                    "source": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                    "checked": ["verify-full", "incorrect-then-valid-keyboard-login", "typed-values",
                                "two-backend-transaction-lock-visibility", "cancel-and-reuse", "disconnect"]}
        if report:
            report.parent.mkdir(parents=True, exist_ok=True)
            report.write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
        if not passed:
            raise RuntimeError("Native PostgreSQL worksheet did not pass")
    subprocess.run(["cargo", "test", "--locked", "-p", "db-core", "--test", "native_secrets",
                    "native_secret_survives_fresh_process", "--", "--ignored", "--exact"],
                   cwd=ROOT, env=env, check=True, timeout=120)
    evidence["driver_catalog"] = run_catalog(env, executable)
    if previous_config := os.environ.get("DB_WORKBENCH_LEGACY_FIXTURE_CONFIG"):
        old_fixture = json.loads(Path(previous_config).read_text(encoding="utf-8"))["executable"]
        if executable is None:
            raise ValueError("An exact current native fixture is required for upgrade verification")
        evidence["previous_catalog_upgrade"] = run_upgrade(old_fixture, executable, env)
    with tempfile.TemporaryDirectory(prefix="db-workbench-remembered-") as isolated:
        env["DB_WORKBENCH_STATE_DIR"] = isolated
        # Every destructive relocation below concerns this private copy only.
        original = Path(isolated) / "fixture driver original" / "postgresql-original.jar"
        original.parent.mkdir()
        shutil.copy2(env["JDBC_TEST_DRIVER_JAR"], original)
        env["JDBC_TEST_DRIVER_JAR"] = str(original)
        relocated = Path(isolated) / "이동한 JDBC drivers" / "복사본 PostgreSQL driver.jar"
        command = ([str(executable.resolve())] if executable else [
            "cargo", "test", "--locked", "-p", "db-gpui", "--features", "ui-integration-tests",
            "--test", "native_workflow", "--",
        ])
        phases = []
        try:
            for phase in ("remembered-form", "remembered-restart", "remembered-stale", "remembered-restart", "remembered-store-failure", "remembered-relocate", "remembered-relocated-restart", "remembered-offline-save"):
                marker = Path(isolated) / (phase + ".done")
                marker.unlink(missing_ok=True)
                process = subprocess.run(command + ["--phase", phase], cwd=ROOT, env=env,
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace", timeout=180)
                print(process.stdout.replace(env["JDBC_TEST_PASSWORD"], "[redacted]"), flush=True)
                if process.returncode or not marker.is_file():
                    raise RuntimeError("Native remembered-login phase failed: " + phase)
                phases.append(phase)
                if phase == "remembered-relocate":
                    if original.exists() or not relocated.is_file():
                        raise RuntimeError("Private driver relocation did not finish")
                    env["JDBC_TEST_DRIVER_JAR"] = str(relocated)
        finally:
            cleanup = subprocess.run(command + ["--phase", "remembered-cleanup"], cwd=ROOT, env=env,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace", timeout=60)
            if cleanup.returncode:
                raise RuntimeError("Synthetic OS credential cleanup failed")
        if report:
            evidence["status"] = "pass"
            evidence["remembered_login"] = {"status": "pass", "phases": phases,
                "native_store_fresh_process": "pass", "scope": "same fixture binary identity, synthetic OS entry, loopback PostgreSQL; injected store-write failure"}
            report.write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", required=True, type=Path)
    parser.add_argument("--executable", type=Path, help="Use an already built native_workflow test binary")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    run(args.runtime, args.executable, args.report)
