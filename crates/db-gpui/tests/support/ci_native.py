#!/usr/bin/env python3
"""Native GUI CI only: pinned dependencies, actual window, explicit failure evidence."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[4]
JDBC = ROOT.parent / 'jdbc-for-rust'
EVIDENCE = ROOT / 'target' / 'gui-evidence'
STATE = EVIDENCE / 'environment.json'
SQLITE_URL = 'https://repo.maven.apache.org/maven2/org/xerial/sqlite-jdbc/3.54.1.0/sqlite-jdbc-3.54.1.0.jar'
SQLITE_SHA = 'f8dce420a6016278497f4f0560f65602b9db858de141b541cf91a4644ebe4639'


def write(name, value):
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    (EVIDENCE / name).write_text(json.dumps(value, indent=2) + '\n', encoding='utf-8')


def prepare():
    # A target cache may contain a prior run's PASS or fixture database.
    # Never allow stale evidence to masquerade as this run's result.
    if EVIDENCE.exists():
        shutil.rmtree(EVIDENCE)
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    spec = importlib.util.spec_from_file_location('package_runtime', JDBC / 'scripts' / 'package_runtime.py')
    package = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(package)
    home = package.fetch_jdk(JDBC / 'target' / 'toolchains')
    worker = JDBC / 'target' / 'worker'
    subprocess.run([sys.executable, str(JDBC / 'scripts' / 'build-worker.py'), '--java-home', str(home), '--output', str(worker), '--with-test-fixtures'], check=True)
    bundle = ROOT / 'target' / 'gui-runtime'
    if bundle.exists():
        shutil.rmtree(bundle)  # CI-owned build output only.
    package.build_bundle(home, worker, bundle)
    driver = ROOT / 'target' / 'gui-deps' / 'sqlite-jdbc-3.54.1.0.jar'
    driver.parent.mkdir(parents=True, exist_ok=True)
    data = urllib.request.urlopen(SQLITE_URL, timeout=120).read()
    if hashlib.sha256(data).hexdigest() != SQLITE_SHA:
        raise RuntimeError('SQLite JDBC checksum mismatch')
    driver.write_bytes(data)
    java = bundle / 'runtime' / 'bin' / ('java.exe' if os.name == 'nt' else 'java')
    write('environment.json', {
        'DB_WORKBENCH_JAVA': str(java.resolve()),
        'DB_WORKBENCH_WORKER': str((bundle / 'worker' / 'jdbc-worker.jar').resolve()),
        'DB_WORKBENCH_TEST_SQLITE_JAR': str(driver.resolve()),
        'DB_WORKBENCH_TEST_CALLABLE_JAR': str((JDBC/'target/test-fixtures/jdbc-fixtures.jar').resolve()),
    })
    write('provenance.json', {
        'platform': platform.platform(), 'machine': platform.machine(),
        'jdbc_commit': subprocess.check_output(['git', '-C', str(JDBC), 'rev-parse', 'HEAD'], text=True).strip(),
        'workbench_commit': subprocess.check_output(['git', '-C', str(ROOT), 'rev-parse', 'HEAD'], text=True).strip(),
        'sqlite_url': SQLITE_URL, 'sqlite_sha256': SQLITE_SHA,
        'runtime': json.loads((bundle / 'manifest.json').read_text()),
        'scope': 'Actual native GPUI window, explicit input-frame boundaries, SQLite JDBC. No OS IME or physical-click certification.',
    })


def build():
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    command = ['cargo', '+1.100.0', 'test', '--locked', '-p', 'db-gpui', '--features', 'ui-integration-tests', '--test', 'native_workflow', '--no-run', '--message-format=json']
    if os.environ.get("DB_WORKBENCH_GUI_RELEASE") == "1":
        command.insert(3, "--release")
    process = subprocess.run(command, cwd=ROOT, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    (EVIDENCE / 'build.jsonl').write_text(process.stdout, encoding='utf-8')
    (EVIDENCE / 'build.stderr.log').write_text(process.stderr, encoding='utf-8')
    print(process.stderr, flush=True)
    executable = None
    for line in process.stdout.splitlines():
        try:
            item = json.loads(line)
        except json.JSONDecodeError:
            continue
        if item.get('reason') == 'compiler-message':
            print(item['message'].get('rendered', ''), flush=True)
        if item.get('reason') == 'compiler-artifact' and item.get('target', {}).get('name') == 'native_workflow':
            executable = item.get('executable') or executable
    if process.returncode or not executable:
        write('result.json', {'status': 'FAIL', 'stage': 'build', 'returncode': process.returncode, 'classification': 'Build failure; inspect compiler logs, not a GUI success.'})
        raise SystemExit(process.returncode or 1)
    environment = json.loads(STATE.read_text()) if STATE.exists() else {}
    environment['executable'] = executable
    write('environment.json', environment)


def run():
    config = json.loads(STATE.read_text())
    executable = config.pop('executable')
    environment = {name: value for name, value in os.environ.items() if not name.startswith('JDBC_TEST_')}
    environment.update(config)
    # No inherited profile/credential/runtime overrides from another workspace.
    environment.pop('DB_WORKBENCH_STATE_DIR', None)
    started = time.monotonic()
    logfile = EVIDENCE / 'native.log'
    try:
        with logfile.open('w', encoding='utf-8') as log:
            result = subprocess.run([executable], cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT, timeout=540)
        output = logfile.read_text(encoding='utf-8', errors='replace')
        print(output, flush=True)
        passed = result.returncode == 0 and 'PASS native workflow suite;' in output
        for line in output.splitlines():
            if 'isolated evidence: ' in line or 'state retained at ' in line:
                path = Path(line.split('isolated evidence: ', 1)[-1].split('state retained at ', 1)[-1])
                if path.is_dir() and path.name.startswith('db-workbench-native-e2e-'):
                    shutil.copytree(path, EVIDENCE / 'fixture-workspace', dirs_exist_ok=True)
        write('result.json', {'status': 'PASS' if passed else 'FAIL', 'stage': 'native-window', 'returncode': result.returncode, 'seconds': round(time.monotonic() - started, 2), 'classification': 'All explicit suite markers observed.' if passed else 'Investigate native.log: distinguish window/GPU/session initialization from application assertions. Failure is not skipped.'})
        raise SystemExit(0 if passed else (result.returncode or 1))
    except subprocess.TimeoutExpired:
        print(logfile.read_text(encoding='utf-8', errors='replace'), flush=True)
        write('result.json', {'status': 'FAIL', 'stage': 'native-window', 'classification': 'Native process timed out; inspect last completed stage and runner desktop/GPU availability.'})
        raise SystemExit(1)


if __name__ == '__main__':
    # Rust's redirected output is UTF-8, including Korean/emoji fixture checks.
    sys.stdout.reconfigure(encoding='utf-8')
    sys.stderr.reconfigure(encoding='utf-8')
    try:
        {'prepare': prepare, 'build': build, 'run': run}[sys.argv[1]]()
    except Exception as error:
        write('result.json', {'status': 'FAIL', 'stage': sys.argv[1], 'classification': type(error).__name__, 'error': str(error)})
        raise
