"""Enums, classes that are made from usual ones, classes that change, dates and UUIDs.

What was found out about a class is kept for the next time. So everything here is written more than once, and sometimes
the class is another one by then."""
import dataclasses
import datetime
import enum
import itertools
import json
import random
import subprocess
import sys
import uuid
from pathlib import Path

import pytest

import boltjson
from things import OPTIONS, ROUNDS, SEED, Level, Text, collect, needs_orjson, orjson, outcome

NAMES, AS_IS = boltjson.OPT_NON_STR_KEYS, boltjson.OPT_PASSTHROUGH_SUBCLASS
ALL_PAIRS = [0, *OPTIONS.values(), *(a | b for a, b in itertools.combinations(OPTIONS.values(), 2))]


def dumps(thing, option=0, **more):
    """There must be no difference between the first time and the next ones."""
    results = [outcome(boltjson.dumps, thing, option=option, **more) for _ in range(3)]
    assert results == results[:1] * 3
    return results[0]


# Enums whose members are also something else

def enum_of(base, content, make=None, value="value"):
    class Mixed(base, enum.Enum):
        def __new__(cls, *args):
            content, value = args if len(args) == 2 else args[0]
            self = base.__new__(cls) if base in (list, dict) else base.__new__(cls, *(content if make else (content,)))
            if base in (list, dict):
                base.__init__(self, content)
            self._value_ = value
            return self

        def __init__(self, *_):
            pass

        ONE = content, value
        __hash__ = object.__hash__

    return Mixed.ONE


MIXED = {
    "str": (enum_of(str, "text é"), '"text é"'), "int": (enum_of(int, 5), "5"), "list": (enum_of(list, [1, "a"]), '[1,"a"]'),
    "dict": (enum_of(dict, {"a": None}), '{"a":null}'), "float": (enum_of(float, 0.5), None),
    "bytes": (enum_of(bytes, b"a"), None), "tuple": (enum_of(tuple, (1, 2)), None),
    "date": (enum_of(datetime.date, (2020, 1, 5), make=True), None),
}


@pytest.mark.parametrize("name", MIXED)
def test_enums_that_are_something_else(name):
    """If they are a str, an int, a list or a dict, that counts. Otherwise it is the `value` that they have as an enum."""
    member, content = MIXED[name]
    assert member.value == "value"
    text = (content or '"value"').encode()
    for option in (0, boltjson.OPT_SORT_KEYS, NAMES):
        assert dumps(member, option) == text
        assert dumps([member, {"a": member}], option) == b'[%b,{"a":%b}]' % (text, text)
        assert dumps(member, option | AS_IS) == b'"value"'
        assert dumps([member], option | AS_IS) == b'["value"]'


@needs_orjson
@pytest.mark.parametrize("name", MIXED)
def test_enums_with_all_options(name):
    member, content = MIXED[name]
    for option in ALL_PAIRS:
        for thing in (member, [member], {"a": member}, (member, 1)):
            assert dumps(thing, option) == outcome(orjson.dumps, thing, option=option), option
            assert dumps(thing, option, default=str) == outcome(orjson.dumps, thing, str, option), option
        if name == "str" and not option & NAMES:
            # orjson refuses names of any class made from str, as long as nobody asks for other names as well.
            assert json.loads(dumps({member: 1}, option)) == {"text é": 1}
        else:
            assert dumps({member: 1}, option) == outcome(orjson.dumps, {member: 1}, option=option), option


class Small(enum.IntEnum):
    ONE = 1


class Flags(enum.Flag):
    A = 1
    B = 2


class Many(enum.IntFlag):
    A = 1
    B = 2**40


class Nested(enum.Enum):
    SMALL = Small.ONE
    LEVEL = Level.HIGH
    LIST = [1, Small.ONE]
    TIME = datetime.date(2020, 1, 2)
    OBJECT = uuid.UUID(int=1)


def test_usual_enums():
    members = [Small.ONE, Flags.A, Flags.A | Flags.B, Many.B, Many.A | Many.B, *Nested]
    expected = [b"1", b"1", b"3", b"1099511627776", b"1099511627777", b"1", b"1099511627776", b"[1,1]", b'"2020-01-02"',
                b'"00000000-0000-0000-0000-000000000001"']
    for member, text in zip(members, expected, strict=True):
        assert dumps(member) == text
        assert dumps({"a": member}) == b'{"a":%b}' % text
        assert dumps({member: 1}) == "TypeError"
        if not isinstance(member.value, list):
            assert dumps({member: 1}, NAMES) == b'{"%b":1}' % text.strip(b'"')
    if sys.version_info >= (3, 11):
        class Word(enum.StrEnum):
            ONE = "one"

        assert dumps([Word.ONE, {Word.ONE: Word.ONE}]) == b'["one",{"one":"one"}]'
        assert dumps([Word.ONE, {Word.ONE: Word.ONE}], NAMES | AS_IS) == b'["one",{"one":"one"}]'


def test_enums_that_never_end():
    """The value of an enum can be another one, or even the same."""
    class Own(enum.Enum):
        A = 1
        value = property(lambda self: self)

    one = "text"
    for i in range(250):
        one = enum.Enum(f"E{i}", {"A": one}).A
    assert dumps(one) == b'"text"' and dumps({one: 1}, NAMES) == b'{"text":1}'
    for option in (NAMES, NAMES | boltjson.OPT_SORT_KEYS):
        assert dumps(Own.A, option) == dumps({Own.A: 1}, option) == "TypeError"
        assert dumps({Own.A: 1, "a": 2}, option) == "TypeError"


def test_the_value_of_an_enum_can_change():
    class Base:
        pass

    class Some(Base, enum.Enum):
        A = 1

    assert dumps(Some.A) == b"1"
    Some.A._value_ = [2]
    assert dumps(Some.A) == b"[2]"
    # Now it is something that somebody has written for it.
    Some.value = property(lambda self: ("new", self._value_))
    assert dumps(Some.A) == b'["new",[2]]'
    Some.value = property(lambda self: "newer")
    assert dumps(Some.A) == b'"newer"'
    del Some.value
    assert dumps(Some.A) == b"[2]"
    Base.value = property(lambda self: "from another class")
    assert dumps(Some.A) == b'"from another class"'
    del Base.value
    assert dumps(Some.A) == b"[2]"
    usual = vars(enum.Enum)["value"]
    enum.Enum.value = property(lambda self: "for all of them")
    try:
        assert dumps([Some.A, Flags.A]) == b'["for all of them","for all of them"]'
    finally:
        enum.Enum.value = usual
    assert dumps([Some.A, Flags.A]) == b"[[2],1]"
    del Some.A._value_
    assert dumps(Some.A) == "TypeError"
    Some.A._value_ = 3
    assert dumps(Some.A) == b"3"


# Classes made from str. Their characters are not at the usual place.

@pytest.mark.parametrize("letters", ["abc defg", "aéß", "aż漢字 é", "a😀é漢 b", "a\"\\\n\0"], ids=ascii)
def test_texts_of_other_classes(letters):
    label = enum_of(str, "x")
    for length in [*range(40), 60, 100, 160, 161, 162, 500, 5000, 20_000]:
        plain = (letters * length)[:length]
        expected = json.dumps(plain, ensure_ascii=False).encode()
        for text in (Text(plain), type("Other", (str,), {"__str__": lambda self: "wrong", "__slots__": ()})(plain)):
            for _ in range(2):
                assert boltjson.dumps(text) == expected
                assert boltjson.dumps([text, {"name": text, text: 1}]) == b'[%b,{"name":%b,%b:1}]' % ((expected,) * 3)
                # Now Python has the UTF-8 as well.
                text.encode()
    assert boltjson.dumps(label) == b'"x"'


# Attributes that start with an underscore

@pytest.mark.parametrize("slots", [False, True])
@pytest.mark.parametrize("letter", ["a", "é", "漢", "\U00020000"], ids=ascii)
def test_hidden_attributes(letter, slots):
    """They are not written, no matter where they are and what comes after the underscore."""
    names = ["_" + letter, letter, "_", letter + "_", f"_{letter}b", "b", "_b" + letter]
    for start in range(len(names)):
        order = names[start:] + names[:start]
        thing = dataclasses.make_dataclass("Thing", order, slots=slots)(*range(len(order)))
        expected = {name: i for i, name in enumerate(order) if not name.startswith("_")}
        expected = json.dumps([expected] * 2, ensure_ascii=False, separators=(",", ":")).encode()
        assert dumps([thing, thing]) == expected
        assert orjson is None or orjson.dumps([thing, thing]) == expected


# Classes that change

def test_classes_that_become_dataclasses():
    class Thing:
        def __init__(self):
            self.a, self._b = 1, 2

    thing = Thing()
    assert dumps([thing, thing]) == "TypeError"
    assert dumps([thing, thing], default=lambda _: "other") == b'["other","other"]'
    Thing.__annotations__ = {"a": int}
    dataclasses.dataclass(Thing)
    assert dumps([thing, thing]) == b'[{"a":1},{"a":1}]'

    class Child(Thing):
        pass

    # Only the class itself counts, as with orjson.
    child = Child()
    assert dumps(child, default=lambda _: "other") == b'"other"'
    dataclasses.dataclass(Child)
    assert dumps(child, default=lambda _: "other") == b'{"a":1}'


def make(i, rng):
    """An object of a new class, and how it is written."""
    kind = rng.randrange(9)
    name = f"Class{i}"
    if kind == 0:
        return enum.Enum(name, {"A": i}).A, str(i)
    if kind == 1:
        return enum_of(str, name), f'"{name}"'
    if kind == 2:
        return dataclasses.make_dataclass(name, ["a", "_b"])(i, 1), '{"a":%d}' % i
    if kind == 3:
        return dataclasses.make_dataclass(name, ["_a", "b", "c"], slots=True)(i, 1, name), '{"b":1,"c":"%s"}' % name
    if kind == 4:
        return type(name, (int,), {})(i), str(i)
    if kind == 5:
        return type(name, (list,), {})([i, None]), f"[{i},null]"
    if kind == 6:
        return type(name, (dict,), {})(a=i), '{"a":%d}' % i
    if kind == 7:
        odd = enum.Enum(name, {"A": 1})
        odd.value = property(lambda self: name)
        return odd.A, f'"{name}"'
    return type(name, (), {})(), '"nobody knows"'


@pytest.mark.parametrize("part", range(3))
def test_many_classes(part):
    """So many that some have to be forgotten. Then there can be another class at the same address."""
    rng = random.Random(f"{SEED} {part}")
    things = []
    for i in range(1500 * ROUNDS):
        if len(things) > rng.choice([30, 700]):
            del things[rng.randrange(len(things))]
        things.append(make(i, rng))
        picked = [things[-1], *rng.choices(things, k=3), things[-1]]
        expected = "[" + ",".join(text for _, text in picked) + "]"
        found = boltjson.dumps([thing for thing, _ in picked], default=lambda _: "nobody knows")
        assert found == expected.encode()
        if i % 100 == 0:
            collect()


def test_classes_that_are_replaced():
    """Tools for tests put their own classes into modules like `datetime` for a while. This must not matter, neither
    before the first time that something is written nor after it."""
    script = Path(__file__).with_name("replaced_classes.py")
    for when in ("first", "later"):
        done = subprocess.run([sys.executable, str(script), when], capture_output=True, text=True, timeout=100)
        assert (done.returncode, done.stderr) == (0, "")


# UUIDs

def test_uuids():
    rng = random.Random(SEED)
    numbers = [digit << 4 * place for place in range(32) for digit in range(16)]
    numbers += [(byte << 8 * place) | 2**128 // 7 for place in range(16) for byte in range(256)]
    numbers += [n for power in range(129) for n in (2**power - 1, 2**power) if n < 2**128]
    numbers += [rng.randrange(2**128) for _ in range(5000 * ROUNDS)]
    ids = [uuid.UUID(int=number) for number in numbers]
    texts = [str(one) for one in ids]
    assert json.loads(boltjson.dumps(ids)) == texts
    assert json.loads(boltjson.dumps(ids, option=boltjson.OPT_INDENT_2)) == texts
    assert list(json.loads(boltjson.dumps(dict.fromkeys(ids), option=NAMES))) == list(dict.fromkeys(texts))
    for one, text in zip(ids[::100], texts[::100]):
        assert dumps(one) == f'"{text}"'.encode()
    assert dumps(uuid.uuid4()) != "TypeError"


def test_strange_uuids():
    def strange(number):
        one = uuid.UUID(int=5)
        object.__setattr__(one, "int", number)
        return one

    for one in (uuid.UUID.__new__(uuid.UUID), *map(strange, (None, -1, 2**128, 2**200, -(2**200), "1", 1.5, b"1"))):
        for thing in (one, [one], {"a": one}):
            with pytest.raises(boltjson.JSONEncodeError):
                boltjson.dumps(thing)
        with pytest.raises(boltjson.JSONEncodeError):
            boltjson.dumps({"a": {one: 1} if hasattr(one, "int") else one}, option=NAMES)
    # These are numbers as well.
    assert dumps(strange(True)) == b'"00000000-0000-0000-0000-000000000001"'
    assert dumps(strange(type("Mine", (int,), {})(2**127))) == b'"80000000-0000-0000-0000-000000000000"'

    class Mine(uuid.UUID):
        pass

    # This one has nothing to do with them, apart from its name.
    assert dumps(type("UUID", (), {"int": 5})(), default=lambda _: "other") == b'"other"'
    assert dumps(Mine(int=5)) == "TypeError"
    assert dumps(Mine(int=5), default=str) == b'"00000000-0000-0000-0000-000000000005"'
    # And nothing of this has any effect on the usual ones.
    assert dumps(uuid.UUID(int=5)) == b'"00000000-0000-0000-0000-000000000005"'


# Dates and times

def check_all(things):
    texts = [thing.isoformat() for thing in things]
    assert json.loads(boltjson.dumps(things)) == texts
    assert json.loads(boltjson.dumps(things, option=boltjson.OPT_INDENT_2)) == texts
    assert list(json.loads(boltjson.dumps(dict.fromkeys(things), option=NAMES))) == list(dict.fromkeys(texts))


def test_all_dates():
    day = datetime.timedelta(days=1)
    first, last = datetime.date.min, datetime.date.max
    days = [first + i * day for i in range(800)] + [last - i * day for i in range(800)]
    days += [datetime.date(year, 1 + year % 12, 1 + year % 28) for year in range(1, 10_000)]
    days += [datetime.date(2000, 1, 1) + i * day for i in range(366)]
    check_all(days)
    check_all([datetime.datetime(date.year, date.month, date.day, date.day % 24, date.year % 60) for date in days])


def test_all_times():
    seconds = [datetime.time(i // 3600, i // 60 % 60, i % 60) for i in range(0, 86_400, 7)]
    seconds += [datetime.time(hour, minute) for hour in range(24) for minute in range(60)]
    seconds += [datetime.time(1, 2, second) for second in range(60)]
    check_all(seconds)
    day = datetime.date(2020, 1, 2)
    check_all([datetime.datetime.combine(day, second) for second in seconds])
    parts = [*range(1000), *range(0, 10**6, 1000), *range(0, 10**6, 53), 999_999, 100_000, 99_999]
    check_all([datetime.time(23, 59, 59, part) for part in parts])
    check_all([datetime.datetime(9999, 12, 31, 23, 59, 59, part) for part in parts])
