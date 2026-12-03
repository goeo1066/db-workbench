#!/usr/bin/env python3
"""Downstream check invoked while jdbc-for-rust's isolated TLS database is alive."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
from package_app import archive_app, manifest_path, package
from verify_app import verify

ROOT=Path(__file__).resolve().parents[1]


def native_secret_check():
    command = ['cargo', 'test', '--locked', '-p', 'db-core', '--test', 'core', 'native_secret_round_trip', '--', '--ignored', '--exact']
    process = subprocess.Popen(command, cwd=ROOT, start_new_session=os.name != 'nt')
    try:
        code = process.wait(timeout=45)
        return {'status': 'pass' if code == 0 else 'fail', 'exit_code': code}
    except subprocess.TimeoutExpired:
        if os.name == 'nt':
            subprocess.run(['taskkill', '/PID', str(process.pid), '/T', '/F'], timeout=15, check=True)
        else:
            os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=10)
        return {'status': 'blocked', 'reason': 'Native credential store did not respond within 45 seconds'}

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--library-repo',type=Path,required=True)
    a=p.parse_args()
    library=a.library_repo.resolve()
    sys.path.insert(0,str(library/'scripts'))
    from package_runtime import host_target,safe_extract
    subprocess.run(['cargo','test','--locked','--workspace','--all-targets'],cwd=ROOT,check=True)
    subprocess.run(['cargo','test','--locked','-p','db-core','--test','postgres_actor','--','--ignored'],cwd=ROOT,check=True)
    secret_status=native_secret_check()
    evidence=ROOT/'target'/'platform-evidence'
    evidence.mkdir(parents=True,exist_ok=True)
    (evidence/'native-secret-store.json').write_text(json.dumps(secret_status,indent=2)+'\n')
    subprocess.run(['cargo','build','--locked','--release','-p','db-gpui'],cwd=ROOT,check=True)
    suffix='.exe' if os.name=='nt' else ''
    target=host_target()
    build_dir = ROOT / os.environ.get('CARGO_TARGET_DIR', 'target')
    app=package(build_dir/'release'/f'db-workbench{suffix}',library/'target'/'packages'/target,ROOT/'target'/'packages'/target)
    archive = archive_app(app, target)
    with tempfile.TemporaryDirectory(prefix='workbench-unpacked-') as unpacked:
        safe_extract(archive,unpacked)
        extracted = Path(unpacked) / app.name
        report = verify(extracted, library)
        manifest = json.loads(manifest_path(extracted).read_text(encoding='utf-8'))
        resources = extracted / manifest['resources']
        gui_runner = ROOT / 'crates/db-gpui/tests/support/ci_native.py'
        subprocess.run([sys.executable, str(gui_runner), 'build'], cwd=ROOT, check=True)
        gui_evidence = ROOT / 'target/gui-evidence'
        configuration = gui_evidence / 'environment.json'
        fixture = json.loads(configuration.read_text(encoding='utf-8'))['executable']
        configuration.write_text(json.dumps({
            'executable': fixture,
            'DB_WORKBENCH_JAVA': str(resources / 'runtime/bin' / ('java.exe' if os.name == 'nt' else 'java')),
            'DB_WORKBENCH_WORKER': str(resources / 'worker/jdbc-worker.jar'),
            'DB_WORKBENCH_TEST_SQLITE_JAR': os.environ['JDBC_TEST_SQLITE_JAR'],
            'DB_WORKBENCH_TEST_CALLABLE_JAR': str((library/'target/test-fixtures/jdbc-fixtures.jar').resolve()),
        }), encoding='utf-8')
        subprocess.run([sys.executable, str(gui_runner), 'run'], cwd=ROOT, check=True)
        actor_env = dict(os.environ,
            DB_WORKBENCH_JAVA=str(resources / 'runtime/bin' / ('java.exe' if os.name == 'nt' else 'java')),
            DB_WORKBENCH_WORKER=str(resources / 'worker/jdbc-worker.jar'),
            DB_WORKBENCH_TEST_SQLITE_JAR=os.environ['JDBC_TEST_SQLITE_JAR'])
        subprocess.run(['cargo', 'test', '--locked', '-p', 'db-core', '--test',
                        'table_data_native', '--', '--ignored', '--nocapture', '--test-threads=1'],
                       cwd=ROOT, env=actor_env, check=True, timeout=240)
        report['table_data_actors'] = {
            'status': 'pass', 'databases': ['SQLite', 'PostgreSQL'],
            'runtime': 'extracted package', 'manual_default': 'asserted',
            'checks': ['atomic batch', 'conflict', 'prior SQL preserved', 'Apply versus Commit observer']}
        report['native_sqlite_worksheet'] = json.loads((gui_evidence / 'result.json').read_text(encoding='utf-8'))
        worksheet_report = evidence / 'postgres-worksheet.json'
        subprocess.run([sys.executable, 'scripts/check_postgres_worksheet.py', '--runtime', str(resources),
                        '--executable', fixture, '--report', str(worksheet_report)], cwd=ROOT, check=True)
        report['native_postgres_worksheet'] = json.loads(worksheet_report.read_text(encoding='utf-8'))
    report['archive_extract']='pass'
    report['native_secret_store']=secret_status
    report_path=ROOT/'target'/'platform-evidence'/f'{target}.json'
    report_path.parent.mkdir(parents=True,exist_ok=True)
    report_path.write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(report,indent=2))
    if secret_status['status'] != 'pass':
        raise RuntimeError('Native credential-store gate did not pass; see native-secret-store.json. Packaging evidence was retained.')
