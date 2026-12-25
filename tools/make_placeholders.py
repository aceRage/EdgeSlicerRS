#!/usr/bin/env python3
"""Writes apps/desktop/src/api/settings/gcode_box/placeholders.json: the placeholders the
reference's "Edit Custom G-code" dialog lists, what it says of each, and
the names its check of a template knows.

- groups: the dialog's groups in its order ("[Global] Slicing State" with
  "Read Only" and "Read Write", "Slicing State", "Print Statistics", ...),
  from the `...ConfigDef` classes of PrintConfig.cpp;
- specific: the placeholders each G-code has of its own
  (`s_CustomGcodeSpecificPlaceholders`), described in `described`;
- presets: what stands under "Presets" beside the settings themselves
  (`OtherPresetsConfigDef`);
- settings: what the dialog says of the settings that stand on none of the
  app's pages of settings; `lists` names every setting that holds a list;
- runtime: names the G-code writer sets as it goes
  (GCodeTemplateLint.cpp `s_runtime_names`), and `keywords`, the macro
  language's words;
- reserved: the comments a G-code may not hold (GCodeProcessor.cpp
  `Reserved_Tags` for Bambu Lab's printers, `Reserved_Tags_compatible` for
  the others).

    tools/make_placeholders.py [--check]

Nothing is run. Run it again whenever the pin is moved, after
make_settings_pages.py and make_preset_options.py; `--check` writes nothing
and fails when the file is not what would be written.
"""
import json, os, re, sys

from make_settings_pages import (
    KINDS, VECTORS, arguments, function_body, options, read, strings, text_of, without_comments)

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
api = os.path.join(root, "apps", "desktop", "src", "api")
out = os.path.join(api, "settings", "gcode_box", "placeholders.json")

# The dialog's groups (EditGCodeDialog.cpp `init_params_list`), and the
# class each takes its placeholders from.
GROUPS = [
    ("[Global] Slicing State", [("Read Only", "ReadOnlySlicingStates"), ("Read Write", "ReadWriteSlicingStates")]),
    ("Slicing State", "OtherSlicingStates"),
    ("Print Statistics", "PrintStatistics"),
    ("Objects Info", "ObjectsInfo"),
    ("Dimensions", "Dimensions"),
    ("Temperatures", "Temperatures"),
    ("Timestamps", "Timestamps"),
]


# The names the dialog gives the kinds; any other is "undef".
TYPES = {"int": "integer", "strings": "string", "points": "point", "float_or_percent": "float or percent", "point3": "undef"}


def is_list(kind):
    return kind in VECTORS or kind.endswith("Groups")


def described(key, option):
    """What the dialog says of a placeholder: its kind, whether it is a
    list, its label and its tooltip."""
    kind = KINDS.get(option["kind"], "undef")
    made = {"key": key, "type": TYPES.get(kind, kind)}
    if is_list(option["kind"]):
        made["list"] = True
    for name in ("full_label", "label", "tooltip"):
        if option.get(name):
            made[name] = option[name]
    return made


def class_options(source, name):
    """The placeholders a `...ConfigDef` defines, by key: `new_def(key,
    kind, label, tooltip)` or `def = this->add(key, kind)` with the fields
    set after it. One of no kind (`coNone`) is not shown and is left out."""
    body = function_body(source, f"{name}ConfigDef::{name}ConfigDef()")
    texts = {found.group(1): "".join(strings(found.group(2)))
             for found in re.finditer(r"std::string\s+(\w+)\s*=\s*([^;]*);", body)}

    def text(expression):
        said = text_of(expression) or ""
        # `"..." + extrusion_role_types`
        tail = re.search(r"\+\s*(\w+)\s*$", expression)
        return said + (texts[tail.group(1)] if tail else "")

    found, current = {}, None
    for at in re.finditer(r"new_def(?=\()|this->add(?=\()|def->(\w+)\s*=", body):
        word = at.group(0)
        if word == "new_def":
            key, kind, label, tooltip = arguments(body, at.end())[0]
            found[strings(key)[0]] = {"kind": kind, "label": text(label), "tooltip": text(tooltip)}
        elif word == "this->add":
            key, kind = arguments(body, at.end())[0]
            current = found.setdefault(strings(key)[0], {"kind": kind})
        elif at.group(1) in ("label", "full_label", "tooltip"):
            current[at.group(1)] = text_of(body[at.end():ending(body, at.end())])
    return {key: option for key, option in sorted(found.items()) if option["kind"] != "coNone"}


def ending(source, at):
    """Where the statement at `at` ends, its strings passed over."""
    while source[at] != ";":
        at = after_string(source, at) if source[at] == '"' else at + 1
    return at


def after_string(source, at):
    at += 1
    while source[at] != '"':
        at += 2 if source[at] == "\\" else 1
    return at + 1


def listed(source, name):
    """The strings of the list `name = { ... }`."""
    at = source.index("{", source.index(name))
    return strings(source[at:source.index("}", at)])


def main():
    source = without_comments(read("src", "libslic3r", "PrintConfig.cpp"))
    lint = without_comments(read("src", "libslic3r", "GCodeTemplateLint.cpp"))
    processor = without_comments(read("src", "libslic3r", "GCode", "GCodeProcessor.cpp"))

    def of(name):
        return [described(key, option) for key, option in class_options(source, name).items()]

    groups = []
    for title, inside in GROUPS:
        if isinstance(inside, str):
            groups.append({"title": title, "params": of(inside)})
        else:
            groups.append({"title": title, "groups": [{"title": each, "params": of(name)} for each, name in inside]})

    table = arguments(source, source.index("{", source.index("s_CustomGcodeSpecificPlaceholders{")))[0]
    specific = {}
    for entry in filter(None, table):
        key, names = arguments(entry, 0)[0]
        specific[strings(key)[0]] = strings(names)
    own = class_options(source, "CustomGcodeSpecific")
    for key, names in specific.items():
        specific[key] = [name for name in names if name in own]

    settings = options(read("src", "libslic3r", "PrintConfig.cpp"))
    with open(os.path.join(api, "settings_pages.json"), encoding="utf-8") as f:
        pages = json.load(f)
    paged = {key for kind in ("process", "filament", "printer") for key in pages[kind]["options"]}
    with open(os.path.join(root, "crates", "edge-config", "src", "preset_options.txt"), encoding="utf-8") as f:
        held = {word for line in f if not line.startswith("#") for word in line.split()}

    made = {
        "made_by": "tools/make_placeholders.py, from reference/EdgeSlicer; do not edit",
        "groups": groups,
        "specific": specific,
        "described": [described(key, option) for key, option in own.items()],
        "presets": of("OtherPresets"),
        "settings": [described(key, option) for key, option in sorted(settings.items()) if key in held and key not in paged],
        "lists": sorted(key for key, option in settings.items() if is_list(option["kind"])),
        "config": sorted(settings),
        "runtime": listed(lint, "s_runtime_names[]"),
        "keywords": listed(lint, "s_keywords"),
        "reserved": {
            "bambu": listed(processor, "GCodeProcessor::Reserved_Tags "),
            "others": listed(processor, "GCodeProcessor::Reserved_Tags_compatible "),
        },
    }
    text = json.dumps(made, ensure_ascii=False, indent=1) + "\n"
    if "--check" in sys.argv[1:]:
        with open(out, encoding="utf-8") as f:
            if f.read() != text:
                sys.exit(f"{os.path.normpath(out)} is not what the reference gives; run tools/make_placeholders.py")
        print("up to date")
        return
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    count = sum(len(sub["params"]) for group in groups for sub in group.get("groups", [group]))
    print(f"{count} placeholders in {len(groups)} groups, {len(own)} of single G-codes, "
          f"{len(made['settings'])} settings on no page, {len(made['runtime'])} names set while writing")


if __name__ == "__main__":
    main()
