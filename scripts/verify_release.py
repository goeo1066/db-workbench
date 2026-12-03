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


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tag', required=True)
    parser.add_argument('--commit', required=True)
    parser.add_argument('archives', type=Path, nargs='+')
    args = parser.parse_args()
    verify(args.archives, args.tag, args.commit)
