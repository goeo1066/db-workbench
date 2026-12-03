import hashlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import fetch_msi_upgrade_baseline as baseline


class BaselineTests(unittest.TestCase):
    def version(self, value):
        return patch.object(baseline.tomllib, "loads", return_value={"workspace": {
            "metadata": {"windows-installer": {"product-version": value}}}})

    def test_current_alpha6_does_not_download_or_install_itself(self):
        with self.version("0.1.6"), patch.object(baseline.urllib.request, "urlopen") as download:
            self.assertFalse(baseline.fetch(Path("unused-alpha6.msi")))
            download.assert_not_called()

    def test_older_version_does_not_download_newer_baseline(self):
        with self.version("0.1.5"), patch.object(baseline.urllib.request, "urlopen") as download:
            self.assertFalse(baseline.fetch(Path("unused-alpha6.msi")))
            download.assert_not_called()

    def test_corrupt_download_is_not_saved_as_baseline(self):
        with tempfile.TemporaryDirectory() as temporary, self.version("0.1.7"), patch.object(baseline.urllib.request, "urlopen", return_value=io.BytesIO(b"not the public installer")):
            destination = Path(temporary) / "alpha6.msi"
            with self.assertRaises(ValueError):
                baseline.fetch(destination)
            self.assertFalse(destination.exists())

    def test_new_version_verifies_frozen_url_bytes_and_cached_reuse(self):
        data = b"synthetic installer fixture"
        digest = hashlib.sha256(data).hexdigest()
        with tempfile.TemporaryDirectory() as temporary, self.version("0.1.7"), patch.object(baseline, "SHA256", digest), patch.object(baseline.urllib.request, "urlopen", return_value=io.BytesIO(data)) as download:
            destination = Path(temporary) / "alpha6.msi"
            self.assertTrue(baseline.fetch(destination))
            self.assertTrue(baseline.fetch(destination))
            download.assert_called_once_with(baseline.URL, timeout=60)
            self.assertEqual(destination.read_bytes(), data)

    def test_hash_mismatch_fails_without_overwriting_or_redownloading(self):
        with tempfile.TemporaryDirectory() as temporary, self.version("0.1.7"), patch.object(baseline.urllib.request, "urlopen") as download:
            destination = Path(temporary) / "alpha6.msi"
            destination.write_bytes(b"wrong bytes")
            with self.assertRaises(ValueError):
                baseline.fetch(destination)
            download.assert_not_called()
            self.assertEqual(destination.read_bytes(), b"wrong bytes")


if __name__ == "__main__":
    unittest.main()
