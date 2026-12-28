#!/usr/bin/env python3
"""Starts a packaged app (tools/package.py) from a new folder, and slices with it.

    tools/check_package.py dist/EdgeSlicerRS_....zip [--no-window]

Unpacks it, serves its page on this machine, and checks that the profiles are
the package's own, that every vendor's are read, and that a calibration model
of the package slices on a Snapmaker U1 and a Bambu Lab P1S. Then opens the
window and sees that it stays. Settings go to a folder of its own; no printer
is spoken to. Standard library only.
"""

import json
import os
import platform
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

PRINTERS = [
    ("Snapmaker", "Snapmaker U1 (0.4 nozzle)", "Snapmaker PLA"),
    ("BBL", "Bambu Lab P1S 0.4 nozzle", "Bambu PLA Basic"),
]


def main():
    work = Path(tempfile.mkdtemp()).resolve()
    try:
        look(Path(sys.argv[1]).resolve(), work)
    finally:
        # Windows may hold the web view's files a moment longer.
        shutil.rmtree(work, ignore_errors=True)


def look(package, work):
    if platform.system() == "Darwin":
        subprocess.run(["ditto", "-x", "-k", package, work], check=True)
        program = work / "EdgeSlicerRS.app/Contents/MacOS/edge-desktop"
        resources = work / "EdgeSlicerRS.app/Contents/Resources/resources"
    else:
        with zipfile.ZipFile(package) as packed:
            packed.extractall(work)
        program = work / "EdgeSlicerRS/EdgeSlicerRS.exe"
        resources = work / "EdgeSlicerRS/resources"
    env = {key: value for key, value in os.environ.items() if not key.startswith("EDGE_")}
    env.update(EDGE_DESKTOP_DATA=str(work / "data"), EDGE_SECRETS="memory")
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        port = free.getsockname()[1]
    served = subprocess.Popen([program, "--serve", str(port)], env=env)
    try:
        check(Page(port, served), resources, work)
    finally:
        served.kill()
        served.wait()
    if "--no-window" in sys.argv:
        return
    window = subprocess.Popen([program], env=env)
    try:
        window.wait(timeout=15)
    except subprocess.TimeoutExpired:
        print("the window opened and stayed")
    else:
        sys.exit(f"the window closed by itself ({window.returncode})")
    finally:
        window.kill()
        window.wait()


class Page:
    def __init__(self, port, served):
        self.at = f"http://127.0.0.1:{port}"
        until = time.monotonic() + 60
        while True:
            try:
                page = urllib.request.urlopen(self.at + "/", timeout=10).read().decode("utf-8")
                break
            except OSError:
                if served.poll() is not None or time.monotonic() > until:
                    sys.exit(f"the app did not serve its page ({served.poll()})")
                time.sleep(0.2)
        self.token = re.search(r'name="edge-token" content="([0-9a-f]+)"', page).group(1)

    def bytes(self, name, folder="bytes", **args):
        request = urllib.request.Request(
            f"{self.at}/{folder}/{name}", data=json.dumps(args).encode("utf-8"),
            headers={"Content-Type": "application/json", "X-Edge-Token": self.token},
        )
        return urllib.request.urlopen(request, timeout=300).read()

    def ask(self, name, **args):
        answer = json.loads(self.bytes(name, "api", **args).decode("utf-8"))
        if "error" in answer:
            sys.exit(f"{name}: {answer['error']}")
        return answer["ok"]


def check(page, resources, work):
    print("build:", page.ask("startup")["build"])
    library = page.ask("library")
    if not Path(library["dir"]).samefile(resources / "profiles"):
        sys.exit(f"profiles of {library['dir']}, not the package's")
    models = page.ask("printer_catalogue")
    print(f"{len(library['vendors'])} vendors, catalogue of {len(json.dumps(models))} bytes")
    if len(library["vendors"]) < 50:
        sys.exit("vendors are missing")
    # What is read beside the profiles only once it is asked for.
    templates = page.ask(
        "create_printer_presets", vendor="BBL", model="Bambu Lab P1S @ 0.4 nozzle", template=True
    )
    texture = min((resources / "textures/displacement").glob("*.png")).stem
    print(f"{len(templates['filaments'])} filament templates, a texture of {len(page.bytes('texture_image', library=texture))} bytes")
    model = resources / "calib/pressure_advance/tower_with_seam.stl"
    for vendor, machine, filament in PRINTERS:
        project = page.ask("project_open", path=str(model))["id"]
        presets = page.ask("presets", vendor=vendor, machine=machine)
        filament = next(name for name in presets["filaments"] if name.startswith(filament))
        page.ask(
            "project_set", project=project, source="presets", vendor=vendor, machine=machine,
            process=presets["processes"][0], filaments=[filament], initial=True,
        )
        page.ask("slice", project=project)
        until = time.monotonic() + 300
        while (status := page.ask("status", project=project))["state"] == "slicing":
            if time.monotonic() > until:
                sys.exit(f"{machine}: still slicing after five minutes")
            time.sleep(0.2)
        if status["state"] != "done":
            sys.exit(f"{machine}: {status}")
        gcode = work / f"{vendor}.gcode"
        page.ask("export", project=project, path=str(gcode))
        text = gcode.read_text(encoding="utf-8")
        moves = sum(line.startswith("G1 ") for line in text.splitlines())
        print(f"{machine}: {moves} moves")
        if moves < 1000:
            sys.exit(f"{machine}: hardly any moves")


if __name__ == "__main__":
    main()
