"""While a dict is being written, Python code can run in more ways than one would think, and it can change that dict. Some
members can be missing then, or there can be an error. But a name must never come with the value of another one."""
import dataclasses
import datetime
import enum
import gc
import itertools
import json
import random

import pytest

import boltjson
from test_objects import CHANGES, Unknown, to_general
from things import HAS_LOCK, ROUNDS, SEED

STYLES = {"plain": 0, "indented": boltjson.OPT_INDENT_2, "sorted": boltjson.OPT_SORT_KEYS,
          "both": boltjson.OPT_INDENT_2 | boltjson.OPT_SORT_KEYS}
HOUR = datetime.timedelta(hours=1)


# Values that run some code when they are written

class Zone(datetime.tzinfo):
    def __init__(self, work):
        self.work = work

    def utcoffset(self, when):
        self.work()
        return HOUR


class Town(datetime.tzinfo):
    """Like those of pytz."""

    def __init__(self, work):
        self.work = work

    def normalize(self, when):
        self.work()
        return when

    def utcoffset(self, when):
        return HOUR


def enum_with_a_value_of_its_own(work):
    class Odd(enum.Enum):
        A = 1

        @property
        def value(self):
            work()
            return "special"

    return Odd.A


def attribute_that_is_missing(work):
    @dataclasses.dataclass(slots=True)
    class Lazy:
        a: int

        def __getattr__(self, name):
            work()
            return 1

    thing = Lazy(1)
    del thing.a
    return thing


def what_nobody_knows(work):
    thing = Unknown()
    thing.work = work
    return thing


def default(thing):
    thing.work()
    return "special"


WAYS = {
    "default": (what_nobody_knows, "special"),
    "utcoffset": (lambda work: datetime.datetime(2026, 1, 1, tzinfo=Zone(work)), "2026-01-01T00:00:00+01:00"),
    "normalize": (lambda work: datetime.datetime(2026, 1, 1, tzinfo=Town(work)), "2026-01-01T00:00:00+01:00"),
    "enum": (enum_with_a_value_of_its_own, "special"),
    "attribute": (attribute_that_is_missing, {"a": 1}),
    # These do not run anything, but Python's garbage collector can start to run when they are written.
    "large number": (2**64 + 1, 2**64 + 1),
    "larger number": (10**4000, 10**4000),
}


class Loop:
    """The garbage collector has to find this. When it does, some code runs."""

    def __init__(self, work):
        self.work, self.me = work, self

    def __del__(self):
        self.work()


@pytest.fixture
def quick_collector():
    """It does not look at all that is there already."""
    gc.collect()
    gc.freeze()
    before = gc.get_threshold()
    yield
    gc.set_threshold(*before)
    gc.enable()
    gc.unfreeze()


def write_while_it_collects(thing, option, work):
    gc.disable()
    Loop(work)
    gc.set_threshold(1)
    gc.enable()
    # From here on, it runs as soon as there is something new.
    try:
        return boltjson.dumps(thing, None, option)
    finally:
        gc.set_threshold(100_000)


def many(make, groups, names=250):
    """So many names in some dicts. For each place, no more than 256 are remembered."""
    numbers = itertools.count()
    return {f"group {i}": {f"name {i} {j}": make(next(numbers)) for j in range(names)} for i in range(groups)}


DEPTH = 26


def chain():
    """Some dicts in each other. Their names are never remembered, so there is a new place for each of them."""
    end = None
    for _ in range(DEPTH):
        end = {"1": end}
    return end


CHAIN = chain()


def learn(names, option=0):
    """Makes the library remember all of these names, each with a place of its own for what is inside. They only count for
    the new class that this returns."""
    # The more text there was, the more names can be remembered.
    boltjson.dumps("x" * (9 << 20), option=option)
    # There is a new place for each new class.
    wrap = dataclasses.make_dataclass("New", ["inside"])
    # If there were many dicts in the first one already, all of them would get the same place.
    boltjson.dumps(wrap(dict.fromkeys(names)), option=option)
    boltjson.dumps(wrap({name: dict.fromkeys(inner) for name, inner in names.items()}), option=option)
    return wrap


def write_with_many_places(names, *others):
    """The others come after all of these names."""
    return boltjson.dumps(learn(names)([names, *others]))


def forget_everything(option=0):
    """There is a limit for how many names are remembered. After that, it starts again."""
    # If the limit comes too early in the first round, the names after it are still known.
    for _ in range(2):
        learn(many(lambda number: None, 30), option)


def with_gaps(members):
    """The same dict, but it has had some more members."""
    found = {}
    for i, (name, value) in enumerate(members.items()):
        found[f"gone {i}"] = 0
        found[name] = value
    for i in range(len(members)):
        del found[f"gone {i}"]
    return found


def in_another_table(members):
    found = {}
    to_general(found, members)
    return found


KINDS = {"usual": dict, "with gaps": with_gaps, "another table": in_another_table}


def own_values(change):
    """The same change, but after it each value is the name that it belongs to."""
    def work(members):
        CHANGES[change](members)
        for name in members:
            members[name] = name
    return work


@pytest.mark.parametrize("style", STYLES)
@pytest.mark.parametrize("way", WAYS)
def test_code_that_runs_in_the_middle(way, style, quick_collector):
    option = STYLES[style]
    forget_everything(option)
    make, special = WAYS[way]
    uses_collector = not callable(make)
    numbers, state = itertools.count(), {"is_inside": False, "times": 0}
    for change, kind, is_known, place in itertools.product(CHANGES, KINDS, (True, False), (0, 2, 4)):
        number = next(numbers)
        names = [f"{letter}{number}" for letter in "ecadb"]
        first = sorted(names)[place]
        plain = {name: name for name in names}
        work = own_values(change)

        def run():
            if state["is_inside"]:
                state["is_inside"] = False
                state["times"] += 1
                work(members)

        plain[first] = make if uses_collector else make(run)
        # Only so many names are remembered for each place, so there is a new one each time.
        around = f"place {number}"
        if is_known:
            for _ in range(5):
                text = boltjson.dumps({around: KINDS[kind](plain)}, default, option)
                assert json.loads(text) == {around: {**plain, first: special}}
        members = KINDS[kind](plain)
        document = {around: members}
        state["is_inside"] = True
        try:
            if uses_collector:
                text = write_while_it_collects(document, option, run)
            else:
                text = boltjson.dumps(document, default, option)
        except boltjson.JSONEncodeError as error:
            assert "changed" in str(error)
            continue
        finally:
            state["is_inside"] = False
        for name, value in json.loads(text)[around].items():
            assert value == name or name == first and value == special, (change, kind, is_known, place)
    # Without the global lock, the garbage collector waits for more than that.
    assert state["times"] > 0 or uses_collector and not HAS_LOCK


# Dicts in dicts

@dataclasses.dataclass
class Node:
    """What is in it is at the same place each time, however deep that is."""
    members: dict


def plain(thing):
    if type(thing) is Node:
        return {"members": plain(thing.members)}
    if type(thing) is list:
        return [plain(value) for value in thing]
    if type(thing) is dict:
        return {name: plain(value) for name, value in thing.items()}
    return thing


def in_order(thing):
    if type(thing) is list:
        return [in_order(value) for value in thing]
    return {name: in_order(thing[name]) for name in sorted(thing)} if type(thing) is dict else thing


def check(thing):
    for style, option in STYLES.items():
        expected = plain(thing)
        if option & boltjson.OPT_SORT_KEYS:
            expected = in_order(expected)
        for _ in range(3):
            # The text, because dicts are equal in any order.
            assert json.dumps(json.loads(boltjson.dumps(thing, option=option))) == json.dumps(expected), style


@pytest.mark.parametrize("inner", [
    {"y": 1, "x": 2}, {"b": 5, "c": 6, "z": 7, "a": 8, "m": 9}, {"z": 7, "a": 8}, {"z": 7, "c": 1, "a": 8}, {"a": 1},
], ids=" ".join)
def test_gaps_in_gaps(inner):
    """Each place only remembers one order for dicts with gaps. This is one where the next dict comes in the middle of the
    first one."""
    check(Node(with_gaps({"m": 1, "a": Node(with_gaps(inner)), "z": 26, "c": 3, "b": 2})))


def tree(rng, depth=0):
    if depth > 5 or rng.random() < 0.3:
        return rng.choice([1, None, "text", 2.5, True, "é", 10**12])
    members = {name: tree(rng, depth + 1) for name in rng.sample("abcdefgh", rng.randrange(6))}
    if rng.random() < 0.7:
        # Another order, another table, or some that are missing.
        members = KINDS[rng.choice([*KINDS])](members)
        for name in rng.sample([*members], rng.randrange(len(members) + 1)) if rng.random() < 0.3 else ():
            del members[name]
    return Node(members) if rng.random() < 0.7 else members


@pytest.mark.parametrize("part", range(3 * ROUNDS))
def test_random_trees(part):
    rng = random.Random(f"{SEED} {part}")
    for _ in range(1500):
        check([tree(rng), tree(rng)])


# Places in documents
#
# The attributes of an object must never be at the place of a dict, because then something that is known from there could be
# written that has to stay hidden.

HIDDEN = {"_hidden": "dict", "shown": "dict"}


def new_class():
    return dataclasses.make_dataclass("Secret", ["_hidden", "shown"])


def test_an_object_after_very_many_places():
    """If there are no new places any more, all others have to share one. The objects of classes have another one."""
    forget_everything()
    # After too many unknown names at some place, it takes a while before it is looked at again.
    dicts = [{"name": HIDDEN}] * 200
    text = write_with_many_places(many(lambda number: CHAIN, 6), *dicts, new_class()("secret", 1))
    assert text.endswith(b'{"name":{"_hidden":"dict","shown":"dict"}},{"shown":1}]}')


def test_objects_before_very_many_places():
    """There are only 65,536 numbers for places. If they started again, some dicts would get the ones of these objects."""
    forget_everything()
    classes = [new_class() for _ in range(100)]
    boltjson.dumps([make(1, 2) for make in classes])
    # The chains take almost all of the numbers. After them, there are three for each of the others.
    chains = 62_000 // DEPTH
    names = many(lambda number: CHAIN if number < chains else {"1": None, "2": HIDDEN}, chains // 25 + 18, 25)
    text = write_with_many_places(names, *(make("secret", 1) for make in classes))
    assert text.endswith(b',{"shown":1}' * len(classes) + b"]}")
