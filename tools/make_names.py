#!/usr/bin/env python3
"""Writes crates/edge-config/src/reference_names.txt: the names every choice
setting may have (`coEnum`, `coEnums`), a line each:

    draft_shield one disabled|enabled|limited
    filament_z_hop_types list? Auto Lift|Normal Lift|Slope Lift|Spiral Lift

the setting, whether it is one choice or a list of them (a `?` where an entry
may be "nil"), and the names the reference reads.

    tools/make_names.py

Nothing is run: the names are those of the tables an option is read by
(`def->enum_keys_map`, `s_keys_map_*`) in src/libslic3r/PrintConfig.cpp of the
pinned `reference/EdgeSlicer`, not those its pages offer (`enum_values`),
which leave some out that older files have. The options are read as
tools/make_settings_pages.py reads them, and which of them a slice holds from
PrintConfig.hpp, with what a filament sets over its printer. Run this again
whenever the pin is moved. `--check` writes nothing and fails when the file is
not what would be written.
"""
import os, re, sys

from make_settings_pages import config_class_keys, options, read, root, without_comments

out = os.path.join(root, "crates", "edge-config", "src", "reference_names.txt")


def name_tables(source, header):
    """The names of each `s_keys_map_*`, by the enum's own name. A few are
    written as constants of the header (`FLOW_MODE_STANDARD`)."""
    constants = dict(re.findall(r"\bconstexpr\s+const\s+char\s*\*\s*(\w+)\s*=\s*\"([^\"]*)\"", header))
    tables = {}
    for table, body in re.findall(r"\bt_config_enum_values\s+s_keys_map_(\w+)\s*(?:=\s*)?\{((?:\s*\{[^{}]*\}\s*,?)*)\s*\}\s*;", source):
        entries = re.findall(r"\{\s*(?:\"([^\"]*)\"|(\w+))\s*,", body)
        if not entries or len(entries) != body.count("{"):
            sys.exit(f"s_keys_map_{table} is not a list of names and values any more")
        tables[table] = [constants[constant] if constant else name for name, constant in entries]
    return tables


def main():
    source = without_comments(read("src", "libslic3r", "PrintConfig.cpp"))
    header = read("src", "libslic3r", "PrintConfig.hpp")
    described, tables = options(source), name_tables(source, header)
    held = {key for name in ("PrintObjectConfig", "PrintRegionConfig", "PrintConfig") for key in config_class_keys(header, name)}
    lines = []
    for key, option in sorted(described.items()):
        if option["kind"] not in ("coEnum", "coEnums"):
            continue
        # `filament_z_hop_types` of the printer's `z_hop_types`.
        if key not in held and not (option.get("nullable") and key.removeprefix("filament_") in held):
            continue
        table = option.get("names")
        if table not in tables:
            sys.exit(f"{key} has no table of names")
        names = tables[table]
        if any("|" in name for name in names) or not set(option.get("enum_values", [])) - {None} <= set(names):
            sys.exit(f"{key} offers names its table s_keys_map_{table} does not have")
        kind = ("list" if option["kind"] == "coEnums" else "one") + ("?" if option.get("nullable") else "")
        lines.append(f"{key} {kind} {'|'.join(names)}")
    text = "# The reference's choices. Made by tools/make_names.py; do not edit.\n" + "\n".join(lines) + "\n"
    if "--check" in sys.argv[1:]:
        with open(out, encoding="utf-8") as f:
            if f.read() != text:
                sys.exit(f"{os.path.normpath(out)} is not what the reference gives; run tools/make_names.py")
        print("up to date")
        return
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"the names of {len(lines)} settings written to {os.path.normpath(out)}")


if __name__ == "__main__":
    main()
