"""What fits the type stays exactly as it is with `repair=True`, also if something else in the document is broken.

If an object could be for several classes, that isn't easy: another class could know more of it, if only something in it was
changed. So this makes random unions of small classes of all kinds. Some have a member that tells the class, and some have a
dict next to them. The documents are more or less what these classes want."""
import dataclasses
import enum
import json
import random
import typing

import pytest

import boltjson
from things import ROUNDS, SEED, difference, newer

PARTS = 8
NAMES = ["a", "b", "user_name", "maxSize", "x", "y", "kind", "id", "the_items"]


class Color(enum.Enum):
    RED = "red"
    BLUE = "blue"
    BOTH = "both of them"


class Size(enum.IntEnum):
    SMALL = 1
    LARGE = 10


# Types without a class in them, with some values. Most of these fit.
SIMPLE = [
    (int, [5, 7, 0, -3, 5, 7, "5", 5.0, 5.5, True]), (str, ["a", "red", "", "5", "żółw", 5, None]), (float, [1.5, 2, 1e30, 3.0, "1.5"]), (bool, [True, False, True, "yes", 1, "false"]), (int | None, [5, None, 5, "none", "5"]),
    (str | None, ["a", None, "", 5]), (int | str, [5, "5", "a", 5.0]), (typing.Any, [5, "a", [1], {"a": 1}, None]), (object, [5, {"x": 5}]), (typing.Literal["red", "blue"], ["red", "blue", "Red", "green"]),
    (typing.Literal[1, 2], [1, 2, 1, "1", 3, True]), (typing.Literal["a"], ["a", "a", "A", "b"]), (typing.Literal["b", None], ["b", None, "a"]), (Color, ["red", "blue", "RED", "both", "both_of_them", "x"]),
    (Size, [1, 10, 1, "1", "large", 5]), (list[int], [[1, 2], [], [5], ["5"], 5, None, [[1]], [1, "x"]]), (list[str], [["a"], [], ["a"], "a", [5]]), (dict[str, int], [{"a": 1}, {}, {"b": "5"}, {"a": "x"}, None]),
    (tuple[int, str], [[1, "a"], [2, ""], [1], ["1", "a"]]), (dict[str, typing.Any], [{"a": [1]}, {"user_name": 5}, {}]), (list[typing.Any], [[1, "a", {}], []]), (set[int], [[1, 1, 2], ["1"], []]),
    (float | bool | None, [1, True, None, "true"]), (dict[int, str], [{"1": "a"}, {"x": "a"}, {" 2": "b"}]),
]
# What can be in a union next to classes.
OTHERS = [dict[str, typing.Any], dict[str, typing.Any], dict[str, object], dict[str, int], dict[str, list[int]], dict, None, list[int], str, int]


class Maker:
    """Makes a type, and a function that makes values for it. `made` says what its classes look like."""

    def __init__(self, rng, pydantic):
        self.rng, self.pydantic, self.made, self.count = rng, pydantic, [], 0

    def kind(self, depth):
        rng, how = self.rng, self.rng.random()
        if how < 0.3:
            return self.a_class(depth)
        if how < 0.75:
            return self.union(depth)
        item, make = self.part(depth) if depth > 0 else self.simple()
        if how < 0.85:
            return list[item], lambda: [make() for _ in range(rng.choice([0, 1, 1, 2, 3]))]
        if how < 0.93:
            return dict[str, item], lambda: {name: make() for name in rng.sample(NAMES, rng.randrange(3))}
        return tuple[item, item], lambda: [make() for _ in range(rng.choice([2, 2, 2, 2, 1, 3]))]

    def simple(self):
        kind, values = self.rng.choice(SIMPLE)
        return kind, lambda: self.rng.choice(values)

    def part(self, depth):
        return self.kind(depth - 1) if depth > 0 and self.rng.random() < 0.6 else self.simple()

    def union(self, depth):
        rng = self.rng
        tags = rng.choice([[None] * 3, [None] * 3, ["a", "b", "c"], [1, 2, 3], ["cat", "dog", "big_dog"]])
        kinds = [self.a_class(depth, tag) for tag in tags[:rng.choice([2, 2, 3])]]
        others = rng.sample(OTHERS, 1) if rng.random() < 0.5 else []

        def make():
            if rng.random() < 0.1:
                return rng.choice([{"a": 1}, {}, {"a": [1]}, None, [1], "a", 5])
            return rng.choice(kinds)[1]()
        return typing.Union[tuple([kind for kind, _ in kinds] + others)], make

    def a_class(self, depth, tag=None):
        rng, members = self.rng, {}
        if tag is not None:
            members["kind"] = typing.Literal[tag], lambda: rng.choice([tag] * 6 + ["other", str(tag).upper()]), rng.random() < 0.8
        for name in rng.sample([name for name in NAMES if name not in members], rng.choice([0, 1, 1, 2, 2, 3, 4])):
            members[name] = *self.part(depth), rng.random() < 0.45
        # Those that have to be there come first.
        members = dict(sorted(members.items(), key=lambda member: not member[1][2]))

        def make():
            value = {name: one() for name, (_, one, is_needed) in members.items() if rng.random() < (0.93 if is_needed else 0.6)}
            if rng.random() < 0.15:
                value[rng.choice(NAMES)] = rng.choice([5, "a", {}, {"x": 5}, [1], None])
            return value
        return self.class_of({name: (kind, is_needed) for name, (kind, _, is_needed) in members.items()}), make

    def class_of(self, members):
        self.count += 1
        configs = {"model": {}, "extra": {"extra": "allow"}, "forbid": {"extra": "forbid"}, "strict": {"strict": True}, "alias": {"alias_generator": str.upper, "populate_by_name": True}}
        how = self.rng.choice(["dataclass", "dataclass", "dict", "tuple"] + [*configs, "model"] * bool(self.pydantic))
        name = f"{how.title()}{self.count}"
        about = ", ".join(f"{name}: {kind}{'' if is_needed else ' = None'}" for name, (kind, is_needed) in members.items())
        self.made.append(f"{name}({about})".replace("typing.", "").replace(f"{__name__}.", ""))
        if how == "dataclass":
            return dataclasses.make_dataclass(name, [(name, kind) if is_needed else (name, kind, dataclasses.field(default=None)) for name, (kind, is_needed) in members.items()])
        if how == "dict":
            return newer.TypedDict(name, {name: kind if is_needed else newer.NotRequired[kind] for name, (kind, is_needed) in members.items()})
        if how == "tuple":
            made = typing.NamedTuple(name, [(name, kind) for name, (kind, _) in members.items()])
            made._field_defaults = {name: None for name, (_, is_needed) in members.items() if not is_needed}
            made.__new__.__defaults__ = tuple(made._field_defaults.values())
            return made
        return self.pydantic.create_model(name, __config__=configs[how], **{name: (kind, ... if is_needed else None) for name, (kind, is_needed) in members.items()})


def loses(value, document):
    """Is there a name in the document that is not in the value? Then `repair=True` may find a place for it."""
    if isinstance(document, list):
        parts = value if isinstance(value, (list, tuple)) and len(value) == len(document) else [None] * len(document)
        return any(map(loses, parts, document))
    if not isinstance(document, dict):
        return False
    if hasattr(value, "_asdict"):
        value = value._asdict()
    elif not isinstance(value, dict):
        fields = getattr(type(value), "model_fields", {})
        others = {field.alias: getattr(value, name) for name, field in fields.items()}
        value = {**getattr(value, "__dict__", {}), **(getattr(value, "__pydantic_extra__", None) or {}), **others}
    # The names of a dict can also be numbers.
    value = {str(name): part for name, part in value.items()}
    return any(name.strip() not in value or loses(value[name.strip()], part) for name, part in document.items())


@pytest.mark.parametrize("part", range(PARTS))
def test_what_fits_stays_as_it_is(part):
    # Half of them are without Pydantic, because then other rules decide which class it is.
    pydantic = pytest.importorskip("pydantic", minversion="2.10") if part % 2 else None
    maker, count = Maker(random.Random(f"{SEED} {part}"), pydantic), 0
    for _ in range(90 * ROUNDS):
        del maker.made[:]
        kind, make = maker.kind(maker.rng.choice([0, 1, 1, 2]))
        try:
            boltjson.loads("[0.5]", type=kind)
        except (TypeError, RuntimeError):
            continue  # For example, there are unions that Pydantic cannot make strict.
        except boltjson.ValidationError:
            pass
        for _ in range(8):
            document = make()
            text = json.dumps(document)
            try:
                right = boltjson.loads(text, type=kind)
            except boltjson.ValidationError:
                continue
            if loses(right, document):
                continue
            count += 1
            for whole, some, place in ((kind, text, None), (list[kind], f"[{text}, ]", 0), (tuple[kind, int], f'[{text}, "5"]', 0), (tuple[int, kind], f'["5", {text}]', 1)):
                try:
                    value = boltjson.loads(some, type=whole, repair=True)
                    value = value if place is None else value[place]
                except boltjson.ValidationError as error:
                    value = error
                assert difference(value, right) is None, "\n".join([str(kind), *maker.made, some])
    assert count > 150 * ROUNDS
