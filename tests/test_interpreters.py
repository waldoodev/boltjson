"""There can be several interpreters in one process, for example in a web server. Each has its own objects, but there is only
one memory for all that the library has learned. So just the first one can use it, and all others get an ImportError."""
import os
import subprocess
import sys
from pathlib import Path

import pytest

SCRIPT = Path(__file__).with_name("interpreters.py")


@pytest.mark.parametrize("kinds, results", [
    ("main other other main", "works, no import, no import, works"),
    # What the other one has left behind must not be used by anybody.
    ("other main other", "works, no import, no import"),
    # Python does not let these have it at all, so they are not the first one.
    pytest.param("own_lock main own_lock main", "no import, works, no import, works", marks=pytest.mark.skipif(
        sys.version_info < (3, 12), reason="all of them have the same lock")),
])
def test_only_one_interpreter(kinds, results):
    environment = {**os.environ, "PYTHONPATH": os.pathsep.join(sys.path)}
    command = [sys.executable, str(SCRIPT), *kinds.split()]
    done = subprocess.run(command, env=environment, capture_output=True, text=True, timeout=100)
    assert (done.returncode, done.stderr, ", ".join(done.stdout.splitlines())) == (0, "", results)
