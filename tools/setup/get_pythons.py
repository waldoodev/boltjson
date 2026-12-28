"""Gets other versions of Python for Windows, only for tests. Nothing gets installed.

Usage: python -I tools/setup/get_pythons.py [3.13 3.14t ...]

They are the official ones from nuget.org (a `t` at the end is the one without a global lock), and end up in
bench/tools/python/VERSION.
"""
import base64
import hashlib
import json
import sys
import urllib.request
import zipfile
from pathlib import Path

FOLDER = Path(__file__).resolve().parents[2] / "bench/tools/python"
WANTED = ["3.10", "3.11", "3.13", "3.14", "3.15", "3.14t", "3.15t"]


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "python", "Accept-Encoding": "identity"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read()


def main():
    for wanted in sys.argv[1:] or WANTED:
        target = FOLDER / wanted
        if target.exists():
            print(wanted, "is there already")
            continue
        package = "python-freethreaded" if wanted.endswith("t") else "python"
        versions = json.loads(get(f"https://api.nuget.org/v3-flatcontainer/{package}/index.json"))["versions"]
        start = wanted.rstrip("t") + "."
        fitting = [version for version in versions if version.startswith(start) and version.replace(".", "").isdigit()]
        if not fitting:
            print(wanted, "is not there, only", versions[-3:])
            continue
        version = max(fitting, key=lambda version: [int(part) for part in version.split(".")])
        entry = json.loads(get(f"https://api.nuget.org/v3/registration5-semver1/{package}/{version}.json"))
        entry = json.loads(get(entry["catalogEntry"]))
        data = get(f"https://api.nuget.org/v3-flatcontainer/{package}/{version}/{package}.{version}.nupkg")
        found = base64.b64encode(hashlib.new(entry["packageHashAlgorithm"].lower(), data).digest()).decode()
        if found != entry["packageHash"]:
            raise SystemExit(f"{package} {version} is not what it should be")
        archive_path = FOLDER / f"{wanted}.zip"
        archive_path.parent.mkdir(parents=True, exist_ok=True)
        archive_path.write_bytes(data)
        with zipfile.ZipFile(archive_path) as archive:
            names = archive.namelist()
            if any(name.startswith(("/", "\\")) or ".." in name or ":" in name for name in names):
                raise SystemExit("strange names in the archive")
            archive.extractall(target, [name for name in names if name.startswith("tools/")])
        archive_path.unlink()
        print(wanted, "is", version, f"({len(data) / 1e6:.0f} MB)")


main()
