"""Which one of several classes is an object for? Often, only what is inside of it can tell that, see docs/types.md.

This compares boltjson with a second implementation of the same rules that is as simple as possible. It has no other purpose, so
it can take its time. The types and the documents are random."""
import dataclasses
import datetime
import json
import random
import typing

import pytest

import boltjson
from boltjson._typed import describe
from things import ROUNDS, SEED, difference

PARTS = 12


@dataclasses.dataclass(eq=False)
class Kind:
    """A type. `parts` has the types inside of it: one for each member of a class, or for each one that it could be."""
    how: str
    hint: object
    parts: object = None
    needed: tuple = ()


class Pairs(list):
    """An object as it is in the document, with all of its names."""


INT, STR, ANY = Kind("int", int), Kind("str", str), Kind("any", typing.Any)
A_DICT = Kind("dict", dict[str, typing.Any], ANY)


def union(kinds):
    return Kind("union", typing.Union[tuple(kind.hint for kind in kinds)], kinds) if len(kinds) > 1 else kinds[0]


class Maker:
    """Makes types and documents. What a value looks like depends on the name of its member, so most of them are fine for all
    classes. If they may be `odd`, then some are not, and there are members that a class needs. The names for objects are `x`
    and `y`, or `x` and `X`: for `repair=True`, that is the same in another style, but otherwise, these are just two names."""

    def __init__(self, rng, is_odd):
        self.rng, self.is_odd, self.count = rng, is_odd, 0
        # After so many classes, there are no new ones, but the same ones in other places.
        self.most, self.known = rng.choice([8, 20, 60]), []
        self.objects = rng.choice(["xy", "xy", "xX"])
        self.names = self.objects + "lmd"

    def kind(self, name, depth):
        rng = self.rng
        if name in "abc":
            return rng.choice([INT] * 6 + [ANY, union([INT, STR])] + [STR] * self.is_odd)
        one = self.object(depth - 1)
        if name in self.objects:
            return one
        if name in "lm":
            return rng.choice([lambda: Kind("list", list[one.hint], one), lambda: Kind("list", list[one.hint], one), lambda: self.row(one, depth), lambda: ANY])()
        return rng.choice([self.dict_of(one), self.dict_of(one), A_DICT, ANY])

    def row(self, one, depth):
        """Lists always have two items."""
        both = [one, self.object(depth - 1)]
        return Kind("row", tuple[both[0].hint, both[1].hint], both)

    def object(self, depth):
        rng = self.rng
        if rng.random() < 0.15:
            return rng.choice([ANY, A_DICT])
        if rng.random() < 0.1 and depth > 0:
            return self.dict_of(self.object(depth - 1))
        if self.known and (self.count >= self.most or rng.random() < 0.1):
            return rng.choice(self.known)
        kinds = self.classes(depth, rng.choice([1, 1, 2, 3] if depth > 0 else [1, 1, 1, 2]))
        self.known.append(union(kinds + [self.a_dict(depth)] * (rng.random() < 0.2)))
        return self.known[-1]

    def dict_of(self, one):
        return Kind("dict", dict[str, one.hint], one)

    def a_dict(self, depth):
        return self.rng.choice([A_DICT, self.dict_of(INT)] + [self.dict_of(self.object(depth - 1))] * (depth > 0))

    def classes(self, depth, count):
        """Some classes that are not easy to tell apart."""
        rng = self.rng
        names = rng.sample("abc" + self.names * (depth > 0), rng.randrange(1, 5 if depth > 0 else 4))
        kinds = {name: self.kind(name, depth) for name in names}
        if kinds.keys() >= {*self.objects} and rng.random() < 0.5:
            kinds[self.objects[1]] = kinds[self.objects[0]]
        classes = []
        for _ in range(count):
            members = {name: kind if rng.random() < 0.4 else self.kind(name, depth) for name, kind in kinds.items() if rng.random() < 0.8}
            if rng.random() < 0.4 or not members:
                name = rng.choice("abc" + self.names * (depth > 0))
                members[name] = self.kind(name, depth)
            classes.append(self.make(members))
        return classes

    def make(self, members):
        rng, self.count = self.rng, self.count + 1
        needed = tuple(name for name in members if self.is_odd and rng.random() < 0.2)
        members = {name: members[name] for name in (*needed, *(name for name in members if name not in needed))}
        if rng.random() < 0.15 and not needed:
            made = typing.TypedDict(f"Dict{self.count}", {name: kind.hint for name, kind in members.items()}, total=False)
        else:
            made = dataclasses.make_dataclass(f"Class{self.count}", [
                (name, kind.hint) if name in needed else (name, kind.hint, dataclasses.field(default=None)) for name, kind in members.items()])
        return Kind("class", made, members, needed)

    def value(self, name, kind, depth):
        """What can be there for a member with this name. It has the names that this type knows, and some others."""
        rng = self.rng
        if name in "abc":
            return rng.randrange(100) if rng.random() < 0.9 or not self.is_odd else rng.choice(["x", None, "5"])
        if name in self.objects:
            return self.pairs(kind, depth)
        parts = kind.parts if kind and kind.how in ("list", "row", "dict") else None
        if name in "lm":
            return [self.pairs(parts[i] if type(parts) is list else parts, depth) for i in range(2)]
        return Pairs((rng.choice(["k", "l", "a", "zz"]), self.pairs(parts, depth)) for _ in range(rng.randrange(4)))

    def pairs(self, kind, depth):
        rng = self.rng
        while kind and kind.how == "union":
            kind = rng.choice(kind.parts)
        known = kind.parts if kind and kind.how == "class" else {}
        if rng.random() < 0.05:
            return Pairs()
        names = [name for name in known if rng.random() < 0.75 or name in kind.needed and rng.random() < 0.95]
        names += [rng.choice("abcz" + self.names * (depth > 0)) for _ in range(rng.choice([0, 0, 0, 0, 1, 2]))]
        names += rng.sample(names, 1) if names and rng.random() < 0.05 else []
        rng.shuffle(names)
        if kind and kind.how == "dict" and kind.parts is not ANY:
            names = [name for name in names if name in ("abc" if kind.parts is INT else self.objects)]
            known = dict.fromkeys(names, kind.parts)
        return Pairs((name, rng.randrange(9) if name == "z" else self.value(name, known.get(name), depth - 1)) for name in names)


def written(value):
    if type(value) is Pairs:
        return "{" + ", ".join(f"{json.dumps(name)}: {written(member)}" for name, member in value) + "}"
    return "[" + ", ".join(map(written, value)) + "]" if type(value) is list else json.dumps(value)


# From here on, this is the second implementation.

class Known(typing.NamedTuple):
    """How much of a value a type knows. What counts first is how many of the names. If that is the same, then the best type is the one
    with the fewest objects of which it knows nothing at all, then with the fewest values that could be anything for it, and then with the
    fewest members that are not there."""
    names: int = 0
    lost: int = 0
    anything: int = 0
    missing: int = 0
    is_open: bool = False

    def rank(self):
        return self.names, -self.lost, -self.anything, -self.missing

    def __add__(self, other):
        return Known(*(a + b for a, b in zip(self[:4], other)), self.is_open or other.is_open)

    def for_anything(self):
        """A type that takes any names is as good as the best one of the others, but not as clear. If nobody knows any of the names,
        then nothing gets lost there, and it is not clear for the others either."""
        if self.names:
            return self._replace(anything=self.anything + 1, is_open=True)
        return self._replace(lost=0, anything=max(self.anything, 1), is_open=True)


def best_of(all):
    return max(all, key=Known.rank, default=Known())


def knows_names(kind):
    parts = kind.parts.values() if type(kind.parts) is dict else kind.parts if type(kind.parts) is list else [kind.parts] if kind.parts else []
    return kind.how == "class" or any(map(knows_names, parts))


def options_of(kind):
    """All that an object or a list can be for."""
    if kind is None:
        return []
    return [option for part in kind.parts for option in options_of(part)] if kind.how == "union" else [kind]


def item_of(kind, i):
    for option in options_of(kind):
        if option.how in ("list", "row", "any"):
            return option.parts if option.how == "list" else option.parts[i] if option.how == "row" else option
    return None


def remembered(function):
    """Values are inside of each other, and every one of them is looked at from each of those that it is in."""
    def ask(kind, value):
        key = id(kind), id(value)
        if key not in KNOWN:
            KNOWN[key] = kind, value, function(kind, value)
        return KNOWN[key][2]
    return ask


# What is known about the values of one document. This also keeps them, so that nothing else gets the same number.
KNOWN = {}


@remembered
def can_be(kind, value):
    """Can the value be read as this type?"""
    if kind.how == "union":
        return any(can_be(option, value) for option in kind.parts)
    if not looks_right(kind, value):
        return False
    if kind.how == "list":
        return all(can_be(kind.parts, item) for item in value)
    if kind.how == "row":
        return all(can_be(part, item) for part, item in zip(kind.parts, value))
    if kind.how == "dict":
        return all(can_be(kind.parts, member) for _, member in value)
    if kind.how == "class":
        is_right = all(can_be(kind.parts[name], member) for name, member in value if name in kind.parts)
        return is_right and {name for name, _ in value}.issuperset(kind.needed)
    return True


def look(kinds, value):
    """How much each of these types knows of the same list or object. None is for nobody, and what the value cannot be does not
    count."""
    kinds = [kind if kind and can_be(kind, value) else None for kind in kinds]
    if not any(kind and knows_names(kind) for kind in kinds):
        return [Known() for _ in kinds]
    if type(value) is Pairs:
        found = look_at_members(kinds, value)
    else:
        found = [Known() for _ in kinds]
        for i, item in enumerate(value):
            if type(item) in (list, Pairs):
                found = [a + b for a, b in zip(found, look([item_of(kind, i) for kind in kinds], item))]
    best = best_of(known for kind, known in zip(kinds, found) if kind and knows_names(kind)).for_anything()
    return [best if known.is_open and not knows_names(kind) else known for kind, known in zip(kinds, found)]


def look_at_members(kinds, value):
    options = [[option for option in options_of(kind) if option.how in ("class", "dict", "any") and can_be(option, value)] for kind in kinds]
    everybody = [option for some in options for option in some]
    # What each of them knows inside of the members. If a name is there twice, the last one counts for a class.
    inside = [[] for _ in everybody]
    for at, (name, member) in enumerate(value):
        if type(member) in (list, Pairs):
            is_last = all(other != name for other, _ in value[at + 1:])
            of_class = lambda option: option.parts.get(name) if is_last else None
            wanted = [of_class(option) if option.how == "class" else option.parts if option.how == "dict" else None for option in everybody]
            for more, known in zip(inside, look(wanted, member)):
                more.append(known)
    known, names = {}, []
    for option, more in zip(everybody, inside):
        if option.how == "class":
            count = len({name for name, _ in value} & option.parts.keys())
            names.append(Known(count, int(count == 0 and len(value) > 0), 0, len(option.parts) - count))
            known[id(option)] = sum(more, names[-1])
    # A dict takes any name, so it is as good as the best class.
    of_dict = best_of(names).for_anything() if value else best_of(names)
    for option, more in zip(everybody, inside):
        if option.how == "dict" and knows_names(option.parts):
            known[id(option)] = sum(more, of_dict)
    # If its values can be anything, this goes for all that is inside of them as well. So it is as good as what the others would take
    # the object for.
    rest = [[option for option in some if id(option) in known] for some in options]
    best = best_of(known[id(best_option(some, known, value))] for some in rest if some)
    for option in everybody:
        known.setdefault(id(option), best.for_anything() if value else best)
    return [known[id(best_option(some, known, value))] if some else Known() for some in options]


def best_option(options, known, value):
    """The best class. But if it knows nothing of the object, it is no better than a dict."""
    best_one = lambda some: max(some, key=lambda option: known[id(option)].rank(), default=None)
    best = best_one([option for option in options if option.how == "class"])
    return best if best and (known[id(best)].names or not value) else best_one(options)


class Unfit(Exception):
    pass


def looks_right(kind, value):
    """Is this the right kind of value, without a look at what is inside?"""
    hows = [option.how for option in options_of(kind)]
    if "any" in hows:
        return True
    if type(value) in (list, Pairs):
        return any(how in (("class", "dict") if type(value) is Pairs else ("list", "row")) for how in hows)
    return value is not None and type(value).__name__ in hows


def is_around(kind, value):
    """Is there an object where nothing is known, and it has only one member, with another object in it? With `repair=True`, that
    can be the right one."""
    if type(value) is Pairs:
        classes = [option for option in options_of(kind) if option.how == "class"]
        if len(value) == 1 and type(value[0][1]) in (list, Pairs) and any(value[0][0] not in option.parts for option in classes):
            return True
        wanted = [(option.parts.get(name) if option.how == "class" else option.parts if option.how == "dict" else None, member)
                  for name, member in value for option in options_of(kind)]
    elif type(value) is list:
        wanted = [(part, item) for i, item in enumerate(value) for option in options_of(kind) for part in [item_of(option, i)]]
    else:
        return False
    return any(is_around(part, member) for part, member in wanted if part)


def order_of(kind):
    """If classes are as good as each other, the one that takes less is tried first. This is the only thing that boltjson is asked for."""
    nodes, number, *_ = describe(kind.hint)
    names = [nodes[option[0]][0] for option in nodes[number][7][1]]
    return {name: i for i, name in enumerate(names)}


def read(kind, value):
    if kind.how == "any":
        if type(value) is Pairs:
            return {name: read(ANY, member) for name, member in value}
        return [read(ANY, item) for item in value] if type(value) is list else value
    if not looks_right(kind, value):
        raise Unfit
    if kind.how in ("int", "str"):
        return value
    if kind.how == "list":
        return [read(kind.parts, item) for item in value]
    if kind.how == "row":
        return tuple(read(part, item) for part, item in zip(kind.parts, value))
    if kind.how == "dict":
        return {name: read(kind.parts, member) for name, member in value}
    if kind.how == "class":
        members = {name: read(kind.parts[name], member) for name, member in value if name in kind.parts}
        if not all(name in members for name in kind.needed):
            raise Unfit
        return kind.hint(**members)
    if type(value) is not Pairs:
        return read(next(option for option in kind.parts if looks_right(option, value)), value)
    return read_one_of(kind, value)


# Objects that are not written as they should be for one of the classes. With `repair=True`, that one can be better if it knows
# something that gets lost.
LESS = []


def loses(value, document):
    """Is there a name in the document that is not in the value?"""
    if isinstance(document, list):
        return any(map(loses, value, document))
    if not isinstance(document, dict):
        return False
    value = value if isinstance(value, dict) else vars(value) if hasattr(value, "__dict__") else value._asdict()
    return any(name not in value or loses(value[name], member) for name, member in document.items())


def read_one_of(kind, value):
    """An object is for the class that knows the most of it, out of those that it can be."""
    options = [option for option in kind.parts if can_be(option, value)]
    if not options:
        raise Unfit
    order = order_of(kind) if len(options) > 1 else {}
    options.sort(key=lambda option: order.get(f"an object ({option.hint.__name__})", len(order)) if option.how == "class" else len(order))
    classes = [option for option in options if option.how == "class"]
    known = {id(option): known for option, known in zip(classes, look(classes, value))}
    others = [option for option in options if option.how != "class"]
    best = best_option(classes, known, value)
    if len(options) < len(kind.parts):
        LESS.append(value)
    return read(best if best and (known[id(best)].names or not value or not others) else others[0], value)


def with_last_names(value):
    """Without the members whose name comes again in the same object."""
    if type(value) is Pairs:
        return Pairs((name, with_last_names(member)) for name, member in dict(value).items())
    return [with_last_names(item) for item in value] if type(value) is list else value


def is_undecided(kind, value, right):
    """If a name is there twice, the last value counts, but the first one can still be wrong for a class. boltjson only finds that out
    when it reads the object for this class. Until then, the class can make others look better that take anything there. So if the
    first values make a difference, any class that fits is fine."""
    KNOWN.clear()
    return difference(read(kind, with_last_names(value)), right) is not None


@pytest.mark.parametrize("part", range(PARTS))
def test_which_class_it_is(part):
    rng = random.Random(SEED * PARTS + part)
    fits = classes = same = undecided = 0
    for number in range(40 * ROUNDS):
        maker = Maker(rng, is_odd=number % 2 == 1)
        kinds = maker.classes(3, rng.choice([2, 2, 3]))
        kind = union(kinds + [maker.a_dict(3)] * (rng.random() < 0.2))
        documents, values = [], []
        for _ in range(25):
            document = maker.pairs(kind, 3)
            text = written(document)
            KNOWN.clear()
            LESS.clear()
            try:
                value = read(kind, document)
            except Unfit:
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads(text, type=kind.hint)
                continue
            found = boltjson.loads(text, type=kind.hint)
            if difference(found, value) is not None and is_undecided(kind, document, value):
                undecided += 1
                continue
            assert difference(found, value) is None, (text, kind.hint)
            if not maker.is_odd and "X" not in maker.objects and not is_around(kind, document) and not (LESS and loses(value, json.loads(text))):
                assert difference(boltjson.loads(text, type=kind.hint, repair=True), value) is None, (text, kind.hint)
                [found, _] = boltjson.loads(f'[{text}, "5"]', type=tuple[kind.hint, int], repair=True)
                assert difference(found, value) is None, (text, kind.hint)
                same += 1
            documents.append(text)
            values.append(value)
            fits += 1
            classes += not isinstance(value, dict)
        # What is remembered from one object to the next must not make a difference.
        for _ in range(2):
            many = rng.choices(range(len(values)), k=60) if values else []
            result = boltjson.loads(f"[{', '.join(documents[i] for i in many)}]", type=list[kind.hint])
            assert difference(result, [values[i] for i in many]) is None, ([documents[i] for i in many], kind.hint)
    assert classes > 200 * ROUNDS and same > 100 * ROUNDS and undecided < 5 * ROUNDS


def outcome(text, kind, repair):
    try:
        return boltjson.loads(text, type=kind, repair=repair)
    except boltjson.ValidationError:
        return Unfit


def takes_long():
    """A type, a document that fits it as it is, and what it is then."""
    # Only what is inside of these objects tells which class they are for, so all classes have to be looked at for each of them.
    insides = [dataclasses.make_dataclass(f"Inside{i}", [(f"n{i}", int)]) for i in range(60)]
    around = [dataclasses.make_dataclass(f"Around{i}", [("x", kind)]) for i, kind in enumerate(insides)]
    long, numbers = list[typing.Union[tuple(around)]], [i * 7 % 60 for i in range(200)]
    busy = "[" + ", ".join(f'{{"x": {{"n{i}": 1}}}}' for i in numbers) + "]"
    return long, busy, [around[i](insides[i](1)) for i in numbers]


def test_a_doubt_behind_something_that_takes_long():
    """`Less` fits, but it loses `b`. This is still so after everything around it was read as something else."""
    make = dataclasses.make_dataclass
    less, more = make("Less", [("a", int)]), make("More", [("a", int), ("b", int)])
    dated, named = (make(name, [("x", less | more), ("at", kind)]) for name, kind in (("Dated", datetime.date), ("Named", str)))
    long, busy, first = takes_long()
    for text, kind, value in (
        ('{"x": {"a": 1, "b": "5"}, "at": "soon"}', dated | named, named(more(1, 5), "soon")),
        ('{"x": {"a": 1, "b": 5}, "at": "soon"}', dated | named, named(more(1, 5), "soon")),
        ('{"x": {"a": 1, "b": "x"}, "at": "soon"}', dated | named, named(less(1), "soon")),
    ):
        assert difference(boltjson.loads(text, type=kind, repair=True), value) is None, text
        both = boltjson.loads(f"[{busy}, {text}]", type=tuple[long, kind], repair=True)
        assert difference(both, (first, value)) is None, text


@pytest.mark.parametrize("part", range(PARTS))
def test_behind_something_that_takes_long(part):
    """After a lot of work, the reader remembers what has become of each object. This must not make a difference for what comes next."""
    rng, fits = random.Random(SEED * PARTS + part), 0
    long, busy, first = takes_long()
    for number in range(8 * ROUNDS):
        maker = Maker(rng, is_odd=number % 2 == 1)
        kinds = maker.classes(3, rng.choice([2, 2, 3]))
        kind = union(kinds + [maker.a_dict(3)] * (rng.random() < 0.3)).hint
        for _ in range(10):
            text = written(maker.pairs(union(kinds), 3))
            for repair in False, True:
                alone = outcome(text, kind, repair)
                both = outcome(f"[{busy}, {text}]", tuple[long, kind], repair)
                if alone is Unfit:
                    assert both is Unfit, (text, kind, repair)
                else:
                    assert both is not Unfit and difference(both, (first, alone)) is None, (text, kind, repair)
                    fits += 1
    assert fits > 50 * ROUNDS
