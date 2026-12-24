"""Python keeps equal things in different ways: strings with one, two or four bytes for each character, dicts of three
kinds, small numbers that are there only once. All of them have to come out right, also if Python code changes them while
they are being written."""
import ctypes
import json
import os
import random
import sys
import sysconfig

import pytest

import boltjson
from things import HAS_LOCK, ROUNDS, SEED, Items, Members, Number, Text, collect, orjson, outcome


def right(thing):
    return json.dumps(thing, ensure_ascii=False, separators=(",", ":")).encode()


def check(thing):
    # There is a text from the first time that can be used again, or something that was remembered.
    expected = right(thing)
    assert boltjson.dumps(thing) == expected
    assert boltjson.dumps(thing) == expected


# Strings

WIDTHS = {"ASCII": "abcdefg hi", "one byte": "aéß ü", "two bytes": "aż漢字 é", "four bytes": "a😀é漢 b"}
LENGTHS = [*range(70), 95, 96, 97, 127, 128, 129, 159, 160, 161, 162, 254, 255, 256, 257, 447, 448, 449, 510, 511, 512, 513]
LONG = [900, 1023, 1024, 1025, 4095, 4096, 4097, 8180, 8191, 8192, 8193, 20_000]
ODD = ['"', "\\", "\n", "\0", "\x1f", "\x7f", "\b", "\x80", "\xff", "\u0100", "\u07ff", "\u0800", "\uffff", "\U00010000",
       "\U0010ffff"]


def text_of(width, length):
    letters = WIDTHS[width]
    return (letters * (length // len(letters) + 1))[:length]


def remember_utf8(text):
    """Other libraries make Python keep the UTF-8 of a string."""
    size = ctypes.c_ssize_t()
    function = ctypes.pythonapi.PyUnicode_AsUTF8AndSize
    function.argtypes, function.restype = [ctypes.py_object, ctypes.c_void_p], ctypes.c_void_p
    assert function(text, ctypes.byref(size))


@pytest.mark.parametrize("width", WIDTHS)
def test_texts(width):
    for length in LENGTHS + LONG:
        plain = text_of(width, length)
        check([plain, {"a": plain}, {plain: plain}, (plain, 1), Text(plain)])
        for place in {0, 1, length // 2, length - 2, length - 1} & set(range(length)):
            texts = [plain[:place] + odd + plain[place + 1:] for odd in ODD]
            check(texts)
            if length < 300:
                check([{text: text} for text in texts])


@pytest.mark.parametrize("width", WIDTHS)
def test_texts_with_utf8_that_is_there_already(width):
    for length in [*range(40), 100, 160, 161, 600, 5000]:
        for odd in ODD:
            text = text_of(width, length) + odd
            before = [text, {"a": text}]
            check(before)
            remember_utf8(text)
            check(before)


@pytest.mark.parametrize("width", WIDTHS)
def test_texts_do_not_grow(width):
    """Python can keep the UTF-8 of a string in it, but nobody has asked for that here."""
    if not boltjson._is_direct():
        pytest.skip("without direct access there is no other way to get the UTF-8")
    texts = [text_of(width, length) + "é" for length in (5, 50, 500, 5000)]
    names = [text + "ü" for text in texts]
    before = [sys.getsizeof(text) for text in texts + names]
    for _ in range(3):
        check([texts, {"a": texts[0]}, {"b": texts[2]}, dict.fromkeys(names)])
    # Looking for the mistakes of the test itself, `json` has not asked for it either.
    assert [sys.getsizeof(text) for text in texts + names] == before
    remember_utf8(texts[0])
    assert sys.getsizeof(texts[0]) > before[0]


def test_direct_access():
    """It has to be there for all versions of Python that are known, so that nobody loses it without noticing."""
    first = (3, 14) if sysconfig.get_config_var("Py_GIL_DISABLED") else (3, 11)
    is_known = (sys.implementation.name == "cpython" and first <= sys.version_info < (3, 16)
                and sys.maxsize > 2**32 and sys.byteorder == "little")
    is_wanted = os.environ.get("BOLTJSON_SAFE") != "1" and os.environ.get("BOLTJSON_WITHOUT_DIRECT") != "1"
    assert boltjson._is_direct() == (is_known and is_wanted)


@pytest.mark.parametrize("width", WIDTHS)
def test_texts_at_the_end_of_a_piece(width):
    """The output goes on in pieces of 8192 bytes."""
    for length in (0, 1, 15, 31, 32, 33, 100, 160, 161, 511, 512, 700):
        text = text_of(width, length) + '"'
        size = len(right(text))
        for end in range(-3, 4):
            check(["x" * max(0, 8192 - size + end - 5), text, None])
        for start in range(8192 - 1100, 8192, 13):
            check(["x" * start, text, {"a": text, "b": 1}])


@pytest.mark.parametrize("width", WIDTHS)
def test_halves_of_surrogate_pairs(width):
    message = "^str is not valid UTF-8: surrogates not allowed$"
    for length in [*range(1, 40), 100, 160, 161, 600, 5000]:
        for place in {0, length // 2, length - 1}:
            for half in ("\ud800", "\udbff", "\udc00", "\udfff"):
                text = text_of(width, length)
                text = text[:place] + half + text[place + 1:]
                things = [text, [text], {"a": text}, {"a": 1, "b": text}, {text: 1}, {"a": {text: text}}, (1, text)]
                for thing in things:
                    with pytest.raises(boltjson.JSONEncodeError, match=message):
                        boltjson.dumps(thing)
                with pytest.raises(boltjson.JSONEncodeError, match=message):
                    boltjson.dumps(text, option=boltjson.OPT_INDENT_2)
    # Nothing is left over from that.
    check(["a", {"a": "b"}])


# Numbers

def test_whole_numbers():
    sizes = {n for power in range(65) for n in range(2**power - 3, 2**power + 3)}
    sizes |= {n for power in range(20) for n in range(10**power - 3, 10**power + 3)}
    numbers = [n for size in sizes for n in (size, -size)] + list(range(-300, 1100))
    # The option allows no numbers that JavaScript cannot have.
    largest = 2**53 - 1
    for thing in (numbers, [[n] for n in numbers], [{"a": n} for n in numbers], [(n, n) for n in numbers]):
        check(thing)
    for number in numbers + [2**64, -(2**64), 10**30, -(10**30), 10**300]:
        for thing in ([number], {"a": number}, [1, Number(number)]):
            check(thing)
            result = outcome(boltjson.dumps, thing, option=boltjson.OPT_STRICT_INTEGER)
            assert result == (right(thing) if abs(number) <= largest else "TypeError")


# Dicts

def table(members):
    """The kind of the table that is in this dict: 0 for any names, 1 for strings, 2 if others use it as well."""
    if sys.version_info < (3, 11) or sys.implementation.name != "cpython" or sys.maxsize <= 2**32:
        return None
    # After what each object starts with, there are two more numbers.
    keys = ctypes.c_void_p.from_address(id(members) + object.__basicsize__ + 16).value
    return ctypes.c_uint8.from_address(keys + 10).value


class Thing:
    pass


def to_general(members, others=None):
    """After a name that is no string, a dict gets another table. It stays if there are strings again."""
    copy = dict(members if others is None else others)
    members.clear()
    members[0] = 0
    del members[0]
    # `update` would take over the table of the other dict.
    for name, value in copy.items():
        members[name] = value


def of_each_kind(members):
    """The same dict in all ways that Python has for it."""
    usual = dict(members)
    assert table(usual) in (None, 1)
    general = {}
    to_general(general, members)
    assert table(general) in (None, 0)
    yield usual
    yield general
    yield Members(members)
    # These two can have the table of all other objects of the class.
    thing = Thing()
    for name, value in members.items():
        setattr(thing, name, value)
    yield vars(thing)
    yield vars(thing).copy()
    # And with something missing in between.
    for source in (usual, general, vars(thing).copy()):
        odd = {}
        for i, (name, value) in enumerate(source.items()):
            odd[f"gone {i}"] = value
            odd[name] = value
        for i in range(len(source)):
            del odd[f"gone {i}"]
        yield odd
        removed = source.copy()
        for name in list(removed)[::3]:
            del removed[name]
        yield removed
        for name in list(removed):
            del removed[name]
        yield removed


def test_there_are_dicts_of_all_kinds():
    if table({}) is None:
        pytest.skip("this Python has other ones")
    kinds = {table(members) for members in of_each_kind({"a": 1, "b": 2})}
    assert kinds == {0, 1, 2}


NAMES = ["id", "name", "a", "b", "c", "a name of 27 bytes, or more", "a name of 28 bytes, or mores", "a name of 29 bytes, or more..",
         "x" * 31, "x" * 32, "x" * 55, "x" * 56, "x" * 57, "x" * 58, "x" * 59, "x" * 60, "x" * 64, "x" * 200, "é", "漢字", "😀", "",
         '"', "a\\b", "a\nb", "1", "2", "_c", "\x7f"]


def new(name):
    """The same name as another object."""
    return (name + "?")[:-1] if len(name) > 1 else name


def value(rng, depth):
    kind = rng.randrange(12)
    if kind < 3 and depth < 4:
        return members(rng, depth + 1)
    if kind == 3 and depth < 4:
        return [value(rng, depth + 1) for _ in range(rng.randrange(4))]
    return rng.choice([None, True, False, 0, 7, 256, 257, 1000, 123456789, 2**40, -5, "", "a", "some text", "é", "漢字かな",
                       "a longer text that is not one of those that fit into a member", new("some text"), [], {}, (), "\n"])


def members(rng, depth=0):
    names = rng.choice([NAMES[:3], NAMES[:5], NAMES, NAMES[3:9]])
    if rng.random() < 0.7:
        # Mostly they are in the same order.
        names = [name for name in names if rng.random() < 0.7]
    else:
        names = rng.sample(names, rng.randrange(len(names)))
    if rng.random() < 0.1:
        names = [*names, *(f"another {rng.randrange(10**6)}" for _ in range(rng.randrange(4)))]
        rng.shuffle(names)
    if rng.random() < 0.5:
        names = [new(name) for name in names]
    return {name: value(rng, depth) for name in names}


@pytest.mark.parametrize("part", range(4 * ROUNDS))
def test_random_dicts(part):
    rng = random.Random(1000 * SEED + part)
    for _ in range(400):
        rows = [members(rng) for _ in range(rng.randrange(1, 5))]
        for row in of_each_kind(rows[0]):
            check(row)
        rows = [rng.choice(list(of_each_kind(rng.choice(rows)))) for _ in range(12)]
        check(rows)
        # New names, but the same members.
        check(json.loads(json.dumps(rows)))
        if orjson:
            check(orjson.loads(orjson.dumps(rows, option=orjson.OPT_PASSTHROUGH_SUBCLASS, default=dict)))
        check(boltjson.loads(right(rows)))


def test_many_different_names():
    """There is a limit for what is remembered. After that, it starts again."""
    rng = random.Random(SEED)
    for round in range(40):
        rows = [{f"name {rng.randrange(20_000)}": i, "a": {f"inside {round} {i}": None}} for i in range(500)]
        check(rows)
        check({f"{round} name {i}": i for i in range(600)})
        check([{"id": 1, "name": "a"}, {"name": "a", "id": 1}])


def test_names_at_the_same_address():
    """If a name goes away, the next one can get its place in the memory."""
    for i in range(20_000):
        name = f"name {i % 7}{i % 11}"
        assert boltjson.dumps({name: i}) == b'{"name %d%d":%d}' % (i % 7, i % 11, i)
        del name


def test_values_at_the_same_address():
    for i in range(20_000):
        text = f"text {i % 3}"
        assert boltjson.dumps({"a": text}) == b'{"a":"text %d"}' % (i % 3)
        number = 1000 + i % 5
        assert boltjson.dumps({"a": number, "b": None}) == b'{"a":%d,"b":null}' % (1000 + i % 5)
        del text, number


@pytest.mark.skipif(sys.version_info < (3, 15), reason="this came with Python 3.15")
def test_frozendicts():
    from builtins import frozendict

    def nested(row, depth):
        for _ in range(depth):
            row = type(row)(a=row, b=1)
        return row

    rows = [{}, {"b": 1, "a": [2.5, "é"]}, {f"name {i * 7 % 600}": i for i in range(600)}, {"b": {"d": 1, "c": 2}, "a": None}]
    for option in (0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS, boltjson.OPT_SORT_KEYS | boltjson.OPT_INDENT_2):
        for row in rows:
            for wrap in (lambda x: x, lambda x: [x, x, 1], lambda x: {"y": x, "x": [x]}):
                for _ in range(2):
                    assert boltjson.dumps(wrap(frozendict(row)), option=option) == boltjson.dumps(wrap(row), option=option)
        for depth in (1, 30, 31, 32, 33, 200, 1000):
            plain, frozen = nested({"c": 1}, depth), nested(frozendict(c=1), depth)
            assert boltjson.dumps(frozen, option=option) == boltjson.dumps(plain, option=option)
        assert boltjson.dumps(Unknown(), default=lambda _: frozendict(b=1, a=2), option=option) == boltjson.dumps(
            {"b": 1, "a": 2}, option=option)
    assert boltjson.dumps(frozendict({1: 2}), option=boltjson.OPT_NON_STR_KEYS) == b'{"1":2}'

    class Mine(frozendict):
        """orjson does not write these either."""

    for thing, message in [(frozendict({1: 2}), "Dict key must be str"), (Mine(a=1), "not JSON serializable: Mine")]:
        with pytest.raises(boltjson.JSONEncodeError, match=message):
            boltjson.dumps(thing)


# Changes while they are being written

class Unknown:
    """The function that is called for this can do anything."""


def replace(members):
    names = list(members)
    members.clear()
    members.update({f"other {i}": i for i in range(len(names))})


def shuffle(members):
    copy = list(members.items())[::-1]
    members.clear()
    members.update(copy)


def remove_some(members):
    for name in list(members)[:3]:
        del members[name]


CHANGES = {
    "nothing": lambda members: None,
    "add": lambda members: members.update({f"new {i}": i for i in range(50)}),
    "add one": lambda members: members.update(new=1),
    "clear": dict.clear,
    "remove": remove_some,
    "another kind": to_general,
    "other names": replace,
    "another order": shuffle,
    "remove and add": lambda members: (members.popitem(), members.update(new=1)),
    "other values": lambda members: members.update(dict.fromkeys(members, [1, "é"])),
}


@pytest.mark.parametrize("change", CHANGES)
def test_dicts_that_change(change):
    for count in (1, 2, 5, 12, 40, 700):
        for place in {0, 1, count // 2, count - 1} & set(range(count)):
            for option in (0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS):
                plain = {f"name {i}": i if i % 5 else f"text {i}" for i in range(count)}
                plain[f"name {place}"] = Unknown()
                for source in list(of_each_kind(plain)):
                    outer = {"a": source, "b": [source], "c": 1}
                    calls = []

                    def default(thing):
                        assert type(thing) is Unknown
                        calls.append(1)
                        if len(calls) == 1:
                            CHANGES[change](source)
                            collect()
                        return None if len(calls) < 5 else "é"

                    result = outcome(boltjson.dumps, outer, default=default, option=option)
                    if type(result) is str:
                        assert result == "TypeError"
                    else:
                        json.loads(result)
                    # Whatever was remembered from this must not be wrong.
                    check({f"name {i}": i for i in range(min(count, 12))})


LIST_CHANGES = {
    "nothing": lambda items: None,
    "add": lambda items: items.extend(range(1000)),
    "clear": list.clear,
    "remove": lambda items: items.__delitem__(slice(0, len(items) // 2 + 1)),
    "other values": lambda items: items.__setitem__(slice(None), ["é"] * len(items)),
    "numbers": lambda items: items.__setitem__(slice(None), [1.5] * 3000),
}


@pytest.mark.parametrize("change", LIST_CHANGES)
def test_lists_that_change(change):
    for count in (1, 2, 5, 64, 65, 700):
        for place in {0, 1, count // 2, count - 1} & set(range(count)):
            for option in (0, boltjson.OPT_INDENT_2):
                for filler in (1, "text", 1.5, [1.5, 2.5], None):
                    source = [filler] * count
                    source[place] = Unknown()
                    outer = [source, {"a": source}, 1]

                    def default(thing):
                        assert type(thing) is Unknown
                        LIST_CHANGES[change](source)
                        collect()
                        return None

                    json.loads(boltjson.dumps(outer, default=default, option=option))


def test_containers_that_nobody_has_any_more():
    """The function removes the last reference to all that is just being written."""
    for option in (0, boltjson.OPT_INDENT_2, boltjson.OPT_SORT_KEYS):
        for wrap in (lambda x: [x, 1], lambda x: {"a": x, "b": 1}, lambda x: (x, 1), lambda x: Items([x, 1]),
                     lambda x: Members(a=x, b=1), lambda x: [{"a": x, "b": "a text " * 5}, 1]):
            for _ in range(50):
                outer = [wrap(wrap(Unknown())), 5]

                def default(_):
                    outer.clear()
                    collect()
                    return ["x" * 30] * 3

                expected = wrap(wrap(["x" * 30] * 3))
                right = [boltjson.dumps([expected], option=option)]
                if not HAS_LOCK:
                    # There, some items are taken out of a list before the first one is written.
                    right.append(boltjson.dumps([expected, 5], option=option))
                assert boltjson.dumps(outer, default=default, option=option) in right


class Name:
    """Whoever compares one of these with another one runs this code. Without the global lock, Python holds the lock of a
    dict meanwhile."""

    def __init__(self, work):
        self.work = work

    def __hash__(self):
        return 1

    def __eq__(self, other):
        self.work()
        return self is other


def test_while_a_dict_is_searched():
    """This thread has the lock already, so it must not wait for itself."""
    found = []
    others = {1: "one", "a": [1, 2], "b": {"c": 1.5}}
    inner = {**others, Name(lambda: None): 1}
    outer = {**others, Name(lambda: None): 2}

    def work():
        for thing in (inner, outer):
            for option in (boltjson.OPT_NON_STR_KEYS, boltjson.OPT_NON_STR_KEYS | boltjson.OPT_SORT_KEYS):
                with pytest.raises(boltjson.JSONEncodeError):
                    boltjson.dumps(thing, option=option)
        text = boltjson.dumps([{**others}], option=boltjson.OPT_NON_STR_KEYS)
        found.append(text == b'[{"1":"one","a":[1,2],"b":{"c":1.5}}]')

    # The second one is searched while the first one is.
    assert inner.get(Name(work)) is None
    assert outer.get(Name(lambda: inner.get(Name(work)))) is None
    assert found == [True, True]


def test_while_a_list_is_sorted():
    """A list is empty as long as Python sorts it."""
    found = []
    things = [3, 1, 2]
    things.sort(key=lambda number: found.append(boltjson.dumps([things, {"a": things}])) or number)
    assert found == [b'[[],{"a":[]}]'] * 3
    check(things)


def test_names_that_are_new_objects():
    """Names are recognized by their objects, and those can be other ones each time."""
    def name(number):
        return "".join(["na", "me é "[number % 3:], str(number)])

    for _ in range(20):
        same = [name(number) for number in range(30)]
        check([dict.fromkeys(same, 1), dict.fromkeys(same, "text"), {name(number): [number] for number in range(30)},
               {name(number): None for number in range(30)}])
