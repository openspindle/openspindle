#!/usr/bin/env python3
"""Generates the app's icon set from lucide-react's icon data (ISC licence).

Reads the names in icons.txt, resolves each through lucide-react's export map to its icon file,
and writes:

- crates/present/src/icon.rs: the `IconId` enum (one variant per distinct lucide icon);
- crates/ui/src/widgets/lucide/data.rs: each icon's SVG elements, as the ui draws them;
- crates/ui/src/widgets/lucide/LICENSE: lucide's licence, copied beside the data.

Usage, from the repository root:

    python3 tools/lucide-icons/generate.py [path/to/node_modules/lucide-react]

The default package path is the main checkout's node_modules. Nothing is downloaded.
"""

import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = pathlib.Path(__file__).resolve().parent
DEFAULT_PACKAGE = pathlib.Path("/Users/dylan/Projects/openspindle/openspindle/node_modules/lucide-react")


def kebab_to_pascal(name):
    return "".join(part[:1].upper() + part[1:] for part in name.split("-"))


def read_names():
    """(name, extra) per line of icons.txt, in order."""
    out = []
    for line in (HERE / "icons.txt").read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        extra = line.startswith("+")
        out.append((line.lstrip("+"), extra))
    return out


def export_map(package):
    """lucide-react export name -> icon file stem."""
    text = (package / "dist/esm/lucide-react.mjs").read_text()
    exports = {}
    for m in re.finditer(r"export \{([^}]*)\} from '\./icons/([a-z0-9-]+)\.mjs';", text):
        for part in m.group(1).split(","):
            alias = part.strip().removeprefix("default as ").strip()
            exports[alias] = m.group(2)
    return exports


ELEMENT = re.compile(r'\[\s*"(\w+)",\s*\{(.*?)\}\s*\]', re.S)
ATTR = re.compile(r'([A-Za-z][\w-]*|"[^"]+"):\s*"([^"]*)"')


def icon_elements(package, stem):
    text = (package / f"dist/esm/icons/{stem}.mjs").read_text()
    m = re.search(r"node:\s*(\[.*?\])\s*(?:,\s*aliases|\n\};)", text, re.S)
    if not m:
        raise SystemExit(f"{stem}: no node data")
    elements = []
    for tag, attrs in ELEMENT.findall(m.group(1)):
        values = {k.strip('"'): v for k, v in ATTR.findall(attrs)}
        values.pop("key", None)
        elements.append((tag, values))
    return elements


def num(values, key, default=None):
    if key not in values:
        if default is None:
            raise SystemExit(f"missing {key} in {values}")
        return default
    return float(values[key])


def f32(v):
    text = repr(float(v))
    return text if "." in text or "e" in text else text + ".0"


def points(values):
    raw = [float(v) for v in re.split(r"[\s,]+", values["points"].strip()) if v]
    return "&[" + ", ".join(f32(v) for v in raw) + "]"


def rust_element(tag, values):
    if values.get("fill") not in (None, "none"):
        raise SystemExit(f"filled {tag}: the ui draws strokes only (add fills to svg.rs first)")
    for key in values:
        if key not in ("d", "cx", "cy", "r", "rx", "ry", "x", "y", "width", "height", "x1", "y1", "x2", "y2", "points", "fill"):
            raise SystemExit(f"unsupported attribute {key} on {tag}")
    if tag == "path":
        body = f'El::Path("{values["d"]}")'
    elif tag == "circle":
        body = f"El::Circle({f32(num(values, 'cx', 0))}, {f32(num(values, 'cy', 0))}, {f32(num(values, 'r'))})"
    elif tag == "ellipse":
        body = (
            f"El::Ellipse({f32(num(values, 'cx', 0))}, {f32(num(values, 'cy', 0))}, "
            f"{f32(num(values, 'rx'))}, {f32(num(values, 'ry'))})"
        )
    elif tag == "rect":
        rx = values.get("rx", values.get("ry", "0"))
        ry = values.get("ry", rx)
        body = (
            f"El::Rect {{ x: {f32(num(values, 'x', 0))}, y: {f32(num(values, 'y', 0))}, "
            f"w: {f32(num(values, 'width'))}, h: {f32(num(values, 'height'))}, "
            f"rx: {f32(float(rx))}, ry: {f32(float(ry))} }}"
        )
    elif tag == "line":
        body = (
            f"El::Line({f32(num(values, 'x1', 0))}, {f32(num(values, 'y1', 0))}, "
            f"{f32(num(values, 'x2', 0))}, {f32(num(values, 'y2', 0))})"
        )
    elif tag == "polyline":
        body = f"El::Polyline({points(values)})"
    elif tag == "polygon":
        body = f"El::Polygon({points(values)})"
    else:
        raise SystemExit(f"unsupported element {tag}")
    return body


def main():
    package = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_PACKAGE
    exports = export_map(package)
    icons = []  # (variant, stem, [ts names], extra)
    by_stem = {}
    for name, extra in read_names():
        stem = exports.get(name)
        if stem is None:
            raise SystemExit(f"{name}: not exported by lucide-react")
        variant = name.removesuffix("Icon") if name.endswith("Icon") and name != "Icon" else name
        if stem in by_stem:
            entry = by_stem[stem]
            entry[2].append(name)
            # Of several names for one icon, the variant is lucide's own name when it is one.
            if variant == kebab_to_pascal(stem):
                entry[0] = variant
            continue
        entry = [variant, stem, [name], extra]
        by_stem[stem] = entry
        icons.append(entry)
    icons.sort(key=lambda e: e[0])

    # present: the IconId enum.
    lines = [
        "//! The icons view models name: lucide icons, drawn by the ui from lucide's own path data.",
        "//!",
        "//! Generated by `tools/lucide-icons/generate.py` from `tools/lucide-icons/icons.txt`; do not",
        "//! edit by hand. Each variant's comment gives its lucide name.",
        "",
        "/// A lucide icon.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]",
        "pub enum IconId {",
    ]
    for variant, stem, ts, extra in icons:
        lines.append(f"    /// `{stem}`.")
        lines.append(f"    {variant},")
    lines += [
        "}",
        "",
        "impl IconId {",
        "    /// Every icon, in name order.",
        "    pub const ALL: &'static [IconId] = &[",
    ]
    lines += [f"        IconId::{v}," for v, *_ in icons]
    lines += [
        "    ];",
        "",
        "    /// Its lucide name (`circle-alert`).",
        "    pub const fn name(self) -> &'static str {",
        "        match self {",
    ]
    lines += [f'            IconId::{v} => "{s}",' for v, s, *_ in icons]
    lines += ["        }", "    }", "}", ""]
    (ROOT / "crates/present/src/icon.rs").write_text("\n".join(lines))

    # ui: the elements.
    out = [
        "//! Each icon's SVG elements (24 × 24 view box), from lucide-react's icon data (ISC licence,",
        "//! `LICENSE` beside this file).",
        "//!",
        "//! Generated by `tools/lucide-icons/generate.py`; do not edit by hand.",
        "",
        "use openspindle_present::IconId;",
        "",
        "use super::svg::El;",
        "",
        "/// The elements of `icon`, in drawing order.",
        "pub(super) fn elements(icon: IconId) -> &'static [El] {",
        "    match icon {",
    ]
    for variant, stem, _ts, _extra in icons:
        els = icon_elements(package, stem)
        body = [rust_element(tag, values) for tag, values in els]
        out.append(f"        IconId::{variant} => &[")
        out += [f"            {b}," for b in body]
        out.append("        ],")
    out += ["    }", "}", ""]
    (ROOT / "crates/ui/src/widgets/lucide/data.rs").write_text("\n".join(out))
    (ROOT / "crates/ui/src/widgets/lucide/LICENSE").write_text((package / "LICENSE").read_text())
    # As `cargo fmt` leaves them, so a run that changes nothing shows no diff.
    subprocess.run(
        ["rustfmt", "--edition", "2024", "crates/present/src/icon.rs", "crates/ui/src/widgets/lucide/data.rs"],
        cwd=ROOT,
        check=True,
    )
    print(f"{len(icons)} icons")


if __name__ == "__main__":
    main()
