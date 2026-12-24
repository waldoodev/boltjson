"""Values inside of values and calls inside of calls. None of this must ever end the program."""
import ctypes
import dataclasses
import enum
import functools
import itertools
import json
import sys
import threading
import typing

import pytest

import boltjson
from test_types import Branch, Leaf
from things import Color, Empty, Items, Members, Point, Slots, needs_orjson, orjson, outcome


class Unknown:
    def __init__(self, inside=None):
        self.inside = inside


WRAPS = {
    "list": lambda x: [x],
    "long list": lambda x: ["a", x, 1.5],
    "tuple": lambda x: (x,),
    "dict": lambda x: {"a": x},
    "other dict": lambda x: {"a rather long name that is another one each time " + str(id(x)): x, 'b"': None},
    "subclass of list": lambda x: Items([1, x]),
    "subclass of dict": lambda x: Members(b=2, a=x),
    "dataclass": Point,
    "slots": lambda x: Slots(1, 2, x),
}
MODES = {"plain": 0, "indented": boltjson.OPT_INDENT_2, "sorted": boltjson.OPT_SORT_KEYS,
         "both": boltjson.OPT_INDENT_2 | boltjson.OPT_SORT_KEYS}


def nest(wrap, count, thing):
    for _ in range(count):
        thing = wrap(thing)
    return thing


@needs_orjson
@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("kind", WRAPS)
def test_all_depths(kind, mode):
    """The first ones are written in another way than those that are very deep."""
    for count in [*range(1, 130), 200, 250]:
        for thing in (1, [], {}, [1.5, 2.5], Color.RED, (), {"b": {"c": 1}, "a": [None]}):
            thing = nest(WRAPS[kind], count, thing)
            assert boltjson.dumps(thing, option=MODES[mode]) == orjson.dumps(thing, option=MODES[mode])


@pytest.mark.parametrize("mode", MODES)
@pytest.mark.parametrize("kind", WRAPS)
def test_limit_for_the_depth(kind, mode):
    """This is 254 for orjson, so it cannot write everything that it can read."""
    deepest = nest(WRAPS[kind], 1024, 1)
    assert boltjson.dumps(deepest, option=MODES[mode])
    with pytest.raises(boltjson.JSONEncodeError, match="Recursion limit reached"):
        boltjson.dumps(WRAPS[kind](deepest), option=MODES[mode])


@pytest.mark.parametrize("before, after, most", [
    ("[", "]", 1024), ('{"a":', "}", 1024), ('[1,{"\\n":null,"a":', '}, "b"]', 512),
])
def test_what_was_read_can_be_written(before, after, most):
    for count in [*range(1, 80), 300, most]:
        document = (before * count + "0" + after * count).encode()
        written = boltjson.dumps(boltjson.loads(document))
        assert written.decode() == document.decode().replace(", ", ",")
        # Python 3.11 cannot compare values that are this deep.
        assert boltjson.dumps(boltjson.loads(written)) == written
    for count in (most + 1, 5000, 100_000):
        for document in (before * count + "0" + after * count, before * count):
            with pytest.raises(boltjson.JSONDecodeError):
                boltjson.loads(document)


def used_stack():
    """How many bytes of its stack this thread has used at most. Only Windows can tell."""
    class Region(ctypes.Structure):
        _fields_ = [("base", ctypes.c_size_t), ("whole", ctypes.c_size_t), ("first", ctypes.c_ulong),
                    ("part", ctypes.c_ushort), ("size", ctypes.c_size_t), ("state", ctypes.c_ulong),
                    ("protect", ctypes.c_ulong), ("type", ctypes.c_ulong)]

    kernel = ctypes.WinDLL("kernel32")
    kernel.VirtualQuery.argtypes = [ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t]
    low, high, region = ctypes.c_size_t(), ctypes.c_size_t(), Region()
    kernel.GetCurrentThreadStackLimits(ctypes.byref(low), ctypes.byref(high))
    at = low.value
    while at < high.value:
        kernel.VirtualQuery(at, ctypes.byref(region), ctypes.sizeof(region))
        # A page is there as soon as it was used once, and before the last one there is a guard.
        if region.state == 0x1000 and not region.protect & 0x100:
            return high.value - at
        at = region.base + region.size


def test_little_of_the_stack():
    """However deep a value is, one call takes about 50 KB of the stack. Some systems give threads only a bit more, and
    if it is not enough, there is no error: the program ends."""
    jobs = []
    for kind, mode in itertools.product(WRAPS, MODES):
        thing = nest(WRAPS[kind], 1024, 1)
        document = boltjson.dumps(thing, option=MODES[mode])
        jobs += [(f"dumps {kind} {mode}", functools.partial(boltjson.dumps, thing, option=MODES[mode]), document),
                 (f"loads {kind} {mode}", functools.partial(boltjson.loads, document), None),
                 (f"repair {kind} {mode}", functools.partial(boltjson.loads, document[:-1], repair=True), None)]
    tree = '{"left": ' * 1000 + '{"value": 5}' + ', "right": {"value": 1}}' * 1000
    for name, text, kind in [("classes", tree, Branch), ("one of several", tree, Leaf | Branch), ("lists", "[" * 1000 + "]" * 1000, typing.Any),
                             ("wrong", tree.replace("5", "null"), Leaf | Branch), ("too deep", tree[9:] * 2, Branch)]:
        jobs += [(f"typed {name}", functools.partial(outcome, boltjson.loads, text, type=kind), None),
                 (f"typed {name}, repair", functools.partial(outcome, boltjson.loads, text.replace("left", "Left"), type=kind, repair=True), None)]
    is_windows, done = sys.platform == "win32", []

    def work(name, job, result):
        before = used_stack() if is_windows else 0
        found = job()
        assert result is None or found == result
        done.append((name, (used_stack() if is_windows else 0) - before))

    usual = threading.stack_size(256 * 1024)
    try:
        for job in jobs:
            thread = threading.Thread(target=work, args=job)
            thread.start()
            thread.join()
    finally:
        threading.stack_size(usual)
    assert [name for name, *_ in jobs] == [name for name, _ in done]
    assert [(name, used) for name, used in done if used > 64 * 1024] == []


def test_values_in_themselves():
    items, members, point, slots = [], {}, Point(1), Slots(1)
    items.append(items)
    members["a"] = members
    point.x = point
    slots.a = slots
    both = [{"a": 1}]
    both[0]["b"] = both
    for thing in (items, members, point, slots, both, (items,)):
        for mode in MODES.values():
            with pytest.raises(boltjson.JSONEncodeError, match="Recursion limit reached"):
                boltjson.dumps(thing, option=mode)


def test_small_values_in_themselves():
    """After some small dicts and lists at the same place, the next ones are expected to be small as well."""
    for mode in MODES.values():
        inner = {"a": {"b": [{"a": 1}, 2]}, "c": [{"b": 1}]}
        for _ in range(3):
            boltjson.dumps([inner, inner, {"d": inner}], option=mode)
        first, second, third = ({"a": {"b": [{"a": 1}, 2]}, "c": [{"b": 1}]} for _ in range(3))
        first["a"]["b"][0]["a"] = first["a"]["b"]
        second["c"].append(second)
        third["a"]["b"].append(third["a"])
        for thing in (first, second, third):
            for wrap in (lambda x: x, lambda x: [inner, x], lambda x: [{"d": inner}, {"d": x}]):
                with pytest.raises(boltjson.JSONEncodeError, match="Recursion limit reached"):
                    boltjson.dumps(wrap(thing), option=mode)
                assert json.loads(boltjson.dumps(wrap(inner), option=mode)) == wrap(inner)


def test_enums_in_themselves():
    """orjson does not survive the first one."""
    class Same(enum.Enum):
        A = 1
        value = property(lambda self: self)

    class Outer(enum.Enum):
        A = Color.RED
        B = [Color.NUMBER]

    with pytest.raises(boltjson.JSONEncodeError):
        boltjson.dumps(Same.A)
    with pytest.raises(boltjson.JSONEncodeError):
        boltjson.dumps({"a": [Same.A]})
    assert boltjson.dumps([Outer.A, Outer.B]) == b'["red",[5]]'


def test_values_that_raise():
    """orjson does not survive this either."""
    class Odd(enum.Enum):
        A = 1
        value = property(lambda self: 1 / 0)

    class Interrupted(enum.Enum):
        A = 1

        @property
        def value(self):
            raise KeyboardInterrupt

    for wrap in (lambda thing: thing, lambda thing: [thing], lambda thing: {"a": [1, thing]}, Point, Slots):
        with pytest.raises(boltjson.JSONEncodeError, match="ZeroDivisionError") as error:
            boltjson.dumps(wrap(Odd.A))
        assert type(error.value.__cause__) is ZeroDivisionError
        with pytest.raises(KeyboardInterrupt):
            boltjson.dumps(wrap(Interrupted.A))
    assert boltjson.dumps([1]) == b"[1]"


@needs_orjson
@pytest.mark.parametrize("mode", MODES)
def test_default(mode):
    """What the function of the user gives back is written as if it had been there from the start."""
    results = [1, "a\n", None, 1.5, [], {}, (), [1, [2]], {"b": [1], "a": {}}, Point(1), Slots([1]), Color.RED, Empty(),
               (1, 2), Items([1]), Members(a=1), 2**63, [1.5] * 20, "é" * 100]

    def default(result, steps):
        """Every so many calls, this gives back the result."""
        calls = itertools.count(1)
        return lambda _: result if next(calls) % steps == 0 else Unknown()

    for result, count, steps in itertools.product(results, (0, 1, 3, 30, 33, 60, 150), (1, 2, 5)):
        for wrap in WRAPS.values():
            for thing in (nest(wrap, count, Unknown()), nest(wrap, count, [Unknown(), {"x": Unknown()}, 2])):
                expected = orjson.dumps(thing, default(result, steps), MODES[mode])
                assert boltjson.dumps(thing, default(result, steps), MODES[mode]) == expected


@needs_orjson
def test_default_many_times():
    def default(value):
        return Unknown(value.inside - 1) if value.inside > 1 else "end"

    for count in (1, 2, 100, 253, 254, 255, 256, 257, 1000):
        for thing in (Unknown(count), [Unknown(count)], {"a": Unknown(count)}, nest(lambda x: [x], 50, Unknown(count))):
            assert outcome(boltjson.dumps, thing, default) == outcome(orjson.dumps, thing, default)


def test_default_goes_deeper_each_time():
    def default(value):
        return [Unknown(value.inside - 1)] if value.inside else 0

    for count in (0, 1, 30, 31, 32, 33, 100, 1024):
        assert boltjson.dumps(Unknown(count), default) == b"[" * count + b"0" + b"]" * count
    for count in (1025, 5000):
        with pytest.raises(boltjson.JSONEncodeError):
            boltjson.dumps(Unknown(count), default)


class Odd(Exception):
    pass


class Stop(BaseException):
    pass


@pytest.mark.parametrize("count", [0, 1, 40, 150])
def test_errors_in_default(count):
    def fail(error):
        raise error

    thing = nest(lambda x: [1, x], count, {"a": Unknown()})
    with pytest.raises(boltjson.JSONEncodeError, match="Type is not JSON serializable: Unknown") as found:
        boltjson.dumps(thing, lambda _: fail(Odd("why")))
    assert type(found.value.__cause__) is Odd
    with pytest.raises(boltjson.JSONEncodeError, match="Type is not JSON serializable: Unknown"):
        boltjson.dumps(thing)
    # Things like Ctrl+C are no errors about the value.
    for error in (Stop, KeyboardInterrupt, SystemExit):
        with pytest.raises(error):
            boltjson.dumps(thing, lambda _: fail(error))
    with pytest.raises(boltjson.JSONEncodeError):
        boltjson.dumps(thing, lambda: 1)
    with pytest.raises(boltjson.JSONEncodeError):
        boltjson.dumps(thing, "no function")


def test_calls_in_calls():
    def default(value):
        return boltjson.Fragment(boltjson.dumps([value.inside], default))

    for count in (1, 5, 20, 60):
        thing = nest(Unknown, count, 5)
        assert boltjson.dumps(thing, default) == b"[" * count + b"5" + b"]" * count
    # Each of these takes some room on the stack, so there is a limit.
    for thing in (nest(Unknown, 200, 5), nest(Unknown, 5000, 5)):
        with pytest.raises(boltjson.JSONEncodeError):
            boltjson.dumps(thing, default)

    def endless(value):
        return boltjson.dumps(value, endless)

    for _ in range(3):
        with pytest.raises(boltjson.JSONEncodeError):
            boltjson.dumps(Unknown(), endless)
    # The deeper the values are, the more room each call takes. orjson does not survive this.
    for wrap, count in itertools.product(WRAPS.values(), (5, 30, 100, 300)):
        def deep(value, wrap=wrap, count=count):
            return boltjson.dumps(nest(wrap, count, value), deep)

        with pytest.raises(boltjson.JSONEncodeError):
            boltjson.dumps(Unknown(), deep)
    # And it still works after that.
    assert boltjson.dumps(nest(Unknown, 60, 5), default) == b"[" * 60 + b"5" + b"]" * 60


def test_calls_in_calls_in_threads():
    problems = []

    def default(value):
        return boltjson.Fragment(boltjson.dumps([value.inside, boltjson.loads(b'[{"a": 1}, "b"]')], default))

    def work():
        try:
            for count in (1, 10, 60) * 20:
                expected = b"[" * count + b"5" + b',[{"a":1},"b"]]' * count
                assert boltjson.dumps(nest(Unknown, count, 5), default) == expected
        except BaseException as error:
            problems.append(error)

    threads = [threading.Thread(target=work) for _ in range(12)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert problems == []


@dataclasses.dataclass
class Changing:
    a: object
    b: object = 1


@pytest.mark.parametrize("wraps", [0, 40, 150])
def test_default_can_change_things(wraps):
    """Whatever the function does with what is just being written, the program has to go on."""
    def attempt(thing, change):
        def default(_):
            change(thing)
            return 1

        result = outcome(boltjson.dumps, nest(lambda x: [x], wraps, thing), default)
        assert result == "TypeError" or boltjson.loads(result) is not None

    for change in (list.clear, lambda x: x.append(Unknown()) if len(x) < 100 else None, lambda x: x.pop(0) if x else None,
                   list.reverse):
        attempt([Unknown(), 1, Unknown(), 2.5, Unknown()], change)
    for change in (dict.clear, lambda x: x.update({str(len(x)): Unknown()}) if len(x) < 100 else None,
                   lambda x: x.pop("a", None), lambda x: x.update(a=1)):
        attempt({"a": Unknown(), "b": Unknown(), "c": 1}, change)
    attempt(Changing(Unknown(), Unknown()), lambda x: x.__dict__.clear())
    attempt(Changing(Unknown(), Unknown()), lambda x: setattr(x, "c", 5))
