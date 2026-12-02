#!/usr/bin/env python3
"""Inspect app layout and verify its JDBC runtime separately from GUI acceptance."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
from package_app import hashes, validate_binary


def verify(app, library_repo, environment=None):
    app, library_repo = Path(app).resolve(), Path(library_repo).resolve()
    manifest = json.loads((app / 'app-manifest.json').read_text())
    if hashes(app) != manifest['files_sha256']:
        raise RuntimeError('App package has missing, changed, or unexpected files')
    executable = app / manifest['executable']
    resources = app / manifest['resources']
    if not executable.resolve().is_relative_to(app) or not resources.resolve().is_relative_to(app):
        raise RuntimeError('App manifest path traversal')
    if not executable.is_file(): raise RuntimeError('Native app executable missing')
    validate_binary(executable, manifest['target'])
    with tempfile.TemporaryDirectory(prefix='workbench-launch-') as empty_dir:
        output = subprocess.check_output([executable, '--version'], cwd=empty_dir, text=True, timeout=20)
    if not output.strip().startswith('DB Workbench '):
        raise RuntimeError('Packaged executable did not report its version')
    inventory = json.loads((resources / 'licenses' / 'rust-components' / 'index.json').read_text())
    if not inventory['dependencies']:
        raise RuntimeError('Missing native dependency attribution')
    if app.suffix == '.app':
        with (app / 'Contents' / 'Info.plist').open('rb') as f: plist = plistlib.load(f)
        if plist['CFBundleExecutable'] != executable.name or plist['CFBundlePackageType'] != 'APPL':
            raise RuntimeError('Info.plist executable/package type mismatch')
    sys.path.insert(0,str(library_repo / 'scripts'))
    from verify_bundle import verify as verify_runtime
    # The Windows resource root also holds the app executable and app manifest;
    # verify only the runtime files defined by the original immutable manifest.
    runtime_manifest = json.loads((resources / 'manifest.json').read_text())
    with tempfile.TemporaryDirectory(prefix='workbench-runtime-check-') as temporary:
        isolated = Path(temporary)
        for relative in runtime_manifest['files_sha256']:
            source = resources / relative
            destination = isolated / relative
            if not destination.resolve().is_relative_to(isolated.resolve()): raise RuntimeError('Manifest path traversal')
            destination.parent.mkdir(parents=True,exist_ok=True)
            shutil.copy2(source,destination)
        shutil.copy2(resources/'manifest.json',isolated/'manifest.json')
        runtime_result = verify_runtime(isolated,environment)
    return {'native_version_command': output.strip(), 'app_layout': 'pass', 'app_inventory': 'pass', 'runtime': runtime_result, 'native_gui_launch': 'not_run', 'ime_and_interaction': 'not_run', 'clean_machine_install': 'not_run', 'signing': manifest['signing']}


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('app',type=Path)
    p.add_argument('--library-repo',type=Path,required=True)
    p.add_argument('--report',type=Path)
    a=p.parse_args()
    r=verify(a.app,a.library_repo)
    if a.report:
        a.report.parent.mkdir(parents=True,exist_ok=True)
        a.report.write_text(json.dumps(r,indent=2)+'\n')
    print(json.dumps(r,indent=2))
