"""Actual macOS codesign/ZIP regression with the native CI private umask."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from package_app import archive_app, package
from verify_app import verify_shared_permissions


@unittest.skipUnless(sys.platform == 'darwin', 'macOS signing regression')
class MacSigningPermissions(unittest.TestCase):
    def test_private_parent_umask_does_not_restrict_signed_archive(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / 'probe'
            # Copy bytes only: system binaries have protected filesystem flags.
            shutil.copyfile('/usr/bin/true', binary)
            binary.chmod(0o755)
            runtime = root / 'runtime'
            (runtime / 'licenses').mkdir(parents=True)
            (runtime / 'manifest.json').write_text(json.dumps({
                'release_eligible_runtime': True, 'target': 'macos-aarch64'}))
            previous = os.umask(0o077)
            try:
                # Fixture binary architecture/attributions are outside this test;
                # package staging, real codesign, archive and permissions are real.
                with patch('package_app.validate_binary'), patch('package_app.collect'):
                    app = package(binary, runtime, root / 'output')
                signature = app / 'Contents/_CodeSignature/CodeResources'
                self.assertEqual(signature.stat().st_mode & 0o777, 0o644)
                verify_shared_permissions(app)
                private = root / 'private-after-signing'
                private.write_text('private fixture')
                self.assertEqual(private.stat().st_mode & 0o777, 0o600)
                archive = archive_app(app, 'macos-aarch64')
                extracted = root / 'extracted'
                with zipfile.ZipFile(archive) as z:
                    z.extractall(extracted)
                    for entry in z.infolist():
                        (extracted / entry.filename).chmod((entry.external_attr >> 16) & 0o777)
                installed = extracted / app.name
                verify_shared_permissions(installed)
                subprocess.run(['codesign', '--verify', '--deep', '--strict', str(installed)], check=True)
                (installed / 'Contents/_CodeSignature/CodeResources').chmod(0o600)
                with self.assertRaisesRegex(RuntimeError, r'Contents/_CodeSignature/CodeResources.*0600'):
                    verify_shared_permissions(installed)
            finally:
                os.umask(previous)


if __name__ == '__main__':
    unittest.main()
