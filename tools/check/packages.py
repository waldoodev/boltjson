"""Installs each package in the folder `dist` with the Python that it is for, and starts it.

Usage: python tools/check/packages.py "3.10 3.14 3.14t" PYTHON ...

There has to be one for each of these versions. A PYTHON can also have a * in it, for all that are there. pip chooses the
package, the same way as for everybody else, and a Python without one does not matter. But if there is a package that nobody
has tried, or one that does not start, this fails.
"""
import glob
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def start():
    import boltjson
    value = {"a": [1, 2.5, "\u00fc"], "b": None}
    assert boltjson.loads(boltjson.dumps(value)) == value
    assert boltjson.loads("Sure: {a: [1, 2.5, '\u00fc'], b: None", repair=True) == value
    print("starts:", sys.version.split()[0], Path(boltjson.boltjson.__file__).name)


def run(python, *args, **env):
    done = subprocess.run([python, *map(str, args)], env={**os.environ, **env}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return done.returncode == 0, done.stdout.strip()


def main():
    needed, *patterns = sys.argv[1:]
    # `cp314t` in the name of a package means Python 3.14t.
    left = {path.name.split("-")[3]: path.name for path in Path("dist").glob("*.whl")}
    missing, all_fine = set(needed.split()) - {f"{abi[2]}.{abi[3:]}" for abi in left}, True
    for python in sorted({python for pattern in patterns for python in glob.glob(pattern)}):
        with tempfile.TemporaryDirectory() as place:
            has_one, said = run(python, "-m", "pip", "install", "-q", "--no-index", "--find-links", "dist", "--no-deps", "--target", place, "boltjson")
            said = said.splitlines()[-1:]
            if has_one:
                [about] = Path(place).glob("boltjson-*.dist-info/WHEEL")
                [abi] = {line.split("-")[1] for line in about.read_text().splitlines() if line.startswith("Tag: ")}
                left.pop(abi, None)
                is_fine, *said = run(python, __file__, "--start", PYTHONPATH=place)
                all_fine &= is_fine
            print(f"{python}:", *said, flush=True)
    if left:
        print("nobody has tried", *left.values())
    if missing:
        print("there is no package for", *sorted(missing))
    sys.exit(bool(left or missing) or not all_fine)


if sys.argv[1:] == ["--start"]:
    start()
else:
    main()
