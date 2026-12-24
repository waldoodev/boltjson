"""Used by test_interpreters.py: several interpreters in one process, and each of them imports the library.

Usage: python interpreters.py KIND ...      one interpreter after the other: main, other, or one with its own_lock
"""
import sys

try:
    import _interpreters as interpreters
except ImportError:
    import _xxsubinterpreters as interpreters

CODE = f"""
import sys
sys.path[:] = {sys.path!r}
try:
    import boltjson
except ImportError as error:
    print("no import", flush=True)
else:
    import datetime
    when = datetime.datetime(2026, 1, 2, tzinfo=datetime.timezone.utc)
    for _ in range(3):
        text = boltjson.dumps({{"when": when, "all": [1, "two"]}})
    assert boltjson.loads(text) == {{"when": "2026-01-02T00:00:00+00:00", "all": [1, "two"]}}
    try:
        boltjson.loads("[")
    except boltjson.JSONDecodeError:
        print("works", flush=True)
"""


def run_in_another_one(has_own_lock):
    if hasattr(interpreters, "new_config"):
        interpreter = interpreters.create("isolated" if has_own_lock else "legacy")
        problem = interpreters.exec(interpreter, CODE)
        assert problem is None, problem
    else:
        interpreter = interpreters.create(isolated=has_own_lock)
        interpreters.run_string(interpreter, CODE)
    interpreters.destroy(interpreter)


for kind in sys.argv[1:]:
    if kind == "main":
        exec(CODE)
    else:
        run_in_another_one(kind == "own_lock")
