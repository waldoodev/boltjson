"""Whatever happens, all memory has to come back in the end."""
import datetime
import gc
import itertools
import json
import random
import sys

import pytest

import boltjson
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
    if not sys.getallocatedblocks():
        pytest.skip("this Python does not count them")
    work = WORK[name]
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
