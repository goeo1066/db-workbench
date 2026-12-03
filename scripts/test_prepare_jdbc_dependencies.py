import hashlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError
import prepare_jdbc_dependencies as dependencies


class VerifiedDownloads(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.target = Path(self.directory.name) / "artifact.jar"
        self.data = b"verified artifact"
        self.artifact = ("group/artifact.jar", hashlib.sha256(self.data).hexdigest())

    def test_429_wait_then_verified_fallback_and_cached_reuse(self):
        error = HTTPError("url", 429, "throttle", {"Retry-After": "900"}, None)
        with patch.object(dependencies.urllib.request, "urlopen", side_effect=[error, io.BytesIO(self.data)]) as request, patch.object(dependencies.time, "sleep") as sleep:
            dependencies.fetch(self.artifact, self.target)
            dependencies.fetch(self.artifact, self.target)
            self.assertEqual(request.call_count, 2)
            sleep.assert_called_once_with(30)
            self.assertTrue(request.call_args_list[0].args[0].startswith(dependencies.MIRROR))
            self.assertTrue(request.call_args_list[1].args[0].startswith(dependencies.CENTRAL))
        self.assertEqual(self.target.read_bytes(), self.data)

    def test_bad_download_and_bad_cache_never_retry(self):
        with patch.object(dependencies.urllib.request, "urlopen", return_value=io.BytesIO(b"wrong")) as request:
            with self.assertRaises(ValueError):
                dependencies.fetch(self.artifact, self.target)
            self.assertEqual(request.call_count, 1)
            self.assertFalse(self.target.exists())
        self.target.write_bytes(b"wrong cached")
        with patch.object(dependencies.urllib.request, "urlopen") as request:
            with self.assertRaises(ValueError):
                dependencies.fetch(self.artifact, self.target)
            request.assert_not_called()

    def test_permissions_fail_immediately_and_throttle_is_bounded(self):
        for code, expected in [(403, 1), (429, 5), (503, 5)]:
            error = HTTPError("url", code, "failure", {}, None)
            with patch.object(dependencies.urllib.request, "urlopen", side_effect=error) as request, patch.object(dependencies.time, "sleep"):
                with self.assertRaises(HTTPError):
                    dependencies.fetch(self.artifact, self.target)
                self.assertEqual(request.call_count, expected)

    def test_mirror_lag_falls_back_without_accepting_unverified_bytes(self):
        error = HTTPError("url", 404, "not mirrored yet", {}, None)
        with patch.object(dependencies.urllib.request, "urlopen", side_effect=[error, io.BytesIO(self.data)]), patch.object(dependencies.time, "sleep"):
            dependencies.fetch(self.artifact, self.target)
        self.assertEqual(self.target.read_bytes(), self.data)


if __name__ == "__main__":
    unittest.main()
