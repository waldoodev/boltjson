"""Whatever happens, all memory has to come back in the end."""
import dataclasses
import datetime
import decimal
import gc
import itertools
import json
import random
import sys
import typing
import uuid

import pytest

import boltjson
from test_types import Box, Cat, Dog, User, own_class, own_new
from things import SEED, Color, Items, Members, Point, Slots, Text, outcome, swap, value

DOCUMENT = json.dumps([{"id": i, "name": f"name {i}", "é": ["漢字", 1.5, None, {"a": [i, {}]}]} for i in range(300)],
                      ensure_ascii=False).encode()


COUNTER = itertools.count()


class Unknown:
    pass


def default(thing):
    return {"a": [str(type(thing)), {"b": Text("c")}]}


def failing(thing):
    raise ValueError("no")


def new_strings():
    """Objects that nobody has seen before, so that their names and texts are not remembered yet."""
    return json.loads(DOCUMENT)


def new_date():
    """Not with `date.today()`: that makes a new string each time, and Python itself keeps some of them."""
    return datetime.date(2026, 1, 1 + next(COUNTER) % 31)


def in_pieces(document, repair=False, close=True, look=True):
    stream = boltjson.Stream(repair=repair)
    for i in range(0, len(document), 97):
        stream.feed(document[i:i + 97])
        if look:
            stream.value
    return stream.close() if close else stream


PETS = json.dumps([{"kind": "cat", "lives": i} if i % 3 else {"age": i, "kind": "dog", "friends": [{"kind": "cat"}]} for i in range(300)]).encode()
USERS = json.dumps([{"id": i, "name": f"name {i}", "tags": ["a", "é"], "boss": {"id": 5, "name": "Bo"}, "x": [1]} for i in range(100)]).encode()
CLASSES = [own_new(), own_class()]
IDS = json.dumps([{"id": f"12345678-1234-4234-8234-{i:012}", "more": ["0" * 32]} for i in range(100)]).encode()


@dataclasses.dataclass
class FailsAfter:
    a: int
    b: object = None

    def __post_init__(self):
        if self.a == 5:
            raise ValueError("no")


class FailsBefore:
    def __init__(self, a: int, b: object = None):
        if a == 5:
            raise KeyError(a, b)
        self.a, self.b = a, b


def code_that_fails():
    document = b'[{"a": 1, "b": [2]}, {"a": 5, "b": "x"}]'
    assert outcome(boltjson.loads, document, type=list[FailsAfter]) == "ValidationError"
    with pytest.raises(KeyError):
        boltjson.loads(document, type=list[FailsBefore])
NOT_KEPT = typing.Annotated[list[User | Cat | Box[int]], {}]


def typed(document, kind, **options):
    return lambda: outcome(boltjson.loads, document, type=kind, **options)


RNG = random.Random(SEED)
VALUES = swap([value(RNG) for _ in range(300)], boltjson)
ALL_OPTIONS = boltjson.OPT_INDENT_2 | boltjson.OPT_SORT_KEYS | boltjson.OPT_NON_STR_KEYS | boltjson.OPT_SERIALIZE_NUMPY

WORK = {
    "loads": lambda: boltjson.loads(DOCUMENT),
    "loads, str": lambda: boltjson.loads(DOCUMENT.decode()),
    "loads, bytearray": lambda: boltjson.loads(bytearray(DOCUMENT)),
    "loads, with a mistake": lambda: [outcome(boltjson.loads, DOCUMENT[:n] + b"?") for n in range(0, 20_000, 501)],
    "loads, cut off": lambda: [outcome(boltjson.loads, DOCUMENT[:n]) for n in range(0, 20_000, 501)],
    "loads, too deep": lambda: outcome(boltjson.loads, b"[" * 100_000),
    "loads, many names": lambda: boltjson.loads(json.dumps({f"name {i} {next(COUNTER) % 5}": i for i in range(1001)})),
    "repair": lambda: [boltjson.loads(DOCUMENT[7:n], repair=True) for n in range(100, 20_000, 501)],
    "repair, str": lambda: boltjson.repair("Here it is: {'a': [1, 2,, 'é\ud800'"),
    "repair, nothing": lambda: outcome(boltjson.repair, "nothing in here"),
    "typed": typed(USERS, list[User]),
    "typed, parts of it": typed(DOCUMENT, list[typing.TypedDict("Part", {"id": int, "é": tuple[str, float, None, object]})]),
    "typed, values": typed(b'{"1": ["2026-12-24", "2026-12-24T10:00:00Z", "10:00:00", 1.10, "red", 5, 7, 123456789012345678901234567890]}', dict[int, list[
        datetime.datetime | datetime.date | datetime.time | decimal.Decimal | Color | int]]),
    "typed, one of several": typed(PETS, list[Cat | Dog]),
    "typed, generic": typed(b'[{"inside": [1, 2], "more": [[3]]}]', tuple[Box[list[int]]]),
    "typed, own code": lambda: [boltjson.loads(b'[{"a": 1}, {"a": 1, "b": "x"}]', type=list[kind]) for kind in CLASSES],
    "typed, a mistake": lambda: [outcome(boltjson.loads, USERS.replace(b"%d," % n, b'"x",'), type=list[User]) for n in range(1, 100, 7)],
    "typed, broken": lambda: [outcome(boltjson.loads, USERS[:n], type=list[User]) for n in range(1, 5000, 501)],
    "typed, member is missing": typed(b'[{"id": 1, "name": "Ann"}, {"id": 1, "boss": {}}]', list[User]),
    "typed, error in own code": code_that_fails,
    "typed, unique numbers": typed(IDS, list[typing.TypedDict("WithId", {"id": uuid.UUID, "more": list[uuid.UUID]})]),
    "typed, repair": typed(USERS.replace(b'"id": 5', b'"Id": "5",'), list[User], repair=True),
    "typed, repair, one of several": typed(PETS.replace(b"cat", b"CAT")[:-1], list[Cat | Dog], repair=True),
    "typed, repair, in strings": typed(json.dumps(json.dumps({"id": "5", "name": "Ann", "boss": "none"})), User, repair=True),
    "typed, repair, does not fit": typed(USERS.replace(b'"id": 7,', b'"id": "seven",'), list[User], repair=True),
    "typed, repair, only a word": typed("Red.", Color, repair=True),
    # This one has no hash, so it is worked out again each time.
    "typed, new plans": lambda: [typed(USERS[:1000], NOT_KEPT, repair=True)() for _ in range(30)],
    "stream": lambda: in_pieces(DOCUMENT),
    "stream, repair": lambda: in_pieces(b"Here: " + DOCUMENT[:3000] + b",,", repair=True),
    "stream, not closed": lambda: in_pieces(DOCUMENT[:-100], close=False),
    "stream, a mistake": lambda: outcome(in_pieces, DOCUMENT[:5000] + b"?" + DOCUMENT[5000:]),
    "stream, long text": lambda: in_pieces(b'{"a": "' + "é long text ".encode() * 5000 + b'"}'),
    "dumps": lambda: boltjson.dumps(new_strings()),
    "dumps, from boltjson": lambda: boltjson.dumps(boltjson.loads(DOCUMENT)),
    "dumps, options": lambda: boltjson.dumps(new_strings(), option=ALL_OPTIONS),
    "dumps, all kinds of values": lambda: [outcome(boltjson.dumps, thing, option=ALL_OPTIONS) for thing in VALUES],
    "dumps, no options": lambda: [outcome(boltjson.dumps, thing) for thing in VALUES],
    "dumps, default": lambda: boltjson.dumps([Unknown(), {"a": Unknown()}] * 20, default=default),
    "dumps, default fails": lambda: outcome(boltjson.dumps, [{"a": [Unknown()]}], default=failing),
    "dumps, no default": lambda: outcome(boltjson.dumps, {"a": [1, "b", (Unknown(),)]}),
    "dumps, surrogates": lambda: outcome(boltjson.dumps, [{"a": "漢字" * 100}, {"b": ["é", "\ud800"]}]),
    "dumps, too deep": lambda: outcome(boltjson.dumps, deep()),
    "dumps, classes": lambda: boltjson.dumps([Point(1, "é"), Slots([1], 2), Members(a=1), Items([1]), Color.RED, Text("a")]),
    "dumps, dates": lambda: boltjson.dumps({"a": datetime.datetime.now(), "b": [new_date()]}),
    "dumps, numbers": lambda: boltjson.dumps([[i, i + 0.5, 2**60 + i, 10**30 + i] for i in range(100)]),
    "dumps, large": lambda: boltjson.dumps(["x" * 300_000, "é" * 100_000]),
}


def deep():
    thing = []
    for _ in range(1100):
        thing = [thing]
    return thing


def blocks():
    gc.collect()
    gc.collect()
    return sys.getallocatedblocks()


@pytest.mark.parametrize("name", WORK)
def test_nothing_stays(name):
    nothing_stays(WORK[name])


def nothing_stays(work):
    if not sys.getallocatedblocks():
        pytest.skip("this Python does not count them")
    growth = []
    # Names, classes and so on are remembered at first, but this has to end. A leak would never do so.
    while len(growth) < 60:
        before = blocks()
        for _ in range(4):
            work()
        growth.append(blocks() - before)
        if growth[-1] <= 1:
            return
    pytest.fail(f"each time, there are more blocks: {growth}")


def test_values_are_released():
    """Nothing keeps values that could be large."""
    class Watched(str):
        alive = 0

        def __init__(self, *_):
            Watched.alive += 1

        def __del__(self):
            Watched.alive -= 1

    things = [Watched("a"), {"a": Watched("b")}, [Watched("c")], {Watched("d"): 1}]
    before = [sys.getrefcount(thing) for thing in things]
    for option in (0, ALL_OPTIONS):
        for _ in range(10):
            boltjson.dumps(things, option=option | boltjson.OPT_NON_STR_KEYS)
    assert [sys.getrefcount(thing) for thing in things] == before
    del things
    gc.collect()
    assert Watched.alive == 0


def test_references_are_counted_right():
    """A reference too much is a leak, and one that is missing ends the program."""
    objects = [[], {}, (1, 2), "a text that is not interned é", "漢字", 10**20, 1.25, 123_456_789, Point(1), Slots(1),
               datetime.datetime.now(), Unknown(), b"bytes", boltjson.Fragment(b"1"), object]
    before = [sys.getrefcount(thing) for thing in objects]
    for thing in objects:
        for wrapped in (thing, [thing], (thing, 1), {"a": thing}, {"b": 1, "a": {"c": [thing] * 3}}, Point(thing), Slots(thing)):
            for option in (0, ALL_OPTIONS):
                outcome(boltjson.dumps, wrapped, option=option)
                outcome(boltjson.dumps, wrapped, option=option, default=lambda thing: [1, "a"])
        for wrong in (thing, bytearray(b"[1]"), memoryview(b"[1, ")):
            outcome(boltjson.loads, wrong)
            outcome(boltjson.repair, wrong)
            outcome(boltjson.Stream().feed, wrong)
    del wrapped, wrong, thing
    gc.collect()
    after = [sys.getrefcount(thing) for thing in objects]
    # The last value of a member can be remembered, if it was the same several times.
    assert all(0 <= new - old <= 2 for old, new in zip(before, after)), (before, after)
