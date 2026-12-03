"""Collect attribution and source information for the selected native app build."""
from collections import deque
import hashlib
import json
from pathlib import Path
import subprocess

TARGETS = {"macos-aarch64":"aarch64-apple-darwin","windows-x86_64":"x86_64-pc-windows-msvc"}


def collect(root, destination, target):
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version", "1",
         "--filter-platform", TARGETS[target]], cwd=root))
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    pending = deque(p["id"] for p in metadata["packages"] if p["name"] == "db-gpui")
    reached = set()
    while pending:
        identity = pending.popleft()
        if identity in reached:
            continue
        reached.add(identity)
        for dep in nodes[identity]["deps"]:
            if any(kind["kind"] != "dev" for kind in dep["dep_kinds"]):
                pending.append(dep["pkg"])
    papers = destination / "texts"
    papers.mkdir(parents=True)
    index = []
    for identity in sorted(reached, key=lambda i: (packages[i]["name"], packages[i]["version"])):
        package = packages[identity]
        source = Path(package["manifest_path"]).parent
        vendored = source.resolve().is_relative_to((Path(root) / "vendor").resolve())
        if not package.get("source") and not vendored:
            continue
        source_identity = package.get("source") or "vendored+" + source.resolve().relative_to(Path(root).resolve()).as_posix()
        paths = {p for p in source.iterdir() if p.name.upper().startswith(("LICEN", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE", "OFL"))}
        if vendored:
            paths.add(source / "PATCHES.md")
        if package.get("license_file"):
            paths.add(source / package["license_file"])
        # Include licenses for embedded asset collections or native libraries when shipped in the crate.
        for asset_dir in ("assets", "vendor", "licenses", "third_party"):
            folder = source / asset_dir
            if folder.is_dir():
                paths.update(p for p in folder.rglob("*") if p.name.upper().startswith(("LICEN","COPYING","NOTICE","COPYRIGHT","OFL")))
        refs = []
        for path in sorted(paths):
            if path.is_file() and path.resolve().is_relative_to(source.resolve()):
                payload=path.read_bytes()
                if not payload or len(payload)>4*1024*1024:
                    continue
                digest=hashlib.sha256(payload).hexdigest()
                (papers / (digest+".txt")).write_bytes(payload)
                refs.append({"source_path":path.relative_to(source).as_posix(),"file":"texts/"+digest+".txt"})
        index.append({"crate":package["name"],"version":package["version"],"license":package.get("license"),"source":source_identity,"repository":package.get("repository"),"authors":package.get("authors",[]),"notices":refs})
    (destination / "index.json").write_text(json.dumps({"target":target,"dependencies":index},indent=2)+"\n",encoding="utf-8")
    lines=["# Rust dependencies", "", "The following crates are used to build this native executable. Links identify the exact source version. The texts directory contains license and attribution files included in those source packages.", ""]
    for entry in index:
        registry=entry["source"].startswith("registry+")
        url=f"https://crates.io/crates/{entry['crate']}/{entry['version']}" if registry else entry["source"].removeprefix("git+").split("?")[0]+" / "+entry["version"]
        lines.extend([f"## {entry['crate']} {entry['version']}", "",f"{entry['license']} — {url}",""])
        for n in entry["notices"]:
            lines.append(f"- [{n['source_path']}]({n['file']})")
        lines.append("")
    (destination/"README.md").write_text("\n".join(lines),encoding="utf-8")
    return index
