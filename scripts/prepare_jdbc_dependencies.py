#!/usr/bin/env python3
"""Populate checksum-verified dependency caches before the frozen JDBC build.

Google's documented Central mirror reduces requests to shared Central egress:
https://docs.cloud.google.com/docs/buildpacks/java#google_cloud_hosted_maven_central_mirror
No library source or dependency version is changed.
"""
import argparse
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime
import hashlib
import os
from pathlib import Path
import tempfile
import time
import urllib.error
import urllib.request

CENTRAL = "https://repo.maven.apache.org/maven2/"
MIRROR = "https://maven-central.storage-download.googleapis.com/maven2/"
# Match the application's frozen library eb147d5 dependency checksums.
GSON = ("com/google/code/gson/gson/2.15.0/gson-2.15.0.jar", "96d3dd843dc2911de01cdabcd50064cb9e860353102a0a78c96fd833d396fc7d")
POSTGRES = ("org/postgresql/postgresql/42.7.15/postgresql-42.7.15.jar", "9776fca62dfc84f312d5c1aff9791f6f3cf56d518a8eca4a3a8dca7a95ef8881")
SQLITE = ("org/xerial/sqlite-jdbc/3.54.1.0/sqlite-jdbc-3.54.1.0.jar", "f8dce420a6016278497f4f0560f65602b9db858de141b541cf91a4644ebe4639")
ORACLE = ("com/oracle/database/jdbc/ojdbc17/23.26.4.0.0/ojdbc17-23.26.4.0.0.jar", "2ba32dbf0a3a51f5690416c1225f26a5f9c190589bf9a23c8c1b54b9aaef167e")


def retry_delay(error, attempt):
    delay = 2 ** attempt
    header = error.headers.get("Retry-After") if error.headers else None
    if header:
        try:
            delay = float(header)
        except ValueError:
            try:
                value = parsedate_to_datetime(header)
                if value.tzinfo is None:
                    value = value.replace(tzinfo=timezone.utc)
                delay = (value - datetime.now(timezone.utc)).total_seconds()
            except (ValueError, TypeError, OverflowError):
                pass
    return max(0, min(delay, 30))


def fetch(artifact, destination):
    path, checksum = artifact
    destination = Path(destination)
    if destination.exists():
        if hashlib.sha256(destination.read_bytes()).hexdigest() != checksum:
            raise ValueError(f"Cached checksum mismatch: {destination.name}")
        return destination
    # At most five requests total; permission and integrity failures fail closed.
    for attempt in range(5):
        origin = MIRROR if attempt % 2 == 0 else CENTRAL
        try:
            with urllib.request.urlopen(origin + path, timeout=60) as response:
                data = response.read(256 * 1024 * 1024 + 1)
            if len(data) > 256 * 1024 * 1024 or hashlib.sha256(data).hexdigest() != checksum:
                raise ValueError(f"Dependency checksum mismatch: {Path(path).name}")
            destination.parent.mkdir(parents=True, exist_ok=True)
            temporary = None
            try:
                with tempfile.NamedTemporaryFile(dir=destination.parent, delete=False) as output:
                    temporary = Path(output.name)
                    output.write(data)
                os.replace(temporary, destination)
            finally:
                if temporary is not None:
                    temporary.unlink(missing_ok=True)
            print(f"Verified {destination.name} sha256={checksum}", flush=True)
            return destination
        except urllib.error.HTTPError as error:
            mirror_miss = origin == MIRROR and error.code == 404
            if not (mirror_miss or error.code == 429 or 500 <= error.code <= 599) or attempt == 4:
                raise
            delay = retry_delay(error, attempt)
            print(f"Dependency HTTP {error.code}; waiting {delay:g}s before bounded retry", flush=True)
            time.sleep(delay)
    raise AssertionError("unreachable")


def prepare(library, scope):
    library = Path(library)
    fetch(GSON, library / "target/worker/lib" / Path(GSON[0]).name)
    if scope == "native":
        for artifact in (POSTGRES, SQLITE):
            fetch(artifact, library / "target/drivers" / Path(artifact[0]).name)
    elif scope == "oracle":
        fetch(ORACLE, library / "target/drivers" / Path(ORACLE[0]).name)
    else:
        raise ValueError("Unknown dependency scope")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--library-repo", type=Path, required=True)
    parser.add_argument("--scope", choices=("oracle", "native"), required=True)
    args = parser.parse_args()
    prepare(args.library_repo.resolve(), args.scope)
