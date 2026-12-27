"""What the tests have in common: all kinds of values, and how to compare the results."""
import collections
import dataclasses
import datetime
import enum
import gc
import itertools
import json
import math
import os
import re
import sys
import uuid

import pytest

import boltjson

try:
    import orjson
except ImportError:
    orjson = None

# Before 3.12, pydantic only takes the `TypedDict` of `typing_extensions`, and this always comes with it. The `typing` of 3.10 has no
# `Self`, no `NotRequired` and no generic named tuples yet.
if sys.version_info >= (3, 12):
    import typing as newer
else:
    try:
        import typing_extensions as newer
    except ImportError:
        import typing as newer

# There are versions of Python that it does not support, like those without the global lock.
needs_orjson = pytest.mark.skipif(orjson is None, reason="there is no orjson for this Python")

ROUNDS = int(os.environ.get("BOLTJSON_ROUNDS", "1"))
SEED = int(os.environ.get("BOLTJSON_SEED", "1"))
# Everything can take so many times as long, for computers that are not real.
PATIENCE = int(os.environ.get("BOLTJSON_PATIENCE", "1"))
HAS_LOCK = getattr(sys, "_is_gil_enabled", lambda: True)()
calls = itertools.count()


def collect():
    """Lets the garbage collector run. Without the global lock, it goes through everything there is each time, so
    there it only does so now and then."""
    if HAS_LOCK or next(calls) % 50 == 0:
        gc.collect(0)


class Color(enum.Enum):
    RED = "red"
    NUMBER = 5
    NOTHING = None


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 2**40


class Text(str):
    pass


class Number(int):
    pass


class Items(list):
    pass


class Members(dict):
    pass


@dataclasses.dataclass
class Point:
    x: object
    y: object = 2
    _hidden: object = 3


@dataclasses.dataclass(slots=True)
class Slots:
    a: object
    _hidden: object = 1
    b: object = None


@dataclasses.dataclass
class Empty:
    pass


@dataclasses.dataclass
class OnlyHidden:
    _a: int = 1


ZONES = [None, datetime.timezone.utc, datetime.timezone(datetime.timedelta(hours=5, minutes=30)),
         datetime.timezone(datetime.timedelta(hours=-3)), datetime.timezone(datetime.timedelta(seconds=-4000))]
OPTIONS = {name: getattr(boltjson, name) for name in dir(boltjson) if name.startswith("OPT_")}


def difference(a, b, way=""):
    """The first place where these are not the same, also in their types."""
    if type(a) is not type(b):
        return way, a, b
    if dataclasses.is_dataclass(a):
        pairs = [(field.name, getattr(a, field.name), getattr(b, field.name)) for field in dataclasses.fields(a)]
    elif isinstance(a, dict) and a.keys() == b.keys():
        pairs = [(name, value, b[name]) for name, value in a.items()]
    elif isinstance(a, (list, tuple, collections.deque)) and len(a) == len(b):
        pairs = [(i, *pair) for i, pair in enumerate(zip(a, b))]
    elif isinstance(a, (set, frozenset)):
        return None if a == b and sorted(map(repr, a)) == sorted(map(repr, b)) else (way, a, b)
    else:
        return None if a == b and repr(a) == repr(b) else (way, a, b)
    return next(filter(None, (difference(x, y, f"{way}/{name}") for name, x, y in pairs)), None)


def text(rng):
    kind = rng.random()
    length = int(rng.expovariate(0.08)) if rng.random() < 0.9 else rng.randrange(5000)
    if kind < 0.5:
        return "".join(rng.choices("abcdefghijklmnopqrstuvwxyz ABC0123456789_-.:/", k=length))
    if kind < 0.7:
        return "".join(rng.choices("abc\"\\\n\t\x00\x1f/\x7f", k=length))
    if kind < 0.9:
        return "".join(rng.choices("aé漢字😀ß\u2028", k=length))
    return rng.choice(["", "a", "id", "name", "0", "\"", "\\"])


def number(rng):
    kind = rng.random()
    if kind < 0.3:
        return rng.randrange(-10, 1000)
    if kind < 0.5:
        return rng.randrange(-2**63, 2**64) >> rng.randrange(64)
    if kind < 0.7:
        return round(rng.uniform(-1000, 1000), rng.randrange(8))
    if kind < 0.8:
        return math.ldexp(rng.uniform(-1, 1), rng.randrange(-1070, 1024))
    return rng.choice([0.0, -0.0, 1e16, 1e17, 1e-5, 1e-7, 1e22, 5e-324, 1.7976931348623157e308, 2**63 - 1, -2**63,
                       2**64 - 1, 2**53, 999999999, 1000000000, -999999999, -1000000000, float("nan"), float("inf")])


def moment(rng):
    when = datetime.datetime(rng.randrange(1, 10000), rng.randrange(1, 13), rng.randrange(1, 29), rng.randrange(24),
                             rng.randrange(60), rng.randrange(60), rng.choice([0, rng.randrange(10**6)]))
    kind = rng.randrange(3)
    if kind == 0:
        return when.date()
    if kind == 1:
        # Version 3.13.0 of orjson writes 0.048725 seconds as .48725 here.
        return when.time() if not 9999 < when.microsecond < 100000 else when.time().replace(microsecond=5)
    return when.replace(tzinfo=rng.choice(ZONES))


def leaf(rng):
    kind = rng.random()
    if kind < 0.35:
        return text(rng)
    if kind < 0.7:
        return number(rng)
    if kind < 0.85:
        return rng.choice([None, True, False])
    return rng.choice([
        lambda: Color.RED, lambda: Color.NUMBER, lambda: Color.NOTHING, lambda: Level.LOW, lambda: Level.HIGH,
        lambda: Text(text(rng)), lambda: Number(rng.randrange(10**12)), lambda: moment(rng), lambda: moment(rng),
        lambda: uuid.UUID(int=rng.randrange(2**128)), lambda: Items([1, "a"]), lambda: Members(b=1, a=2), lambda: Empty(),
        lambda: OnlyHidden(), lambda: (), lambda: [], lambda: {},
        lambda: orjson_fragment(b'{"a": [1, 2]}')])()


def orjson_fragment(contents):
    return Fragment(contents)


class Fragment:
    """Stands for the class of the library that is going to write it."""

    def __init__(self, contents):
        self.contents = contents


NAMES = ["id", "name", "text", "a", "b", "c", "value", "_private", "a rather long name of a member", "\"", "é", "漢字",
         "x" * 28, "x" * 29, "", "1", "2"]


def value(rng, depth=0):
    kind = rng.random()
    if depth > 5 or kind < 0.45:
        return leaf(rng)
    size = int(rng.expovariate(0.25))
    if kind < 0.55:
        return [value(rng, depth + 1) for _ in range(size)]
    if kind < 0.6:
        return tuple(value(rng, depth + 1) for _ in range(size))
    if kind < 0.65:
        return [rng.uniform(-100, 100) for _ in range(rng.choice([size, 1023, 1024, 1025, 2048, 2050]))]
    if kind < 0.7:
        length = rng.randrange(1, 6)
        rows = [[rng.uniform(-100, 100) for _ in range(length)] for _ in range(rng.choice([size, 511, 512, 513, 1030]))]
        if rows and rng.random() < 0.3:
            rows.insert(rng.randrange(len(rows) + 1), rng.choice([[1.5], [1.0, 2], [], None, (1.0, 2.0), [1.0] * 7]))
        return rows
    if kind < 0.75:
        # The same things again and again.
        names = rng.sample(NAMES, rng.randrange(1, 8))
        rows = [{name: leaf(rng) for name in names} for _ in range(3)]
        return [dict(rng.choice(rows)) for _ in range(size * 3)]
    if kind < 0.8:
        return Point(value(rng, depth + 1), value(rng, depth + 1))
    if kind < 0.85:
        return Slots(value(rng, depth + 1), 1, value(rng, depth + 1))
    names = NAMES if rng.random() < 0.8 else [text(rng) for _ in range(20)]
    return {rng.choice(names): value(rng, depth + 1) for _ in range(size)}


def swap(thing, library):
    """The same value with the fragments of the other library."""
    if type(thing) is Fragment:
        return library.Fragment(thing.contents)
    if type(thing) is list:
        return [swap(item, library) for item in thing]
    if type(thing) is tuple:
        return tuple(swap(item, library) for item in thing)
    if type(thing) is dict:
        return {name: swap(item, library) for name, item in thing.items()}
    if type(thing) is Point:
        return Point(swap(thing.x, library), swap(thing.y, library), 3)
    if type(thing) is Slots:
        return Slots(swap(thing.a, library), 1, swap(thing.b, library))
    return thing


def document(rng):
    """The text of some random value."""
    while True:
        try:
            text = boltjson.dumps(swap(value(rng), boltjson), option=rng.choice([None, boltjson.OPT_INDENT_2])).decode()
        except TypeError:
            continue
        # Some of them have an escape for everything that is not ASCII.
        return json.dumps(json.loads(text)) if rng.random() < 0.3 else text


def outcome(work, *args, **kwargs):
    try:
        return work(*args, **kwargs)
    except (TypeError, ValueError) as error:
        return type(error).__name__


def random_options(rng):
    options = 0
    for bit in OPTIONS.values():
        if rng.random() < 0.15:
            options |= bit
    return options


def right(result):
    """What orjson should have written."""
    if not isinstance(result, bytes):
        return result
    # Dataclasses without anything to write get an empty line if there are lines.
    return re.sub(rb"\{\n *\n *\}", b"{}", result)


def read(document):
    """What orjson should have read. It makes floats of whole numbers with more than 64 bits."""
    result = outcome(orjson.loads, document)
    return result if type(result) is str and result == "JSONDecodeError" else json.loads(document)


def has_odd_offset(result):
    """orjson writes offsets like +00:60, and -00:00."""
    return b":60" in result or b"-00:00" in result


def wrap(rng, thing):
    """Puts something into one more list, dict or the like."""
    return rng.choice([
        lambda: [thing], lambda: [1, thing, 2.5], lambda: (thing,), lambda: {"a": thing}, lambda: Point(thing),
        lambda: {"b": 1, "a name that is a bit longer": thing, "_c": None}, lambda: Slots(1, 2, thing),
        lambda: Items([thing]), lambda: Members(x=thing)])()
