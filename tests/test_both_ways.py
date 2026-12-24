"""There is a fast way to write, which looks right into the objects of Python, and one that asks Python for everything.
Both must give the same text. The other tests compare the fast one with orjson, but that is not there for all versions of
Python."""
import os
import subprocess
import sys
from pathlib import Path

import pytest

import boltjson
from things import ROUNDS, SEED

SCRIPT = Path(__file__).with_name("both_ways.py")
COUNT = 400


def results(is_safe, *arguments):
    environment = {**os.environ, "BOLTJSON_SAFE": "1" if is_safe else "0", "PYTHONUTF8": "1"}
    command = [sys.executable, str(SCRIPT), *map(str, arguments)]
    done = subprocess.run(command, env=environment, capture_output=True, text=True, encoding="utf-8", timeout=300)
    assert (done.returncode, done.stderr) == (0, "")
    return done.stdout.splitlines()


@pytest.mark.parametrize("part", range(3 * ROUNDS))
def test_both_ways(part):
    if not boltjson._is_direct():
        pytest.skip("there is just one way")
    seed = 1000 * SEED + part
    fast, safe = results(False, seed, COUNT), results(True, seed, COUNT)
    assert len(fast) == len(safe) == COUNT
    wrong = [number for number, (a, b) in enumerate(zip(fast, safe)) if a != b]
    if wrong:
        assert results(False, seed, COUNT, wrong[0]) == results(True, seed, COUNT, wrong[0])
        pytest.fail(f"{len(wrong)} are different, but not each time")
