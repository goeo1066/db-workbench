"""Exercise an unsigned MSI and a major upgrade on a disposable Windows runner."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib

from package_app import hashes
from windows_msi import ROOT, compile_msi, product_code


def msiexec(operation, package, log):
    result = subprocess.run(["msiexec.exe", operation, str(package), "/qn", "/norestart",
                             "/L*v", str(log)], timeout=300)
    if result.returncode:
        raise RuntimeError(f"Windows Installer returned {result.returncode}. See {log}.")


def verify_payload(installed, shortcut, expected):
    manifest = installed / "app-manifest.json"
    if manifest.read_bytes() != expected:
        raise ValueError("The installed application manifest differs from the verified payload")
    metadata = json.loads(expected)
    if hashes(installed) != metadata["files_sha256"]:
        raise ValueError("Installed files do not match the verified portable package")
    output = subprocess.check_output([installed / "db-workbench.exe", "--version"], text=True)
    if output.strip() != "DB Workbench " + metadata["version"] or not shortcut.is_file():
        raise ValueError("Installed version or Start menu shortcut is incorrect")
    # Run Java by absolute path to check real installed DLL lookup in Program Files.
    subprocess.run([installed / "runtime/bin/java.exe", "-version"], check=True, timeout=20)


def verify(msi, app, evidence):
    if not (os.name == "nt" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"):
        raise RuntimeError("Installer mutation tests require an isolated GitHub-hosted Windows VM")
    installed = Path(os.environ["ProgramW6432"]) / "DB Workbench"
    shortcut = Path(os.environ["ProgramData"]) / "Microsoft/Windows/Start Menu/Programs/DB Workbench.lnk"
    if installed.exists() or shortcut.exists():
        raise RuntimeError("An existing installation would interfere with this test")

    expected = (app / "app-manifest.json").read_bytes()
    metadata = json.loads(expected)
    version = metadata["version"]
    evidence.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="workbench-msi-test-") as temporary:
        scratch = Path(temporary)
        previous = scratch / "previous"
        previous.mkdir()
        (previous / "obsolete-file.txt").write_text("Synthetic previous installer")
        old_msi = scratch / "previous.msi"
        previous_version = "integration-test-predecessor"
        compile_msi(previous, old_msi, "0.0.1", previous_version)

        msiexec("/i", msi, evidence / "install.log")
        verify_payload(installed, shortcut, expected)
        msiexec("/x", product_code(version), evidence / "uninstall.log")
        if installed.exists() or shortcut.exists():
            raise ValueError("Fresh uninstall left application files or its shortcut")

        msiexec("/i", old_msi, evidence / "install-previous.log")
        if not (installed / "obsolete-file.txt").exists():
            raise ValueError("Previous-version fixture was not installed")
        msiexec("/i", msi, evidence / "upgrade.log")
        verify_payload(installed, shortcut, expected)
        if (installed / "obsolete-file.txt").exists():
            raise ValueError("Major upgrade left an obsolete program file")
        msiexec("/x", product_code(version), evidence / "uninstall-upgrade.log")
        if installed.exists() or shortcut.exists():
            raise ValueError("Uninstall following upgrade left application files or its shortcut")

    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
    with msi.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    report = {
        "version": version,
        "source_commit": metadata["source_commit"],
        "runtime_source_commit": metadata["runtime_source_commit"],
        "msi_product_version": workspace["metadata"]["windows-installer"]["product-version"],
        "sha256": digest,
        "install": "pass",
        "upgrade": "pass",
        "uninstall": "pass",
        "payload_and_shortcut": "pass",
    }
    (evidence / "installer.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("msi", type=Path)
    parser.add_argument("app", type=Path)
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    verify(args.msi.resolve(), args.app.resolve(), args.evidence.resolve())
