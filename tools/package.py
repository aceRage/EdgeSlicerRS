#!/usr/bin/env python3
"""Builds the desktop app and packs it with what it reads, to run anywhere.

    tools/package.py --version 0.0.0-nightly.20261227 [--build TEXT] [--out dist]

On a Mac: EdgeSlicerRS_Mac_arm64_<version>.zip with the app bundle
(tools/make_app.sh). On Windows: EdgeSlicerRS_Windows_x64_<version>.zip with
the program and its folder. Both hold the reference's resources the app reads
(profiles, fonts, calibration models, textures, HMS texts), its licence and those of the
crates in it. Nothing is signed here (tools/sign_mac.sh, .github/SIGNING.md). The UltraNet bridge is never put in.
Standard library only.
"""

import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DESKTOP = ROOT / "apps" / "desktop"
REFERENCE = ROOT / "reference" / "EdgeSlicer"
# What apps/desktop reads beside the profiles when it runs. A folder it comes
# to read has to be named here too.
RESOURCES = [
    "profiles", "profiles_template", "fonts", "calib", "hms", "printers", "shapes", "textures/displacement",
    "handy_models",
]
NAME = "EdgeSlicerRS"


def run(*command, **kwargs):
    print("+", *command, flush=True)
    subprocess.run([str(part) for part in command], check=True, **kwargs)


def pack_resources(to):
    for name in RESOURCES:
        folder = REFERENCE / "resources" / name
        if not folder.is_dir():
            sys.exit(f"{folder} is missing: the reference submodule is not checked out")
        shutil.copytree(folder, to / name, ignore=shutil.ignore_patterns(".DS_Store"))
    shutil.copy(ROOT / "LICENSE", to / "LICENSE.txt")
    (to / "THIRD-PARTY-LICENSES.txt").write_bytes(licences().encode("utf-8"))


def licences():
    """The licence texts of every crate the app is built from for this system."""
    host = next(
        line.split()[1]
        for line in subprocess.run(["rustc", "-vV"], check=True, capture_output=True, text=True).stdout.splitlines()
        if line.startswith("host:")
    )
    made = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host],
        cwd=DESKTOP, check=True, capture_output=True, encoding="utf-8",
    )
    metadata = json.loads(made.stdout)
    used = {node["id"] for node in metadata["resolve"]["nodes"]}
    out = [f"{NAME} is AGPL-3.0 (LICENSE.txt). It is built from these crates:\n"]
    for crate in sorted(metadata["packages"], key=lambda one: (one["name"], one["version"])):
        folder = Path(crate["manifest_path"]).parent
        ours = ROOT in folder.parents and ROOT / "vendor" not in folder.parents
        if crate["id"] not in used or ours:
            continue
        out.append("=" * 72)
        out.append(f"{crate['name']} {crate['version']}: {crate['license'] or 'see below'}")
        out.append(crate["repository"] or "")
        for file in sorted(folder.iterdir()):
            if file.is_file() and file.name.lower().startswith(("license", "licence", "copying", "notice", "copyright")):
                out += [f"--- {file.name}", file.read_text(encoding="utf-8", errors="replace").strip()]
    return "\n".join(out) + "\n"


def mac(version, out, resources):
    with tempfile.TemporaryDirectory() as work:
        app = Path(work) / f"{NAME}.app"
        run(ROOT / "tools" / "make_app.sh", app, env={**os.environ, "EDGE_RESOURCES": str(resources)})
        run("codesign", "--verify", "--deep", "--strict", app)
        package = out / f"{NAME}_Mac_{platform.machine()}_{version}.zip"
        # ditto keeps the bundle whole, as the Finder's own archives do.
        run("ditto", "-c", "-k", "--keepParent", app, package)
    return package


def windows(version, out, resources):
    run("cargo", "build", "--release", "--locked", cwd=DESKTOP)
    package = out / f"{NAME}_Windows_x64_{version}.zip"
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED) as packed:
        packed.write(DESKTOP / "target" / "release" / "edge-desktop.exe", f"{NAME}/{NAME}.exe")
        for file in sorted(resources.rglob("*")):
            if file.is_file():
                packed.write(file, f"{NAME}/resources/{file.relative_to(resources).as_posix()}")
    return package


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--version", required=True, help="put in the file's name")
    ask.add_argument("--build", help="what About says it is (the version if not given)")
    ask.add_argument("--out", type=Path, default=ROOT / "dist")
    asked = ask.parse_args()
    # Built into the program (`startup` in apps/desktop/src/api.rs).
    os.environ["EDGE_BUILD"] = asked.build or asked.version
    out = asked.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    make = {"Darwin": mac, "Windows": windows}.get(platform.system())
    if make is None:
        sys.exit("package.py: macOS and Windows only")
    with tempfile.TemporaryDirectory() as work:
        resources = Path(work) / "resources"
        resources.mkdir()
        pack_resources(resources)
        package = make(asked.version, out, resources)
    print(f"{package} ({package.stat().st_size / 1e6:.0f} MB)")


if __name__ == "__main__":
    main()
