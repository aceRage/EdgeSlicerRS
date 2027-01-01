#!/usr/bin/env python3
"""Checks the menus of the right button (objects, parts, plates, the empty
bed) in a hidden test copy of the desktop app, on an empty folder of its own.

    python3 menus.py [--exe PROGRAM] [--pictures FOLDER] [--light] [--list]

For each kind of selection: which rows the menu has and in which groups, that
nothing stands in it twice, that no sub-menu holds a single row and that
"Delete" is last and apart. `--pictures` keeps a picture of each menu, open;
`--list` prints them. Ends with 1 when something does not hold."""

import argparse
import sys
import tempfile
import time
import zipfile
from pathlib import Path

from agent_copy import Copy, Refused, program

# At most so many rows before a sub-menu or a heading has to take them.
MOST = 15


def top(entries):
    return [one["label"] for one in entries if one["depth"] == 0]


def same(rows, wanted):
    """The English catalog has some of them in capitals."""
    return [row.lower() for row in rows] == [row.lower() for row in wanted]


def twice(entries):
    """What stands in a menu more than once. The kinds of part under "Add"
    each have the same shapes, and there the path counts."""
    seen, found = set(), []
    for one in entries:
        name = one["path"] if one["path"].split(">")[0] in ("Add", "Add Primitive") else one["label"]
        if one["kind"] == "item" and name in seen or "#" in one["path"].rpartition(">")[2]:
            found.append(name)
        seen.add(name)
    return found


def lonely(entries):
    """Sub-menus with fewer than two rows."""
    menus = [one["path"] for one in entries if one["kind"] == "menu"]
    return [path for path in menus if sum(1 for one in entries if one["path"].rpartition(">")[0] == path) < 2]


OBJECT = ["Rename", "Clone", "Fill bed with copies", "Change Filament", "Print settings", "Printable", "Position", "Mirror", "Split", "Shape", "Add", "Visibility", "File", "Delete"]
WANTED = {
    "object": OBJECT,
    "copies of one object": [row for row in ["Assemble", *OBJECT[:3], "Set as individual objects", *OBJECT[3:]] if row != "Mirror"],
    "several objects": ["Assemble", "Auto-Fit Assembly", "Clone", "Set Filament for selected items", "Print settings", "Printable", "Position", "Shape", "Visibility", "File", "Delete"],
    "part": ["Change type", "Separate", "Change Filament", "Print settings", "Position", "Mirror", "Split", "Shape", "Visibility", "File", "Delete"],
    "modifier": ["Change type", "Change Filament", "Override paint", "Print settings", "Position", "Mirror", "Split", "Shape", "Visibility", "File", "Delete"],
    "several parts": ["Change type", "Assemble Separately", "Merge into Single Part", "Set Filament for selected items", "Support group", "Position", "Mirror", "Shape", "Visibility", "Reload from disk", "Delete"],
    "empty bed": ["Add Models", "Add Primitive", "Add Handy models", "Add Custom Models", "Image to object...", "Show Labels"],
    "plate": ["Add", "Select All", "Arrange", "Auto Rotate", "Reload All", "Delete All", "Edit Plate Name", "Customize current plate", "Lock",
              "Move plate to the front", "Duplicate Current Plate", "Print history", "Delete Plate"],
}


def twins(path):
    """A 3MF with one object that stands on the plate twice."""
    points = [(0, 0, 0), (20, 0, 0), (0, 20, 0), (0, 0, 20)]
    faces = [(0, 2, 1), (0, 1, 3), (1, 2, 3), (2, 0, 3)]
    model = "".join([
        '<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">',
        '<resources><object id="1" type="model" name="Twins"><mesh><vertices>', *(f'<vertex x="{x}" y="{y}" z="{z}"/>' for x, y, z in points),
        "</vertices><triangles>", *(f'<triangle v1="{a}" v2="{b}" v3="{c}"/>' for a, b, c in faces), "</triangles></mesh></object></resources>",
        "<build>", *(f'<item objectid="1" transform="1 0 0 0 1 0 0 0 1 {x} 60 0"/>' for x in (60, 120)), "</build></model>",
    ])
    kind = "http://schemas.openxmlformats.org/package/2006"
    with zipfile.ZipFile(path, "w") as file:
        file.writestr("[Content_Types].xml", f'<Types xmlns="{kind}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                      '<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>')
        file.writestr("_rels/.rels", f'<Relationships xmlns="{kind}/relationships"><Relationship Target="/3D/3dmodel.model" Id="r" '
                      'Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>')
        file.writestr("3D/3dmodel.model", model)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--exe")
    parser.add_argument("--pictures")
    parser.add_argument("--light", action="store_true")
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args()
    folder = tempfile.mkdtemp(prefix="edge-menus-")
    copy = Copy(program(args.exe), folder)
    call = copy.client.call
    failed = []

    def held(what, good, why=""):
        print(f"{'ok    ' if good else 'FAILED'} {what}{'' if good else f': {why}'}", flush=True)
        if not good:
            failed.append(what)

    def ref(query, kind="button"):
        """The ref of the first element of that kind that begins with `query`."""
        for line in call("widget_list", {"query": query, "menus": False})["tree"].splitlines():
            if f'] {kind} "{query}' in line:
                return line.split("[")[1].split("]")[0]
        raise SystemExit(f"Nothing says {query}")

    def read():
        """The menu that is open, once it is."""
        until = time.monotonic() + 10
        while True:
            try:
                return call("menu_list")["entries"]
            except Refused:
                if time.monotonic() > until:
                    raise
                time.sleep(0.1)

    def on_row(name):
        call("widget_click", {"ref": ref(name), "button": "right"})
        return read()

    def on_scene(at):
        call("canvas_click", {"at": at, "button": "right"})
        return read()

    def checked(what, entries, wanted, opened=None):
        if args.list:
            for one in entries:
                marks = "".join([" >" if one["kind"] == "menu" else "", "" if one["enabled"] else f" (off: {one['help']})", " ✓" if one.get("checked") else ""])
                print(f"    {'    ' * one['depth']}{one['label']}{marks}{'   [' + one['section'] + ']' if one.get('section') else ''}")
        rows = top(entries)
        held(f"{what}: its {len(rows)} rows", same(rows, wanted), rows)
        held(f"{what}: nothing is in it twice", not twice(entries), twice(entries))
        held(f"{what}: no sub-menu of one row", not lonely(entries), lonely(entries))
        held(f"{what}: at most {MOST} rows", len(rows) <= MOST, len(rows))
        if args.pictures:
            if opened:
                call("widget_click", {"ref": ref(opened, "menu_item")})
            call("app_wait", {"for": "idle"})
            _, picture = copy.client.picture({"max_dim": 2000})
            (Path(args.pictures) / f"{what.replace(' ', '-')}{'-light' if args.light else ''}.png").write_bytes(picture)
        call("menu_choose", {"dismiss": True})

    try:
        if args.pictures:
            Path(args.pictures).mkdir(parents=True, exist_ok=True)
        call("preset_add_system", {"vendor": "Snapmaker", "model": "Snapmaker U1", "nozzle": "0.4"})
        # The look is said, not the system's.
        call("widget_click", {"ref": "m:app.preferences"})
        call("app_wait", {"for": "dialog", "timeout_s": 10})
        call("widget_set", {"ref": ref("Enable Dark Mode", "checkbox"), "value": not args.light})
        call("dialog_answer", {"button": "ok"})
        for name in ("cube", "cylinder"):
            call("add_shape", {"shape": name})
        checked("object", on_scene({"object": 0, "direction": "top"}), OBJECT, "Print settings")
        checked("plate", on_row("Plate 1"), WANTED["plate"])
        call("object_select", {"objects": [0, 1]})
        checked("several objects", on_scene({"object": 0, "direction": "top"}), WANTED["several objects"], "File")
        call("object_select", {"objects": []})
        checked("empty bed", on_scene({"position": [-25, 60, 0]}), WANTED["empty bed"], "Add Primitive")
        for kind, shape, at in (("part", "sphere", [0, 0, 20]), ("part", "cube", [40, 0, 0]), ("modifier", "cube", [0, 40, 0])):
            call("add_volume", {"object": 0, "volume_type": kind, "shape": shape, "position": at, "size": [15, 15, 15]})
        parts = [{"object": 0, "part": at, "space": "object", "position": top_of} for at, top_of in ((1, [0, 0, 27.5]), (2, [40, 0, 7.5]))]
        for at, what in ((1, "part"), (3, "modifier")):
            entries = call("object_menu", {"object": 0, "part": at})["entries"]
            held(f"{what}: its rows", same(top(entries), WANTED[what]), top(entries))
        call("canvas_click", {"at": parts[0], "alt": True})
        checked("part", on_scene(parts[0]), WANTED["part"], "Change Filament")
        call("canvas_click", {"at": parts[0], "alt": True})
        call("canvas_click", {"at": parts[1], "alt": True, "shift": True})
        checked("several parts", on_scene(parts[0]), WANTED["several parts"], "Visibility")
        # A row is found by its path, and by the end of it.
        for path in ("Mirror>Along X Axis", "Print settings>Flush into this object", "Convert from Inches", "Printable"):
            call("object_menu_click", {"object": 1, "path": path})
            call("app_wait", {"for": "idle"})
        after = {one["path"]: one for one in call("object_menu", {"object": 1})["entries"]}
        held("picked rows did what they say", after["Print settings>Flush into this object"]["checked"] and not after["Printable"]["checked"] and any(path.startswith("Shape>Restore to") for path in after),
             [one for path, one in after.items() if path.startswith(("Shape>", "Print")) and one["enabled"]])
        # "Export as STEP..." of an object and of a part of one.
        for place, path, name in (({"object": 1}, "File>Export as STEP...", "object.step"), ({"object": 0, "part": 1}, "File>Export part as STEP...", "part.step")):
            call("object_menu_click", {**place, "path": path})
            call("app_wait", {"for": "dialog", "timeout_s": 10})
            call("dialog_answer", {"path": name})
            call("app_wait", {"for": "idle"})
            file = Path(folder) / "mcp" / "out" / name
            until = time.monotonic() + 10
            while not file.exists() and time.monotonic() < until:
                time.sleep(0.1)
            held(f"{path} writes a solid", file.exists() and file.read_text(encoding="ascii").count("=MANIFOLD_SOLID_BREP(") == 1)
        # What the rows of paint, filaments and joined parts do.
        def picked(place, path):
            call("object_menu_click", {**place, "path": path})
            call("app_wait", {"for": "idle"})

        def rows(place):
            return {one["path"]: one for one in call("object_menu", place)["entries"]}

        modifier = {"object": 0, "part": 3}
        held("paint is not overridden without a filament", not rows(modifier)["Override paint"]["enabled"])
        chosen = next(path for path in rows(modifier) if path.startswith("Change Filament>2 "))
        picked(modifier, chosen)
        picked(modifier, "Override paint")
        after = rows(modifier)
        held("a modifier overrides paint in its filament", after["Override paint"]["checked"] and after[chosen]["checked"])
        picked({"object": 1}, chosen)
        held("an object takes a filament", rows({"object": 1})[chosen]["checked"])
        held("an object is put in the middle", rows({"object": 1})["Position>Center"]["enabled"])
        picked({"object": 1}, "Position>Center")
        held("and is there then", not rows({"object": 1})["Position>Center"]["enabled"])
        held("a turn and a size can be applied", all("Shape>Apply Transform..." in rows(place) for place in ({"object": 1}, {"object": 0, "part": 1})))
        file = Path(folder) / "twins.3mf"
        twins(file)
        call("project_import", {"path": str(file)})
        checked("copies of one object", on_row("Twins"), WANTED["copies of one object"])
        held("the page noted no error", not call("app_log", {"level": "error"})["lines"])
    finally:
        held("the copy ends when asked", copy.end())
    print(f"{len(failed)} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
