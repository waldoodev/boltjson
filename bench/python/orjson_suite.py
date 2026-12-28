"""Runs the tests of orjson itself, but with this library in its place.

They come from its repository, unpacked in bench/rivals/orjson_repo, together with the files that
they read (among them JSONTestSuite and JSON_checker). First they run with the real orjson, to see
which ones cannot work on this computer at all.

Usage: python -I bench/python/orjson_suite.py [-v] [--python 3.15]
--python takes another version from tools/setup/get_pythons.py, and our build for it from tools/build/pythons.py.
"""
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = next((ROOT / "bench/rivals/orjson_repo").glob("orjson-*/test")).parent
PLACE = ROOT / "bench/out/orjson_suite"
PYTHON, OURS = sys.executable, ROOT / "bench/out/py"
if "--python" in sys.argv:
    version = sys.argv[sys.argv.index("--python") + 1]
    PYTHON, OURS = ROOT / "bench/tools/python" / version / "tools/python.exe", ROOT / "bench/out" / f"py_{version}"
SHIM = '''"""Stands for orjson."""
import boltjson
from boltjson import *
from boltjson import Fragment, JSONDecodeError, JSONEncodeError, dumps, loads

__version__ = "3.13.0"
globals().update({name: getattr(boltjson, name) for name in dir(boltjson) if name.startswith("OPT_")})
__all__ = ("__version__", "dumps", "Fragment", "JSONDecodeError", "JSONEncodeError", "loads", *(
    name for name in dir(boltjson) if name.startswith("OPT_")))
'''
# Tests that say what orjson refuses, and this library does it.
MORE = {
    "test_dumps_normalize_exception": "whole numbers of any size",
    "test_dict_keys_int_range_invalid": "whole numbers of any size as names",
    "test_int_128": "whole numbers of any size",
    "test_numpy_array_d1_datetime64_picoseconds": "times of numpy in all units",
    "test_numpy_array_dimension_zero": "arrays of numpy without dimensions",
    "test_numpy_array_fortran": "arrays of numpy with any layout",
    "test_numpy_array_non_contiguous_message": "arrays of numpy with any layout",
    "test_numpy_datetime_nat": "NaT is null, like NaN",
    "test_dumps_recursion_limit": "writes everything that it can read, 1024 levels",
}
# Tests for how something is called.
WORDS = {"test_dumps_module_str", "test_loads_module_str", "test_empty", "test_fragment_repr"}


def run(paths):
    env = dict(os.environ, PYTHONPATH=os.pathsep.join(map(str, paths)), PYTHONUTF8="1")
    p = subprocess.run([PYTHON, "-m", "pytest", str(PLACE / "test"), "-q", "-p", "no:cacheprovider", "--tb=short",
                        "-rfEs", "--color=no"], capture_output=True, text=True, encoding="utf-8", env=env, cwd=PLACE)
    names = set(re.findall(r"^(?:FAILED|ERROR) test\S+?::(\S+)", p.stdout, re.M))
    return p.stdout, names, p.stdout.strip().splitlines()[-1]


shutil.rmtree(PLACE, ignore_errors=True)
for name in ("test", "data"):
    shutil.copytree(SOURCE / name, PLACE / name)
(PLACE / "shim/orjson").mkdir(parents=True)
(PLACE / "shim/orjson/__init__.py").write_text(SHIM, encoding="utf-8")
text, usual, line = run([])
print("orjson: ", line)
for reason in sorted(set(re.findall(r"^SKIPPED .*", text, re.M))):
    print("   ", reason[:150])
text, failed, line = run([PLACE / "shim", OURS])
print("boltjson:", line)
(PLACE / "result.txt").write_text(text, encoding="utf-8")
unknown = 0
for name in sorted(failed):
    short = name.split("::")[-1].split("[")[0]
    if short in MORE:
        print(f"   does more: {short} ({MORE[short]})")
    elif short in WORDS:
        print(f"   other words: {short}")
    else:
        unknown += 1
        print(f"   DIFFERENT: {name}{' (with orjson too)' if name in usual else ''}")
if "-v" in sys.argv:
    print(text)
sys.exit(bool(unknown))
