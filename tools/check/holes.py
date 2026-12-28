"""Asks osv.dev if there are known security holes in the libraries that this is built on.

Usage: python -I tools/check/holes.py [NAME ...]     with names: these packages from PyPI, in their newest versions
"""
import json
import sys
import tomllib
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def ask(url, question=None):
    data = json.dumps(question).encode() if question else None
    with urllib.request.urlopen(urllib.request.Request(url, data, {"Content-Type": "application/json"}), timeout=60) as answer:
        return json.load(answer)


def main():
    if sys.argv[1:]:
        packages = [("PyPI", name, ask(f"https://pypi.org/pypi/{name}/json")["info"]["version"]) for name in sys.argv[1:]]
    else:
        locked = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"]
        # Without a source, it is one of our own.
        packages = [("crates.io", one["name"], one["version"]) for one in locked if "source" in one]
    questions = [{"package": {"ecosystem": system, "name": name}, "version": version} for system, name, version in packages]
    results = ask("https://api.osv.dev/v1/querybatch", {"queries": questions})["results"]
    holes, known = 0, set()
    for (_, name, version), result in zip(packages, results, strict=True):
        for hole in result.get("vulns", []):
            about = ask(f"https://api.osv.dev/v1/vulns/{hole['id']}")
            # The same one can be there under several names.
            names = {hole["id"], *about.get("aliases", [])}
            if names & known:
                continue
            known |= names
            holes += 1
            fixed = [event["fixed"] for one in about.get("affected", []) for part in one.get("ranges", [])
                     if part["type"] != "GIT" for event in part["events"] if "fixed" in event]
            print(f"{name} {version}: {', '.join(sorted(names))}, fixed in {', '.join(fixed) or 'no version yet'}")
            print("    " + (about.get("summary") or about.get("details", "").splitlines()[0])[:200])
    print(f"{len(packages)} packages, {holes} known holes")
    sys.exit(holes > 0)


main()
