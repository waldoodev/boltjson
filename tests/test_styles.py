"""Dicts in the order of their names, and values on lines of their own.

The order of the names is remembered for each kind of dict that has been there, so everything has to be right the
first time and also when it comes again, whatever has been there in between."""
import itertools
import json
import random

import pytest

import boltjson
from test_objects import CHANGES, NAMES, Unknown, members, new, of_each_kind
from things import HAS_LOCK, ROUNDS, SEED, collect, outcome

STYLES = {"plain": 0, "indented": boltjson.OPT_INDENT_2, "sorted": boltjson.OPT_SORT_KEYS,
          "both": boltjson.OPT_INDENT_2 | boltjson.OPT_SORT_KEYS}


def right(thing, style):
    look = {"separators": (",", ":")} if style in ("plain", "sorted") else {"indent": 2}
    return json.dumps(thing, ensure_ascii=False, sort_keys=style in ("sorted", "both"), **look).encode()


def check(thing, styles=STYLES):
    for style in styles:
        expected = right(thing, style)
        for _ in range(2):
            assert boltjson.dumps(thing, option=STYLES[style]) == expected


@pytest.mark.parametrize("part", range(4 * ROUNDS))
def test_random_dicts(part):
    rng = random.Random(1000 * SEED + part)
    for _ in range(100):
        rows = [members(rng) for _ in range(rng.randrange(1, 5))]
        for row in of_each_kind(rows[0]):
            check(row)
        rows = [rng.choice(list(of_each_kind(rng.choice(rows)))) for _ in range(12)]
        check(rows)
        # New names, but the same members.
        check(json.loads(json.dumps(rows)))


def turns(rng, depth=0):
    """What can come at the same place one after the other: small dicts and lists, long ones and deep ones."""
    kind = rng.randrange(20)
    if kind < 7:
        names = ["b", "a", "name", "é", "x" * 40][:rng.randrange(1, 6)]
        return {name: rng.choice([1, None, "text", 1.5, 10**30, "漢字", [], {}, {"b": 1, "a": 2}]) for name in names}
    if kind < 10:
        return [rng.choice([1, "text", {"b": None, "a": 1}, 2.5, (), [1], ["a", {}]]) for _ in range(rng.randrange(6))]
    if kind == 10:
        return {"b": "x" * rng.randrange(900, 1100), "a": 1}
    if kind == 11:
        return {"b": ["x" * 100] * rng.randrange(8, 12), "a": rng.randrange(1000)}
    if kind == 12:
        return [{"b": i, "a": "x" * 30} for i in range(rng.randrange(40))]
    if kind == 13:
        return [1.5] * rng.randrange(12)
    if kind == 14:
        return {str(i): {"b": i, "a": [i]} for i in range(rng.randrange(6))}
    if kind == 15:
        return rng.choice([None, True, 5, "text", 10**25, "é" * rng.randrange(400)])
    if kind == 16:
        thing = {"b": 1, "a": None}
        for _ in range(rng.randrange(25, 36)):
            thing = rng.choice([{"b": thing, "a": 1}, {"b": 1, "a": thing}, [thing], (1, thing)])
        return thing
    if depth < 3:
        return {"b": turns(rng, depth + 1), "a": turns(rng, depth + 1)}
    return {"_": (1, 2)}


@pytest.mark.parametrize("part", range(4 * ROUNDS))
def test_small_and_large_ones(part):
    rng = random.Random(1000 * SEED + part)
    for _ in range(100):
        rows = [{"first": turns(rng), "second": turns(rng), "x": [turns(rng) for _ in range(3)]}
                for _ in range(rng.randrange(1, 12))]
        check(rows)
        # Dicts with other names each time are not remembered.
        check({f"{rng.random()} {i}": row for i, row in enumerate(rows)})
        # The output goes on in pieces of 8192 bytes.
        check(["x" * rng.randrange(8192), *rows])


@pytest.mark.parametrize("part", range(4 * ROUNDS))
def test_orders(part):
    """Dicts at the same place with a part of the same names, in any order and with gaps."""
    rng = random.Random(1000 * SEED + part)
    names = rng.sample(NAMES, 12) + [f"name {i}" for i in range(rng.choice([3, 30]))]
    rng.shuffle(names)
    for _ in range(300):
        rows = []
        for _ in range(rng.randrange(1, 8)):
            some = [name for name in names if rng.random() < 0.8]
            if rng.random() < 0.3:
                rng.shuffle(some)
            row = {rng.choice([name, new(name)]): rng.choice([None, True, 1, 5000, "text", {}, []]) for name in some}
            for name in rng.sample(some, min(len(some), rng.choice([0, 0, 0, 1, 1, 5]))):
                value = row.pop(name)
                if rng.random() < 0.5:
                    row[name] = value
            rows.append(row)
        check(rows, ["sorted", "both"])
        check(rows[0], ["sorted", "both"])


def test_the_same_dict_with_changes():
    """What was there the last time must not count if something was removed or added."""
    rng = random.Random(SEED)
    for count in (1, 2, 3, 8, 30, 200, 300):
        row = {f"{rng.randrange(10**6)} or {i}": i for i in range(count)}
        for _ in range(60):
            check(row, ["sorted"])
            kind = rng.randrange(4)
            if row and kind < 2:
                value = row.pop(rng.choice(list(row)))
                if kind == 1:
                    row[f"new {value}"] = value
            elif row and kind == 2:
                row[rng.choice(list(row))] = None
            else:
                row = dict(row)


def test_names_that_are_alike():
    """The first eight bytes are compared before all others."""
    names = ["", "\0", "\0\0", "a", "a\0", "a\0\0", "a\0b", "ab", "abcdefg", "abcdefgh", "abcdefgh\0", "abcdefgh\0a",
             "abcdefgha", "abcdefghb", "abcdefgi", "abcdefgé", "abcdefg漢", "\x7f", "\x80", "\xff", "\u0100", "\u07ff", "\u0800",
             "\ud7ff", "\ue000", "\uffff", "\U00010000", "\U0010ffff", "é", "é" * 4, "é" * 5, "漢字", "漢字漢字漢字", "z", "~",
             "\"", "\\", "\n", " ", "!", "0", "1", "10", "2", "00000000", "000000001", "000000002"]
    rng = random.Random(SEED)
    for _ in range(300):
        rng.shuffle(names)
        some = names[:rng.randrange(len(names) + 1)]
        # Dicts with a name like this one are never remembered.
        for more in ([], ["1 is a number"], ["x" * 300]):
            check([dict.fromkeys(some + more, 1)] * 2, ["sorted", "both"])


@pytest.mark.parametrize("count", [255, 256, 257, 1000, 5000, 70_000])
def test_large_dicts(count):
    rng = random.Random(SEED)
    names = [f"{rng.choice('abc1é')}{i * 7919 % count}" for i in range(count)]
    row = dict.fromkeys(names, 1)
    check(row)
    check([row, {"a": 1, "b": 2}, row], ["sorted"])
    # With a large gap, or with hardly anything left.
    for name in names[:count // 2]:
        del row[name]
    check(row, ["sorted"])
    for name in names[count // 2:-3]:
        del row[name]
    check([row, dict(row), row])


def test_many_different_orders():
    """There is a limit for what is remembered. After that, it starts again."""
    rng = random.Random(SEED)
    names = [f"name {i}" for i in range(100)]
    for _ in range(20):
        rows = [dict.fromkeys(rng.sample(names, rng.randrange(1, 100)), None) for _ in range(100)]
        check(rows, ["sorted", "both"])
        check([{"b": 1, "a": 2}, {"a": 1, "b": 2}], ["sorted"])
    row = dict.fromkeys(names)
    for name in names[::-1]:
        check([row, {"b": row, "a": 1}], ["sorted"])
        del row[name]


def test_lines_of_any_length():
    """The output goes on in pieces of 8192 bytes, and each of them can end within a line."""
    for depth in (1, 2, 14, 15, 16, 17, 29, 30, 31, 32, 33, 40):
        inside = {"a": 1, "": None, "name": [1.5, "text", True], "x" * 60: {}, "y" * 31: [[]], "z" * 70: "é" * 170}
        for _ in range(depth - 1):
            inside = [inside, 5] if depth % 2 else {"b": inside, "a": "text"}
        for start in range(8192 - 1200, 8192, 41 if depth < 30 else 13):
            check(["x" * start, inside], ["indented", "both"])


def by_the_rule(source, change):
    """The members of a dict in the order of their names, as it should be if some code changes the dict meanwhile."""
    if not HAS_LOCK:
        # Other threads can always change it, so all members are taken from it before.
        rows = {name: None if type(value) is Unknown else value for name, value in sorted(source.items())}
        if Unknown in map(type, source.values()):
            change(source)
        return rows
    count, rows, has_run = len(source), {}, False
    for name in sorted(source):
        if has_run and len(source) != count or name not in source:
            return "TypeError"
        rows[name] = source[name]
        if type(source[name]) is Unknown:
            rows[name] = None
            change(source)
            has_run = True
    return "TypeError" if len(source) != count else rows


def change_while_sorting(change, prefix, count, place, style):
    plain = {f"{prefix}{i * 7 % 41}": i if i % 5 else f"text {i}" for i in range(count)}
    for is_changed in (True, False, True, True):
        plain[f"{prefix}{place * 7 % 41}"] = Unknown() if is_changed else 1
        for source, other in zip(of_each_kind(plain), of_each_kind(plain)):
            rows = by_the_rule(other, change)
            expected = rows if rows == "TypeError" else right([rows], "plain" if style == "sorted" else "indented")

            def default(thing):
                change(source)
                collect()

            assert outcome(boltjson.dumps, [source], default=default, option=STYLES[style]) == expected


@pytest.mark.parametrize("change", CHANGES)
def test_sorted_dicts_that_change(change):
    change = CHANGES[change]
    for count, style in itertools.product((1, 2, 5, 12, 40), ("sorted", "both")):
        for place in {0, 1, count // 2, count - 1} & set(range(count)):
            # These have to be the same names each time. At a place where there are new ones all the time, nothing is
            # remembered any more. Names that start with a digit never are.
            for prefix in ("name ", "1"):
                change_while_sorting(change, prefix, count, place, style)


def test_errors_in_sorted_dicts():
    """After an error, nothing of the dicts around it must be left over."""
    for style in ("sorted", "both"):
        for depth in (0, 1, 3, 40):
            for thing, message in [(Unknown(), "Type is not JSON serializable: Unknown"), ({1: 2}, "Dict key must be str"),
                                   ({"\ud800": 1}, "surrogates not allowed"), ({"1": 1, "\ud800": 1}, "surrogates not allowed")]:
                for _ in range(depth):
                    thing = {"b": 1, "a": thing, "c": [2]}
                for _ in range(3):
                    with pytest.raises(boltjson.JSONEncodeError, match=message):
                        boltjson.dumps(thing, option=STYLES[style])
                    check({"b": {"d": 1, "c": None}, "a": {"1": {"f": 1, "e": 2}, "0": 2}})
