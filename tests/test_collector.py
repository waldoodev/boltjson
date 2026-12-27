"""Large documents are read without Python's garbage collector. Nobody must be able to notice that, except for the time."""
import collections
import dataclasses
import enum
import gc
import json
import sys
import threading
import typing

import pytest

import boltjson
from things import outcome

SMALL = b'{"a": [1, {}]}'
LARGE = json.dumps([{"id": i, "tags": [[], {}]} for i in range(20_000)]).encode()
BROKEN = LARGE[:-1]
WRONG = LARGE.replace(b"19000", b"19000x")


@dataclasses.dataclass
class Row:
    id: int
    tags: list[typing.Any]
    more: list[str] = dataclasses.field(default_factory=list)


FROZEN = dataclasses.make_dataclass("FROZEN", [("id", int), ("tags", typing.Any)], frozen=True)
SLOTS = dataclasses.make_dataclass("SLOTS", [("id", int), ("tags", typing.Any)], slots=True)
NAMED = typing.NamedTuple("NAMED", [("id", int), ("tags", typing.Any)])
PARTS = typing.TypedDict("PARTS", {"id": int})
OLD = collections.namedtuple("OLD", "id tags")


def is_locked():
    return getattr(sys, "_is_gil_enabled", lambda: True)()


@pytest.fixture(autouse=True)
def leave_it_as_it_was():
    yield
    gc.enable()


@pytest.mark.parametrize("is_enabled", [True, False])
def test_it_is_on_or_off_as_before(is_enabled):
    gc.enable() if is_enabled else gc.disable()
    for document in (SMALL, LARGE, BROKEN, WRONG, b"", LARGE.decode(), bytearray(LARGE)):
        outcome(boltjson.loads, document)
        assert gc.isenabled() == is_enabled
        outcome(boltjson.loads, document, repair=True)
        assert gc.isenabled() == is_enabled
        for kind in (list[Row], list[str], int):
            for repair in (False, True):
                outcome(boltjson.loads, document, type=kind, repair=repair)
                assert gc.isenabled() == is_enabled
    stream = boltjson.Stream()
    for i in range(0, len(LARGE), 50_000):
        stream.feed(LARGE[i:i + 50_000])
        assert gc.isenabled() == is_enabled
    assert stream.close() == json.loads(LARGE)
    assert gc.isenabled() == is_enabled


@pytest.mark.parametrize("kind", [None, list[Row], list[FROZEN], list[SLOTS], list[NAMED], list[PARTS], list[OLD], list[Row | None]])
def test_there_are_no_collections_meanwhile(kind):
    if not is_locked():
        pytest.skip("others could need it meanwhile")
    kept = boltjson.loads(LARGE, type=kind)
    gc.collect()
    phases = []
    gc.callbacks.append(lambda phase, info: phases.append(phase))
    try:
        for _ in range(5):
            kept = boltjson.loads(LARGE, type=kind)
            # From 3.12 on, a collection that is due runs a bit later.
            during = len(phases)
        assert during == 0
    finally:
        gc.callbacks.pop()
    assert len(kept) == 20_000


def classes_with_code(work):
    """All ways in which code of the user can run while a document is read."""
    @dataclasses.dataclass
    class After(Row):
        def __post_init__(self):
            work()

    @dataclasses.dataclass(frozen=True)
    class FrozenAfter(FROZEN):
        def __post_init__(self):
            work()

    @dataclasses.dataclass(init=False)
    class Own(Row):
        def __init__(self, id, tags):
            work()

    @dataclasses.dataclass
    class New(Row):
        def __new__(cls, *args, **named):
            work()
            return super().__new__(cls)

    @dataclasses.dataclass
    class Factory:
        id: int
        x: int = dataclasses.field(default_factory=work)

    @dataclasses.dataclass
    class Setter:
        id: int

        def __setattr__(self, name, value):
            work()

    class Property:
        id = property(lambda self: 1, lambda self, value: work())

    child = dataclasses.make_dataclass("child", [("id", int, dataclasses.field())], bases=(Property,))
    frozen = dataclasses.make_dataclass("frozen", [("id", int, dataclasses.field())], bases=(Property,), frozen=True)

    class Named(NAMED):
        def __new__(cls, *args):
            work()
            return super().__new__(cls, *args)

    class Started(NAMED):
        def __init__(self, *args):
            work()

    class Number(int):
        def __new__(cls, value):
            work()
            return super().__new__(cls, value)

    class Missing(enum.Enum):
        A = "a"

        @classmethod
        def _missing_(cls, value):
            work()
            return cls.A

    class Plain:
        def __init__(self, id: int):
            work()

    return [After, FrozenAfter, Own, New, Factory, Setter, child, frozen, Named, Started, dict[str, typing.Union[Number, list]],
            typing.TypedDict("wrapped", {"id": Missing}), Plain, Plain | dict[str, str]]


SMALL_KINDS = [enum.Enum("Simple", {"A": "a"}), dataclasses.make_dataclass("Row", [("a", int)]), typing.NamedTuple("Pair", [("a", int)]), typing.TypedDict("Told", {"a": int})]


def test_code_of_the_user_can_do_what_it_wants_with_it():
    """It is on as always when code of the user runs, and what this code does with it stays like that."""
    seen = []
    for kind in classes_with_code(lambda: seen.append(gc.isenabled())):
        seen.clear()
        boltjson.loads(LARGE, type=list[kind])
        assert seen == [True] * 20_000, kind
        # What comes after it has no code of the user. That changes nothing.
        for simple in SMALL_KINDS:
            seen.clear()
            boltjson.loads(b'[%s, []]' % LARGE, type=tuple[list[kind], list[simple]])
            assert seen == [True] * 20_000, (kind, simple)
    for kind in classes_with_code(lambda: gc.disable()):
        boltjson.loads(LARGE, type=list[kind])
        assert not gc.isenabled(), kind
        gc.enable()


def test_garbage_goes_away_later():
    """What others leave behind does not stay forever."""
    if not is_locked():
        pytest.skip("this Python waits until it needs a lot more memory than before")

    class Loop:
        alive = 0

        def __init__(self):
            self.me = self
            Loop.alive += 1

        def __del__(self):
            Loop.alive -= 1

    document = LARGE[:LARGE.index(b"}, {", 40_000) + 1] + b"]"
    most = 0
    for _ in range(4000):
        Loop()
        boltjson.loads(document)
        most = max(most, Loop.alive)
    # Python collects them after some hundred new objects. From 3.13 on, that can be 2000.
    assert most < 3000


def test_other_threads_do_not_see_it():
    if not is_locked():
        pytest.skip("it stays on in this Python")
    seen, stop = set(), threading.Event()

    def watch():
        while not stop.is_set():
            seen.add(gc.isenabled())

    def work():
        for _ in range(20):
            boltjson.loads(LARGE)

    threads = [threading.Thread(target=work) for _ in range(4)]
    watcher = threading.Thread(target=watch)
    for thread in (watcher, *threads):
        thread.start()
    for thread in threads:
        thread.join()
    stop.set()
    watcher.join()
    assert seen == {True}
    assert gc.isenabled()
