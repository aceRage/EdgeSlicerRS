#!/usr/bin/env python3
"""Takes the program out of a packed Windows app (tools/package.py), or puts it back, signed.

    tools/swap_exe.py take PACKAGE.zip FOLDER     FOLDER/EdgeSlicerRS.exe
    tools/swap_exe.py put PACKAGE.zip FOLDER      the zip again, with that one

Every other file of the package stays as it is. Standard library only.
"""

import os
import shutil
import sys
import zipfile
from pathlib import Path

EXE = "EdgeSlicerRS.exe"
INSIDE = f"EdgeSlicerRS/{EXE}"


def main():
    if len(sys.argv) != 4 or sys.argv[1] not in ("take", "put"):
        sys.exit(__doc__)
    package, exe = Path(sys.argv[2]), Path(sys.argv[3]) / EXE
    if sys.argv[1] == "take":
        exe.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(package) as packed:
            exe.write_bytes(packed.read(INSIDE))
        return
    fresh = package.with_suffix(".new")
    with zipfile.ZipFile(package) as old, zipfile.ZipFile(fresh, "w", zipfile.ZIP_DEFLATED) as new:
        if old.namelist().count(INSIDE) != 1:
            sys.exit(f"{package} holds no {INSIDE}")
        for file in old.infolist():
            if file.filename == INSIDE:
                new.write(exe, INSIDE)
            else:
                with old.open(file) as source, new.open(file, "w") as to:
                    shutil.copyfileobj(source, to)
    os.replace(fresh, package)
    print(package)


if __name__ == "__main__":
    main()
