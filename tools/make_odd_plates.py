#!/usr/bin/env python3
"""Writes plates of odd solids with odd settings to compare with the
reference slicer on, to find what either loses without a word.

    tools/make_odd_plates.py OUT_DIR SETTINGS_FROM.3mf FIRST_SEED COUNT

    tools/make_odd_plates.py /tmp/odd reference/.../project.3mf 0 100
    for f in /tmp/odd/*.3mf; do target/release/edge-parity $f; done

One seed is one plate, the same every time, and the file is named after it:
odd-SEED.3mf. A plate has one to three objects of one or two parts, each a
heap of boxes, cylinders, spheres, cones, tubes and wedges as thin as 0.2 mm
that run through one another, touch, float or stand one in another, now and
then inside out, with a triangle missing or turned round, with corners that
are not shared, or twice in one place. Some copies are turned, mirrored,
scaled or sunk, some objects have a modifier, a negative part or a support
enforcer, and some settings are changed for the plate, an object or a height
range. The rest is as in the project given, whose bed they stand on.
Beside each plate is a text file that says what is odd about it.

A seed from 1000 up keeps to what the reference is known to get right: it
cuts every copy of an object to the height of the first, and loses outlines
of a mesh whose corners are not shared or whose triangles face both ways.
"""
import json
import math
import os
import random
import sys
import zipfile

CORE = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02"
TYPES = (
    '<?xml version="1.0" encoding="UTF-8"?>\n'
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    '<Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>'
    "</Types>\n"
)
RELS = (
    '<?xml version="1.0" encoding="UTF-8"?>\n'
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    '<Relationship Target="/3D/3dmodel.model" Id="rel-1" '
    'Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>\n'
)

# What may be set for a plate; an object takes from the first of them.
OF_PLATE = {
    "layer_height": ["0.08", "0.12", "0.28", "0.3"],
    "initial_layer_print_height": ["0.1", "0.3", "0.35"],
    "raft_layers": ["1", "3"],
    "print_sequence": ["by object"],
    "resolution": ["0.05", "0.2"],
    "line_width": ["0.3", "0.6"],
    "skirt_loops": ["0", "2"],
    "spiral_mode": ["1"],
    "interlocking_beam": ["1"],
}
OF_ANY = {
    "wall_loops": ["0", "1", "5"],
    "top_shell_layers": ["0", "1", "8"],
    "bottom_shell_layers": ["0", "1"],
    "sparse_infill_density": ["0%", "5%", "100%"],
    "sparse_infill_pattern": ["gyroid", "cubic", "grid", "honeycomb", "concentric", "lightning"],
    "wall_generator": ["classic", "arachne"],
    "enable_support": ["1"],
    "support_type": ["normal(auto)", "tree(auto)"],
    "xy_contour_compensation": ["-0.2", "0.3", "-1"],
    "xy_hole_compensation": ["0.3", "-0.3", "2"],
    "elefant_foot_compensation": ["0", "0.4"],
    "slicing_mode": ["even_odd", "close_holes"],
    "slice_closing_radius": ["0", "0.2"],
    "detect_thin_wall": ["1"],
    "only_one_wall_top": ["1"],
    "only_one_wall_first_layer": ["1"],
    "brim_type": ["outer_only", "auto_brim", "no_brim", "outer_and_inner"],
    "ironing_type": ["top", "topmost", "solid"],
    "fuzzy_skin": ["external", "all"],
    "wall_sequence": ["outer wall/inner wall", "inner-outer-inner wall"],
    "ensure_vertical_shell_thickness": ["none", "ensure_all", "ensure_critical_only"],
    "make_overhang_printable": ["1"],
    "seam_position": ["random", "back"],
    "bridge_flow": ["0.5", "1.5"],
    "alternate_extra_wall": ["1"],
    "infill_wall_overlap": ["0%", "50%"],
}
OF_PART = ["wall_loops", "top_shell_layers", "bottom_shell_layers", "sparse_infill_density"]


def prism(rings):
    """A closed solid of rings of as many points, one over another."""
    count = len(rings[0])
    points = [point for ring in rings for point in ring]
    triangles = [(0, i + 1, i) for i in range(1, count - 1)]
    for level in range(len(rings) - 1):
        low, high = level * count, (level + 1) * count
        for i in range(count):
            j = (i + 1) % count
            triangles += [(low + i, low + j, high + j), (low + i, high + j, high + i)]
    top = (len(rings) - 1) * count
    triangles += [(top, top + i, top + i + 1) for i in range(1, count - 1)]
    return points, triangles


def ring(x, y, z, radius, count):
    turn = 2 * math.pi / count
    return [(x + radius * math.cos(turn * i), y + radius * math.sin(turn * i), z) for i in range(count)]


def box(x, y, z, wide, deep, high):
    corners = [(x, y), (x + wide, y), (x + wide, y + deep), (x, y + deep)]
    return prism([[(*corner, level) for corner in corners] for level in (z, z + high)])


def tube(x, y, z, high, outer, inner, count):
    points = [
        point
        for radius in (outer, inner)
        for level in (z, z + high)
        for point in ring(x, y, level, radius, count)
    ]
    triangles = []
    for i in range(count):
        j = (i + 1) % count
        out_low, out_high, in_low, in_high = 0, count, 2 * count, 3 * count
        for a, b, c, d in (
            (out_low + i, out_low + j, out_high + j, out_high + i),
            (in_low + j, in_low + i, in_high + i, in_high + j),
            (out_high + i, out_high + j, in_high + j, in_high + i),
            (out_low + j, out_low + i, in_low + i, in_low + j),
        ):
            triangles += [(a, b, c), (a, c, d)]
    return points, triangles


def joined(meshes):
    points, triangles = [], []
    for own_points, own_triangles in meshes:
        start = len(points)
        points += own_points
        triangles += [tuple(corner + start for corner in triangle) for triangle in own_triangles]
    return points, triangles


def solid(dice, sound):
    """One solid about the middle, and what is odd about it."""

    def size(low, high):
        value = dice.uniform(low, high)
        return dice.choice([round(value, 1), value])

    kind = dice.choice(["box", "box", "box", "cylinder", "sphere", "cone", "tube", "wedge"])
    x, y = dice.uniform(-12, 12), dice.uniform(-12, 12)
    z = dice.choice([0, 0, 0, 0.2, 1, 2.5, 5])
    if kind == "box":
        mesh = box(x, y, z, size(0.3, 20), size(0.3, 20), size(0.2, 10))
    elif kind == "cylinder":
        radius, count = size(0.3, 9), dice.choice([3, 5, 12, 48])
        mesh = prism([ring(x, y, level, radius, count) for level in (z, z + size(0.3, 10))])
    elif kind == "cone":
        count, high = dice.choice([4, 24]), size(1, 10)
        mesh = prism([ring(x, y, z, size(0.2, 8), count), ring(x, y, z + high, size(0.01, 8), count)])
    elif kind == "sphere":
        radius, rings, count = size(1, 7), dice.choice([4, 10, 24]), dice.choice([5, 12, 48])
        at = [math.pi * (step + 0.5) / rings for step in range(rings)]
        mesh = prism(
            [ring(x, y, z + 4 - radius * math.cos(a), radius * math.sin(a), count) for a in at]
        )
    elif kind == "tube":
        outer = size(2, 9)
        inner = max(0.2, outer - size(0.2, 3))
        mesh = tube(x, y, z, size(1, 10), outer, inner, dice.choice([6, 24]))
    else:
        points, triangles = box(0, 0, 0, size(1, 15), size(1, 8), size(1, 8))
        turn = math.radians(dice.uniform(5, 85))
        cos, sin = math.cos(turn), math.sin(turn)
        points = [(px, py * cos - pz * sin, py * sin + pz * cos) for px, py, pz in points]
        low = min(point[2] for point in points) + dice.choice([0, 0.3])
        mesh = ([(px + x, py + y, pz - low) for px, py, pz in points], triangles)
    points, triangles = mesh
    odd = dice.random()
    if odd < 0.08:
        return (points, [(a, c, b) for a, b, c in triangles]), f"{kind} inside out"
    if odd < 0.13 and not sound:
        corners = [points[corner] for triangle in triangles for corner in triangle]
        apart = [(at, at + 1, at + 2) for at in range(0, len(corners), 3)]
        return (corners, apart), f"{kind} with no corner shared"
    if odd < 0.17:
        lost = dice.randrange(len(triangles))
        return (points, triangles[:lost] + triangles[lost + 1 :]), f"{kind} short of a triangle"
    if odd < 0.2 and not sound:
        turned = [t if dice.random() > 0.2 else (t[0], t[2], t[1]) for t in triangles]
        return (points, turned), f"{kind} with triangles turned round"
    if odd < 0.24:
        return joined([mesh, mesh]), f"{kind} twice"
    return mesh, kind


def some(dice, choices, count):
    return {key: dice.choice(choices[key]) for key in dice.sample(sorted(choices), count)}


def metadata(settings):
    return "".join(f'<metadata key="{key}" value="{value}"/>' for key, value in settings.items())


def plate(seed, settings, path):
    dice = random.Random(seed)
    sound = seed >= 1000
    corners = [[float(value) for value in corner.split("x")] for corner in settings["printable_area"]]
    middle = [(min(axis) + max(axis)) / 2 for axis in zip(*corners)]
    resources, config, build, ranges, instances, told = [], [], [], [], [], []
    number = 1
    for place in range(dice.choice([1, 1, 1, 2, 3])):
        heap = [solid(dice, sound) for _ in range(dice.choice([1, 2, 2, 3, 4]))]
        parts = [("normal_part", {}, joined([mesh for mesh, _ in heap]))]
        what = [name for _, name in heap]
        if dice.random() < 0.3:
            kinds = ["normal_part", "modifier_part", "negative_part", "support_enforcer", "support_blocker"]
            kind = dice.choice(kinds)
            mesh, name = solid(dice, sound)
            key = dice.choice(OF_PART)
            parts.append((kind, {key: dice.choice(OF_ANY[key])}, mesh))
            what.append(f"{kind} {name} {parts[-1][1]}")
        own = some(dice, OF_ANY, dice.choice([0, 0, 1, 2]))
        components, about = "", ""
        for kind, theirs, (points, triangles) in parts:
            vertices = "".join('<vertex x="%.9g" y="%.9g" z="%.9g"/>' % point for point in points)
            faces = "".join('<triangle v1="%d" v2="%d" v3="%d"/>' % face for face in triangles)
            resources.append(
                f'<object id="{number}" type="model"><mesh><vertices>{vertices}</vertices>'
                f"<triangles>{faces}</triangles></mesh></object>"
            )
            components += f'<component objectid="{number}"/>'
            about += f'<part id="{number}" subtype="{kind}">{metadata({"name": f"p{number}", **theirs})}</part>'
            number += 1
        resources.append(
            f'<object id="{number}" type="model"><components>{components}</components></object>'
        )
        named = {"name": f"odd{place + 1}", "extruder": "1", **own}
        config.append(f'<object id="{number}">{metadata(named)}{about}</object>')
        low = min(z for kind, _, mesh in parts if kind == "normal_part" for _, _, z in mesh[0])
        size, depth = dice.choice([1, 1, 1, 1.5, 0.5]), dice.choice([0, 0, 0, 0.1, 1])
        for copy in range(dice.choice([1, 1, 1, 2])):
            scale = size if sound else dice.choice([1, 1, 1, 1.5, 0.5])
            turn = math.radians(dice.choice([0, 0, 90, 37]))
            across = [scale * math.cos(turn), scale * math.sin(turn)]
            mirror = -1 if dice.random() < 0.1 else 1
            sunk = depth if sound else dice.choice([0, 0, 0, 0, 0, 0, 0.1, 1])
            at = len(build)
            row = [across[0] * mirror, across[1], 0, -across[1] * mirror, across[0], 0, 0, 0, scale]
            row += [middle[0] + 62 * (at % 3 - 1), middle[1] + 62 * (at // 3 - 1), -low * scale - sunk]
            transform = " ".join("%.9g" % value for value in row)
            build.append(f'<item objectid="{number}" transform="{transform}" printable="1"/>')
            instances.append(
                "<model_instance>"
                + metadata({"object_id": number, "instance_id": copy, "identify_id": 100 + at})
                + "</model_instance>"
            )
            what.append(f"copy x{scale} sunk {sunk}" + (" mirrored" if mirror < 0 else ""))
        if dice.random() < 0.1:
            top, high = dice.choice(["2", "3.3", "50"]), dice.choice(["0.1", "0.24"])
            ranges.append(
                f'<object id="{place + 1}"><range min_z="1" max_z="{top}">'
                f'<option opt_key="layer_height">{high}</option></range></object>'
            )
            what.append(f"layers of {high} from 1 to {top}")
        told.append(f"odd{place + 1}: {', '.join(what)}; {own}")
        number += 1
    changes = some(dice, {**OF_PLATE, **OF_ANY}, dice.choice([0, 1, 2, 3, 4]))
    if "spiral_mode" in changes:
        changes.update(wall_loops="1", top_shell_layers="0", sparse_infill_density="0%")
    settings = dict(settings)
    for key, value in changes.items():
        old = settings.get(key)
        settings[key] = [value] * len(old) if isinstance(old, list) else value
    model = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        f'<model unit="millimeter" xmlns="{CORE}">'
        '<metadata name="Application">BambuStudio-02.03.00.70</metadata>'
        '<metadata name="BambuStudio:3mfVersion">1</metadata>'
        f"<resources>{''.join(resources)}</resources><build>{''.join(build)}</build></model>"
    )
    plates = f'<plate>{metadata({"plater_id": 1, "plater_name": ""})}{"".join(instances)}</plate>'
    files = {
        "[Content_Types].xml": TYPES,
        "_rels/.rels": RELS,
        "3D/3dmodel.model": model,
        "Metadata/project_settings.config": json.dumps(settings, indent=1),
        "Metadata/model_settings.config": f"<config>{''.join(config)}{plates}</config>",
    }
    if ranges:
        files["Metadata/layer_config_ranges.xml"] = f"<objects>{''.join(ranges)}</objects>"
    with zipfile.ZipFile(path + ".3mf", "w", zipfile.ZIP_DEFLATED) as package:
        for name, text in files.items():
            # A date of its own would make the file another each time.
            package.writestr(zipfile.ZipInfo(name), text, zipfile.ZIP_DEFLATED)
    with open(path + ".txt", "w", encoding="utf-8") as out:
        out.write("\n".join([f"plate: {changes}", *told]) + "\n")


def main():
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    folder, source, first, count = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
    os.makedirs(folder, exist_ok=True)
    with zipfile.ZipFile(source) as package:
        settings = json.loads(package.read("Metadata/project_settings.config"))
    for seed in range(first, first + count):
        plate(seed, settings, os.path.join(folder, f"odd-{seed}"))


if __name__ == "__main__":
    main()
