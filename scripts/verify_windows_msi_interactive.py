"""Verify full MSI UI on an isolated Windows runner, using real Win32 controls.

No quiet/reduced UI flags are used. Finish must remain visible until dismissed.
The payload may be frozen release bytes for an installer-only trial, which is
explicitly recorded separately from the new MSI product version.
"""
import argparse
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from verify_windows_msi import msiexec, verify_payload
from windows_msi import product_code


def wizard(msi, evidence, cancel=False):
    user = ctypes.windll.user32
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.IsWindowEnabled.argtypes = [wintypes.HWND]
    user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    user.EnumWindows.argtypes = [callback, wintypes.LPARAM]
    user.EnumChildWindows.argtypes = [wintypes.HWND, callback, wintypes.LPARAM]
    evidence.mkdir(parents=True, exist_ok=True)
    process = subprocess.Popen(["msiexec.exe", "/i", str(msi), "/norestart", "/L*v", str(evidence / "install.log")])
    transcript = []
    deadline = time.monotonic() + 300
    cancelled = False
    confirmed = False
    finished = False
    last = None

    def text(handle, class_name=False):
        value = ctypes.create_unicode_buffer(4096)
        function = user.GetClassNameW if class_name else user.GetWindowTextW
        function(handle, value, len(value))
        return value.value

    def snapshot():
        windows = []
        @callback
        def visit(handle, _):
            if user.IsWindowVisible(handle) and "DB Workbench" in text(handle):
                controls = []
                @callback
                def child(control, _):
                    if user.IsWindowVisible(control):
                        controls.append({"handle": control, "class": text(control, True),
                                         "text": text(control), "enabled": bool(user.IsWindowEnabled(control))})
                    return True
                user.EnumChildWindows(handle, child, 0)
                windows.append({"handle": handle, "title": text(handle), "controls": controls})
            return True
        user.EnumWindows(visit, 0)
        return windows

    def click(control):
        if not user.PostMessageW(control["handle"], 0x00F5, 0, 0):
            raise RuntimeError("Failed to activate installer button")

    try:
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError(f"Installer exited before a visible Finish page: {process.returncode}")
            windows = snapshot()
            signature = json.dumps(windows)
            if signature != last:
                transcript.append(windows)
                last = signature
            controls = [control for window in windows for control in window["controls"]]
            buttons = {control["text"].replace("&", "").strip(" >"): control for control in controls
                       if control["class"] == "Button" and control["enabled"]}
            body = "\n".join(control["text"] for control in controls)
            if "Finish" in buttons:
                expected = "interrupted" if cancel else "completed"
                if expected not in body.lower():
                    raise RuntimeError(f"Unexpected Finish outcome: {body}")
                # This is the regression assertion: successful setup cannot silently vanish.
                time.sleep(3)
                if process.poll() is not None or not user.IsWindowVisible(buttons["Finish"]["handle"]):
                    raise RuntimeError("Finish page vanished without user dismissal")
                (evidence / "finish.txt").write_text(body, encoding="utf-8")
                click(buttons["Finish"])
                finished = True
                break
            if cancel:
                if not cancelled and "Cancel" in buttons:
                    click(buttons["Cancel"])
                    cancelled = True
                elif cancelled and not confirmed and "Yes" in buttons:
                    click(buttons["Yes"])
                    confirmed = True
            elif "Install" in buttons:
                click(buttons["Install"])
            elif "Next" in buttons:
                if "License" in body or "license agreement" in body.lower():
                    raise RuntimeError("Unexpected license acceptance page")
                click(buttons["Next"])
            elif "error" in body.lower() and "Finish" not in buttons:
                raise RuntimeError(f"Installer error: {body}")
            time.sleep(0.5)
        if not finished:
            raise RuntimeError("Timed out waiting for interactive Finish")
        code = process.wait(timeout=60)
        if code != (1602 if cancel else 0):
            raise RuntimeError(f"Unexpected installer exit code: {code}")
        return {"ui": "full", "finish_visible_until_dismissed": "pass", "return_code": code,
                "cancel_confirmation": confirmed if cancel else None}
    finally:
        (evidence / "windows.json").write_text(json.dumps(transcript, ensure_ascii=False, indent=2), encoding="utf-8")
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=15)


def verify(msi, app, evidence, version, previous=None, previous_version=None):
    if os.name != "nt" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Interactive installer mutation requires an isolated GitHub-hosted Windows VM")
    installed = Path(os.environ["ProgramW6432"]) / "DB Workbench"
    shortcut = Path(os.environ["ProgramData"]) / "Microsoft/Windows/Start Menu/Programs/DB Workbench.lnk"
    if installed.exists() or shortcut.exists():
        raise RuntimeError("Refusing to touch an existing installation")
    expected = (app / "app-manifest.json").read_bytes()
    report = {"msi_trial_version": version, "payload_version": json.loads(expected)["version"],
              "source_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
              "msi_sha256": hashlib.sha256(msi.read_bytes()).hexdigest()}
    evidence.mkdir(parents=True, exist_ok=True)
    report["cancel"] = wizard(msi, evidence / "cancel", cancel=True)
    if installed.exists() or shortcut.exists():
        raise RuntimeError("Cancelled installation left program files")
    report["install"] = wizard(msi, evidence / "install")
    verify_payload(installed, shortcut, expected)
    msiexec("/x", product_code(version), evidence / "uninstall.log")
    if installed.exists() or shortcut.exists():
        raise RuntimeError("Uninstall left program files")
    if previous:
        msiexec("/i", previous, evidence / "previous-install.log")
        previous_manifest = (installed / "app-manifest.json").read_bytes()
        if json.loads(previous_manifest)["version"] != previous_version:
            raise ValueError("Installed upgrade baseline is not the declared release")
        verify_payload(installed, shortcut, previous_manifest)
        report["upgrade"] = wizard(msi, evidence / "upgrade")
        verify_payload(installed, shortcut, expected)
        installer = ctypes.windll.msi
        installer.MsiQueryProductStateW.argtypes = [wintypes.LPCWSTR]
        if installer.MsiQueryProductStateW(product_code(previous_version)) != -1:
            raise RuntimeError("Previous product remains registered after major upgrade")
        report["previous_msi_sha256"] = hashlib.sha256(previous.read_bytes()).hexdigest()
        report["previous_version"] = previous_version
        msiexec("/x", product_code(version), evidence / "uninstall-upgrade.log")
    if installed.exists() or shortcut.exists():
        raise RuntimeError("Final uninstall left program files")
    report["payload_shortcut_java_and_uninstall"] = "pass"
    (evidence / "interactive.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("msi", type=Path)
    parser.add_argument("app", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--version")
    parser.add_argument("--previous-msi", type=Path)
    parser.add_argument("--previous-version")
    args = parser.parse_args()
    verify(args.msi.resolve(), args.app.resolve(), args.evidence.resolve(), args.version or json.loads((args.app / "app-manifest.json").read_text())["version"],
           args.previous_msi.resolve() if args.previous_msi else None, args.previous_version)
