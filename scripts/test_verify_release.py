import hashlib
import json
from pathlib import Path
import tempfile
import tomllib
import unittest
import zipfile
from verify_release import LAYOUT, ROOT, verify, verify_installer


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

    def test_installer_requires_matching_native_validation(self):
        msi = self.directory / 'workbench.msi'
        msi.write_bytes(bytes.fromhex('d0cf11e0a1b11ae1') + b'synthetic installer fixture')
        report = self.directory / 'installer.json'
        record = {
            'version': self.version,
            'source_commit': self.commit,
            'runtime_source_commit': self.workspace['dependencies']['jdbc-for-rust']['rev'],
            'msi_product_version': self.workspace['metadata']['windows-installer']['product-version'],
            'sha256': hashlib.sha256(msi.read_bytes()).hexdigest(),
            'install': 'pass', 'upgrade': 'pass', 'uninstall': 'pass', 'payload_and_shortcut': 'pass',
        }
        tag = 'v' + self.version
        report.write_text(json.dumps(record))
        verify_installer(msi, report, tag, self.commit)
        for key, value in [('source_commit', 'b' * 40), ('sha256', '0' * 64), ('upgrade', 'fail')]:
            with self.subTest(key=key):
                report.write_text(json.dumps({**record, key: value}))
                with self.assertRaises(ValueError):
                    verify_installer(msi, report, tag, self.commit)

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
