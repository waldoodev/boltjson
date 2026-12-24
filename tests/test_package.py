"""The files of the package, and when they are imported."""
import modulefinder
import subprocess
import sys
from pathlib import Path

import boltjson

PACKAGE = Path(boltjson.__file__).parent
MODULES = {".".join(("boltjson", *file.relative_to(PACKAGE).with_suffix("").parts)).removesuffix(".__init__")
           for file in PACKAGE.rglob("*.py")}


def test_types_are_imported_late():
    code = """
import sys
sys.path[:0] = [sys.argv[1]]
import boltjson
boltjson.loads('{"a": [1.5]}', repair=True)
print(*sorted(name for name in sys.modules if name.startswith("boltjson")))
boltjson.loads("5", type=int)
print(*sorted(name for name in sys.modules if name.startswith("boltjson")))
"""
    done = subprocess.run([sys.executable, "-I", "-c", code, str(PACKAGE.parent)], capture_output=True, text=True, timeout=100)
    assert done.stderr == ""
    before, after = map(set, map(str.split, done.stdout.splitlines()))
    assert before == {"boltjson", "boltjson.boltjson", "boltjson.boltjson.only_one_interpreter"} & after
    assert after - before == MODULES - {"boltjson", "boltjson.__main__"}


def test_all_modules_are_found(tmp_path):
    # Programs that pack a whole program into one file look into the code for what it imports. They cannot see what the part
    # in Rust does.
    script = tmp_path / "program.py"
    script.write_text("import boltjson\n")
    finder = modulefinder.ModuleFinder([str(PACKAGE.parent)])
    finder.run_script(str(script))
    assert MODULES - {"boltjson.__main__"} <= finder.modules.keys()
