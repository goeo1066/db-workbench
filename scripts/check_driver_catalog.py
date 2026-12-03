#!/usr/bin/env python3
"""Exercise the native shared-driver manager using only isolated fixture JARs/state."""
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def run_catalog(env, executable=None):
    env = dict(env)
    source = Path(env["JDBC_TEST_DRIVER_JAR"]).resolve(strict=True)
    sqlite_source = Path(env["JDBC_TEST_SQLITE_JAR"]).resolve(strict=True)
    command = ([str(executable.resolve())] if executable else [
        "cargo", "test", "--locked", "-p", "db-gpui", "--features",
        "ui-integration-tests", "--test", "native_workflow", "--",
    ])
    phases = []
    with tempfile.TemporaryDirectory(prefix="db-workbench-driver-catalog-") as isolated:
        state = Path(isolated)
        env["DB_WORKBENCH_STATE_DIR"] = isolated
        original = state / "private catalog original" / "postgresql.jar"
        original.parent.mkdir()
        shutil.copy2(source, original)
        env["JDBC_TEST_DRIVER_JAR"] = str(original)
        alternate = state / "independent PostgreSQL variant.jar"
        sqlite = state / "independent SQLite.jar"
        shutil.copy2(source, alternate)
        shutil.copy2(sqlite_source, sqlite)
        env["DB_WORKBENCH_CATALOG_ALTERNATE_JAR"] = str(alternate)
        env["DB_WORKBENCH_CATALOG_SQLITE_JAR"] = str(sqlite)
        try:
            for phase in ("catalog-create", "catalog-relocate", "catalog-restart"):
                process = subprocess.run(command + ["--phase", phase], cwd=ROOT, env=env,
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
                    errors="replace", timeout=180)
                print(process.stdout.replace(env["JDBC_TEST_PASSWORD"], "[redacted]"), flush=True)
                if process.returncode or not (state / (phase + ".done")).is_file():
                    raise RuntimeError("Native driver-catalog phase failed: " + phase)
                phases.append(phase)
            if original.exists():
                raise RuntimeError("Relocation did not remove the private original JAR")
            if not source.is_file():
                raise RuntimeError("Shared fixture JAR was unexpectedly removed")
        finally:
            cleanup = subprocess.run(command + ["--phase", "catalog-cleanup"], cwd=ROOT,
                env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                encoding="utf-8", errors="replace", timeout=60)
            if cleanup.returncode:
                raise RuntimeError("Driver-catalog synthetic OS credential cleanup failed")
    return {"status": "pass", "phases": phases,
            "scope": "two OS-store profiles, native manager, isolated JAR relocation, fresh process, real loopback PostgreSQL"}
