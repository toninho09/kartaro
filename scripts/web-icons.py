#!/usr/bin/env python3
"""Adds icons of Lucide to the file of the web interface: scripts/web-icons.py <name>...

The icons are the files of the crate `gpui-kit-assets`, so the GUI and the web interface show the same ones.
"""

import glob
import os
import re
import sys

OUT = os.path.join(os.path.dirname(__file__), "../crates/web/assets/icons.svg")
CARGO = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))

folders = sorted(glob.glob(f"{CARGO}/registry/src/*/gpui-kit-assets-*/assets/icons"))
if not folders:
    sys.exit("gpui-kit-assets is not in the cargo registry; build the GUI first")
names = set(sys.argv[1:])
if os.path.exists(OUT):
    names |= set(re.findall(r'<symbol id="([^"]+)"', open(OUT).read()))
symbols = []
for name in sorted(names):
    svg = open(f"{folders[-1]}/{name}.svg").read()
    shapes = re.sub(r"\s+", " ", re.search(r"<svg[^>]*>(.*)</svg>", svg, re.S).group(1)).strip()
    symbols.append(f'<symbol id="{name}" viewBox="0 0 24 24">{shapes}</symbol>')
with open(OUT, "w") as out:
    out.write('<svg xmlns="http://www.w3.org/2000/svg">\n' + "\n".join(symbols) + "\n</svg>\n")
print(f"{len(symbols)} icons")
