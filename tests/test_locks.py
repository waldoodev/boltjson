"""Without the global lock, each dict and each list has a lock of its own. If something goes wrong with these, everything
stops, and nothing in the same process can say so. So these are in processes of their own."""
import os
import subprocess
import sys
from pathlib import Path

import pytest

from things import HAS_LOCK

SCRIPT = Path(__file__).with_name("locks.py")


@pytest.mark.skipif(HAS_LOCK, reason="there is only one lock")
@pytest.mark.parametrize("kind", ["references", "rows"])
def test_nothing_gets_stuck(kind):
    environment = {**os.environ, "PYTHONPATH": os.pathsep.join(sys.path)}
    done = subprocess.run([sys.executable, str(SCRIPT), kind, "3"], env=environment, capture_output=True, text=True, timeout=100)
    assert (done.returncode, done.stderr, done.stdout) == (0, "", "fine\n")
