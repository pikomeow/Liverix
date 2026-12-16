"""Build assets/material-symbols.db: every Material Symbols Rounded icon with
English and Russian keywords, gzip-packed into one file (see src/symbols.rs).

    python build.py CACHE_DIR

CACHE_DIR keeps the Google Fonts metadata and the downloaded SVGs between
runs (only missing icons are fetched). Russian keywords come from ru.txt:
`english=русское,другое` per line; an English word of the icon's name or tags
found there brings its Russian words.
"""

import gzip
import json
import os
import re
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "material-symbols.db")
META = "https://fonts.google.com/metadata/icons?key=material_symbols&incomplete=true"
SVG = "https://fonts.gstatic.com/s/i/short-term/release/materialsymbolsrounded/{}/default/24px.svg"
FAMILY = "Material Symbols Rounded"

# tags that describe the drawing, not the meaning
NOISE = {
    "app", "basic", "button", "graphic", "icon", "icons", "interface", "isolated", "line", "minimalist",
    "outline", "simple", "symbol", "ui", "ux", "vector", "web", "glyph", "material", "google", "sign",
}


def fetch(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return r.read()


def words(text):
    return re.findall(r"[a-z0-9]+", text.lower())


def main(cache):
    os.makedirs(os.path.join(cache, "svg"), exist_ok=True)
    meta_path = os.path.join(cache, "meta.json")
    if not os.path.exists(meta_path):
        with open(meta_path, "wb") as f:
            f.write(fetch(META))
    with open(meta_path, encoding="utf-8") as f:
        meta = json.loads(f.read().split("\n", 1)[1])
    icons = [i for i in meta["icons"] if FAMILY not in i.get("unsupported_families", [])]

    def svg(name):
        path = os.path.join(cache, "svg", name + ".svg")
        if not os.path.exists(path):
            data = fetch(SVG.format(name))
            with open(path, "wb") as f:
                f.write(data)
        with open(path, encoding="utf-8") as f:
            return f.read()

    with ThreadPoolExecutor(16) as pool:
        svgs = dict(zip((i["name"] for i in icons), pool.map(svg, (i["name"] for i in icons))))

    ru = {}
    with open(os.path.join(HERE, "ru.txt"), encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                en, tr = line.split("=", 1)
                ru.setdefault(en.strip(), []).extend(t.strip() for t in tr.split(",") if t.strip())

    lines = ["LVXSYM 2"]
    for i in icons:
        name = i["name"]
        if "viewBox=\"0 -960 960 960\"" not in svgs[name]:
            sys.exit(f"{name}: unexpected viewBox")
        d = " ".join(re.findall(r'<path d="([^"]+)"', svgs[name]))
        own = words(name.replace("_", " "))
        en = []
        for tag in i["tags"]:
            for w in words(tag):
                if w not in NOISE and w not in own and w not in en:
                    en.append(w)
        # the Russian for the name's own words apart: they rank like the name
        named = []
        for w in own:
            for t in ru.get(w, []):
                if t not in named:
                    named.append(t)
        rus = []
        for w in en:
            for t in ru.get(w, []):
                if t not in rus and t not in named:
                    rus.append(t)
        fields = [name.replace("_", "-"), str(i.get("popularity", 0)), " ".join(en), " ".join(named), " ".join(rus), d]
        lines.append("\t".join(fields))

    data = gzip.compress(("\n".join(lines) + "\n").encode("utf-8"), compresslevel=9, mtime=0)
    with open(OUT, "wb") as f:
        f.write(data)
    print(f"{len(icons)} icons, {len(data) // 1024} KiB -> {os.path.normpath(OUT)}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
