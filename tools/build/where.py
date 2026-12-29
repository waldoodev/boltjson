"""Prints where each of these versions of Python is, on a computer of GitHub with Windows or macOS.

Usage: python tools/build/where.py 3.10 3.14 3.14t

The release workflow gives this to maturin. If that only gets the numbers, it asks `py` on Windows. But when 3.14t has been
installed after 3.14, `py -3.14` starts 3.14t.
"""
import os
import re
import sys
from pathlib import Path

PLACE, PROCESSOR = Path(os.environ["RUNNER_TOOL_CACHE"]) / "Python", os.environ["RUNNER_ARCH"].lower()


def where(version):
    """The newest one of this version, like 3.14.2/x64 or 3.14.2/x64-freethreaded."""
    kind = PROCESSOR + ("-freethreaded" if version.endswith("t") else "")
    folder = max(PLACE.glob(f"{version.rstrip('t')}.*/{kind}"), key=age)
    return next(path for path in (folder / "python.exe", folder / "bin/python") if path.exists()).as_posix()


def age(folder):
    """3.15.0 comes after 3.15.0-rc.2."""
    version = folder.parent.name
    return "-" not in version, [int(part) for part in re.findall(r"\d+", version)]


print(*map(where, sys.argv[1:]))
