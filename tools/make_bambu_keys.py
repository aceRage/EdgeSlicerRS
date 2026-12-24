#!/usr/bin/env python3
"""Writes crates/edge-config/src/bambu/known.rs: what "Export Bambu 3MF"
translates a project's settings with, read from the pinned reference.

- every option Bambu Studio keeps when it loads a project, with its type,
  whether it may hold "nil", its per-extruder-variant class and the enum
  values it accepts, and the enum values of ours it spells otherwise
  (src/libslic3r/Format/BambuKnownKeys.cpp, which the reference generates
  from Bambu Studio's PrintConfig.cpp with scripts/gen_bambu_known_keys.py);
- the settings both have under other names, and the enum values the two
  spell differently (Format/BambuKeyAliases.cpp `make_aliases`,
  `make_enum_aliases`), each value conversion named by the reference's
  function, which edge-config's `bambu` module carries out; and, for the way
  back when a Bambu Studio project is opened (`import_key`,
  `import_enum_value`, `load_fallbacks`), the type of our option, the enum
  values read as ours, Bambu's keys that also feed one of ours, and the enum
  values that have no counterpart here (from PrintConfig.cpp's enum tables);
- Bambu's keys that the reference has looked at and does not have
  (Format/BambuUiKeys.cpp `reviewed_missing`);
- what a percentage of each of our options is of (`def->ratio_over` in
  src/libslic3r/PrintConfig.cpp), and the filament options kept per flow
  variant (`filament_flow_variant_options`).

    tools/make_bambu_keys.py [--check]

Nothing is run. Run it again whenever the pin is moved; `--check` writes
nothing and fails when the file is not what would be written.
"""
import os, re, sys

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..")
reference = os.path.join(root, "reference", "EdgeSlicer", "src", "libslic3r")
out = os.path.join(root, "crates", "edge-config", "src", "bambu", "known.rs")


def read(*path):
    with open(os.path.join(reference, *path), encoding="utf-8") as f:
        return f.read()


def body(source, start):
    """The text from `start` to the end of the brace block that opens after it."""
    at = source.index(start)
    at = source.index("{", at)
    depth = 0
    for i in range(at, len(source)):
        if source[i] == "{":
            depth += 1
        elif source[i] == "}":
            depth -= 1
            if depth == 0:
                return source[at:i + 1]
    raise SystemExit(f"no end to {start}")


def strip_comments(text):
    return re.sub(r"//[^\n]*", "", text)


STRING = r'"((?:[^"\\]|\\.)*)"'
NULLABLE_STRING = r'(?:"((?:[^"\\]|\\.)*)"|nullptr)'


def rust(text):
    """A Rust string literal of C++ literal text (its escapes kept)."""
    return '"' + (text or "") + '"'


def option(text):
    return "None" if text is None else f"Some({rust(text)})"


def our_options(config):
    """Our options' types, the values each enum among them has, and those with a "nil"."""
    values = {}
    for found in re.finditer(r"t_config_enum_values\s+s_keys_map_(\w+)", config):
        text = strip_comments(body(config[found.start():], "s_keys_map_"))
        values[found.group(1)] = re.findall(r"\{\s*" + STRING + r"\s*,", text)
    kinds, choices, nullable = {}, {}, set()
    current = None
    for line in config.splitlines():
        found = re.search(r'def\s*=\s*this->add(_nullable)?\("([^"]+)",\s*(\w+)', line)
        if found:
            current = found.group(2)
            kinds.setdefault(current, found.group(3))
            if found.group(1):
                nullable.add(current)
            continue
        found = re.search(r"def->enum_keys_map\s*=\s*&(?:ConfigOptionEnum<(\w+)>|s_keys_map_(\w+))", line)
        if found and current:
            choices[current] = values[found.group(1) or found.group(2)]
        if current and re.search(r"def->nullable\s*=\s*true", line):
            nullable.add(current)
    return kinds, choices, nullable


def without_nil(defs, alias_rows, kinds, nullable):
    """Our options with no "nil" that Bambu holds a list for: the option, whether it has one value."""
    ours_of = {bambu: ours for ours, bambu, *_ in alias_rows}
    found = []
    for key, kind, *_ in defs:
        ours = ours_of.get(key, key)
        if not kind.endswith("s") or kind == "coStrings" or ours not in kinds or ours in nullable:
            continue
        if kinds[ours] not in ("coString", "coStrings"):
            found.append((ours, not kinds[ours].endswith("s")))
    return sorted(set(found))


def back_to_ours(defs, translations, enum_rows, kinds, choices):
    """Bambu's enum values as ours, and those without one, for each key both have."""
    imports, unmatched = [], []
    for key, _, _, _, enums in defs:
        if not enums or key not in kinds or kinds[key] not in ("coEnum", "coEnums"):
            continue
        for value in enums.split("|"):
            if value in choices[key]:
                continue
            ours = [o for k, o, b, back in enum_rows if (k, b, back) == (key, value, "true")]
            ours += [o for k, o, b in translations if (k, b) == (key, value) and o in choices[key]]
            if ours and kinds[key] == "coEnum":
                imports.append((key, value, ours[0]))
            else:
                unmatched.append((key, value))
    return imports, unmatched


def main():
    check = "--check" in sys.argv[1:]
    known = read("Format", "BambuKnownKeys.cpp")
    version = re.search(r'bambu_reference_version\(\) \{ return "([^"]+)"', known).group(1)
    commit = re.search(r'bambu_reference_commit\(\) \{ return "([^"]+)"', known).group(1)
    defs_text = strip_comments(body(known, "bambu_key_defs()"))
    defs = [m.groups() for m in re.finditer(
        r'\{ ' + STRING + r', ' + STRING + r', (true|false), VariantClass::(\w+), ' + NULLABLE_STRING + r' \}',
        defs_text)]
    if len(defs) < 500:
        raise SystemExit(f"only {len(defs)} Bambu keys read")
    translations = re.findall(r'\{ ' + STRING + ', ' + STRING + ', ' + STRING + r' \}',
                              strip_comments(body(known, "generated_enum_translations()")))

    aliases_source = read("Format", "BambuKeyAliases.cpp")
    alias_rows = re.findall(
        r'\{ ' + STRING + r',\s+' + STRING + r',\s+(\w+), (\w+),\s*' + NULLABLE_STRING + r'\s*\}',
        strip_comments(body(aliases_source, "std::vector<Alias> make_aliases()")))
    enum_body = strip_comments(body(aliases_source, "std::vector<EnumAlias> make_enum_aliases()"))
    enum_rows = re.findall(r'\{ ' + STRING + r',\s*' + STRING + r',\s*' + STRING + r',\s*(true|false) \}', enum_body)
    loop = re.search(r'for \(const char \*key : \{([^}]*)\}\)\s*v\.push_back\(\{ key, ' + STRING + ', ' + STRING
                     + r', (true|false) \}\);', enum_body)
    if loop:
        for key in re.findall(STRING, loop.group(1)):
            enum_rows.append((key, loop.group(2), loop.group(3), loop.group(4)))

    fallbacks = re.findall(r'\{ ' + STRING + ', ' + STRING + r' \}',
                           strip_comments(body(aliases_source, "const Fallback s_fallbacks[]")))
    if not fallbacks:
        raise SystemExit("no fallback read")
    missing = re.findall(STRING, strip_comments(body(read("Format", "BambuUiKeys.cpp"), "&reviewed_missing()")))

    config = read("PrintConfig.cpp")
    kinds, choices, nullable = our_options(config)
    no_nil = without_nil(defs, alias_rows, kinds, nullable)
    imports, unmatched = back_to_ours(defs, translations, enum_rows, kinds, choices)
    for ours, bambu, *_ in alias_rows:
        if ours not in kinds or bambu in kinds:
            raise SystemExit(f"{ours} / {bambu}: not a setting of ours under Bambu's name")
    ratio = {}
    current = None
    for line in config.splitlines():
        found = re.search(r'def\s*=\s*this->add(?:_nullable)?\("([^"]+)"', line)
        if found:
            current = found.group(1)
            continue
        if re.search(r'def\s*=\s*this->add', line):
            current = None
        over = re.search(r'def->ratio_over = "([^"]*)"', line)
        if over and current:
            ratio[current] = over.group(1)
    flow = re.findall(STRING, strip_comments(body(config, "filament_flow_variant_options()")))

    lines = [
        "// GENERATED by tools/make_bambu_keys.py from the pinned reference; do not edit.",
        f"// Bambu Studio {version} (commit {commit}), as Format/BambuKnownKeys.cpp has it.",
        "",
        "use super::{Alias, Def, Variant};",
        "",
        f'pub(super) const REFERENCE_VERSION: &str = "{version}";',
        "",
        "/// Every option Bambu Studio keeps when it loads a project (`bambu_key_defs`).",
        "pub(super) const KEYS: &[Def] = &[",
    ]
    for key, kind, nullable, variant, enums in defs:
        lines.append(f"    Def {{ key: {rust(key)}, kind: {rust(kind)}, nullable: {nullable}, "
                     f"variant: Variant::{variant}, enums: {option(enums)} }},")
    lines += [
        "];",
        "",
        "/// Our enum values Bambu does not take as written: key, ours, Bambu's (\"\": none)",
        "/// (`generated_enum_translations`).",
        "pub(super) const ENUMS: &[(&str, &str, &str)] = &[",
    ]
    lines += [f"    ({rust(k)}, {rust(o)}, {rust(b)})," for k, o, b in translations]
    lines += [
        "];",
        "",
        "/// Settings both have under other names: ours, Bambu's, the conversion to",
        "/// Bambu's value and the one back (the reference's functions), why the",
        "/// first can refuse one (`make_aliases`), and the type of our option.",
        "pub(super) const ALIASES: &[Alias] = &[",
    ]
    for ours, bambu, to_bambu, from_bambu, reason in alias_rows:
        there, back = (None if fn == "nullptr" else fn for fn in (to_bambu, from_bambu))
        lines.append(f"    Alias {{ ours: {rust(ours)}, bambu: {rust(bambu)}, to_bambu: {option(there)}, "
                     f"from_bambu: {option(back)}, refused: {option(reason if reason else None)}, "
                     f"kind: {rust(kinds[ours])} }},")
    lines += [
        "];",
        "",
        "/// Enum values spelled otherwise for the same key: key, ours, Bambu's",
        "/// (`make_enum_aliases`).",
        "pub(super) const ENUM_ALIASES: &[(&str, &str, &str)] = &[",
    ]
    lines += [f"    ({rust(k)}, {rust(o)}, {rust(b)})," for k, o, b, _ in enum_rows]
    lines += [
        "];",
        "",
        "/// Enum values of Bambu's read as ours for the same key: key, Bambu's, ours",
        "/// (`import_enum_value`, the first of several).",
        "pub(super) const ENUM_IMPORTS: &[(&str, &str, &str)] = &[",
    ]
    lines += [f"    ({rust(k)}, {rust(b)}, {rust(o)})," for k, b, o in imports]
    lines += [
        "];",
        "",
        "/// Enum values of Bambu's that our option of the same key has nothing for:",
        "/// the option's default stands.",
        "pub(super) const ENUMS_UNMATCHED: &[(&str, &str)] = &[",
    ]
    lines += [f"    ({rust(k)}, {rust(b)})," for k, b in unmatched]
    lines += [
        "];",
        "",
        "/// Bambu's keys that are read as they are and also set one of ours where the",
        "/// file does not: Bambu's, ours (`s_fallbacks`).",
        "pub(super) const FALLBACKS: &[(&str, &str)] = &[",
    ]
    lines += [f"    ({rust(b)}, {rust(o)})," for b, o in fallbacks]
    lines += [
        "];",
        "",
        "/// Our settings with no \"nil\", an entry that does not apply, which Bambu has a",
        "/// list for that may hold one, and whether ours has one value",
        "/// (`ConfigOptionDef::nullable`, `is_scalar`).",
        "pub(super) const WITHOUT_NIL: &[(&str, bool)] = &[",
    ]
    lines += [f"    ({rust(k)}, {str(one).lower()})," for k, one in no_nil]
    lines += [
        "];",
        "",
        "/// Bambu's settings the reference looked at and does not have",
        "/// (Format/BambuUiKeys.cpp `reviewed_missing`), for a test to hold the notes",
        "/// against.",
        "#[cfg(test)]",
        "pub(super) const REVIEWED_MISSING: &[&str] = &[",
    ]
    lines += [f"    {rust(k)}," for k in missing]
    lines += [
        "];",
        "",
        "/// What a percentage of one of our options is of (`ratio_over`).",
        "pub(super) const RATIO_OVER: &[(&str, &str)] = &[",
    ]
    lines += [f"    ({rust(k)}, {rust(v)})," for k, v in sorted(ratio.items())]
    lines += [
        "];",
        "",
        "/// The filament options our full settings keep per flow variant",
        "/// (`filament_flow_variant_options`).",
        "pub(super) const FILAMENT_FLOW_VARIANT: &[&str] = &[",
    ]
    lines += [f"    {rust(k)}," for k in flow]
    lines += ["];", ""]
    text = "\n".join(lines)

    if check:
        try:
            with open(out, encoding="utf-8") as f:
                if f.read() == text:
                    print("up to date")
                    return
        except FileNotFoundError:
            pass
        raise SystemExit(f"{out} is not what tools/make_bambu_keys.py would write")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"{len(defs)} Bambu keys, {len(translations)} enum translations, {len(alias_rows)} renamed keys, "
          f"{len(enum_rows)} enum spellings, {len(imports)} enum values read back, {len(unmatched)} without ours, "
          f"{len(no_nil)} without a nil, {len(ratio)} ratios, {len(flow)} flow-variant options")


main()
