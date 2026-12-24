"""The program for the terminal: python -m boltjson"""
import json
import subprocess
import sys
from pathlib import Path

import boltjson
import pytest

PROGRAM = Path(__file__).resolve().parents[1] / "python/boltjson/__main__.py"
VALUE = {"name": "Ann é 漢 😀", "a": [1, 2.5, None, True], "big": 2**70, "empty": [{}, []]}


def run(*args, text=b""):
    """Returns the exit code, what was written, and what was written about errors."""
    done = subprocess.run([sys.executable, str(PROGRAM), *map(str, args)], input=text, capture_output=True, timeout=100)
    return done.returncode, done.stdout, done.stderr.decode("utf-8", "replace").replace("\r\n", "\n")


def test_all_ways_to_write():
    text = json.dumps(VALUE).encode()
    pretty = boltjson.dumps(VALUE, option=boltjson.OPT_INDENT_2) + b"\n"
    assert json.loads(pretty) == VALUE
    assert run(text=text) == run("-", text=text) == (0, pretty, "")
    both = boltjson.dumps(VALUE, option=boltjson.OPT_INDENT_2 | boltjson.OPT_SORT_KEYS) + b"\n"
    assert run("--sort-keys", text=text) == run("-s", text=text) == (0, both, "")
    assert run("--compact", text=text) == run("-c", text=text) == (0, boltjson.dumps(VALUE) + b"\n", "")
    assert run("-cs", text=text) == (0, boltjson.dumps(VALUE, option=boltjson.OPT_SORT_KEYS) + b"\n", "")


@pytest.mark.parametrize("encoding", ["utf-8", "utf-8-sig", "utf-16", "utf-16-le", "utf-16-be", "utf-32"])
def test_files(tmp_path, encoding):
    file = tmp_path / "a file.json"
    file.write_bytes(json.dumps(VALUE, ensure_ascii=False).encode(encoding))
    assert run("-c", file) == (0, boltjson.dumps(VALUE) + b"\n", "")


def test_repair():
    text = "Sure!\n```json\n{name: 'Ann', tags: ['a', 'b',], \"note\": \"she said \"hi\"\", done: Tru".encode()
    fixed = b'{"name":"Ann","tags":["a","b"],"note":"she said \\"hi\\"","done":true}\n'
    assert run("--repair", "--compact", text=text) == run("-rc", text=text) == (0, fixed, "")
    assert run("-rc", text=fixed) == (0, fixed, "")


def test_errors(tmp_path):
    assert run(text=b"[1, 2, ]") == (
        1, b"", "boltjson: there is nothing after this comma: line 1 column 8 (char 7) (--repair can help)\n")
    for args, text, part, is_broken in [
        ([], b"", "line 1 column 1", True),
        ([], b'["\xff"]', "UTF-8", True),
        (["-r"], b"nothing in here", "line 1 column 1", False),
        # Half of a character in UTF-16
        ([], b"\xff\xfe\x00", "", False),
        ([tmp_path], b"", "", False),
        ([tmp_path / "missing.json"], b"", "missing.json", False),
    ]:
        code, out, error = run(*args, text=text)
        assert (code, out) == (1, b"") and error.startswith("boltjson: ") and part in error and error.count("\n") == 1
        assert error.endswith(" (--repair can help)\n") == is_broken
    assert run("--what")[0] == 2


def test_version():
    code, out, error = run("--version")
    assert (code, out.decode().strip(), error) == (0, f"boltjson {boltjson.__version__}", "")


def test_a_reader_that_stops():
    """Like `boltjson big.json | head`."""
    program = subprocess.Popen(
        [sys.executable, str(PROGRAM)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    program.stdout.close()
    program.stdin.write(json.dumps([[1]] * 100_000).encode())
    program.stdin.close()
    assert program.stderr.read() == b""
    program.stderr.close()
    assert program.wait(timeout=100) == 1
