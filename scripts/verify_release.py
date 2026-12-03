#!/usr/bin/env python3
"""Match both native ZIP inventories to the release and its library pin."""
import argparse
import hashlib
import json
from pathlib import Path
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
LAYOUT = {
    'macos-aarch64': ('app-manifest.json', 'DB Workbench.app/'),
    'windows-x86_64': ('DBWorkbench/app-manifest.json', 'DBWorkbench/'),
}


def verify(archives, tag, commit):
    with (ROOT / 'Cargo.toml').open('rb') as source:
        workspace = tomllib.load(source)['workspace']
    version = workspace['package']['version']
    if tag != f'v{version}':
        raise ValueError('Release tag differs from Cargo version')
    runtime = workspace['dependencies']['jdbc-for-rust']['rev']
    targets = set()
    for path in archives:
        with zipfile.ZipFile(path) as bundle:
            files = [entry for entry in bundle.infolist() if not entry.is_dir()]
            (meta,) = [e for e in files if Path(e.filename).name == 'app-manifest.json']
            if meta.file_size > 4 * 1024 * 1024:
                raise ValueError('Manifest exceeds its size limit')
            manifest = json.loads(bundle.read(meta))
            target = manifest['target']
            if (target not in LAYOUT or target in targets or manifest['version'] != version
                    or manifest['source_commit'] != commit or manifest['runtime_source_commit'] != runtime
                    or manifest['product'] != 'DB Workbench' or manifest['schema_version'] != 2):
                raise ValueError(f'{path.name} does not match the tagged application and runtime')
            targets.add(target)
            expected_meta, prefix = LAYOUT[target]
            if meta.filename != expected_meta:
                raise ValueError('Unexpected manifest location')
            inventory = {}
            for entry in files:
                if entry == meta:
                    continue
                relative = entry.filename.removeprefix(prefix)
                if relative == entry.filename or relative in inventory or '..' in relative.split('/'):
                    raise ValueError('Unexpected or duplicate archive member')
                with bundle.open(entry) as stream:
                    inventory[relative] = hashlib.file_digest(stream, 'sha256').hexdigest()
            if manifest['files_sha256'] != inventory:
                raise ValueError(f'{path.name} differs from its native file inventory')
    if targets != set(LAYOUT):
        raise ValueError('Both native release targets are required')


def verify_installer(msi, report_path, tag, commit):
    report = json.loads(report_path.read_text(encoding='utf-8'))
    workspace = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']
    with msi.open('rb') as stream:
        if stream.read(8) != bytes.fromhex('d0cf11e0a1b11ae1'):
            raise ValueError('Unexpected Windows Installer file format')
        stream.seek(0)
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    expected = {
        'sha256': digest, 'version': tag.removeprefix('v'), 'source_commit': commit,
        'runtime_source_commit': workspace['dependencies']['jdbc-for-rust']['rev'],
        'msi_product_version': workspace['metadata']['windows-installer']['product-version'],
        'install': 'pass', 'upgrade': 'pass', 'uninstall': 'pass', 'payload_and_shortcut': 'pass',
    }
    if any(report.get(key) != value for key, value in expected.items()):
        raise ValueError('Windows Installer differs from its native installation evidence')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tag', required=True)
    parser.add_argument('--commit', required=True)
    parser.add_argument('--msi', type=Path)
    parser.add_argument('--installer-report', type=Path)
    parser.add_argument('archives', type=Path, nargs='+')
    args = parser.parse_args()
    verify(args.archives, args.tag, args.commit)
    if args.msi or args.installer_report:
        if not args.msi or not args.installer_report:
            parser.error('--msi and --installer-report must be supplied together')
        verify_installer(args.msi, args.installer_report, args.tag, args.commit)
