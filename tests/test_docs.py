"""What the README and the pages in docs/ say is true."""
import dataclasses
import datetime
import doctest
import importlib.util
import json
import re
import sys
import types
import typing
from pathlib import Path

import boltjson
import pytest

ROOT = Path(__file__).resolve().parents[1]
PAGES = [path for path in (ROOT / "README.md", *sorted((ROOT / "docs").glob("*.md"))) if path.exists()]


def code_blocks(page, language):
    """The contents of the blocks for one language. A fence can have more than three backticks, and only one that is
    as long ends the block."""
    found = re.findall(rf"^(`{{3,}}){language}\n(.*?)^\1$", page.read_text(encoding="utf-8"), re.M | re.S)
    return [text for _, text in found]


SESSIONS = [(page, block) for page in PAGES for block in code_blocks(page, "python") if ">>>" in block]
ROWS = re.findall(r"^\| `(.*?)` \| `(.*?)` \|$", (ROOT / "docs/repair.md").read_text(encoding="utf-8"), re.M)
TYPED = re.findall(r"^\| `(.*?)` \| `(.*?)` \| `(.*?)` \|$", (ROOT / "docs/types.md").read_text(encoding="utf-8"), re.M)


def test_there_is_something_to_check():
    assert len(SESSIONS) >= 5 and len(ROWS) > 30 and len(TYPED) > 15


@pytest.mark.parametrize("page, block", SESSIONS, ids=lambda part: getattr(part, "name", ""))
def test_sessions(page, block, monkeypatch):
    if "pydantic" in block:
        pytest.importorskip("pydantic")
    # The first block of a page has the imports for the others.
    first = next(text for other, text in SESSIONS if other == page)
    # Classes look for the module that they are in.
    module, problems = types.ModuleType("page"), []
    monkeypatch.setitem(sys.modules, "page", module)
    for text in dict.fromkeys([first, block]):
        test = doctest.DocTestParser().get_doctest(text, {}, page.name, str(page), 0)
        test.globs = vars(module)
        result = doctest.DocTestRunner(verbose=False).run(test, out=problems.append, clear_globs=False)
        assert test.examples and not result.failed, "".join(problems)


@pytest.mark.parametrize("text, result", ROWS)
def test_repairs(text, result):
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads(text)
    found = boltjson.loads(text, repair=True)
    assert json.dumps(found) == json.dumps(json.loads(result))


@dataclasses.dataclass
class Review:
    stars: int
    mood: typing.Literal["good", "bad"]
    tags: list[str]
    would_buy_again: bool | None = None


@pytest.mark.parametrize("text, kind, result", TYPED)
def test_types(text, kind, result):
    names = {"Review": Review, "Literal": typing.Literal, "date": datetime.date}
    kind, result = eval(kind.replace("\\|", "|"), names), eval(result, names)
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads(text, type=kind)
    found = boltjson.loads(text, type=kind, repair=True)
    assert (type(found), found) == (type(result), result)


def test_rust_code():
    """The README of the Rust package is tested with the package. It has the same example."""
    blocks = code_blocks(ROOT / "README.md", "rust")
    assert blocks and set(blocks) <= set(code_blocks(ROOT / "crates/core/README.md", "rust"))


@pytest.mark.parametrize("name", ["LICENSE-MIT", "LICENSE-APACHE"])
@pytest.mark.parametrize("package", ["core", "derive"])
def test_licenses(package, name):
    """What people download from crates.io needs them as well."""
    assert (ROOT / "crates" / package / name).read_bytes() == (ROOT / name).read_bytes()


def test_other_python_code():
    """The blocks without results at least have to run."""
    count = 0
    for page in PAGES:
        for block in code_blocks(page, "python"):
            if "import numpy" in block:
                if importlib.util.find_spec("numpy"):
                    around = {"__name__": __name__}
                    exec(compile(block, page.name, "exec"), around)
                    assert (around["first"].index, around["first"].embedding.tolist()) == (0, [0.25, -1.5])
            elif ">>>" not in block:
                shown = []
                around = {"boltjson": boltjson, "answer": '{"items": [{"a": 1}, {"a": 2}, {"a": 3}],}', "show": shown.append}
                if "boltjson.Stream()" in block:
                    around["answer"] = ['{"items": [{"a": 1}, {"a"', ': 2}, {"a": 3', '}]}']
                exec(compile(block, page.name, "exec"), around)
                if "show(item)" in block:
                    assert shown == [{"a": 1}, {"a": 2}] and around["result"]["items"] == [*shown, {"a": 3}]
                else:
                    assert around["data"] == {"items": [{"a": 1}, {"a": 2}, {"a": 3}]}
                count += 1
    assert count >= 1
