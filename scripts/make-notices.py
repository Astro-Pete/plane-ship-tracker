#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: the licence texts of every library inside the released programs.

Run it after changing dependencies. Needs cargo, and the crates to have been downloaded.
"""
import json, pathlib, subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc",
           "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"]


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


used = set()
for target in TARGETS:
    for line in cargo("tree", "-e", "normal", "--prefix", "none", "--target", target, "--format", "{p}").splitlines():
        used.add(tuple(line.split()[:2]))

packages = [p for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"]
            if (p["name"], "v" + p["version"]) in used and p["name"] != "plane-ship-tracker"]
texts, missing = {}, []
listing = []
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    name = f'{p["name"]} {p["version"]}'
    listing.append(f'{name}: {p["license"]}\n    {p["repository"] or "https://crates.io/crates/" + p["name"]}')
    files = sorted(f for f in pathlib.Path(p["manifest_path"]).parent.iterdir()
                   if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "UNLICENSE", "NOTICE")))
    if not files:
        missing.append(name)
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(name)

rule = "=" * 78
out = ["Plane and Ship Tracker includes these libraries, each under its own licence.", "",
       "rtl-sdr-rs and nusb are slightly changed copies; their source is in the vendor folder of",
       "https://github.com/Astro-Pete/plane-ship-tracker, and vendor/README.md says what changed.",
       "The source of every other library is at the address shown.",
       "The Rust standard library is also included, under MIT or Apache-2.0: https://www.rust-lang.org", "",
       *listing, ""]
if missing:
    out += ["These did not come with a licence text; the licence named above applies: " + ", ".join(missing), ""]
for text, names in sorted(texts.items(), key=lambda t: t[1][0]):
    out += [rule, "For: " + ", ".join(dict.fromkeys(names)), rule, "", text, ""]
(ROOT / "THIRD-PARTY-LICENSES.txt").write_text("\n".join(out))
print(len(packages), "libraries,", len(texts), "texts; without a text:", missing)
