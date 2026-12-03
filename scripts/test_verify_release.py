import hashlib
import json
from pathlib import Path
import tempfile
import tomllib
import unittest
import zipfile
from verify_release import LAYOUT, ROOT, verify


class ReleaseInventoryTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)
        self.workspace = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']
        self.version = self.workspace['package']['version']
        self.commit = 'a' * 40
        self.paths = [self.archive(target) for target in LAYOUT]

    def archive(self, target, *, content=b'native-fixture', commit=None):
        meta, prefix = LAYOUT[target]
        manifest = {'schema_version': 2, 'product': 'DB Workbench', 'version': self.version,
                    'source_commit': commit or self.commit, 'target': target,
                    'runtime_source_commit': self.workspace['dependencies']['jdbc-for-rust']['rev'],
                    'files_sha256': {'binary': hashlib.sha256(b'native-fixture').hexdigest()}}
        path = self.directory / (target + '.zip')
        with zipfile.ZipFile(path, 'w') as archive:
            archive.writestr(meta, json.dumps(manifest))
            archive.writestr(prefix + 'binary', content)
        return path

    def test_both_layouts(self):
        verify(self.paths, 'v' + self.version, self.commit)

    def test_missing_platform(self):
        with self.assertRaises(ValueError):
            verify(self.paths[:1], 'v' + self.version, self.commit)

    def test_different_source(self):
        self.archive('windows-x86_64', commit='c' * 40)
        with self.assertRaises(ValueError):
            verify(self.paths, 'v' + self.version, self.commit)

    def test_changed_payload(self):
        self.archive('macos-aarch64', content=b'changed')
        with self.assertRaises(ValueError):
            verify(self.paths, 'v' + self.version, self.commit)
