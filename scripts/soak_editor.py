#!/usr/bin/env python3
"""Exercise an opt-in native Workbench test executable in a new synthetic workspace."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def memory_sample(pid):
    if os.name == "nt":
        code = """
        $p = Get-Process -Id $env:WORKBENCH_SAMPLE_PID -ErrorAction Stop
        $kids = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($p.Id)" |
                  Where-Object Name -eq 'java.exe')
        $total = ($kids | Measure-Object WorkingSetSize -Sum).Sum
        Write-Output "$([long]($p.WorkingSet64/1024)) $([long]($total/1024)) $($kids.Count)"
        """
        output = subprocess.check_output(["powershell.exe", "-NoProfile", "-Command", code],
                                         text=True, timeout=15,
                                         env=dict(os.environ, WORKBENCH_SAMPLE_PID=str(pid)))
        return tuple(map(int, output.split()))
    app = subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)], text=True, timeout=5)
    children = subprocess.run(["pgrep", "-P", str(pid)], capture_output=True, text=True, timeout=5)
    if children.returncode not in (0, 1):
        raise RuntimeError("Could not inspect the fixture's child processes")
    worker_rss = workers = 0
    for child in children.stdout.split():
        info = subprocess.run(["ps", "-o", "rss=,comm=", "-p", child],
                              capture_output=True, text=True, timeout=5)
        if info.returncode == 0 and info.stdout.strip():
            rss, executable = info.stdout.strip().split(maxsplit=1)
            if Path(executable).name == "java":
                workers += 1
                worker_rss += int(rss)
    return int(app.strip()), worker_rss, workers


def run(args):
    os.umask(0o077)
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=False)
    state = root / "isolated-state"
    state.mkdir()
    executable = root / ("native-workflow.exe" if os.name == "nt" else "native-workflow")
    shutil.copy2(args.executable, executable)
    env = dict(os.environ, DB_WORKBENCH_STATE_DIR=str(state),
               DB_WORKBENCH_STABILITY_SECONDS=str(args.seconds),
               DB_WORKBENCH_JAVA=str(args.java.resolve()), DB_WORKBENCH_WORKER=str(args.worker.resolve()),
               DB_WORKBENCH_TEST_SQLITE_JAR=str(args.driver.resolve()))
    manifest = {"source": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                "host": platform.platform(), "architecture": platform.machine(),
                "requested_seconds": args.seconds, "executable_sha256": sha256(executable),
                "worker_sha256": sha256(args.worker), "driver_sha256": sha256(args.driver),
                "java": subprocess.check_output([args.java, "-version"], stderr=subprocess.STDOUT, text=True).splitlines()[0]}
    (root / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    started = time.monotonic()
    with (root / "native.log").open("w") as log, (root / "resources.csv").open("w", newline="") as samples:
        writer = csv.writer(samples)
        writer.writerow(["elapsed_s", "app_rss_kib", "jvm_rss_kib", "workers"])
        proc = subprocess.Popen([executable, "--phase", "stability"], stdout=log, stderr=subprocess.STDOUT, env=env)
        progress = state / "stability.tsv"
        previous_size = 0
        last_progress = time.monotonic()
        try:
            while proc.poll() is None:
                if progress.exists():
                    size = progress.stat().st_size
                    if size > previous_size:
                        previous_size = size
                        last_progress = time.monotonic()
                if time.monotonic() - last_progress > 120:
                    raise TimeoutError("Native editor progress stopped for more than 120 seconds")
                if time.monotonic() - started > args.seconds + 180:
                    raise TimeoutError("Native workload exceeded the duration and shutdown allowance")
                try:
                    sample = memory_sample(proc.pid)
                    writer.writerow([round(time.monotonic() - started, 2), *sample])
                    samples.flush()
                except (subprocess.SubprocessError, OSError, ValueError):
                    if proc.poll() is None:
                        raise
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=15)
        if proc.returncode or not (state / "timing.json").is_file():
            raise RuntimeError(f"Native workload did not complete. Inspect {root / 'native.log'}")
        subprocess.run([executable, "--phase", "stability-restore"], stdout=log, stderr=subprocess.STDOUT,
                       cwd=ROOT, env=env, timeout=90, check=True)
    report = json.loads((state / "timing.json").read_text())
    with (root / "resources.csv").open() as samples:
        measured = list(csv.DictReader(samples))
    report.update(restart_exact_sql="pass", resource_samples=len(measured),
                  app_max_rss_kib=max(int(r["app_rss_kib"]) for r in measured),
                  workers_max_rss_kib=max(int(r["jvm_rss_kib"]) for r in measured),
                  max_workers=max(int(r["workers"]) for r in measured))
    (root / "result.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ["executable", "java", "worker", "driver", "output"]:
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--seconds", type=int, default=60)
    arguments = parser.parse_args()
    if not 10 <= arguments.seconds <= 8 * 3600:
        parser.error("--seconds must be between 10 and 28800")
    run(arguments)
