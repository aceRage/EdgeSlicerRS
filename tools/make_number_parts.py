#!/usr/bin/env python3
"""Writes the parts that show the numbers no ordinary project shows, for
`edge-parity --each-number`.

    tools/make_number_parts.py OUT_DIR SETTINGS_FROM.3mf... [--only PART,...]
    target/release/edge-parity --each-number --jobs 2 OUT_DIR/*.3mf

Each line of number_parts.txt is one part: a shape of make_fixture.py, what
is set on it so that the numbers do something, and the numbers with the
values to try. It is written once for each project given, with that project's
printer and presets. Each part says which numbers it is for, and edge-parity
tries those alone.
"""
import json
import pathlib
import shlex
import subprocess
import sys
import zipfile

HERE = pathlib.Path(__file__).resolve().parent


def parts():
    for line in (HERE / "number_parts.txt").read_text(encoding="utf-8").splitlines():
        if line.strip() and not line.startswith("#"):
            name, printers, shape, settings, numbers = (cell.strip() for cell in line.split("|"))
            yield name, printers, shape, shlex.split(settings), numbers.replace(" ", ",")


def takes(printers, source):
    """Whether a part for `printers` ("all", "bambu", "other") is for the project."""
    settings = json.loads(zipfile.ZipFile(source).read("Metadata/project_settings.config"))
    bambu = str(settings.get("printer_settings_id", "")).startswith("Bambu Lab")
    return printers == "all" or (printers == "bambu") == bambu


def main():
    arguments, only = sys.argv[1:], None
    if "--only" in arguments:
        at = arguments.index("--only")
        only = set(arguments[at + 1].split(","))
        del arguments[at:at + 2]
    if len(arguments) < 2:
        sys.exit(__doc__)
    out, sources = pathlib.Path(arguments[0]), arguments[1:]
    out.mkdir(parents=True, exist_ok=True)
    written = 0
    for name, printers, shape, settings, numbers in parts():
        if only is not None and name not in only:
            continue
        for source in sources:
            if not takes(printers, source):
                continue
            to = out / f"{pathlib.Path(source).stem}_{name}.3mf"
            subprocess.run([sys.executable, str(HERE / "make_fixture.py"), str(to), source,
                            shape, *settings, "numbers=" + numbers], check=True)
            written += 1
    print(f"{written} parts in {out}")


main()
