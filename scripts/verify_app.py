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
from package_app import hashes, manifest_path, validate_binary


def verify_shared_permissions(app):
    for path in [app, *app.rglob('*')]:
        if path.is_symlink():
            continue
        required = 0o005 if path.is_dir() else 0o004
        mode = path.stat().st_mode & 0o7777
        if mode & required != required:
            raise RuntimeError(f'Installed Mac application contains an owner-only resource: '
                               f'{path.relative_to(app)} (mode {mode:04o}, required bits {required:04o})')


def verify(app, library_repo, environment=None):
    app, library_repo = Path(app).resolve(), Path(library_repo).resolve()
    metadata = manifest_path(app)
    if not metadata.exists() and app.suffix == '.app':
        metadata = app / 'app-manifest.json'
    manifest = json.loads(metadata.read_text(encoding='utf-8'))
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
    if output.strip() != f"DB Workbench {manifest['version']}":
        raise RuntimeError('Packaged executable version differs from the application manifest')
    inventory = json.loads((resources / 'licenses' / 'rust-components' / 'index.json').read_text())
    if not inventory['dependencies']:
        raise RuntimeError('Missing native dependency attribution')
    if app.suffix == '.app':
        if manifest['schema_version'] >= 2:
            verify_shared_permissions(app)
            subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)
        with (app / 'Contents' / 'Info.plist').open('rb') as f: plist = plistlib.load(f)
        if plist['CFBundleExecutable'] != executable.name or plist['CFBundlePackageType'] != 'APPL':
            raise RuntimeError('Info.plist executable/package type mismatch')
        icon = resources / plist['CFBundleIconFile']
        raw = icon.read_bytes()
        if raw[:4] != b'icns' or len(raw) != int.from_bytes(raw[4:8], 'big'):
            raise RuntimeError('Packaged macOS icon is invalid')
    elif os.name == 'nt':
        import ctypes
        from ctypes import wintypes
        extract = ctypes.windll.shell32.ExtractIconExW
        extract.argtypes = [wintypes.LPCWSTR, ctypes.c_int, ctypes.POINTER(wintypes.HICON),
                            ctypes.POINTER(wintypes.HICON), wintypes.UINT]
        extract.restype = wintypes.UINT
        if not 1 <= extract(str(executable), -1, None, None, 0) < 256:
            raise RuntimeError('Packaged Windows executable has no icon group')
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
        if app.suffix == '.app':
            for directory in isolated.rglob('*'):
                if directory.is_dir():
                    shutil.copymode(resources / directory.relative_to(isolated), directory)
        shutil.copy2(resources/'manifest.json',isolated/'manifest.json')
        runtime_result = verify_runtime(isolated,environment)
    return {'native_version_command': output.strip(), 'app_layout': 'pass', 'native_app_icon': 'pass', 'app_inventory': 'pass', 'runtime': runtime_result, 'native_gui_launch': 'not_run', 'ime_and_interaction': 'not_run', 'clean_machine_install': 'not_run', 'signing': manifest['signing']}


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
