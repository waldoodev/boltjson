"""Writes THIRD-PARTY.md: the licenses of everything that ends up inside the package for Python.

Usage: python tools/build/third_party.py [--check]
"""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WHERE = ROOT / "THIRD-PARTY.md"
START = """# Licenses of others

These libraries are compiled into the package for Python. Thank you to everybody who has worked on them!
This list is made by `tools/build/third_party.py`.
"""


def linked():
    """The packages that are linked into the library, without those that only run while it is compiled."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    found = json.loads(subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout)
    packages = {package["id"]: package for package in found["packages"]}
    nodes = {node["id"]: node for node in found["resolve"]["nodes"]}
    open_ones = [package for package in packages if packages[package]["name"] == "boltjson-python"]
    seen = set()
    while open_ones:
        package = open_ones.pop()
        is_macro = any("proc-macro" in target["kind"] for target in packages[package]["targets"])
        if package in seen or is_macro:
            continue
        seen.add(package)
        for other in nodes[package]["deps"]:
            if any(kind["kind"] is None for kind in other["dep_kinds"]):
                open_ones.append(other["pkg"])
    # Those of this repository have no source.
    return sorted((packages[package] for package in seen if packages[package]["source"]), key=lambda one: one["name"])


def main():
    parts = [START]
    for package in linked():
        folder = Path(package["manifest_path"]).parent
        files = sorted(path for path in folder.iterdir() if path.name.upper().startswith("LICENSE"))
        # All of them can be used under the MIT license, so that is the one that is taken.
        chosen = [path for path in files if "MIT" in path.name.upper()] or files
        assert chosen and "MIT" in package["license"], (package["name"], package["license"], files)
        link = package["repository"] or f"https://crates.io/crates/{package['name']}"
        text = chosen[0].read_text(encoding="utf-8").strip()
        parts.append(f"## {package['name']}\n\n<{link}>, {package['license']}\n\n```\n{text}\n```\n")
    text = "\n".join(parts)
    if "--check" in sys.argv:
        sys.exit(0 if WHERE.read_text(encoding="utf-8") == text else "THIRD-PARTY.md is not up to date")
    WHERE.write_text(text, encoding="utf-8", newline="\n")
    print("wrote", WHERE.name, "with", len(parts) - 1, "libraries")


main()
