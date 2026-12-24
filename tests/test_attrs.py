"""Classes of attrs. They are classes with type hints in their `__init__`, so nothing is special about them."""
import dataclasses
import datetime
import random
import typing

import pytest

import boltjson
from test_types_repair import Mood, scramble
from things import ROUNDS, SEED, difference

attrs = pytest.importorskip("attrs", minversion="22.2")
import attr  # noqa: E402

T = typing.TypeVar("T")


@attrs.define
class Point:
    x: int
    y: int = 5
    tags: list[str] = attrs.Factory(list)
    _hidden: float = 1.0


@attrs.frozen
class Frozen:
    a: Point
    b: "Frozen | None" = None


@attr.s(auto_attribs=True, kw_only=True)
class Old:
    a: int = attr.ib(validator=attr.validators.instance_of(int))
    b: str = attr.ib(default="b", converter=str.upper)


@attr.s
class Older:
    first_name = attr.ib(type=str)
    born = attr.ib(type=datetime.date, default=None)


@attrs.define(slots=False)
class Checked:
    age: int = attrs.field(validator=attrs.validators.ge(18))
    twice: int = attrs.field(init=False)
    half: float = attrs.field(default=attrs.Factory(lambda self: self.age / 2, takes_self=True))

    def __attrs_post_init__(self):
        self.twice = 2 * self.age


@attrs.define
class Child(Point):
    child_name: str = "none"


@attrs.define
class Box(typing.Generic[T]):
    inside: T


@attrs.define
class Renamed:
    user_id: int = attrs.field(alias="number")


@attrs.define
class Cat:
    kind: typing.Literal["cat"]
    lives: int = 9


@dataclasses.dataclass
class Dog:
    kind: typing.Literal["dog"]
    friends: list["Cat | Dog"] = dataclasses.field(default_factory=list)


def to_words(text):
    return text if isinstance(text, list) else text.split()


@attrs.define
class Words:
    """Nobody says what `to_words` takes, so it gets the value as it is."""
    words: list[str] = attrs.field(converter=to_words)


FINE = [
    ('{"x": 1}', Point, Point(1)), ('{"x": 1, "y": 2, "tags": ["a"], "hidden": 2}', Point, Point(1, 2, ["a"], 2.0)), ('{"a": {"x": 1}, "b": {"a": {"x": 2}}}', Frozen, Frozen(Point(1), Frozen(Point(2)))),
    ('[{"a": 1}, {"a": 1, "b": "x"}]', list[Old], [Old(a=1), Old(a=1, b="x")]), ('{"first_name": "Ann", "born": "2026-12-24"}', Older, Older("Ann", datetime.date(2026, 12, 24))),
    ('{"age": 20}', Checked, Checked(20)), ('{"age": 20, "half": 1}', Checked, Checked(20, 1.0)), ('{"x": 1, "child_name": "Bo"}', Child, Child(1, child_name="Bo")), ('{"inside": [1]}', Box[list[int]], Box([1])),
    ('{"number": 5}', Renamed, Renamed(5)), ('[{"kind": "cat"}, {"kind": "dog", "friends": [{"kind": "cat", "lives": 1}]}]', list[Cat | Dog], [Cat("cat"), Dog("dog", [Cat("cat", 1)])]),
    ('{"words": "a b"}', Words, Words(["a", "b"])), ('{"words": ["a b"]}', Words, Words(["a b"])), ("null", Point | None, None), ('{"a": {"x": 1}}', dict[str, Point], {"a": Point(1)}),
]


@pytest.mark.parametrize("text, kind, value", FINE)
def test_classes_of_attrs(text, kind, value):
    for data in [text, text.encode()] * 2:
        assert difference(boltjson.loads(data, type=kind), value) is None
        assert difference(boltjson.loads(data, type=kind, repair=True), value) is None
    # Many of them in a row are read in a faster way.
    many = f"[{', '.join([text] * 9)}]"
    assert difference(boltjson.loads(many, type=list[kind]), [value] * 9) is None


@pytest.mark.parametrize("text, kind, value", [
    ('{"X": "1", "Hidden": "2", "tags": "a"}', Point, Point(1, 5, ["a"], 2.0)), ('{"firstName": "Ann", "born": "December 24, 2026"}', Older, Older("Ann", datetime.date(2026, 12, 24))),
    ('{"point": {"x": 1}}', Point, Point(1)), ('{"a": {"x": "1"}, "b": null}', Frozen, Frozen(Point(1))), ('{"A": 1.0, "B": "x"}', Old, Old(a=1, b="x")), ('{"Inside": "5"}', Box[int], Box(5)),
    ('{"Number": 5}', Renamed, Renamed(5)), ('{"kind": "Cat", "lives": "3"}', Cat | Dog, Cat("cat", 3)), ("{'words': 'a b',}", Words, Words(["a", "b"])),
])
def test_repair(text, kind, value):
    for data in [text, text.encode()] * 2:
        assert difference(boltjson.loads(data, type=kind, repair=True), value) is None


@pytest.mark.parametrize("text, kind, message, path, cause", [
    ('{"y": 1}', Point, "x is missing", ("x",), None), ('[{"x": "a"}]', list[Point], '[0].x should be an int, but this is "a"', (0, "x"), None),
    ('[{"age": 20}, {"age": 1}]', list[Checked], "[1]: 'age' must be >= 18: 1", (1,), ValueError), ('{"user_id": 5}', Renamed, "number is missing", ("number",), None),
    ('{"a": 1, "b": 5}', Old, "the document: descriptor 'upper' for 'str' objects doesn't apply to a 'int' object", (), TypeError),
])
def test_what_is_wrong(text, kind, message, path, cause):
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads(text, type=kind)
    assert (caught.value.msg, caught.value.path) == (message, path)
    assert type(caught.value.__cause__) is (cause or type(None))


def test_mistakes_in_the_code_of_the_user():
    """These are not about the value, so they arrive as they are."""
    with pytest.raises(AttributeError, match="'int' object has no attribute 'split'"):
        boltjson.loads('{"words": 5}', type=Words)


@attrs.define
class Item:
    item_name: str
    price: float
    tags: list[str] = attrs.Factory(list)


@attrs.define
class Report:
    report_id: int
    is_final: bool
    mood: Mood
    items: list[Item]
    best_item: Item | None
    more_reports: "list[Report]"

    __pydantic_fields__ = ("report_id", "is_final", "mood", "items", "best_item", "more_reports")  # For `scramble`


Item.__pydantic_fields__ = ("item_name", "price", "tags")


def random_report(rng, depth=0):
    item = lambda: Item(rng.choice(["a", "żółw", "x y"]), rng.choice([1.5, 0.0, -2.25]), rng.choice([[], ["new"], ["a", "b"]]))  # noqa: E731
    return Report(rng.randrange(10**12), rng.random() < 0.5, rng.choice([Mood.GOOD, Mood.NOT_SO_GOOD]), [item() for _ in range(rng.randrange(4))],
                  rng.choice([None, item()]), [random_report(rng, depth + 1) for _ in range(rng.randrange(3) if depth < 3 else 0)])


def test_careless_answers():
    rng = random.Random(SEED)
    for _ in range(100 * ROUNDS):
        report = random_report(rng)
        text = scramble(report, rng)
        assert boltjson.loads(text, type=Report, repair=True) == report, text
