"""Compares everything with orjson and with the json module of Python.

Where the results are different on purpose, it says so in here.
"""
import collections
import datetime
import itertools
import json
import math
import random
import uuid
from pathlib import Path

import pytest

import boltjson
from things import (
    OPTIONS, ROUNDS, SEED, ZONES, Color, Level, Members, Number, Point, Slots, Text, has_odd_offset, orjson, outcome,
    random_options, read, right, swap, value, wrap,
)

if orjson is None:
    pytest.skip("there is no orjson for this Python", allow_module_level=True)

DATA = Path(__file__).resolve().parents[1] / "bench" / "data"
DOCUMENTS = sorted(DATA.glob("*.json"))


def test_the_options_have_the_same_numbers():
    assert OPTIONS == {name: getattr(orjson, name) for name in dir(orjson) if name.startswith("OPT_")}


@pytest.mark.parametrize("path", DOCUMENTS, ids=lambda path: path.stem)
def test_documents(path):
    document = path.read_bytes()
    right = json.loads(document)
    for _ in range(3):
        found = boltjson.loads(document)
        assert found == right
        assert repr(found) == repr(right)
    for option in (None, orjson.OPT_INDENT_2, orjson.OPT_SORT_KEYS, orjson.OPT_INDENT_2 | orjson.OPT_SORT_KEYS):
        expected = orjson.dumps(right, option=option)
        for _ in range(3):
            assert boltjson.dumps(right, option=option) == expected
        assert boltjson.dumps(found, option=option) == expected
    assert json.loads(boltjson.dumps(found)) == right


@pytest.mark.parametrize("part", range(20))
def test_random_values(part):
    rng = random.Random(SEED * 1000 + part)
    seen = collections.Counter()
    for i in range(300 * ROUNDS):
        thing = value(rng)
        ours, theirs = swap(thing, boltjson), swap(thing, orjson)
        if i % 4 == 0:
            # From some depth on, this is done in another way.
            for _ in range(rng.randrange(28, 45)):
                state = rng.getstate()
                ours = wrap(rng, ours)
                rng.setstate(state)
                theirs = wrap(rng, theirs)
        for _ in range(2):
            option = random_options(rng) if i % 3 else None
            expected = right(outcome(orjson.dumps, theirs, option=option))
            found = outcome(boltjson.dumps, ours, option=option)
            if isinstance(expected, bytes) and has_odd_offset(expected):
                continue
            assert found == expected, (option, thing)
            seen[type(found).__name__] += 1
    assert seen["bytes"] > 100


@pytest.mark.parametrize("part", range(10))
def test_random_texts(part):
    """Reads what was written, and then the same with something broken in it."""
    rng = random.Random(SEED * 1000 + 500 + part)
    seen = collections.Counter()
    for _ in range(200 * ROUNDS):
        thing = swap(value(rng), orjson)
        try:
            document = orjson.dumps(thing, option=rng.choice([None, orjson.OPT_INDENT_2]))
        except TypeError:
            continue
        if rng.random() < 0.25:
            for _ in range(rng.randrange(28, 45)):
                before, after = rng.choice([(b"[", b"]"), (b'{"a":', b"}"), (b'[1, {"\\u00e9" : ', b' , "b":[]} ]')])
                document = before + document + after
        for _ in range(4):
            expected, found = read(document), outcome(boltjson.loads, document)
            assert repr(found) == repr(expected), document
            assert repr(outcome(boltjson.loads, bytearray(document))) == repr(expected)
            seen[type(found).__name__ == "str" and found == "JSONDecodeError"] += 1
            broken = bytearray(document)
            for _ in range(rng.randrange(1, 3)):
                if broken:
                    place = rng.randrange(len(broken))
                    kind = rng.randrange(4)
                    if kind == 0:
                        del broken[place]
                    elif kind == 1:
                        broken[place] = rng.choice(b"{}[],:\"\\0 9e.-tnf\n\x00\xff\xc3")
                    elif kind == 2:
                        broken.insert(place, rng.choice(b"{}[],:\"\\0 9e.-tnf\n\x00\xff\xc3"))
                    else:
                        del broken[place:]
            document = bytes(broken)
    assert min(seen.values()) > 100


LETTERS = {
    "ASCII": "abcdefghijklmnopqrstuvwxyz ,.",
    "French": "abcdefghijklmnopqrstuvwxyz ,.éèàçêù",
    "marks": "abcdefghijklmnopqrstuvwxyz ,.“”–…",
    "Polish": "abcdefghijklmnopqrstuvwxyząćęłńóśźż ",
    "Cyrillic": "абвгдежзийклмнопрстуфхцчшщъыьэюя ",
    "Chinese": "的一是不了人我在有他这为之大来以个中上们到说国 ",
    "emojis": "😀😂🎉🔥👍",
    "mixed": "aé漢字😀ß\u2028ą ",
    "edges": "\x01\x7f\x80\xff\u0100\u07ff\u0800\ud7ff\ue000\ufeff\ufffe\uffff\U00010000\U0010ffff",
    "escapes": "\"\\\n\t/\x00\x1f abc",
}


@pytest.mark.parametrize("name", LETTERS)
def test_texts_of_all_alphabets(name):
    rng = random.Random(SEED)
    lengths = [*range(140), 200, 255, 256, 257, 400, 1000, 5000]
    for length in lengths * (3 * ROUNDS):
        letters = LETTERS[name] if rng.random() < 0.8 else LETTERS[name] + LETTERS["escapes"]
        thing = "".join(rng.choices(letters, k=length))
        if rng.random() < 0.2:
            # Only a few that are different.
            place = rng.randrange(length + 1)
            thing = "a" * place + thing[:3] + "b" * (length - place)
        for ascii_only in (False, True):
            document = json.dumps(thing, ensure_ascii=ascii_only).encode()
            assert boltjson.loads(document) == thing
            assert boltjson.loads(b'["", %b, {%b: %b}]' % ((document,) * 3)) == ["", thing, {thing: thing}]
            assert boltjson.loads(document.decode()) == thing
            # And now with something wrong in it.
            broken = bytearray(document)
            for _ in range(3):
                place = rng.randrange(1, len(broken))
                if rng.random() < 0.5:
                    broken[place] = rng.choice(b"\x80\xbf\xc0\xc1\xc2\xe0\xed\xa0\x9f\xf0\xf4\xf5\xff\"\\u0")
                else:
                    del broken[place]
                broken = broken if len(broken) > 1 else bytearray(document)
                assert repr(outcome(boltjson.loads, broken)) == repr(read(bytes(broken))), bytes(broken)


@pytest.mark.parametrize("option", [0, *OPTIONS.values()])
@pytest.mark.parametrize("key", [
    Color.RED, Color.NUMBER, Color.NOTHING, Level.HIGH, 3, 2**63, -2**63, True, False, None, 1.5, 1e16, -0.0,
    float("inf"), datetime.datetime(2020, 1, 2, 3, 4, 5, 6), datetime.date(2020, 1, 2), datetime.time(3, 4, 5, 6),
    datetime.datetime(2020, 1, 2, tzinfo=ZONES[2]), uuid.UUID(int=5), (1, 2), b"x", frozenset(), "\ud800",
], ids=repr)
def test_names(key, option):
    for names in ([key], ["a", key, "b"]):
        members = {name: i for i, name in enumerate(names)}
        expected = outcome(orjson.dumps, members, option=option)
        found = outcome(boltjson.dumps, members, option=option)
        if option != orjson.OPT_NON_STR_KEYS and key is Level.HIGH:
            continue
        assert found == expected
        both = option | orjson.OPT_NON_STR_KEYS
        assert outcome(boltjson.dumps, members, option=both) == outcome(orjson.dumps, members, option=both)


def test_large_numbers():
    """orjson cannot write these at all, and gives back floats for them."""
    for number in (2**64, -2**63 - 1, 10**100, -10**100):
        assert boltjson.dumps(number) == str(number).encode()
        assert boltjson.loads(str(number)) == number
        assert boltjson.dumps({number: 1}, option=boltjson.OPT_NON_STR_KEYS) == b'{"%d":1}' % number


@pytest.mark.parametrize("number", [
    -2**63, -2**63 + 1, -2**53 - 1, -2**53, -2**53 + 1, -10**9, -999_999_999, -1, 0, 1, 256, 257, 999_999_999, 10**9,
    2**53 - 1, 2**53, 2**53 + 1, 2**63 - 1, 2**63, 2**64 - 1,
])
def test_strict_numbers(number):
    """If the value of a member is always the same object, its text is remembered. There is only
    room for it if the name is short."""
    for name in ("a", "b", f"c{number % 1000}"):
        things = [number, [number], [1, number], [1.5, number], {name: number}, [1] * 5000 + [number], [{name: number}] * 9]
        for _ in range(5):
            for option in (None, orjson.OPT_STRICT_INTEGER, orjson.OPT_INDENT_2):
                for thing in things:
                    assert outcome(boltjson.dumps, thing, option=option) == outcome(orjson.dumps, thing, option=option)


@pytest.mark.parametrize("deep", [*range(1, 40), *range(40, 1024, 41), 1023, 1024])
def test_deep_and_indented(deep):
    lists, dicts = 1, 1
    for _ in range(deep):
        lists, dicts = [lists], {"a": dicts}
    lines = [i * "  " + "[" for i in range(deep)] + [deep * "  " + "1"] + [i * "  " + "]" for i in range(deep)][::-1]
    assert boltjson.dumps(lists, option=boltjson.OPT_INDENT_2).decode() == "\n".join(lines)
    lines = ["{"] + [i * "  " + '"a": {' for i in range(1, deep)] + [deep * "  " + '"a": 1']
    lines += [i * "  " + "}" for i in range(deep)][::-1]
    assert boltjson.dumps(dicts, option=boltjson.OPT_INDENT_2).decode() == "\n".join(lines)
    with pytest.raises(boltjson.JSONEncodeError):
        boltjson.dumps([lists] if deep == 1024 else {1: 2}, option=boltjson.OPT_INDENT_2)


def test_same_names_and_options():
    for name, number in OPTIONS.items():
        assert getattr(boltjson, name) == number
    missing = set(dir(orjson)) - set(dir(boltjson)) - {"orjson"}
    assert {name for name in missing if not name.startswith("__")} == set()


def test_all_pairs_of_options():
    things = [
        {"b": Point(1), "a": [1.5, {"z": 2**53, "y": datetime.datetime(2020, 1, 1)}], "n": None},
        [Members(b=1, a={"d": (), "c": {}}), Text("x"), Level.LOW, Slots(1)],
        {"when": datetime.datetime(2020, 1, 1, 1, 1, 1, 5, tzinfo=datetime.timezone.utc), "t": datetime.time(1, 2, 3, 4)},
    ]
    for (_, a), (_, b) in itertools.combinations(OPTIONS.items(), 2):
        for thing in things:
            expected = outcome(orjson.dumps, thing, option=a | b)
            assert outcome(boltjson.dumps, thing, option=a | b) == expected, (a, b, thing)
            expected = outcome(orjson.dumps, thing, lambda _: "default", a | b)
            assert outcome(boltjson.dumps, thing, lambda _: "default", a | b) == expected, (a, b, thing)


@pytest.mark.parametrize("option", [None, orjson.OPT_INDENT_2])
def test_all_places(option):
    """The text is written in parts, so let each kind of value come at the end of one."""
    values = [
        None, True, 5, 1234567, -(2**62), 2**63, 1.5, -0.1, 0.0, 1e300, -5e-324, math.nan, "", "a", "a\n", "é" * 9,
        "a" * 31, '"' * 31, "b" * 40, "\\" * 40, [], {}, [1.5, 1e300, 2.5], [[1.5, 2.5]] * 3, {"name": 1.5},
        {"\n": 1e300}, {"a" * 40: "é"}, (1, 2.5), datetime.datetime(2026, 12, 23, 1, 2, 3, 4), uuid.UUID(int=5),
        Point(1.5, 1e300), Color.RED, Text("a"), Number(5), [1, 2.5, 3],
    ]
    for thing in values:
        for length in range(7600, 8200):
            many = ["x" * length, thing, thing]
            assert boltjson.dumps(many, option=option) == orjson.dumps(many, option=option), (length, thing)
