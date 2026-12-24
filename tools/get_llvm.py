"""Gets llvm-mingw, which links the Python package in the same way as the one for release.

The usual Rust for Windows without the tools of Microsoft (windows-gnu) has slow thread locals,
and PyO3 needs one of them for each call. The packages on PyPI are not made with it, so the
package for the races should not be either.
"""
import hashlib
import json
import urllib.request
import zipfile
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[1] / "bench/tools"
END = "ucrt-x86_64.zip"

release = json.loads((TOOLS / "llvm_release.json").read_bytes())
asset = next(a for a in release["assets"] if a["name"].endswith(END))
place = TOOLS / asset["name"]
if not place.exists():
    request = urllib.request.Request(asset["browser_download_url"], headers={"User-Agent": "python"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        place.write_bytes(answer.read())
found = "sha256:" + hashlib.sha256(place.read_bytes()).hexdigest()
if found != asset["digest"]:
    raise SystemExit(f"{place.name} is not what it should be: {found}")
target = TOOLS / "llvm"
with zipfile.ZipFile(place) as archive:
    names = archive.namelist()
    if any(name.startswith(("/", "\\")) or ".." in name or ":" in name for name in names):
        raise SystemExit("strange names in the archive")
    # The other kinds of processors are not needed.
    unwanted = ("i686-w64", "armv7-w64", "aarch64-w64", "arm64ec-w64")
    archive.extractall(target, [name for name in names if not any(part in name for part in unwanted)])
place.unlink()
print("in", target, [path.name for path in target.iterdir()])
