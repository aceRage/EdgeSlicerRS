#!/usr/bin/env python3
"""Writes crates/edge-config/src/reference_ranges.txt: the least and the
greatest value of every setting whose value the reference looks at before it
slices (PrintConfig.cpp `validate`, "Out of range validation of numeric
values"), a line each:

    outer_wall_speed float 0 -
    filament_retraction_length floats? 0 -

the name, the kind of value (an `s` for a list, a `?` where an entry may be
"nil"), the least and the greatest, `-` where there is none.

    tools/make_ranges.py

Nothing is run: the options are read from `PrintConfigDef`
(src/libslic3r/PrintConfig.cpp) of the pinned `reference/EdgeSlicer`, as
tools/make_settings_pages.py reads them, and which of them a slice holds from
`FullPrintConfig` (PrintConfig.hpp). Left out are the kinds `validate` passes
over (switches, choices, texts, points and lists of numbers or percentages,
`coFloatsOrPercents`), and a plate's orders of filaments. Run this again whenever the pin is moved. `--check`
writes nothing and fails when the file is not what would be written.
"""
import os, re, sys

from make_settings_pages import config_class_keys, options, read, root, without_comments

out = os.path.join(root, "crates", "edge-config", "src", "reference_ranges.txt")
KINDS = {
    "coFloat": "float", "coFloats": "floats", "coPercent": "percent", "coPercents": "percents",
    "coFloatOrPercent": "float_or_percent", "coInt": "int", "coInts": "ints",
}
# A plate's own, which the reference puts into the settings after it looked:
# orders of filaments, the later layers' with layer numbers between them.
OF_A_PLATE = {"first_layer_print_sequence", "other_layers_print_sequence"}


def named_limits(source):
    """`source` with the limits given by a name of the function's own
    (`const int max_temp = 1500;`) written out."""
    for name, value in re.findall(r"\bconst\s+(?:int|double|float)\s+(\w+)\s*=\s*(-?[0-9.]+)f?\s*;", source):
        source = re.sub(rf"(->(?:min|max)\s*=\s*-?){name}\b", rf"\g<1>{value}", source)
    return source


def main():
    described = options(named_limits(without_comments(read("src", "libslic3r", "PrintConfig.cpp"))))
    header = read("src", "libslic3r", "PrintConfig.hpp")
    held = {key for name in ("PrintObjectConfig", "PrintRegionConfig", "PrintConfig") for key in config_class_keys(header, name)}
    # Declared and never defined, which the reference's own caches leave out,
    # or made in a loop as `coFloatsOrPercents`: the widths of each nozzle.
    unknown = sorted(held - set(described))
    lines = []
    for key in sorted((held & set(described)) - OF_A_PLATE):
        option = described[key]
        kind = KINDS.get(option["kind"])
        if kind is None or not {"min", "max"} & set(option):
            continue
        limits = [f"{option[name]}" if name in option else "-" for name in ("min", "max")]
        lines.append(" ".join([key, kind + ("?" if option.get("nullable") else ""), *limits]))
    text = "# The reference's limits. Made by tools/make_ranges.py; do not edit.\n" + "\n".join(lines) + "\n"
    if "--check" in sys.argv[1:]:
        with open(out, encoding="utf-8") as f:
            if f.read() != text:
                sys.exit(f"{os.path.normpath(out)} is not what the reference gives; run tools/make_ranges.py")
        print("up to date")
        return
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"{len(lines)} settings with limits written to {os.path.normpath(out)}")
    print("not among the options read: " + ", ".join(unknown))


if __name__ == "__main__":
    main()
