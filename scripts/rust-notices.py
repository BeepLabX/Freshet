"""Writes the third-party notices for the Rust 2.0 build (release packaging).

Lists every crate that ends up in Freshet.exe for x86_64-pc-windows-msvc (normal
dependencies only, not build tools or tests) with its license expression and the
license and notice files the crate ships.

    python -I scripts/rust-notices.py out/THIRD-PARTY-NOTICES.txt
"""
import json
import pathlib
import subprocess
import sys

TARGET = "x86_64-pc-windows-msvc"
ROOT = "freshet"
TEXTS = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")

meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET],
    check=True, capture_output=True, text=True, encoding="utf-8").stdout)
packages = {(p["name"], p["version"]): p for p in meta["packages"]}
# cargo tree applies the real feature resolution (cargo metadata unifies build
# tools' features in) and leaves out proc macros, which run only while building.
tree = subprocess.run(
    ["cargo", "tree", "-p", ROOT, "--locked", "--target", TARGET, "-e", "normal,no-proc-macro",
     "--prefix", "none", "--no-dedupe", "--format", "{p}"],
    check=True, capture_output=True, text=True, encoding="utf-8").stdout
shipped = set()
for line in tree.splitlines():
    parts = line.split()
    if len(parts) >= 2 and parts[1].startswith("v"):
        shipped.add((parts[0], parts[1][1:]))
shipped.discard((ROOT, packages_root := next(p["version"] for p in meta["packages"] if p["name"] == ROOT)))
workspace = {(p["name"], p["version"]) for p in meta["packages"] if p["id"] in set(meta["workspace_members"])}
out = ["Freshet 2.0: third-party components", "",
       "Slint is used under the Slint Royalty-free Desktop, Mobile, and Web Applications",
       "License 2.0 (shown as \"Made with Slint\" in Settings > About).",
       "Pretendard fonts: SIL Open Font License 1.1, see Pretendard-OFL.txt.", ""]
missing = []
seen = {}
for key in sorted(shipped - workspace):
    p = packages[key]
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.upper().startswith(TEXTS))
    out += ["=" * 72, f"{p['name']} {p['version']}", f"License: {p.get('license') or p.get('license_file') or 'not stated'}"]
    if p.get("repository"):
        out.append(f"Source: {p['repository']}")
    if not files:
        missing.append(p["name"])
    for f in files:
        text = f.read_text(encoding="utf-8", errors="replace").rstrip()
        if text in seen:
            out += [f"{f.name}: same text as {seen[text]}"]
        else:
            seen[text] = f"{p['name']} {f.name}"
            out += ["", f"--- {f.name} ---", text]
    out.append("")

# Crates that ship no license file are under the standard texts their license names.
standard = {"MIT": ("serde", "LICENSE-MIT"), "Apache-2.0": ("serde", "LICENSE-APACHE")}
for spdx, (crate, name) in standard.items():
    p = next(p for k, p in packages.items() if k[0] == crate and k in shipped)
    out += ["=" * 72, f"Standard {spdx} text (for the crates above that ship no license file)", "",
            (pathlib.Path(p["manifest_path"]).parent / name).read_text(encoding="utf-8").rstrip(), ""]

pathlib.Path(sys.argv[1]).write_text("\n".join(out) + "\n", encoding="utf-8")
print(f"{len(shipped - workspace)} crates, {len(missing)} without a license file: {', '.join(missing)}")
