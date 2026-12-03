"""Verify a real alpha.5 profile migration against the loopback database fixture."""
from contextlib import closing
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile


def phase(binary, name, environment, *, marker=True):
    state = Path(environment["DB_WORKBENCH_STATE_DIR"])
    done = state / f"{name}.done"
    done.unlink(missing_ok=True)
    result = subprocess.run([binary, "--phase", name], env=environment, timeout=180,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            encoding="utf-8", errors="replace")
    print(result.stdout.replace(environment["JDBC_TEST_PASSWORD"], "[redacted]"), flush=True)
    if result.returncode or (marker and not done.is_file()):
        raise RuntimeError(f"Cross-version fixture failed in {name}")


def run_upgrade(old_binary, new_binary, env):
    with tempfile.TemporaryDirectory(prefix="workbench-catalog-upgrade-") as temporary:
        root = Path(temporary).resolve()
        state = root / "profiles"
        original = state / "fixture driver original" / "postgresql-original.jar"
        original.parent.mkdir(parents=True)
        shutil.copy2(env["JDBC_TEST_DRIVER_JAR"], original)
        env = dict(env, DB_WORKBENCH_STATE_DIR=str(state), JDBC_TEST_DRIVER_JAR=str(original))
        old_state = root / "prior-version-state"
        old_state.mkdir()
        backup = old_state / "state.sqlite3"
        try:
            phase(old_binary, "remembered-form", env)
            phase(old_binary, "remembered-relocate", env)
            with closing(sqlite3.connect(state / "state.sqlite3")) as source, closing(sqlite3.connect(backup)) as dest:
                if source.execute("PRAGMA user_version").fetchone() != (2,):
                    raise ValueError("Expected the published schema v2")
                source.backup(dest)
            env["JDBC_TEST_DRIVER_JAR"] = str(state / "이동한 JDBC drivers" / "복사본 PostgreSQL driver.jar")
            phase(new_binary, "catalog-legacy-identity", env)
            with closing(sqlite3.connect(state / "state.sqlite3")) as source:
                if source.execute("PRAGMA user_version").fetchone() != (3,):
                    raise ValueError("Catalog migration did not finish")
            # Two ad-hoc macOS executables have different Keychain access identities.
            # The migration phase above compares the actual key. Use its creator
            # to prove the original item is still readable after migration.
            reader = "previous executable after identity comparison"
            if os.name == "nt":
                phase(new_binary, "remembered-relocated-restart", env)
                reader = "new executable after migration"
            else:
                phase(old_binary, "remembered-restart", dict(env, DB_WORKBENCH_STATE_DIR=str(old_state)))
        finally:
            if backup.is_file() or (state / "state.sqlite3").is_file():
                cleanup = old_state if backup.is_file() else state
                phase(old_binary, "remembered-cleanup", dict(env, DB_WORKBENCH_STATE_DIR=str(cleanup)), marker=False)
    return {"status": "pass", "from": "0.1.0-alpha.5", "schema": "2 to 3",
            "credential_identity": "identical", "postgres_os_credential_reader": reader}
