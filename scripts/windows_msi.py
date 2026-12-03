"""Build an x64 Windows Installer package from the verified portable payload."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import uuid
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
WIX_NS = "http://schemas.microsoft.com/wix/2006/wi"
UPGRADE_NAMESPACE = uuid.UUID("748e5751-4b27-4c84-9c92-d76d7ad52e40")


def product_code(version):
    return "{" + str(uuid.uuid5(UPGRADE_NAMESPACE, version)).upper() + "}"


def wix_tool(name):
    executable = shutil.which(name)
    if executable:
        return executable
    location = os.environ.get("WIX")
    if location and (Path(location) / "bin" / name).is_file():
        return str(Path(location) / "bin" / name)
    raise FileNotFoundError(f"{name} is required; install WiX Toolset 3.14")


def payload_fragment(app, destination):
    wix = ET.Element("Wix", xmlns=WIX_NS)
    fragment = ET.SubElement(wix, "Fragment")
    directories = {app: ET.SubElement(fragment, "DirectoryRef", Id="INSTALLDIR")}
    group = ET.SubElement(fragment, "ComponentGroup", Id="Payload")
    for path in sorted(app.rglob("*")):
        element_id = hashlib.sha256(path.relative_to(app).as_posix().encode()).hexdigest()[:32]
        parent = directories[path.parent]
        if path.is_dir():
            directories[path] = ET.SubElement(parent, "Directory", Id="D" + element_id, Name=path.name)
            continue
        component = ET.SubElement(parent, "Component", Id="C" + element_id, Guid="*", Win64="yes")
        file = ET.SubElement(component, "File", Id="F" + element_id, Name=path.name,
                             Source=str(path), KeyPath="yes")
        if path == app / "db-workbench.exe":
            ET.SubElement(file, "Shortcut", Id="WorkbenchShortcut", Name="DB Workbench",
                          Directory="ProgramMenuFolder", WorkingDirectory="INSTALLDIR", Advertise="yes")
        ET.SubElement(group, "ComponentRef", Id=component.get("Id"))
    ET.ElementTree(wix).write(destination, encoding="utf-8", xml_declaration=True)


def compile_msi(app, output, numeric_version, version):
    template = ROOT / "packaging/windows/product.wxs"
    with tempfile.TemporaryDirectory(prefix="workbench-wix-") as temporary:
        build = Path(temporary)
        source = build / "payload.wxs"
        payload_fragment(app, source)
        subprocess.run(
            [wix_tool("candle.exe"), "-nologo", "-arch", "x64", "-ext", "WixUIExtension",
             f"-dProductCode={product_code(version)}", f"-dMsiVersion={numeric_version}",
             f"-dIconPath={ROOT / 'assets/app-icon.ico'}", str(template), str(source)],
            cwd=build, check=True,
        )
        subprocess.run(
            [wix_tool("light.exe"), "-nologo", "-spdb", "-ext", "WixUIExtension", "-cultures:en-us", "-out", str(output),
             "product.wixobj", "payload.wixobj"], cwd=build, check=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, help="Staged DBWorkbench portable directory")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    app = args.app.resolve()
    output = args.output.resolve()
    if os.name != "nt" or output.exists():
        raise SystemExit("Use Windows and a new MSI output path.")
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
    version = workspace["package"]["version"]
    manifest = json.loads((app / "app-manifest.json").read_text(encoding="utf-8"))
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    if (manifest["target"] != "windows-x86_64" or manifest["version"] != version
            or manifest["source_commit"] != commit
            or manifest["runtime_source_commit"] != workspace["dependencies"]["jdbc-for-rust"]["rev"]):
        raise SystemExit("Windows payload does not match this checkout.")
    numeric_version = workspace["metadata"]["windows-installer"]["product-version"]
    compile_msi(app, output, numeric_version, version)


if __name__ == "__main__":
    main()
