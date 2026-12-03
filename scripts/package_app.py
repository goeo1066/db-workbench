#!/usr/bin/env python3
"""Stage DB Workbench as a macOS .app or Windows portable directory."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import struct
import tomllib
import zipfile
from third_party import collect
import sys

ROOT = Path(__file__).resolve().parents[1]


def hashes(root):
    return {p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(root.rglob('*')) if p.is_file() and p != root / 'app-manifest.json'}


def manifest_path(app):
    return (app.parent if app.suffix == '.app' else app) / 'app-manifest.json'


def archive_app(app, target):
    output = app.parent / f'db-workbench-{target}.zip'
    with zipfile.ZipFile(output, 'x', compression=zipfile.ZIP_DEFLATED) as archive:
        for path in [app, *sorted(app.rglob('*'))]:
            archive.write(path, path.relative_to(app.parent))
        if app.suffix == '.app':
            archive.write(manifest_path(app), 'app-manifest.json')
    return output


def validate_binary(binary, target):
    with Path(binary).open('rb') as f:
        header = f.read(64)
        if target == 'macos-aarch64':
            if len(header) < 8 or header[:4] != b'\xcf\xfa\xed\xfe' or struct.unpack('<I', header[4:8])[0] != 0x0100000C:
                raise RuntimeError('Expected a native ARM64 Mach-O executable')
        elif target == 'windows-x86_64':
            if len(header) < 64 or header[:2] != b'MZ':
                raise RuntimeError('Expected a Windows PE executable')
            offset = struct.unpack('<I', header[60:64])[0]
            f.seek(offset)
            pe = f.read(6)
            if pe[:4] != b'PE\0\0' or len(pe) < 6 or struct.unpack('<H', pe[4:6])[0] != 0x8664:
                raise RuntimeError('Expected an AMD64 Windows executable')
        else:
            raise RuntimeError('Unsupported executable target')


def workspace_version():
    with (ROOT / 'Cargo.toml').open('rb') as manifest:
        return tomllib.load(manifest)['workspace']['package']['version']


def package(binary, runtime_bundle, output, version=None):
    version = version or workspace_version()
    if version != workspace_version():
        raise ValueError('Requested package version differs from Cargo workspace version')
    binary, runtime_bundle, output = (Path(x).resolve() for x in (binary, runtime_bundle, output))
    if output.exists(): raise RuntimeError('Output directory already exists; refusing to overwrite')
    if not binary.is_file(): raise RuntimeError('Build the native db-workbench binary first')
    runtime_manifest = json.loads((runtime_bundle / 'manifest.json').read_text())
    if not runtime_manifest.get('release_eligible_runtime'):
        raise RuntimeError('Client packages require a checksum-verified pinned runtime bundle')
    expected = 'macos-aarch64' if platform.system() == 'Darwin' else 'windows-x86_64' if os.name == 'nt' else None
    if not expected or runtime_manifest['target'] != expected:
        raise RuntimeError('Runtime bundle target does not match this packaging host')
    validate_binary(binary, expected)
    output.mkdir(parents=True)
    try:
        if platform.system() == 'Darwin':
            app = output / 'DB Workbench.app'
            executable = app / 'Contents' / 'MacOS' / 'db-workbench'
            resources = app / 'Contents' / 'Resources'
            executable.parent.mkdir(parents=True)
            shutil.copytree(runtime_bundle, resources)
            shutil.copy2(ROOT / 'assets' / 'app-icon.icns', resources / 'DBWorkbench.icns')
            plist = {'CFBundleIconFile': 'DBWorkbench.icns', 'CFBundleName': 'DB Workbench', 'CFBundleDisplayName': 'DB Workbench', 'CFBundleIdentifier': 'com.goeo.db-workbench', 'CFBundleExecutable': 'db-workbench', 'CFBundlePackageType': 'APPL', 'CFBundleShortVersionString': version.split('-')[0], 'CFBundleVersion': version.split('-')[0], 'LSMinimumSystemVersion': '15.0', 'NSHighResolutionCapable': True}
            with (app / 'Contents' / 'Info.plist').open('wb') as f: plistlib.dump(plist, f)
        else:
            app = output / 'DBWorkbench'
            resources = app
            shutil.copytree(runtime_bundle, resources)
            executable = app / 'db-workbench.exe'
        shutil.copy2(binary, executable)
        shutil.copy2(ROOT / 'LICENSE', resources / 'licenses' / 'db-workbench-MIT.txt')
        collect(ROOT, resources / 'licenses' / 'rust-components', expected)
        signing = 'unsigned developer artifact'
        if app.suffix == '.app':
            # A build user's private umask must not make installed program resources unreadable.
            app.chmod(0o755)
            for entry in app.rglob('*'):
                if entry.is_symlink():
                    continue
                entry.chmod(0o755 if entry.is_dir() or entry.stat().st_mode & 0o111 else 0o644)
            # codesign creates CodeResources after staging normalization. Keep only
            # that child on a public-resource umask; the parent retains its private umask.
            subprocess.run(['codesign', '--force', '--sign', '-', '--timestamp=none', str(app)], check=True, umask=0o022)
            subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)
            signing = 'ad hoc bundle signature; no Developer ID or notarization'
        # App additions are accounted for separately from the immutable runtime manifest.
        git = subprocess.run(['git','rev-parse','HEAD'], cwd=ROOT, capture_output=True, text=True)
        manifest = {'schema_version': 2, 'product': 'DB Workbench', 'version': version, 'target': expected, 'source_commit': git.stdout.strip() if git.returncode == 0 else None, 'runtime_source_commit': runtime_manifest.get('source_commit'), 'executable': executable.relative_to(app).as_posix(), 'resources': resources.relative_to(app).as_posix(), 'signing': signing, 'files_sha256': hashes(app)}
        manifest_path(app).write_text(json.dumps(manifest, indent=2)+'\n', encoding='utf-8')
    except BaseException:
        shutil.rmtree(output)
        raise
    return app


if __name__ == '__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--runtime-bundle', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    p.add_argument('--version', help='Assert the version declared in Cargo.toml')
    a=p.parse_args()
    print(package(a.binary,a.runtime_bundle,a.output,a.version))
