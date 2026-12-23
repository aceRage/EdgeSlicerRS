#!/usr/bin/env python3
"""Writes crates/edge-config/src/preset_options.txt: which settings a
process, a filament and a printer preset of the reference hold, read from
the pinned reference (src/libslic3r/Preset.cpp `s_Preset_print_options`,
`s_Preset_filament_options`, `s_Preset_printer_options` with the machine
limits and the nozzles' of PrintConfig.cpp `m_extruder_option_keys`).

Left out are what names a preset or says what it suits (`inherits`,
`compatible_*`), and what the reference keeps for the project over its
presets (PresetBundle.cpp `s_project_options`).

    tools/make_preset_options.py [--check]

Nothing is run. Run it again whenever the pin is moved; `--check` writes
nothing and fails when the file is not what would be written.
"""
import os, re, sys

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
reference = os.path.join(root, "reference", "EdgeSlicer", "src", "libslic3r")
out = os.path.join(root, "crates", "edge-config", "src", "preset_options.txt")


def source(name):
    text = open(os.path.join(reference, name), encoding="utf-8").read()
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return re.sub(r"//[^\n]*", "", text)


def listed(text, name):
    """The names in the braces after `name`."""
    found = re.search(re.escape(name) + r"\s*(?:=\s*)?\{(.*?)\}\s*;", text, re.S)
    if not found:
        sys.exit(f"{name} is not in the reference as this script reads it")
    return re.findall(r'"(\w+)"', found.group(1))


presets = source("Preset.cpp")
config = source("PrintConfig.cpp")
projects = set(listed(source("PresetBundle.cpp"), "s_project_options"))
headers = {"inherits", "compatible_printers", "compatible_printers_condition",
           "compatible_prints", "compatible_prints_condition"}
kinds = [
    ("process", listed(presets, "s_Preset_print_options")),
    ("filament", listed(presets, "s_Preset_filament_options")),
    ("printer", listed(presets, "s_Preset_printer_options")
     + listed(presets, "s_Preset_machine_limits_options")
     + listed(config, "m_extruder_option_keys")),
]
lines = ["# What each kind of preset holds in the reference. Made by tools/make_preset_options.py; do not edit."]
for kind, keys in kinds:
    lines += [f"{kind} {key}" for key in sorted(set(keys) - projects - headers)]
text = "\n".join(lines) + "\n"
if "--check" in sys.argv[1:]:
    if open(out, encoding="utf-8").read() != text:
        sys.exit(f"{os.path.relpath(out, root)} is not what {os.path.basename(__file__)} writes")
else:
    open(out, "w", encoding="utf-8").write(text)
    print(f"{len(lines) - 1} settings")
