"""Reading right into the classes of the user, with `loads(text, type=...)`. See also `test_random_types.py`, and for
`repair=True`, `test_types_repair.py`."""
import abc
import collections
import dataclasses
import datetime
import decimal
import enum
import functools
import gc
import importlib
import itertools
import json
import random
import re
import sys
import threading
import time
import types
import typing
import uuid
import weakref

import pytest

import boltjson
from things import PATIENCE, difference, newer, outcome

T, K = typing.TypeVar("T"), typing.TypeVar("K")


@dataclasses.dataclass
class User:
    id: int
    name: str
    tags: list[str] = dataclasses.field(default_factory=list)
    boss: "User | None" = None


@dataclasses.dataclass
class Cat:
    kind: typing.Literal["cat"]
    lives: int = 9


@dataclasses.dataclass
class Dog:
    kind: typing.Literal["dog", "puppy"]
    age: int
    friends: "list[Cat | Dog]" = dataclasses.field(default_factory=list)


@dataclasses.dataclass
class Circle:
    radius: float


@dataclasses.dataclass
class Square:
    side: float
    color: str = "red"


@dataclasses.dataclass
class Box(typing.Generic[T]):
    inside: T
    more: list[T] = dataclasses.field(default_factory=list)


class Movie(newer.TypedDict):
    title: str
    year: newer.NotRequired[int]


class Point(typing.NamedTuple):
    x: int
    y: int = 0


class Color(enum.Enum):
    RED = "red"
    BLUE = "blue"


class Rate(enum.Enum):
    LOW = 0.5
    ONE = 1.0
    TWO = 2.0


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 2


UTC = datetime.timezone.utc
ID = "12345678-1234-5678-1234-567812345678"

FINE = [
    # What JSON itself has
    ("5", int, 5), ("-0", int, 0), ("123456789012345678901234567890", int, 123456789012345678901234567890), ("5", float, 5.0),
    ("5.5", float, 5.5), ("1e3", float, 1000.0), ("18446744073709551616", float, 18446744073709551616.0), ("true", bool, True),
    ('"\\u00e9"', str, "é"), ("null", type(None), None), ('{"a": [1, null]}', typing.Any, {"a": [1, None]}), ("5", object, 5),
    # Lists and the like
    ("[]", list, []), ("[1, 2]", list, [1, 2]), ("[1, 2]", list[int], [1, 2]), ("[1, 2.5]", list[float], [1.0, 2.5]),
    ("[1, 2]", typing.List[int], [1, 2]), ("[1, 2]", typing.Sequence[int], [1, 2]), ("[1, 2]", typing.Iterable[int], [1, 2]),
    ("[1, 2]", tuple, (1, 2)), ("[1, 2]", tuple[int, ...], (1, 2)), ('[1, "a"]', tuple[int, str], (1, "a")), ("[]", tuple[()], ()),
    ("[1, 1, 2]", set[int], {1, 2}), ("[1, 1]", frozenset[int], frozenset({1})), ("[[1], [2]]", set[tuple[int, ...]], {(1,), (2,)}),
    ("[1, 2]", collections.deque[int], collections.deque([1, 2])), ("[[1], []]", list[list[float]], [[1.0], []]),
    ('{"a": 1}', dict, {"a": 1}), ('{"a": 1}', dict[str, int], {"a": 1}), ('{"5": 1}', dict[int, int], {5: 1}),
    ('{"5": 1, "1.5": 2}', dict[float, int], {5.0: 1, 1.5: 2}), ('{"true": 1}', dict[bool, int], {True: 1}), ('{"true": 1, "false": 2}', dict[bool, int], {True: 1, False: 2}),
    ('{"1": 1, "a": 2, "true": 3, "2.5": 4}', dict[typing.Literal[1, "a"] | bool | float, int], {1: 3, "a": 2, 2.5: 4}),
    ('{"red": 1}', dict[Color, int], {Color.RED: 1}), ('{"2": 1}', dict[Level, int], {Level.HIGH: 1}),
    ('{"2026-12-24": 1}', dict[datetime.date, int], {datetime.date(2026, 12, 24): 1}), (f'{{"{ID}": 1}}', dict[uuid.UUID, int], {uuid.UUID(ID): 1}),
    ('{"a": 1}', typing.Mapping[str, float], {"a": 1.0}), ('{"b": 1, "a": 2}', typing.OrderedDict[str, int], collections.OrderedDict(b=1, a=2)),
    ('{"a": 1, "b": 2, "a": 3}', dict[str, int], {"a": 3, "b": 2}),
    # There are many names for the same
    ("[1, 2]", typing.Collection[int], [1, 2]), ("[1, 2]", typing.MutableSequence[int], [1, 2]), ("[1, 2]", typing.Reversible[int], [1, 2]), ("[1, 1]", typing.AbstractSet[int], {1}), ("[1, 1]", typing.MutableSet[int], {1}),
    ('{"a": 1}', typing.MutableMapping[str, int], {"a": 1}), ('{"a": 1}', dict[typing.Any, int], {"a": 1}), ('{"a": 1}', dict[object, typing.Any], {"a": 1}),
    ("[1, 2]", typing.Tuple, (1, 2)), ("[1, 2]", typing.List, [1, 2]), ("[1, 1]", typing.Set, {1}), ("[1, 1]", typing.FrozenSet, frozenset({1})), ('{"a": 1}', typing.Dict, {"a": 1}),
    ("5", typing.Annotated[int, "how many"], 5), ("[5]", list[typing.Annotated[int, "how many"]], [5]),
    # What else can be written in JSON
    ('"2026-12-24T10:00:00Z"', datetime.datetime, datetime.datetime(2026, 12, 24, 10, tzinfo=UTC)),
    ('"2026-12-24 10:00:00.5"', datetime.datetime, datetime.datetime(2026, 12, 24, 10, 0, 0, 500_000)),
    ('"2026-12-24"', datetime.date, datetime.date(2026, 12, 24)), ('"10:30:00"', datetime.time, datetime.time(10, 30)),
    (f'"{ID}"', uuid.UUID, uuid.UUID(ID)), ("1.10", decimal.Decimal, decimal.Decimal("1.10")), ('"1.10"', decimal.Decimal, decimal.Decimal("1.10")),
    ("1e400", decimal.Decimal, decimal.Decimal("1e400")), (f"[{'1.10, ' * 50}0]", list[decimal.Decimal], [decimal.Decimal("1.10")] * 50 + [decimal.Decimal(0)]),
    ('"red"', Color, Color.RED), ("2", Level, Level.HIGH), ('"cat"', typing.Literal["cat", "dog"], "cat"), ("5", typing.Literal[5, True], 5),
    ("true", typing.Literal[5, True], True), ('"red"', typing.Literal[Color.RED], Color.RED),
    ("[0.5, 1.0, 1, 2, 2e0]", list[Rate], [Rate.LOW, Rate.ONE, Rate.ONE, Rate.TWO, Rate.TWO]),
    # One of several
    ("null", int | None, None), ("5", int | None, 5), ("5", int | float, 5), ("5.0", int | float, 5.0), ("5", str | int, 5), ('"5"', int | str, "5"),
    ("[1]", int | list[int], [1]), ('"red"', Color | str, Color.RED), ('"red"', str | Color, Color.RED), ('"green"', Color | str, "green"),
    ('"2026-12-24"', str | datetime.date, datetime.date(2026, 12, 24)), ('"someday"', str | datetime.date, "someday"),
    ('"2026-12-24"', datetime.datetime | datetime.date, datetime.date(2026, 12, 24)), ("1.5", decimal.Decimal | int, decimal.Decimal("1.5")),
    ("1e400", float | decimal.Decimal, decimal.Decimal("1e400")), ("[1e400, 1.5, 7]", list[float | decimal.Decimal], [decimal.Decimal("1e400"), decimal.Decimal("1.5"), decimal.Decimal(7)]),
    ("true", bool | int, True), ("1", bool | int, 1), ("5", typing.Any | None, 5), ("null", typing.Any | None, None),
    # Classes
    ('{"id": 1, "name": "Ann"}', User, User(1, "Ann")), ('{"name": "Ann", "tags": ["a"], "id": 1}', User, User(1, "Ann", ["a"])),
    ('{"id": 1, "name": "Ann", "boss": {"id": 2, "name": "Bo", "boss": null}}', User, User(1, "Ann", [], User(2, "Bo"))),
    ('{"id": 1, "unknown": [{}, "x"], "name": "Ann", "x": 1}', User, User(1, "Ann")), ('{"id": 1, "name": "Bo", "id": 2}', User, User(2, "Bo")),
    ('[{"title": "Up"}, {"title": "Up", "year": 2009, "x": 1}]', list[Movie], [{"title": "Up"}, {"title": "Up", "year": 2009}]),
    ("[1]", Point, Point(1)), ("[1, 2]", Point, Point(1, 2)), ('{"y": 2, "x": 1}', Point, Point(1, 2)), ('{"x": 1}', Point, Point(1)),
    ('{"inside": 1, "more": [2]}', Box[int], Box(1, [2])), ('{"inside": 1, "more": [2]}', Box[float], Box(1.0, [2.0])),
    ('{"inside": {"inside": "a"}, "more": []}', Box[Box[str]], Box(Box("a"))), ('{"inside": [1, "a"]}', Box, Box([1, "a"])),
    ('{"inside": {"id": 1, "name": "Ann"}}', Box[User | None], Box(User(1, "Ann"))),
    # Which one of them it is
    ('{"kind": "cat"}', Cat | Dog, Cat("cat")), ('{"age": 5, "kind": "dog"}', Cat | Dog, Dog("dog", 5)), ('{"age": 5, "kind": "puppy"}', Cat | Dog, Dog("puppy", 5)),
    ('{"\\u006bind": "d\\u006fg", "age": 5, "friends": [{"kind": "cat"}]}', Cat | Dog | None, Dog("dog", 5, [Cat("cat")])),
    ('[{"radius": 1}, {"side": 2}, {"color": "blue", "side": 3}]', list[Circle | Square], [Circle(1.0), Square(2.0), Square(3.0, "blue")]),
    ('{"side": 1, "color": "red"}', dict[str, int | str] | Square, Square(1.0, "red")), ('{"side": 1, "color": 5}', dict[str, int | str] | Square, {"side": 1, "color": 5}),
    ('{"a": 1}', Circle | dict[str, int], {"a": 1}), ('{"radius": 1, "name": "x"}', Circle | Movie, Circle(1.0)), ('{"radius": 1, "title": "x"}', Circle | Movie, Circle(1.0)),
    ('{"year": 1, "title": "x"}', Circle | Movie, {"year": 1, "title": "x"}),
]


@pytest.mark.parametrize("text, kind, value", FINE)
def test_fine_documents(text, kind, value):
    # More often, because it learns from what it has seen.
    for data in [text, text.encode(), bytearray(text.encode()), memoryview(text.encode()), f" \n{text}\t"] * 3:
        assert difference(boltjson.loads(data, type=kind), value) is None
    # What fits already is the same if something else has to be repaired.
    assert difference(boltjson.loads(text, type=kind, repair=True), value) is None
    assert difference(boltjson.loads(f'[{text}, "5"]', type=tuple[kind, int], repair=True), (value, 5)) is None


WRONG = [
    # The text, the type, what is wrong, the path to it, and the place in the text
    ('"5"', int, 'the document should be an int, but this is "5"', (), 0),
    ("1.0", int, "the document should be an int, but this is 1.0", (), 0),
    ("true", int, "the document should be an int, but this is true", (), 0),
    ("1", bool, "the document should be a bool, but this is 1", (), 0),
    (" null", str, "the document should be a str, but this is null", (), 1),
    ("{}", list, "the document should be a list, but this is an object", (), 0),
    ("[1]", dict, "the document should be an object, but this is a list", (), 0),
    ("[1]", type(None), "the document should be null, but this is a list", (), 0),
    ('[1, 2, "3"]', list[int], '[2] should be an int, but this is "3"', (2,), 7),
    ('["ż", 5]', list[str], "[1] should be a str, but this is 5", (1,), 6),
    ("[[1, 2], [3, null]]", list[list[int]], "[1][1] should be an int, but this is null", (1, 1), 13),
    ('{"a": 1, "b c": "x"}', dict[str, int], '["b c"] should be an int, but this is "x"', ("b c",), 16),
    ('{"": {"5": "x"}}', dict[str, dict[int, int]], '[""]["5"] should be an int, but this is "x"', ("", "5"), 11),
    ('{"x": 1}', dict[int, int], 'the name "x" in the document should be an int', (), 0),
    ('{"a": {"purple": 1}}', dict[str, dict[Color, int]], 'the name "purple" in a should be one of "red", "blue"', ("a",), 6),
    ("[1]", tuple[int, str], "the document should be a list of 2, but it has only one item", (), 0),
    ("[1, []]", tuple[int, str], "[1] should be a str, but this is a list", (1,), 4),
    ('{"a": [1, "b", 3, {}]}', dict[str, tuple[int, str]], "a should be a list of 2, but it has more items", ("a",), 6),
    ('"2026-13-01"', datetime.date, 'the document should be a date, but this is "2026-13-01"', (), 0),
    ('"10:00"', datetime.datetime, 'the document should be a date with a time, but this is "10:00"', (), 0),
    ('"x"', uuid.UUID, 'the document should be a UUID, but this is "x"', (), 0),
    ('"1.1.1"', decimal.Decimal, 'the document should be a number, but this is "1.1.1"', (), 0),
    *((f'"{text}"', decimal.Decimal, f'the document should be a number, but this is "{text}"', (), 0) for text in ["5 ", " 5", "1.", ".5", "+5", "1e", "0x5", "05"]),
    *((f'"2026-12-24T10:00:00{zone}"', datetime.datetime, f'the document should be a date with a time, but this is "2026-12-24T10:00:00{zone}"', (), 0) for zone in ["+24:00", "-24:00", "+99:00", "+05:60"]),
    ('"NaN"', decimal.Decimal, 'the document should be a number, but this is "NaN"', (), 0),
    ('"RED"', Color, 'the document should be one of "red", "blue", but this is "RED"', (), 0),
    ("true", Rate, "the document should be one of 0.5, 1.0, 2.0, but this is true", (), 0), ("3", Rate, "the document should be one of 0.5, 1.0, 2.0, but this is 3", (), 0),
    ("true", Level, "the document should be one of 1, 2, but this is true", (), 0), ("true", typing.Literal[False], "the document should be false, but this is true", (), 0),
    ("12", typing.Literal[tuple(range(12))], "the document should be one of 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, but this is 12", (), 0),
    ("13", typing.Literal[tuple(range(13))], "the document should be one of 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, ..., but this is 13", (), 0),
    ('"5"', typing.Annotated[int, "how many"], 'the document should be an int, but this is "5"', (), 0), ('"5"', typing.Union[None, int], 'the document should be an int or null, but this is "5"', (), 0),
    ('"x"', typing.Literal["y"], 'the document should be "y", but this is "x"', (), 0),
    ("1.5", int | str | None, "the document should be an int or a str or null, but this is 1.5", (), 0),
    ('[{"id": 1, "name": "Ann"}, {"id": 2}]', list[User], "[1].name is missing", (1, "name"), 27),
    ('{"id": 1, "name": "Ann", "boss": {"id": "x", "name": 5}}', User, 'boss.id should be an int, but this is "x"', ("boss", "id"), 40),
    ('{"id": 1, "name": "Ann", "boss": {"name": "Bo"}}', User, "boss.id is missing", ("boss", "id"), 33),
    ('{"id": 1, "name": "Ann", "tags": null}', User, "tags should be a list, but this is null", ("tags",), 33),
    ('{"id": 1, "name": "Ann", "boss": []}', User, "boss should be an object (User) or null, but this is a list", ("boss",), 33),
    # Each value has to fit, also if there is another one with the same name.
    ('{"id": "x", "name": "Ann", "id": 1}', User, 'id should be an int, but this is "x"', ("id",), 7),
    ('{"year": 2009}', Movie, "title is missing", ("title",), 0),
    ('{"title": "Up", "year": null}', Movie, "year should be an int, but this is null", ("year",), 24),
    ("[]", Point, "the document should be a list (Point), but it has no items", (), 0),
    ("[1, 2, 3]", Point, "the document should be a list (Point), but it has more items", (), 0),
    ('{"y": 2}', Point, "x is missing", ("x",), 0),
    ('{"inside": "a"}', Box[int], 'inside should be an int, but this is "a"', ("inside",), 11),
    ('{"kind": "cow", "age": 3}', Cat | Dog, 'kind should be one of "cat", "dog", "puppy", but this is "cow"', ("kind",), 0),
    ('{"kind": "dog"}', Cat | Dog, "age is missing", ("age",), 0),
    ('{"kind": "dog", "age": "3"}', Cat | Dog, 'age should be an int, but this is "3"', ("age",), 23),
    ('{"radius": "1"}', Circle | Square, 'radius should be a float, but this is "1"', ("radius",), 11),
    ('{"color": "red"}', Circle | Square, "side is missing", ("side",), 0),
    ('[{"name": 1}]', list[Circle | Square], "[0] should be an object (Circle) or an object (Square), but its members are for none of them", (0,), 1),
    ('{"name": "x", "color": "red"}', Square | User, "the document should be an object (Square) or an object (User), but its members are for none of them", (), 0),
    ('{"name": "x", "color": "red", "tags": []}', Square | User, "id is missing", ("id",), 0),
    ("5", Circle | Square, "the document should be an object (Circle) or an object (Square), but this is 5", (), 0),
    (f'"{"é" * 100}"', int, 'the document should be an int, but this is "' + "é" * 59 + "...", (), 0),
    (f"[{'1, ' * 300}null, 1]", list[int], "[300] should be an int, but this is null", (300,), 901),
]


@pytest.mark.parametrize("text, kind, message, path, place", WRONG)
def test_what_errors_say(text, kind, message, path, place):
    for data in [text, text.encode()] * 3:
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads(data, type=kind)
        error = caught.value
        assert (error.msg, error.path, error.pos, error.doc) == (message, path, place, text)
        assert str(error) == f"{message}: line 1 column {place + 1} (char {place})"
        assert isinstance(error, boltjson.JSONDecodeError) and error.__cause__ is None


@pytest.mark.parametrize("text", [
    "", "{", '{"id": 1, "name": "Ann"', '{"id": "x", "name": "Ann"', '{"id": "x"} 5', '[{"id": "x",}]', '{"unknown": [1, 2 3]}', '{"unknown": "\\ud800"}', '{"unknown": "\t"}', '{"unknown": nul}', "[" * 2000, '{"boss": ' * 2000, '{"id": 1, "name": "\\ud800"}',
    b'{"unknown": "\xff"}', b'{"\xff": 1}', b'{"id": "x", "name": "\xff"}',
])
def test_first_of_all_it_has_to_be_json(text):
    """The error is the same as without a type, no matter what else is wrong before that place."""
    for kind in (User, Cat | Dog, dict[str, User]):
        with pytest.raises(boltjson.JSONDecodeError) as expected:
            boltjson.loads(text)
        with pytest.raises(boltjson.JSONDecodeError) as caught:
            boltjson.loads(text, type=kind)
        assert type(caught.value) is boltjson.JSONDecodeError
        assert [getattr(caught.value, name) for name in ("msg", "pos", "doc")] == [getattr(expected.value, name) for name in ("msg", "pos", "doc")]


# Classes

def test_a_new_list_for_each_object():
    users = boltjson.loads('[{"id": 1, "name": "Ann"}, {"id": 1, "name": "Ann"}]' * 1, type=list[User]) + [
        boltjson.loads('{"id": 1, "name": "Ann"}', type=User) for _ in range(20)]
    assert len({id(user.tags) for user in users}) == len(users)


def test_inheritance():
    @dataclasses.dataclass
    class Base:
        a: int
        b: str = "b"

    @dataclasses.dataclass
    class Child(Base):
        c: float = 1.0
        a: float = 0.0  # The first class has said something else.

    class Plain(Child):
        """This one is no dataclass itself."""

    for kind in (Child, Plain):
        assert difference(boltjson.loads('{"a": 1, "b": "x"}', type=kind), kind(1.0, "x", 1.0)) is None
        assert difference(boltjson.loads("{}", type=kind), kind()) is None


def test_a_member_with_other_values_in_each_class():
    # Nobody has said that `size` tells which class it is, but it does. So the message names all of the values.
    class Shirt(enum.Enum):
        SMALL = "S"
        LARGE = "L"

    class Shoe(enum.IntEnum):
        SMALL = 38
        LARGE = 45

    @dataclasses.dataclass
    class Top:
        size: Shirt
        color: str = "white"

    @dataclasses.dataclass
    class Boot:
        size: Shoe
        color: str = "black"

    assert boltjson.loads('[{"size": 38}, {"size": "L"}]', type=list[Top | Boot]) == [Boot(Shoe.SMALL), Top(Shirt.LARGE)]
    with pytest.raises(boltjson.ValidationError) as error:
        boltjson.loads('{"color": "red", "size": 39}', type=Top | Boot)
    assert error.value.msg == 'size should be one of "S", "L", 38, 45, but this is 39'
    assert error.value.path == ("size",)


@pytest.mark.parametrize("kind", [Cat | Dog, Dog | Cat | None])
def test_objects_with_the_same_start(kind):
    """What an object is does not depend on the ones before it."""
    parts = ['"kind": "cat"', '"kind": "dog"', '"lives": 5', '"age": 5', '"kind": null', '"other": 1']
    first = ['{"kind": "cat"}', '{"kind": "dog", "age": 1}', '{"age": 1, "kind": "dog"}']
    for length in 1, 2, 3:
        for some in itertools.product(parts, repeat=length):
            text = "{" + ", ".join(some) + "}"
            for repair in False, True:
                alone = outcome(boltjson.loads, f"[{text}]", type=list[kind], repair=repair)
                together = outcome(boltjson.loads, f"[{', '.join(first)}, {text}]", type=list[kind], repair=repair)
                assert (together if isinstance(alone, str) else together[3:]) == alone, text


@pytest.mark.parametrize("values", [(1, 10, 100), (-1, -10, 1), (1, "1", True), ("a", "ab", "a ")], ids=str)
def test_values_that_start_like_another_one(values):
    """What an object is for depends on all of the value: 1 is not 10."""
    kinds = [dataclasses.make_dataclass(f"Kind{i}", [("tag", typing.Literal[value]), ("size", int, 0)]) for i, value in enumerate(values)]
    for style in ('{"tag": %s}', '{"tag":%s,"size":0}', '{"tag": %s , "size": 0}', '{"size": 0, "tag": %s}', '{"tag":%s\n}', '{"tag":%s\t,"size":0}'):
        for some in itertools.product(range(len(values)), repeat=3):
            text = f"[{', '.join(style % json.dumps(values[i]) for i in some)}]"
            for repair in (False, True):
                assert boltjson.loads(text, type=list[typing.Union[tuple(kinds)]], repair=repair) == [kinds[i](values[i]) for i in some], text


@dataclasses.dataclass
class Visit:
    at: datetime.date
    who: list[int] = dataclasses.field(default_factory=list)
    more: "Visit | Memo | None" = None


@dataclasses.dataclass
class Memo:
    at: str
    who: list[str] = dataclasses.field(default_factory=list)
    more: "Visit | Memo | None" = None


def test_if_a_class_does_not_fit_the_next_one_is_tried():
    """From the outside, an object of one of these looks just like one of the other."""
    day = datetime.date(2026, 12, 24)
    cases = [
        ('{"at": "2026-12-24"}', Visit(day)), ('{"at": "2026-12-24", "who": [1, 2]}', Visit(day, [1, 2])), ('{"at": "soon"}', Memo("soon")),
        ('{"at": "2026-12-24", "who": [1, 2, "x"]}', None), ('{"at": "2026-12-24", "who": ["x"]}', Memo("2026-12-24", ["x"])), ('{"at": "soon", "who": [1]}', None),
        ('{"at": "2026-12-24", "more": {"at": "soon", "who": ["x"]}}', Visit(day, more=Memo("soon", ["x"]))),
        ('{"at": "soon", "more": {"at": "2026-12-24", "who": [5]}}', Memo("soon", more=Visit(day, [5]))),
        ('{"who": ["x"], "more": {"who": [5], "at": "2026-12-24"}, "at": "2026-12-24"}', Memo("2026-12-24", ["x"], Visit(day, [5]))),
        ('{"at": "2026-12-24", "more": {"at": "soon", "who": [5]}}', None), ('{"at": "2026-12-24", "more": {"more": {"at": "2026-12-24", "who": [5]}, "at": "soon"}, "who": ["x"]}', Memo("2026-12-24", ["x"], Memo("soon", more=Visit(day, [5])))),
    ]
    for kind in (Visit | Memo, Memo | Visit):
        for text, value in cases:
            for repair in (False, True):
                if value is not None:
                    assert boltjson.loads(text, type=kind, repair=repair) == value, text
            if value is None:
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads(text, type=kind)
        # Also if it is deep inside of others, and if there are many of them.
        for depth in (1, 29, 30, 31, 32, 33, 40, 200):
            for text, value in cases:
                if value is not None:
                    result = boltjson.loads('{"at": "2026-12-24", "more": ' * depth + text + "}" * depth, type=kind)
                    for _ in range(depth):
                        assert type(result) is Visit
                        result = result.more
                    assert result == value
        fine = [case for case in cases if case[1] is not None] * 7
        assert boltjson.loads(f"[{', '.join(text for text, _ in fine)}]", type=list[kind]) == [value for _, value in fine]


def test_a_class_that_knows_more_but_does_not_fit():
    """What a class knows only counts if the object can be for it."""
    less = dataclasses.make_dataclass("Less", [("id", int)])
    more = dataclasses.make_dataclass("More", [("id", int), ("name", int), ("note", str, "")])
    also = dataclasses.make_dataclass("Also", [("id", int), ("name", int), ("size", int), ("note", str, "")])
    for kinds in itertools.permutations([less, more, also]):
        for repair in (False, True):
            result = boltjson.loads('[{"id": 1, "name": "x"}, {"id": 1, "name": 2}, {"id": 1}, {"id": 1, "name": [], "note": "n"}, {"id": 1, "note": "n"}]', type=list[typing.Union[kinds]], repair=repair)
            assert result == [less(1), more(1, 2), less(1), less(1), less(1)]


def test_nothing_is_read_again_and_again():
    """If an object does not fit, then each of the types gets only one chance. With `repair=True` there are two passes, so it can be one for each of these."""
    made = []

    class Word(str):
        def __new__(cls, text):
            made.append(text)
            return super().__new__(cls, text)

    def make(name, *members):
        return dataclasses.make_dataclass(name, [("word", Word), *members])

    one, two = make("One", ("size", int), ("n", int, 0)), make("Two", ("size", bool), ("more", list[int], ()))
    first, second = make("First", ("kind", typing.Literal["a"]), ("size", int)), make("Second", ("kind", typing.Literal["b"]), ("size", list[int]))
    for kind, texts in [
        (one | two, ['{"word": "x", "size": "z"}', '{"word": "x", "size": "z", "n": 1}', '{"word": "x", "size": true, "more": [1, "z"]}', '{"word": "x", "size": 5, "n": 1.5}', '{"word": "x"}']),
        (one | dict[str, Word | int], ['{"word": "x", "size": "z", "n": []}', '{"word": "x", "size": [1, 2]}', '{"word": "x", "size": 1, "n": "z", "zz": {}}']),
        (one | None | dict[str, Word], ['{"word": "x", "size": 1, "n": {"a": 1}}', '{"word": "x", "size": [1, 2]}']),
        (first | second, ['{"kind": "a", "word": "x", "size": "z"}', '{"word": "x", "kind": "b", "size": [5, "z"]}', '{"word": "x", "kind": "b"}', '{"word": "x", "kind": "a", "size": [1, 2]}']),
        (first | second | dict[str, Word], ['{"kind": "a", "word": "x", "size": 1.5}', '{"word": "x", "kind": "b", "size": [5, "z"]}']),
        (one | list[int], ['{"word": "x", "size": "z"}', '{"word": "x"}']),
    ]:
        for text in texts:
            for repair in (False, True):
                for whole, around, count in ((kind, "%s", 1), (list[kind], "[%s]", 1), (dict[str, kind], '{"a": %s}', 1)):
                    made.clear()
                    result = outcome(boltjson.loads, around % text, type=whole, repair=repair)
                    assert result == "ValidationError", (text, whole, repair)
                    # A dict makes a word of each of its values.
                    most = sum(4 if typing.get_origin(option) is dict else 1 for option in typing.get_args(kind))
                    assert made.count("x") <= (repair + 1) * most, (text, whole, made)


def test_errors_if_no_class_fits():
    """They are about the one that was tried first."""
    for text, message, path, place in [
        ('{"at": "soon", "who": [1]}', 'at should be a date, but this is "soon"', ("at",), 7),
        ('{"at": "2026-12-24", "who": [1, "x"]}', 'who[1] should be an int, but this is "x"', ("who", 1), 32),
        ('{"at": "2026-12-24", "more": {"at": "soon", "who": [5]}}', 'more.at should be a date, but this is "soon"', ("more", "at"), 36),
        ('{"more": {"at": "soon", "who": [5]}, "at": "2026-12-24"}', 'more.at should be a date, but this is "soon"', ("more", "at"), 16),
    ]:
        for depth in (0, 1, 40):
            around = '{"at": "2026-12-24", "more": '
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(around * depth + text + "}" * depth, type=Visit | Memo)
            way = "more." * depth
            assert (caught.value.msg, caught.value.path, caught.value.pos) == (way + message, ("more",) * depth + path, len(around) * depth + place)
    # A dict only has to fit if none of the classes does.
    assert boltjson.loads('[{"at": "2026-12-24"}, {"at": "soon"}]', type=list[Visit | dict[str, str]]) == [Visit(datetime.date(2026, 12, 24)), {"at": "soon"}]


def test_the_class_that_takes_less_comes_first():
    """As always: an int before a float, and a date before a str. The names of the classes make no difference."""
    for less, more, text in [
        (int, float, "5"), (datetime.date, str, '"2026-12-24"'), (Color, str, '"red"'), (int, int | None, "5"), (str, typing.Any, '"a"'),
        (list[int], list[float], "[5]"), (list[datetime.date], list[str], '["2026-12-24"]'), (dict[str, int], dict[str, typing.Any], '{"a": 5}'),
        (tuple[int, uuid.UUID], tuple[int, str], f'[5, "{ID}"]'), (list[list[int]], list[list[float]], "[[5]]"), (float, float | str, "5.5"),
        (dict[int, int], dict[str, int], '{"5": 1}'), (dict[int, int], dict[float, int], '{"5": 1}'), (dict[float, int], dict[str, int], '{"5": 1}'), (dict[Level, int], dict[int, int], '{"2": 1}'),
        (dict[datetime.date, int], dict[str, int], '{"2026-12-24": 1}'), (dict[Color, int], dict[Color | str, int], '{"red": 1}'), (dict[int, int], dict[typing.Any, int], '{"5": 1}'),
        # However many kinds of names there can be, a str takes any of them.
        (dict[float | None, int], dict[str, int], '{"5": 1}'), (dict[bool | int | float, int], dict[str | None, int], '{"5": 1}'),
        # Two items are less than any number of them, and one known value is less than two.
        (tuple[int, int], list[int], "[5, 6]"), (tuple[int, int, int, int], tuple[int, ...], "[5, 6, 7, 8]"), (tuple[int, str], list[int | str], '[5, "a"]'), (tuple[int, str], list[typing.Any], '[5, "a"]'),
        (tuple[list[int], list[int]] | None, list[list[int]] | None, "[[5], []]"), (list[tuple[int, int]], list[list[int]], "[[5, 6]]"), (tuple[()], tuple[int, ...], "[]"),
        (typing.Literal["red"], typing.Literal["red", "blue"], '"red"'), (typing.Literal["red", 1], typing.Literal["red", "blue", 1] | None, '"red"'), (list[typing.Literal["red"]], list[Color], '["red"]'),
    ]:
        for names in (("A", "B"), ("B", "A")):
            small, large = (dataclasses.make_dataclass(name, [("a", kind)]) for name, kind in zip(names, (less, more)))
            for repair in (False, True):
                for kind in (small | large, large | small):
                    assert boltjson.loads(f'{{"a": {text}}}', type=kind, repair=repair) == small(boltjson.loads(text, type=less)), (kind, text)


@dataclasses.dataclass
class Easy:
    """This needs no member at all, so any object would be fine for it."""
    max_results: int = 10


@dataclasses.dataclass
class Calm:
    with_images: bool = False


@dataclasses.dataclass
class Wide:
    """The same, but this one takes more than most other types, so it comes after them."""
    first: float = 0.0
    second: str | None = None
    third: str | list[str] | None = None
    fourth: dict[str, str] | None = None


@dataclasses.dataclass
class LeftNode:
    next: "LeftNode | None" = None
    left: int = 0


@dataclasses.dataclass
class RightNode:
    next: "RightNode | None" = None
    right: int = 0


@dataclasses.dataclass
class Account:
    id: int
    name: str = "x"


@dataclasses.dataclass
class Admin:
    id: int
    name: str = "x"
    rights: list[str] | None = None


@dataclasses.dataclass
class AroundAccount:
    x: Account


def test_a_class_that_knows_nothing_of_an_object():
    """Then a dict is better, because nothing gets lost there."""
    cases = [
        ('{"zz": 5}', {"zz": 5}), ('{"maxResults": 5}', {"maxResults": 5}), ('{"zz": 5, "max_results": 5}', Easy(5)), ('{"max_results": 5}', Easy(5)),
        ("{}", Easy()), ('{"zz": "x"}', Easy()), ('{"zz": null}', Easy()),
    ]
    for kind in (Easy | dict[str, int], dict[str, int] | Easy, typing.Union[None, Easy, dict[str, int], list[int]]):
        for repair in (False, True):
            for text, value in cases:
                assert difference(boltjson.loads(text, type=kind, repair=repair), value) is None, text
            many = cases * 10
            assert boltjson.loads(f"[{', '.join(text for text, _ in many)}]", type=list[kind], repair=repair) == [value for _, value in many]
    # If such a dict does not fit after all, there is still the class.
    kind = Easy | dict[str, dict[str, int]]
    assert boltjson.loads('[{"a": {"b": 1}}, {"a": {"b": "x"}}]', type=list[kind]) == [{"a": {"b": 1}}, Easy()]


def animals(cat, dog):
    """Two classes with a member that says which one of them it is, and another member with this name in each."""
    return typing.Union[tuple(dataclasses.make_dataclass(kind.title(), [("kind", typing.Literal[kind], kind), (name, int, 0)]) for kind, name in (("cat", cat), ("dog", dog)))]


SHAPES = [
    (lambda kind: kind, "{}"), (lambda kind: typing.Optional[kind], "{}"), (lambda kind: list[kind], "[{0}, {0}]"), (lambda kind: tuple[int, kind], "[5, {}]"), (lambda kind: dict[str, kind], '{{"a": {}, "b": {{}}}}'),
    (lambda kind: list[list[kind]], "[[], [{}]]"), (lambda kind: dataclasses.make_dataclass("Inside", [("more", kind)]), '{{"other": [{{}}], "more": {}}}'), (lambda kind: kind | int if kind is not typing.Any else kind, "{}"),
]


@pytest.mark.parametrize("first, second, cases", [
    (Account, Admin, {'{"id": 1}': 0, '{"id": 1, "rights": ["a"]}': 1, '{"rights": null, "id": 1}': 1, '{"id": 1, "right": 5}': 0}),
    (Easy, Calm, {'{"max_results": 5}': 0, '{"with_images": true}': 1, '{"zz": 1, "with\\u005fimages": true}': 1}),
    (Easy, dict[str, int], {'{"max_results": 5, "zz": 5}': 0, '{"zz": 5}': 1}), (Easy, typing.Any, {'{"max_results": 5}': 0, '{"zz": 5}': 1}),
    (Wide, dict[str, int], {'{"first": 5, "zz": 5}': 0, '{"zz": 5}': 1}), (Wide, typing.Any, {'{"second": "x"}': 0, '{"zz": 5}': 1}),
    (Easy, newer.TypedDict("DictCalm", {"with_images": bool}, total=False), {'{"max_results": 5}': 0, '{"with_images": true}': 1}),
    (Easy, typing.NamedTuple("NamedCalm", [("with_images", bool)]), {'{"max_results": 5}': 0, '{"with_images": true}': 1}),
    (animals("lives", "age"), animals("fur", "size"), {'{"kind": "cat", "lives": 7}': 0, '{"kind": "dog", "size": 7}': 1, '{"fur": 5, "kind": "cat"}': 1, '{"age": 5, "kind": "dog"}': 0}),
], ids=["more members", "others", "a dict", "anything", "a dict and more members", "anything and more members", "a typed dict", "a named tuple", "one of two classes"])
def test_what_is_inside_tells_which_class_it_is(first, second, cases):
    """All these objects have the same members. So it is only clear for which class one is if somebody looks at what is in them."""
    for (around, form), names in itertools.product(SHAPES, (("One", "Two"), ("Two", "One"))):
        if '"b"' in form and (first is Account or hasattr(second, "_fields")):
            continue  # There is an empty object in it, but these need some of their members.
        kinds = [around(first), around(second)]
        classes = [dataclasses.make_dataclass(name, [("data", kind), ("last", int, 0)]) for name, kind in zip(names, kinds)]
        documents, values = [], []
        for text, right in cases.items():
            text = form.format(text)
            documents.append(f'{{"data": {text}, "last": {len(documents)}}}')
            values.append(classes[right](boltjson.loads(text, type=kinds[right]), len(values)))
        for kind in (classes[0] | classes[1], classes[1] | classes[0]):
            for repair in (False, True):
                for document, value in zip(documents, values):
                    assert boltjson.loads(document, type=kind, repair=repair) == value, document
                assert boltjson.loads(f"[{', '.join(documents * 12)}]", type=list[kind], repair=repair) == values * 12
                assert boltjson.loads(f"[{', '.join(documents[::-1] * 12)}]", type=list[kind], repair=repair) == values[::-1] * 12


def test_all_values_of_a_name_have_to_fit():
    One = dataclasses.make_dataclass("One", [("a", int)])
    for kind, right in (One, One(2)), (dict[str, int], {"a": 2}):
        for repair in False, True:
            assert boltjson.loads('{"a": 1, "a": 2}', type=kind, repair=repair) == right
            for text in '{"a": "x", "a": 2}', '{"a": 2, "a": "x"}', '{"a": [1, 2], "a": 2}':
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads(text, type=kind, repair=repair)


def test_a_name_is_there_twice_inside():
    """For a class, only the last one counts. A dict takes any name, so what is inside of each of them counts there."""
    @dataclasses.dataclass
    class Deep:
        z: int = 0

    @dataclasses.dataclass
    class Inner:
        n: int = 0
        k: Deep | None = None

    one = dataclasses.make_dataclass("One", [("x", Inner)])
    two = newer.TypedDict("Two", {"x": Inner}, total=False)
    for known in (one, two):
        class_, dict_ = dataclasses.make_dataclass("HasClass", [("m", known), ("p", int, 0)]), dataclasses.make_dataclass("HasDict", [("m", dict[str, Inner]), ("q", int, 0)])
        for text, right in [
            ('{"m": {"x": {"n": 1}}}', class_), ('{"m": {"x": {"n": 1}}, "q": 1}', dict_), ('{"m": {"x": {"n": 1}, "x": {"n": 2}}}', dict_), ('{"m": {"x": {"n": 1}, "x": {"n": 2}}, "p": 1}', class_), ('{"m": {"x": {"n": 1}, "x": {}}}', dict_), ('{"m": {"x": {"n": 1}, "x": {}}, "p": 1}', class_),
            ('{"m": {"x": {"k": {"z": 1}}, "x": {}}}', dict_), ('{"m": {"x": {"k": {"z": 1}}, "x": {}}, "p": 1}', dict_), ('{"m": {"x": {"k": {}}, "x": {}}, "p": 1}', class_), ('{"m": {"x": {}, "x": {"k": {"z": 1}}}, "p": 1}', class_),
        ]:
            for kind in (class_ | dict_, dict_ | class_):
                for repair in (False, True):
                    assert type(boltjson.loads(text, type=kind, repair=repair)) is right, text
                    assert {type(one) for one in boltjson.loads(f"[{text}, {text}, {text}]", type=list[kind], repair=repair)} == {right}, text


def test_items_of_other_kinds_tell_which_class_it_is():
    """Each item of a tuple can be something else. And in a list, each object counts."""
    account, admin, easy, calm = Account, Admin, Easy, Calm
    for first, second, cases in [
        (tuple[account, easy], tuple[easy, account], {'[{"id": 1}, {"max_results": 5}]': 0, '[{"max_results": 5}, {"id": 1}]': 1}),
        (tuple[int, easy, easy], tuple[int, easy, calm], {'[1, {}, {"max_results": 5}]': 0, '[1, {}, {"with_images": true}]': 1, '[1, {"max_results": 5, "with_images": true}, {"with_images": true}]': 1}),
        (list[admin], list[account], {'[{"id": 1}, {"id": 2, "rights": ["a"]}, {"id": 3}]': 0, '[{"id": 1}, {"id": 2, "right": 5}, {"id": 3}]': 1}),
    ]:
        for names in (("One", "Two"), ("Two", "One")):
            one, two = (dataclasses.make_dataclass(name, [("data", kind)]) for name, kind in zip(names, (first, second)))
            other = dataclasses.make_dataclass("Other", [("data", list[dict[str, int]] if first == list[admin] else tuple[dict[str, int], ...])])
            for kind in (one | two, two | one, other | one | two, one | two | other):
                for text, right in cases.items():
                    value = (one, two)[right](boltjson.loads(text, type=(first, second)[right]))
                    for repair in (False, True):
                        assert boltjson.loads(f'{{"data": {text}}}', type=kind, repair=repair) == value, (text, kind)


def test_many_members_with_objects_in_them():
    """What was found out about the types of one member is kept for the next object, but not for all of them if there are very many."""
    count = 40
    kinds = [dataclasses.make_dataclass(f"Part{i}", [(f"a{i}", int, 0), ("b", int, 0)]) for i in range(count)]
    for at in (0, 1, 15, 16, 17, 38, 39):
        other = dataclasses.make_dataclass("PartOther", [("other", int, 0), ("b", int, 0)])
        for names in (("One", "Two"), ("Two", "One")):
            one, two = (dataclasses.make_dataclass(name, [(f"m{i}", other if i == at and is_other else kind, None) for i, kind in enumerate(kinds)]) for name, is_other in zip(names, (False, True)))
            texts = [{f"m{i}": {f"a{i}": i, "b": 1} for i in range(count)}, {f"m{i}": {f"a{i}": i, "b": 1} if i != at else {"other": 5} for i in range(count)}]
            values = [one(*(kind(i, 1) for i, kind in enumerate(kinds))), two(*(kind(i, 1) if i != at else other(5) for i, kind in enumerate(kinds)))]
            for kind in (one | two, two | one):
                assert boltjson.loads(json.dumps(texts * 3), type=list[kind]) == values * 3
                assert boltjson.loads(json.dumps(texts), type=list[kind], repair=True) == values


def test_only_so_many_levels_are_compared():
    """What tells the classes apart can be deep inside. But at some point nobody looks any deeper."""
    for depth in (0, 1, 2, 10, 25, 31, 40, 90):
        for name, kind in (("left", LeftNode), ("right", RightNode)):
            text, value = f'{{"{name}": 5}}', kind(**{name: 5})
            for _ in range(depth):
                text, value = f'{{"next": {text}}}', kind(value)
            for union in (LeftNode | RightNode, RightNode | LeftNode, list[LeftNode] | LeftNode | RightNode):
                for repair in (False, True):
                    result = boltjson.loads(text, type=union, repair=repair)
                    assert result == value if depth <= 31 else type(result) in (LeftNode, RightNode), depth


@pytest.mark.parametrize("taker", [typing.Any, dict[str, typing.Any], dict], ids=["anything", "a dict with anything", "a dict"])
@pytest.mark.parametrize("around, form", [
    (lambda kind: kind, "{}"), (lambda kind: list[kind], "[{0}, {0}, {0}]"), (lambda kind: dict[str, kind], '{{"a": {0}, "b": {0}}}'),
], ids=["the member", "a list", "a dict"])
def test_anything_says_nothing_about_the_class(taker, around, form):
    """So it counts as much as the class that is there in another one, and never more, however much there is that nobody knows."""
    def make(name, inside, **more):
        return dataclasses.make_dataclass(name, [("data", around(inside)), *more.items()])

    unknown = '"more": {"a": {"b": [{"c": 1}, {"d": 2}]}, "e": {"f": {"g": null}}}'
    known = form.format(f'{{"id": 1, "name": "n", {unknown}}}')
    unknown = form.format(f"{{{unknown}}}")
    for names in (("One", "Two"), ("Two", "One")):
        whatever, users, named = make(names[0], taker), make(names[1], Account), make(names[1], Account, title=str)
        easy, easy_named = make(names[1], Easy), make(names[1], Easy, title=str)
        for text, other, right in [
            # Here, the title would get lost.
            (f'{{"data": {known}, "title": "t"}}', named, named), (f'{{"data": {known}}}', named, whatever),
            # If a class knows as much as there is to know, it is that one. But if it knows nothing, all of it would get lost.
            (f'{{"data": {known}}}', users, users), (f'{{"data": {unknown}}}', easy, whatever), (f'{{"data": {unknown}, "title": "t"}}', easy_named, easy_named),
        ]:
            for kind in (whatever | other, other | whatever):
                for repair in (False, True):
                    assert type(boltjson.loads(text, type=kind, repair=repair)) is right, text
                    assert {type(one) for one in boltjson.loads(f"[{', '.join([text] * 30)}]", type=list[kind], repair=repair)} == {right}, text
                for broken in (text[:-1] + ",}", text.replace('"data"', '"Data"'), f"Look: {text}!"):
                    assert type(boltjson.loads(broken, type=kind, repair=True)) is right, broken


@pytest.mark.parametrize("one, two, cases", [
    (dict[str, typing.Any], dict[str, Account], {'{"m": {"x": {"id": 1, "name": "n"}}, "q": 1}': 0, '{"m": {"x": {"id": 1, "name": "n"}}}': 1}),
    (Easy | dict[str, typing.Any], dict[str, Account], {'{"m": {"x": {"id": 1, "name": "n"}}, "q": 1}': 0, '{"m": {"x": {"id": 1, "name": "n"}}}': 1, '{"m": {"max_results": 1}, "q": 1}': 0}),
    (Easy | dict[str, typing.Any], AroundAccount, {'{"m": {"x": {"id": 1, "name": "n"}}, "q": 1}': 0, '{"m": {"x": {"id": 1, "name": "n"}}}': 1}),
    (Easy | dict[str, Account], AroundAccount, {'{"m": {"x": {"id": 1, "name": "n"}}, "q": 1}': 0, '{"m": {"x": {"id": 1, "name": "n"}}}': 1}),
    (dict[str, dict], dict[str, dict[str, Account]], {'{"m": {"x": {"y": {"id": 1}}}, "q": 1}': 0, '{"m": {"x": {"y": {"id": 1}}}}': 1, '{"m": {"x": {"y": {}}}}': 0}),
], ids=["any dict or a dict", "a class next to any dict", "or a class", "a class next to a dict", "deeper"])
def test_a_dict_of_anything_is_as_good_as_the_others(one, two, cases):
    """Whatever else is in the same place. Otherwise, what only the other class knows would get lost."""
    classes = dataclasses.make_dataclass("One", [("m", one), ("q", int, 0)]), dataclasses.make_dataclass("Two", [("m", two)])
    for text, right in cases.items():
        for kind in (classes[0] | classes[1], classes[1] | classes[0]):
            for repair in (False, True):
                assert type(boltjson.loads(text, type=kind, repair=repair)) is classes[right], text
                # An empty object before it makes no difference.
                many = f'[{{"m": {{}}, "q": 1}}, {text}, {text}, {text}]' if two is not AroundAccount else f"[{text}, {text}, {text}]"
                assert {type(value) for value in boltjson.loads(many, type=list[kind], repair=repair)[-3:]} == {classes[right]}, text


@pytest.mark.parametrize("repair", [False, True])
def test_names_in_a_function(repair):
    """Classes that are written inside of a function only find each other there."""
    @dataclasses.dataclass
    class Plain:
        items: "list[Named | Plain]"
        size: "Size" = 0

    class Named(typing.NamedTuple):
        name: str
        next: "Ordinary | None" = None

    class Ordinary:
        def __init__(self, inside: "Dict", size: "Size" = 0):
            self.inside, self.size = inside, size

    class Dict(typing.TypedDict):
        plain: "Plain"

    Size = int
    text = '{"items": [{"name": "a", "next": {"inside": {"plain": {"items": [], "size": 5}}}}, {"items": []}]}'
    found = boltjson.loads(text.replace('"items"', '"Items"') if repair else text, type=Plain, repair=repair)
    assert found == Plain([Named("a", found.items[0].next), Plain([])])
    assert type(found.items[0].next) is Ordinary and vars(found.items[0].next) == {"inside": {"plain": Plain([], 5)}, "size": 0}


@pytest.mark.parametrize("repair", [False, True])
def test_names_in_quotes_inside_of_a_type(repair):
    """`"list[Node]"` is easy, but in `list["Node"]`, Python 3.10 leaves the name as it is."""
    @dataclasses.dataclass
    class Node:
        size: int
        parts: list["Node"] = dataclasses.field(default_factory=list)
        by_name: "dict[str, Node] | None" = None

    class Tuple(typing.NamedTuple):
        # Only one of these texts is a name.
        parts: typing.Annotated[list["Tuple | Node"], "Nowhere"]
        kind: typing.Literal["Nowhere"] = "Nowhere"
        pair: typing.Optional[tuple["Node", "Inside.Dict"]] = None

    class Inside:
        class Dict(typing.TypedDict):
            more: dict[str, "Inside.Dict"]

    class Ordinary:
        def __init__(self, size: int, others: tuple["Ordinary", ...] = (), sets: typing.Union[dict[str, set["Size"]], None] = None):
            self.size, self.others, self.sets = size, others, sets

    Size = int
    for kind, text, right in [
        (Node, '{"size": 1, "parts": [{"size": 2, "by_name": {"a": {"size": 3}}}]}', Node(1, [Node(2, [], {"a": Node(3)})])),
        (Tuple, '{"parts": [{"parts": []}, {"size": 5}], "kind": "Nowhere", "pair": [{"size": 1}, {"more": {"a": {"more": {}}}}]}',
         Tuple([Tuple([]), Node(5)], "Nowhere", (Node(1), {"more": {"a": {"more": {}}}}))),
        (Inside.Dict, '{"more": {"a": {"more": {}}}}', {"more": {"a": {"more": {}}}}),
    ]:
        for whole, form in ((kind, "{}"), (list[kind], "[{}]")):
            document = form.format(text)
            found = boltjson.loads(document.replace('"size"', '"Size"') if repair else document, type=whole, repair=repair)
            assert found == (right if whole is kind else [right])
    found = boltjson.loads('{"size": 1, "others": [{"size": 2, "sets": {"a": [5, 5]}}]}', type=Ordinary, repair=repair)
    [other] = found.others
    assert (found.size, type(other), vars(other)) == (1, Ordinary, {"size": 2, "others": (), "sets": {"a": {5}}})


@pytest.mark.parametrize("repair", [False, True])
def test_a_type_that_is_inside_of_itself(repair):
    """This works with a class, but not with another name for a list or a dict. Looking it up has to end anyway."""
    Nested, One, Two = list["Nested"], list["Two"], dict[str, "One"]
    for kind in Nested, One, Two, dict[str, Nested]:
        @dataclasses.dataclass
        class Holder:
            x: kind

        with pytest.raises(TypeError, match=r"Holder\.x: boltjson cannot read the type "):
            boltjson.loads('{"x": []}', type=Holder, repair=repair)


def test_names_of_another_module(monkeypatch):
    """The names in a class are those of the place where it was written, also in a class that is made of it somewhere else."""
    there = types.ModuleType("a_place_of_its_own")
    monkeypatch.setitem(sys.modules, there.__name__, there)
    exec("""
import dataclasses

@dataclasses.dataclass
class Leaf:
    size: int

@dataclasses.dataclass
class Branch:
    leaves: list["Leaf"]
    first: "Leaf"
""", vars(there))

    @dataclasses.dataclass
    class Garden(there.Branch):
        others: list["Leaf"]  # This is the one in this file.

    for repair in (False, True):
        found = boltjson.loads('{"leaves": [{"size": 1}], "first": {"size": 2}, "others": [{"value": 3}]}', type=Garden, repair=repair)
        assert found == Garden([there.Leaf(1)], there.Leaf(2), [Leaf(3)])


def test_a_name_that_is_not_there():
    for hint, value, right in ("Nowhere", "5", 5), (list["Nowhere"], "[5]", [5]), (typing.Optional[dict[str, "Nowhere"]], '{"a": 5}', {"a": 5}):  # noqa: F821
        holder = dataclasses.make_dataclass("Holder", [("size", hint)])
        for repair in (False, True):
            with pytest.raises(NameError, match="Nowhere"):
                boltjson.loads(f'{{"size": {value}}}', type=holder, repair=repair)
        # Later, it could be there.
        Nowhere = int  # noqa: F841
        assert boltjson.loads(f'{{"size": {value}}}', type=holder) == holder(right)
        del Nowhere


def a_class(name, /, **members):
    """Each member has a type, or a type and a default."""
    return dataclasses.make_dataclass(name, [(member, *kind) if type(kind) is tuple else (member, kind) for member, kind in members.items()])


@pytest.mark.parametrize("repair", [False, True])
def test_the_member_that_tells_the_class_is_left_out(repair):
    """It has a default, so the object could be for all of them. Then it is for the one that knows the other members."""
    cat, dog = a_class("TheCat", kind=(typing.Literal["cat"], "cat"), lives=(int, 9)), a_class("TheDog", kind=(typing.Literal["dog"], "dog"), name=(str, ""))
    for more in ([], [dict[str, int]], [None]):
        for some in itertools.permutations([cat, dog, *more]):
            kind = typing.Union[some]
            for text, right in [
                ('{"name": "x"}', dog(name="x")), ('{"lives": 5}', cat(lives=5)), ('{"name": "x", "zz": 5}', dog(name="x")), ('{"zz": [], "lives": 5}', cat(lives=5)), ('{"kind": "dog"}', dog()),
                ('{"lives": 5, "kind": "dog"}', dog()), ('{"name": "x", "kind": "dog"}', dog(name="x")),
            ]:
                assert difference(boltjson.loads(text, type=kind, repair=repair), right) is None, (kind, text)
                assert difference(boltjson.loads(f'[{text}, {{"kind": "cat"}}, {text}]', type=list[kind], repair=repair), [right, cat(), right]) is None, (kind, text)


@pytest.mark.parametrize("repair", [False, True])
def test_the_object_is_for_none_of_the_kinds_and_also_no_dict(repair):
    """The dict is for all kinds that nobody knows. If the object does not fit there either, then the kind is what is wrong with it, wherever it stands."""
    cat, dog = a_class("TheCat", kind=typing.Literal["cat"], lives=(int, 9)), a_class("TheDog", kind=typing.Literal["dog"], name=(str, ""))
    for some in itertools.permutations([cat, dog, dict[str, int]]):
        kind = typing.Union[some]
        assert boltjson.loads('{"a": 1, "kind": 5}', type=kind, repair=repair) == {"a": 1, "kind": 5}
        for text in ('{"a": "x", "kind": 5}', '{"kind": 5, "a": "x"}', '{"a": "x", "kind": "bird"}', '{"kind": "bird", "a": 1}', '{"a": [1], "b": 1, "kind": 5, "c": 1}'):
            for form, way in [("{}", ()), ('[{{"kind": "cat"}}, {}]', (1,))]:
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(form.format(text), type=list[kind] if way else kind, repair=repair)
                assert caught.value.path == (*way, "kind"), (kind, text)


def test_two_classes_are_the_same_inside_and_a_third_one_is_not():
    """What is in the page says nothing about which one of the first two is meant. But the third one does not know any of it."""
    user = a_class("User", id=int, name=str, mail=str)
    one, two = a_class("One", page=a_class("Page", owner=user)), a_class("Two", page=a_class("LongPage", owner=user, size=(int, 0)))
    three = a_class("Three", x=(int, 0), y=(int, 0), z=(int, 0))
    page, numbers = '"page": {"owner": {"id": 1, "name": "Ann", "mail": "ann@example.com"}}', '"x": 1, "y": 2, "z": 3'
    right = boltjson.loads(f"{{{page}}}", type=one)
    for kinds in itertools.permutations([one, two, three]):
        for text in (f"{{{page}, {numbers}}}", f"{{{numbers}, {page}}}"):
            for repair in (False, True):
                assert boltjson.loads(text, type=typing.Union[kinds], repair=repair) == right, (text, kinds)


def test_anything_is_only_as_good_as_what_fits():
    """`Any` counts as much as the best one of the others. But there is only one for `x`, and it does not fit."""
    one, two = a_class("One", x=a_class("Inner", a=int, b=int)), a_class("Two", x=typing.Any)
    three = a_class("Three", y=(int, 0))
    for kinds in itertools.permutations([one, two, three]):
        for text in ('{"x": {"a": 1, "b": "zz"}, "y": 5}', '{"y": 5, "x": {"b": "zz", "a": 1}}', '{"y": 5, "x": {"a": 1}}'):
            assert boltjson.loads(text, type=typing.Union[kinds]) == three(5), (text, kinds)


def test_anything_is_as_good_as_a_dict_of_classes():
    """The first class knows nothing of what is in `x`, so it is for the dict. That one knows a lot of it, and a dict of anything keeps all of that as well. But only the class with this one also has a place for `m`."""
    nothing, other, point = a_class("Nothing", q=(int, 0)), a_class("Other", zz=(int, 0)), a_class("Point", a=int, b=int, c=int)
    one, three = a_class("One", x=other | dict[str, point]), a_class("Three", x=a_class("Little", k=a_class("LittlePoint", a=int)))
    inside = {"k": {"a": 1, "b": 2, "c": 3}}
    for anything in (typing.Any, nothing | dict[str, typing.Any], dict[str, typing.Any] | nothing):
        two = a_class("Two", x=anything, m=int)
        for kinds in itertools.permutations([one, two, three]):
            for text in (json.dumps({"x": inside, "m": 1}), json.dumps({"m": 1, "x": inside})):
                for repair in (False, True):
                    assert boltjson.loads(text, type=typing.Union[kinds], repair=repair) == two(inside, 1), (text, kinds)


Unknown, Small, Big = a_class("Unknown"), a_class("Small", a=int), a_class("Big", a=int, b=int, c=int)


@pytest.mark.parametrize("anything", [dict[str, typing.Any], Easy | dict[str, typing.Any], Unknown | dict[str, typing.Any] | None, typing.Any], ids=str)
def test_what_nobody_would_take_does_not_count(anything):
    """A dict that knows more of an object than the class next to it is still not what the object is for. So for the other
    outer class, this is no reason to be any better."""
    small, count = a_class("OnlySmall", y=Small), a_class("Count", b=(int, 0))
    takes = a_class("Takes", y=(typing.Any, None))
    for inner, text, right in [
        (small | dict[str, Big], '{"x": {"y": {"a": 1, "b": 2, "c": 3}}}', small(Small(1))),
        (takes | dict[str, count], '{"x": {"y": {"b": 1}, "y": {}}}', takes({})),
        (takes | dict[str, count], '{"x": {"y": {"b": 1}, "y": {}, "m": [{}, {}]}}', takes({})),
        (takes | dict[str, count], '{"x": {"y": {"b": 1}, "y": {}, "m": []}}', takes({})),
    ]:
        one, two = a_class("One", x=(inner, None)), a_class("Two", x=(anything, None))
        for kind in (one | two, two | one):
            for repair in (False, True):
                assert boltjson.loads(text, type=kind, repair=repair) == one(right), text
                assert boltjson.loads(f"[{', '.join([text] * 30)}]", type=list[kind], repair=repair) == [one(right)] * 30, text
        # Without the class next to it, the object is for the dict.
        if "Small" in str(inner):
            alone = a_class("One", x=(dict[str, Big], None))
            assert boltjson.loads(text, type=alone | two) == alone({"y": Big(1, 2, 3)})


def test_many_members_that_tell_it():
    """What is in each of them is compared, and only the last one makes a difference."""
    count = 40
    small, large = ([a_class(f"{name}{i}", **{f"{one}{i}": (int, 0) for one in names}) for i in range(count)] for name, names in (("Small", "s"), ("Large", "sl")))
    one, two = (a_class(name, **{f"m{i}": kind for i, kind in enumerate(kinds)}) for name, kinds in (("One", small), ("Two", large)))
    text = "{" + ", ".join(f'"m{i}": {{"s{i}": {i}}}' for i in range(count)) + "}"
    for kind in (one | two, two | one):
        for repair in (False, True):
            assert boltjson.loads(text, type=kind, repair=repair) == one(*(kind(i) for i, kind in enumerate(small)))
            more = text.replace('"s39": 39', '"s39": 39, "l39": 5')
            assert boltjson.loads(more, type=kind, repair=repair) == two(*(kind(i, 5 if i == 39 else 0) for i, kind in enumerate(large)))


def test_a_better_class_that_does_not_fit_either():
    """The first class knows the most, until there is a day that does not exist. Then the other one is better, but for that one the
    next member is wrong. So it is the first one after all."""
    one = a_class("One", x=a_class("AllOfIt", a=int, b=str, c=datetime.date) | a_class("Less", a=(int, 0)))
    two = a_class("Two", x=a_class("Most", a=int, b=datetime.date))
    text = '{"x": {"a": 1, "b": "2026-02-30", "c": "2026-02-30"}}'
    for kind in (one | two, two | one):
        for repair in (False, True):
            for form, whole, get in [("{}", kind, lambda it: it), ("[{0}, {0}]", list[kind], lambda it: it[1]), ('{{"k": {}}}', dict[str, kind], lambda it: it["k"])]:
                result = get(boltjson.loads(form.format(text), type=whole, repair=repair))
                assert type(result) is one and type(result.x).__name__ == "Less" and result.x.a == 1
                result = get(boltjson.loads(form.format(text.replace("02-30", "02-03", 1)), type=whole, repair=repair))
                assert type(result) is two and result.x.b == datetime.date(2026, 2, 3)


@pytest.mark.parametrize("repair", [False, True])
def test_the_first_one_if_nothing_tells_them_apart(repair):
    """What counts is the order in the union, and not the names of the classes. Python thinks that both orders are the same type, so they come one after the other."""
    success, error = a_class("Success", text=str, code=(int, 0)), a_class("Error", text=str, code=(int, 0))
    good, bad, late = enum.Enum("Good", {"X": "x"}), enum.Enum("Bad", {"X": "x", "Y": "y"}), a_class("Late", text=str, code=(int, 0), more=(str, ""))
    for _ in range(3):
        for first, second in ((success, error), (error, success)):
            for kind in (first | second, typing.Union[first, second], first | second | None, late | first | second, first | None | second, first | dict[str, int] | second):
                for text, right in (('{"text": "x"}', first("x")), ('{"code": 5, "text": "x"}', first("x", 5)), ('{"text": "x", "other": 1}', first("x"))):
                    holder = a_class("Holder", x=kind)
                    for form, whole, value in ((text, kind, right), (f"[{text}, {text}]", list[kind], [right] * 2), (f'{{"k": {text}}}', dict[str, kind], {"k": right}), (f'{{"x": {text}}}', holder, holder(right))):
                        assert difference(boltjson.loads(form, type=whole, repair=repair), value) is None, (form, whole)
        for first, second in ((good, bad), (bad, good)):
            assert boltjson.loads('["x", "y"]', type=list[first | second], repair=repair) == [first.X, bad.Y]
            assert boltjson.loads('{"x": "x"}', type=dict[first | second, int | first | second], repair=repair) == {first.X: first.X}


def test_the_order_only_has_to_be_compared_if_it_can_change():
    """That takes some time in each call. A union inside of a class is always the same one."""
    from boltjson._typed import describe

    one, two = a_class("One", x=int), a_class("Two", x=int)
    holder = a_class("Holder", x=one | two)
    for kind, right in [
        (one | two, True), (list[one | two], True), (dict[str, two | None | one], True), (typing.Union[one, dict[str, int]], True), (enum.Enum("Good", {"X": "x"}) | enum.Enum("Bad", {"X": "x"}), True),
        (holder, False), (list[holder], False), (dict[str, holder], False), (holder | None, False), (one | None, False), (int | str, False), (list[int | None | str], False),
    ]:
        assert [describe(kind, mode)[5] for mode in ("strict", "careful", "loose")] == [right] * 3, kind


def test_a_type_that_is_known_is_found_at_once(monkeypatch):
    """Working out what a type means takes much longer than reading a small document. So this only happens once, also if the
    union is written in the call and is a new one each time. Only the other order needs a second look."""
    from boltjson import _typed

    asked = []
    for name in "describe", "ordered":
        monkeypatch.setattr(_typed, name, lambda *given, name=name, real=getattr(_typed, name): asked.append(name) or real(*given))
    one, two = a_class("One", x=int), a_class("Two", y=int)
    for write in (
        lambda: one | two, lambda: list[one | two], lambda: dict[str, list[one] | two | None], lambda: typing.Union[one, dict[str, int]], lambda: tuple[one | two, two | one],
        lambda: typing.Literal["a", "b"], lambda: one | two | dict[str, typing.Literal["a"]], lambda: list[one], lambda: one,
    ):
        for repair, text in itertools.product((False, True), ("[{", "null")):  # An error needs the same plans.
            with pytest.raises(boltjson.JSONDecodeError):
                boltjson.loads(text, type=tuple[write(), write(), int], repair=repair)
        asked.clear()
        for repair, text in itertools.product((False, True), ("[{", "null")):
            with pytest.raises(boltjson.JSONDecodeError):
                boltjson.loads(text, type=tuple[write(), write(), int], repair=repair)
        assert asked == [], write()
    for kind in list[one | two], list[two | one]:
        assert boltjson.loads('[{"x": 1}]', type=kind) == [one(1)]
    assert "ordered" in asked


def test_three_classes_one_after_the_other():
    """Nobody can see from the outside that this is no date and no time. So the first class turns out to be wrong at its end, and then the second one does. The third one
    keeps all of it."""
    day, clock, text, other = a_class("Day", a=datetime.date), a_class("Clock", a=datetime.time), a_class("Text", a=str), a_class("Other", z=(int, 0))
    one, two, three = a_class("One", p=day | other, q=day | other), a_class("Two", p=text | other, q=clock | other), a_class("Three", p=text, q=text)
    for kinds in itertools.permutations([one, two, three]):
        kind = typing.Union[kinds]
        for document in ('{"p": {"a": "2024-13-45"}, "q": {"a": "2024-13-45"}}', '{"q": {"a": "2024-13-45"}, "p": {"a": "2024-13-45"}}'):
            for repair in (False, True):
                right = three(text("2024-13-45"), text("2024-13-45"))
                assert boltjson.loads(document, type=kind, repair=repair) == right, kind
                assert boltjson.loads(f'{{"k": [{document}, {document}]}}', type=dict[str, list[kind]], repair=repair) == {"k": [right] * 2}, kind


def test_objects_inside_that_never_come_to_an_end():
    """Two classes seem to be just as good for `i`, but then something in there fits none of them. So `o` is read as the class with `Any`. At the end of the whole
    object, there is another class that knows all of it."""
    same = [a_class(name, a=int, b=(int, 0)) for name in ("G1", "G2", "G3")]
    deep = [a_class(name, g=inside, e=kind) for name, inside, kind in zip(("V1", "V2", "V3"), same, (datetime.date, datetime.date, str))]
    for inside in (same, deep):
        first, second = a_class("First", v=inside[0], d=datetime.date), a_class("Second", v=inside[1], d=datetime.date)
        if inside is deep:
            first, second = a_class("First", v=deep[0] | deep[1], d=str), a_class("Second", v=deep[1] | deep[0], d=str)
        better, both = a_class("Better", v=inside[2], d=str), first | second
        value, text = same[2](1), '{"a": 1}'
        if inside is deep:
            value, text = deep[2](value, "2024-13-45"), f'{{"g": {text}, "e": "2024-13-45"}}'
        for anything in (typing.Any, dict[str, typing.Any], a_class("Less", d=str, z=(int, 0))):
            one = a_class("One", o=a_class("A", i=both, n=int) | a_class("B", i=anything, n=int))
            known = a_class("Known", i=better, n=int)
            two = a_class("Two", o=known)
            for kind in (one | two, two | one):
                for document, repairs in ((f'{{"o": {{"i": {{"v": {text}, "d": "2024-13-45"}}, "n": 1}}}}', (False, True)), (f'{{"o": {{"n": "1", "i": {{"d": "2024-13-45", "v": {text}}}}}}}', (True,))):
                    for repair in repairs:
                        right = two(known(better(value, "2024-13-45"), 1))
                        assert boltjson.loads(document, type=kind, repair=repair) == right, (kind, document)
                        assert boltjson.loads(f"[{document}, {document}]", type=list[kind], repair=repair) == [right] * 2, (kind, document)


def test_other_unions_in_an_object_that_was_not_clear():
    """What comes after the member that was read as something else is no reason to forget about it."""
    sure = a_class("Cat", kind=typing.Literal["cat"], lives=int) | a_class("Dog", kind=typing.Literal["dog"], age=int) | None
    plain = a_class("Left", p=int) | a_class("Right", q=int) | None
    one = a_class("One", x=a_class("AllOfIt", a=int, b=str, c=datetime.date) | a_class("Less", a=(int, 0)), y=(sure, None), z=(plain, None))
    two = a_class("Two", x=a_class("Most", a=int, b=str), y=(sure, None), z=(plain, None))
    first, more = '"x": {"a": 1, "b": "x", "c": "2026-02-30"}', ['"y": {"kind": "dog", "age": 3}', '"z": {"q": 1}', '"y": {"kind": "cat", "lives": 7}', '"z": {"p": 1}', '"y": null']
    for others in [[], *([one] for one in more), *itertools.permutations(more[:3], 2)]:
        for members in ([first, *others], [*others, first]):
            text = f"{{{', '.join(members)}}}"
            for kind in (one | two, two | one):
                for repair in (False, True):
                    for result in (boltjson.loads(text, type=kind, repair=repair), *boltjson.loads(f"[{text}, {text}]", type=list[kind], repair=repair)):
                        assert type(result) is two and result.x.b == "x", text
                        assert (result.y is None) == ('"kind"' not in text) and (result.z is None) == ('"z"' not in text), text


# With each document, there is the class that it is for.
@pytest.mark.parametrize("classes, cases", [
    ([a_class("One", m=a_class("Aged", name=str, age=int) | Unknown), a_class("Two", m=a_class("Named", name=str, age=str))],
     {'{"m": {"name": "x", "age": "old"}}': 1, '{"m": {"name": "x", "age": 5}}': 0}),
    ([a_class("One", m=a_class("Scores", name=str, points=list[int]) | Unknown), a_class("Two", m=a_class("Words", name=str, points=list[str]))],
     {'{"m": {"name": "x", "points": ["a"]}}': 1, '{"m": {"name": "x", "points": [5]}}': 0}),
    ([a_class("One", m=Big | Unknown), a_class("Two", m=a_class("Less", a=(int, 0), b=(int, 0)))], {'{"m": {"a": 1, "b": 2}}': 1, '{"m": {"a": 1, "b": 2, "c": 3}}': 0}),
    ([a_class("One", m=a_class("Search", q=(str, "")) | dict[str, int]), a_class("Two", m=dict[str, typing.Any])],
     {'{"m": {"n": "x"}}': 1, '{"m": {"n": 5}}': 0, '{"m": {"q": "x", "n": "x"}}': 0, '{"m": {}}': 0}),
    ([a_class("One", m=list[Cat | Unknown]), a_class("Two", m=list[Dog | Unknown])],
     {'{"m": [{"kind": "dog", "age": 3}]}': 1, '{"m": [{"kind": "cat", "lives": 7}]}': 0, '{"m": [{"kind": "fish"}, {"kind": "dog", "age": 3}]}': 1}),
    ([a_class("One", m=a_class("Bag", items=list[a_class("Item", name=str, size=int)]) | Unknown), a_class("Two", m=a_class("Notes", items=list[a_class("Note", name=str, size=str)]))],
     {'{"m": {"items": [{"name": "x", "size": "L"}]}}': 1, '{"m": {"items": [{"name": "x", "size": 5}]}}': 0}),
    # What takes anything is only as good as those that could be right.
    ([a_class("One", m=typing.Any), a_class("Two", m=Small, y=int), a_class("Three", m=Big)],
     {'{"m": {"a": 1, "b": "x", "c": 1}, "y": 1}': 1, '{"m": {"a": 1, "b": 1, "c": 1}, "y": 1}': 2, '{"m": {"a": "x", "b": "x"}, "y": 1}': 0}),
    ([a_class("One", m=typing.Any), a_class("Two", m=Small, y=int), a_class("Three", m=Big, z=list[Small])],
     {'{"m": {"a": 1, "b": 1, "c": 1}, "z": [{}], "y": 1}': 1, '{"m": {"a": 1, "b": 1, "c": 1}, "z": [{"a": 5}], "y": 1}': 2}),
], ids=["another kind of value", "in a list", "something is missing", "a dict", "the wrong name", "deeper", "anything", "anything next to it"])
def test_a_class_inside_that_does_not_fit_does_not_count(classes, cases):
    """It knows the most of the object, but the object is something else. Then the class around it can be the wrong one as well."""
    for order in itertools.permutations(classes):
        kind = typing.Union[order]
        whole = a_class("Whole", n=int, all=list[kind])
        for text, right in cases.items():
            for repair in (False, True):
                assert type(boltjson.loads(text, type=kind, repair=repair)) is classes[right], text
            # The same if something else has to be repaired, and far inside of other lists.
            result = boltjson.loads(f'{{"n": "5", "all": [{text}, {text}]}}', type=whole, repair=True)
            assert result.n == 5 and [type(one) for one in result.all] == [classes[right]] * 2, text
            deep, around = text, kind
            for _ in range(40):
                deep, around = f"[{deep}]", list[around]
            result = boltjson.loads(deep, type=around)
            for _ in range(40):
                [result] = result
            assert type(result) is classes[right], text


def test_the_error_is_about_the_class_that_knows_the_most():
    """Nothing fits. So the best one can only be the one that knows the most, and what is inside counts as well."""
    @dataclasses.dataclass
    class Middle:
        inner: Admin

    @dataclasses.dataclass
    class Whole:
        x: Middle

    @dataclasses.dataclass
    class Part:
        x: int
        p: int = 0
        q: int = 0

    one, two = dataclasses.make_dataclass("One", [("m", Whole)]), dataclasses.make_dataclass("Two", [("m", Part)])
    text = '{"m": {"x": {"inner": {"id": 1, "name": "n", "rights": "none"}}, "p": 1, "q": 1}}'
    for kind in (one | two, two | one):
        with pytest.raises(boltjson.ValidationError, match='m.x.inner.rights should be a list or null, but this is "none"'):
            boltjson.loads(text, type=kind)


def test_looking_inside_of_broken_documents():
    """This happens before anybody knows if the rest of the document is right."""
    one, two = (dataclasses.make_dataclass(name, [("data", list[inside]), ("last", int, 0)]) for name, inside in (("One", Account), ("Two", Admin)))
    text = '{"data": [{"id": 1, "name": "x\\u00e9"}, {"id": 2, "rights": ["a", "b"]}, {"na\\u006de": "", "id": 3}], "last": 5}'
    assert boltjson.loads(text, type=one | two) == two([Admin(1, "x\u00e9"), Admin(2, "x", ["a", "b"]), Admin(3, "")], 5)
    count = 0
    for end in range(len(text)):
        for broken in (text[:end], text[:end] + text[end + 1:], *(text[:end] + extra + text[end:] for extra in ("]", "}", "[", "{", '"', "\\", ",", ":", "\n", "\x01"))):
            try:
                boltjson.loads(broken)
            except boltjson.JSONDecodeError as error:
                with pytest.raises(boltjson.JSONDecodeError) as caught:
                    boltjson.loads(broken, type=one | two)
                # Something else can be wrong with it before the place where it stops to be JSON.
                if type(caught.value) is boltjson.JSONDecodeError:
                    assert (caught.value.msg, caught.value.pos) == (error.msg, error.pos), broken
                    count += 1
                else:
                    assert caught.value.pos <= error.pos, broken
    assert count > 900


@dataclasses.dataclass
class Left:
    data: "list[Left | Right]"
    name: str = ""


@dataclasses.dataclass
class Right:
    data: "list[Left | Right | Easy]"
    name: str = ""


def test_looking_inside_takes_no_time():
    """Each of these objects has to be looked at to its end, and there are more of them inside of each one."""
    def seconds(depth, repair):
        text = '{"data": [' * depth + '{"max_results": 5}' + "]}" * depth
        start = time.perf_counter()
        value = boltjson.loads(text, type=Left | Right, repair=repair)
        taken = time.perf_counter() - start
        for _ in range(depth):
            assert type(value) in (Left, Right)
            [value] = value.data
        assert value == Easy(5)
        return taken

    for repair in (False, True):
        seconds(10, repair)
        small, large = (min(seconds(depth, repair) for _ in range(3)) for depth in (100, 400))
        assert large < 12 * small + 0.05


made = []


@dataclasses.dataclass
class Picky:
    a: int
    b: "list[Picky | Relaxed]" = dataclasses.field(default_factory=list)

    def __post_init__(self):
        made.append(self.a)
        if self.a > 5:
            raise ValueError("too much")
        if self.a < 0:
            raise KeyError("this is not about the value")


@dataclasses.dataclass
class Relaxed:
    a: int
    b: "list[Picky | Relaxed]"


def test_what_is_made_meanwhile():
    """To see that a class does not fit, it can be necessary to make some of its objects."""
    del made[:]
    kind = Picky | Relaxed
    result = boltjson.loads('{"a": 7, "b": [{"a": 1}, {"a": 8, "b": []}]}', type=kind)
    # The inner ones again, but it is known by then that the last one of them cannot be the first class.
    assert made == [1, 8, 7, 1]
    assert result == Relaxed(7, [Picky(1), Relaxed(8, [])])
    with pytest.raises(boltjson.ValidationError, match="too much") as caught:
        boltjson.loads('{"b": [{"a": 9}], "a": 1}', type=kind)
    assert caught.value.path == ("b", 0) and type(caught.value.__cause__) is ValueError
    del made[:]
    with pytest.raises(KeyError):
        boltjson.loads('{"a": 1, "b": [{"a": -1, "b": []}]}', type=kind)
    assert made == [-1]


def test_generic_classes():
    @dataclasses.dataclass
    class Pair(typing.Generic[K, T]):
        first: K
        second: dict[str, T]

    @dataclasses.dataclass
    class Swapped(Pair[T, int], typing.Generic[T]):
        third: T | None = None

    class Named(newer.NamedTuple, typing.Generic[T]):
        x: T

    class Typed(newer.TypedDict, typing.Generic[T]):
        x: list[T]

    text = '{"first": 1, "second": {"a": 2}, "third": 3}'
    assert boltjson.loads(text, type=Swapped[float]) == Swapped(1.0, {"a": 2}, 3.0)
    assert boltjson.loads(text, type=Pair[int, float]) == Pair(1, {"a": 2.0})
    assert boltjson.loads(text, type=Box[Pair[int, int]] | Pair[int, int]) == Pair(1, {"a": 2})
    for kind, message in [(Swapped[str], "first should be a str, but this is 1"), (Pair[int, str], "second.a should be a str, but this is 2")]:
        with pytest.raises(boltjson.ValidationError, match=re.escape(message)):
            boltjson.loads(text, type=kind)
    assert boltjson.loads('[{"x": 1}, [2]]', type=list[Named[float]]) == [Named(1.0), Named(2.0)]
    assert boltjson.loads('{"x": [1]}', type=Typed[float]) == {"x": [1.0]}
    with pytest.raises(boltjson.ValidationError, match=re.escape("x[0] should be a str")):
        boltjson.loads('{"x": [1]}', type=Typed[str])


def test_children_know_the_types_of_their_parents():
    @dataclasses.dataclass
    class Middle(Box[int]):
        pass

    @dataclasses.dataclass
    class Child(Middle):
        note: str = ""

    class Plain(typing.Generic[T]):
        def __init__(self, inside: T):
            self.inside = inside

    class PlainChild(Plain[int]):
        pass

    for kind in (Middle, Child, PlainChild):
        assert boltjson.loads('{"inside": 5}', type=kind).inside == 5
        with pytest.raises(boltjson.ValidationError, match='inside should be an int, but this is "5"'):
            boltjson.loads('{"inside": "5"}', type=kind)


def test_variables_that_nobody_has_set():
    limited = typing.TypeVar("limited", int, str)

    @dataclasses.dataclass
    class Limited(typing.Generic[limited]):
        inside: limited

    class Some(newer.TypedDict, typing.Generic[T]):
        one: newer.NotRequired[T]
        more: newer.NotRequired[list[T]]

    assert [boltjson.loads(f'{{"inside": {text}}}', type=Limited).inside for text in ("5", '"a"')] == [5, "a"]
    with pytest.raises(boltjson.ValidationError, match="inside should be an int or a str, but this is a list"):
        boltjson.loads('{"inside": [1]}', type=Limited)
    assert difference(boltjson.loads('{"one": 1, "more": [2]}', type=Some[float]), {"one": 1.0, "more": [2.0]}) is None
    assert boltjson.loads('{"one": [1]}', type=Some) == {"one": [1]} and boltjson.loads("{}", type=Some[int]) == {}


def test_a_class_in_a_function_knows_itself():
    @dataclasses.dataclass
    class Node:
        value: int
        after: "typing.Annotated[Node, 'the next one'] | None" = None

    class Own:
        after: int  # The parameter is something else.

        def __init__(self, value: int, after: "Own | None" = None):
            self.value, self.after = value, after

    assert boltjson.loads('{"value": 1, "after": {"value": 2}}', type=Node) == Node(1, Node(2))
    result = boltjson.loads('{"value": 1, "after": {"value": 2}}', type=Own)
    assert (result.value, type(result.after), result.after.value, result.after.after) == (1, Own, 2, None)


@pytest.mark.parametrize("name", ["list", "dict", "set", "tuple", "Sequence", "Set", "Mapping", "deque", "OrderedDict", "date", "UUID", "Decimal", "Final",
                                  "Self", "Required", "NotRequired", "ReadOnly", "Literal", "Union", "Annotated", "InitVar", "ClassVar", "Any", "TypeAliasType"])
def test_classes_with_the_name_of_something_else(name):
    kind = dataclasses.make_dataclass(name, [("a", int)])
    assert boltjson.loads('{"a": 1}', type=kind) == kind(1)
    assert boltjson.loads('[{"a": "1"}]', type=list[kind], repair=True) == [kind(1)]
    # The same inside of something else, and with a type of its own.
    generic = dataclasses.make_dataclass(name, [("a", T)], bases=(typing.Generic[T],))
    outer, movie = dataclasses.make_dataclass("Outer", [("b", kind), ("c", generic[int])]), typing.TypedDict("Outer", {"b": generic[str]})
    assert boltjson.loads('{"b": {"a": 1}, "c": {"a": 2}}', type=outer) == outer(kind(1), generic(2))
    assert boltjson.loads('{"b": {"a": "x"}}', type=movie) == {"b": generic("x")}
    with pytest.raises(boltjson.ValidationError, match="b is missing"):
        boltjson.loads("{}", type=movie)


@pytest.mark.skipif(sys.version_info < (3, 12), reason="this is new in Python 3.12")
def test_new_generic_classes():
    space = {"dataclasses": dataclasses}
    exec("""
@dataclasses.dataclass
class New[T: float]:
    inside: T
    more: "list[T] | None" = None

type Pairs[A] = dict[str, tuple[A, A]]
type Tree = int | list[Tree]
""", space)
    new, pairs, tree = space["New"], space["Pairs"], space["Tree"]
    assert boltjson.loads('{"inside": 1, "more": [2]}', type=new[int]) == new(1, [2])
    assert difference(boltjson.loads('{"inside": 1}', type=new), new(1.0)) is None
    assert boltjson.loads('{"a": [1, 2]}', type=pairs[float]) == {"a": (1.0, 2.0)}
    assert boltjson.loads("[1, [2, []]]", type=tree) == [1, [2, []]]
    with pytest.raises(boltjson.ValidationError, match=re.escape('[1][0] should be an int or a list, but this is "2"')):
        boltjson.loads('[1, ["2"]]', type=tree)


def test_self():
    @dataclasses.dataclass
    class Tree(typing.Generic[T]):
        value: T
        kids: list[newer.Self] = dataclasses.field(default_factory=list)
        parent: newer.Self | None = None

    text = '{"value": 1, "kids": [{"value": 2, "parent": {"value": 3}}]}'
    assert boltjson.loads(text, type=Tree[float]) == Tree(1.0, [Tree(2.0, [], Tree(3.0))])
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads(text.replace("3", '"x"'), type=Tree[float])
    assert caught.value.path == ("kids", 0, "parent", "value")


def test_members_that_are_no_parameters():
    @dataclasses.dataclass
    class Price:
        count: typing.ClassVar[int] = 5
        value: float
        rate: dataclasses.InitVar[float]
        _: dataclasses.KW_ONLY
        note: str = ""
        total: float = dataclasses.field(init=False)

        def __post_init__(self, rate):
            self.total = self.value * rate

    result = boltjson.loads('{"value": 2, "rate": 1.5, "total": 99, "count": 7, "note": "x"}', type=Price)
    assert (result.value, result.total, result.note, result.count) == (2.0, 3.0, "x", 5) and not hasattr(result, "rate")
    # What a member is does not matter if it is not used.
    assert boltjson.loads('{"value": 2, "rate": 1, "total": "x"}', type=Price).total == 2.0


def own_init():
    @dataclasses.dataclass(init=False)
    class Own:
        a: int
        b: str = "b"

        def __init__(self, a, b="other"):
            self.a, self.b = a * 2, b
    return Own


def own_new():
    @dataclasses.dataclass
    class Own:
        a: int
        b: str = "other"

        def __new__(cls, *args, **named):
            self = super().__new__(cls)
            self.from_new = True
            return self

        def __post_init__(self):
            assert self.from_new
            self.a *= 2
    return Own


def own_class():
    class Meta(type):
        def __call__(cls, *args, **named):
            self = super().__call__(*args, **named)
            self.a *= 2
            return self

    @dataclasses.dataclass
    class Own(metaclass=Meta):
        a: int
        b: str = "other"
    return Own


def own_decorator():
    def twice(function):
        @functools.wraps(function)
        def new(self, *args, **named):
            function(self, *args, **named)
            self.a *= 2
        return new

    @dataclasses.dataclass
    class Own:
        a: int
        b: str = "other"

    Own.__init__ = twice(Own.__init__)
    return Own


def abstract_base():
    class Base(abc.ABC):
        @abc.abstractmethod
        def twice(self):
            pass

    @dataclasses.dataclass
    class Own(Base):
        a: int
        b: str = "other"

        def __post_init__(self):
            self.twice()

        def twice(self):
            self.a *= 2
    return Own


def without_dataclass():
    class Own:
        def __init__(self, a: int, b: str = "other", *, c: "list[int] | None" = None):
            self.a, self.b, self.c = a * 2, b, c
    return Own


@pytest.mark.parametrize("make", [own_init, own_new, own_class, own_decorator, abstract_base, without_dataclass])
def test_code_of_the_user_runs(make):
    """It is the same as if somebody calls the class."""
    kind = make()
    for _ in range(3):
        many = boltjson.loads('[{"a": 1}, {"a": 2, "b": "x"}, {"b": "y", "a": 3}, {"a": 1}, {"a": 1}, {"a": 5}]', type=list[kind])
        assert [(type(one), one.a, one.b) for one in many] == [
            (kind, 2, "other"), (kind, 4, "x"), (kind, 6, "y"), (kind, 2, "other"), (kind, 2, "other"), (kind, 10, "other")]
    for text, message in [('{"b": "x"}', "a is missing"), ('{"a": "x"}', 'a should be an int, but this is "x"')]:
        with pytest.raises(boltjson.ValidationError, match=re.escape(message)):
            boltjson.loads(text, type=kind)


def test_fields_that_are_no_parameters():
    """Also if boltjson has to call the class with the name of each member."""
    def new(cls, *args, **named):
        return object.__new__(cls)

    for how in ({}, {"__new__": new}):
        kind = dataclasses.make_dataclass("Own", [
            ("count", typing.ClassVar[int], 5), ("a", int), ("b", int, 3), ("c", list, dataclasses.field(init=False, default_factory=list))], namespace=how)
        [one, other] = boltjson.loads('[{"a": 1, "c": [5], "count": 3}, {"b": 2, "a": 1}]', type=list[kind])
        assert (one.a, one.b, one.c, one.count, other.b) == (1, 3, [], 5, 2) and one.c is not other.c
        with pytest.raises(boltjson.ValidationError, match="^a is missing"):
            boltjson.loads('{"b": 1}', type=kind)


def test_parameters_that_are_no_fields():
    """If somebody has written the `__init__` of a dataclass, its parameters can have other names and types."""
    kind = typing.TypeVar("kind")

    @dataclasses.dataclass(init=False)
    class Span:
        days: int

        def __init__(self, start: datetime.date, end: datetime.date, *, weeks: bool = False):
            self.days = (end - start).days // (7 if weeks else 1)

    @dataclasses.dataclass
    class Day(typing.Generic[kind]):
        when: datetime.date
        note: str = ""

        def __init__(self, when: str, note="", more: list[kind] = ()):
            self.when, self.note = datetime.date.fromisoformat(when), note + "".join(map(repr, more))

    @dataclasses.dataclass
    class Child(Day[int]):
        pass

    dates = '"start": "2026-12-01", "end": "2026-12-24"'
    result = boltjson.loads(f'[{{{dates}}}, {{{dates}, "weeks": true}}, {{{dates}, "days": 5}}]', type=list[Span])
    assert [one.days for one in result] == [23, 3, 23]
    for text, repair in [('{"when": "2026-12-24", "note": "a", "more": [1.0, 2.5]}', False), ('{"When": "2026-12-24", "note": "a", "more": ["1", "2.5"]}', True)]:
        assert boltjson.loads(text, type=Day[float], repair=repair) == Day("2026-12-24", "a", [1.0, 2.5])
    with pytest.raises(boltjson.ValidationError, match=re.escape("note should be a str, but this is 5")):
        boltjson.loads('{"when": "2026-12-24", "note": 5}', type=Day[int])
    # This one is written by `dataclasses` again.
    assert boltjson.loads('{"when": "2026-12-24", "note": "a", "more": [1]}', type=Child) == Child(datetime.date(2026, 12, 24), "a")


@dataclasses.dataclass
class Text:
    v: str
    child: "dict[str, Text | Part | Count | Anything]" = dataclasses.field(default_factory=dict)


@dataclasses.dataclass
class Part:
    v: float
    child: "Text | Part | Count | Anything | None"


@dataclasses.dataclass
class Count:
    v: int
    w_x: int = 0
    w: int = 0
    child: "Text | Part | Count | Anything | dict[str, typing.Any] | None" = None


@dataclasses.dataclass
class Anything:
    v: typing.Any = None
    w: str = ""
    child: "Text | None" = None


def test_a_dict_with_much_in_it_stays_one():
    """Nobody has to look twice at an object that is not fine as it is. Otherwise there would be no time left for the others in it, and then this dict
    would become a class although nothing is wrong with it."""
    inner = {"V": 1, "child": {"child": {"V": 1, "child": {"child": {"V": 1, "w_x": {}, "child": {"child": {"u": 1}}}}}, "v": [1]}}
    whole = Text | Part | Count | Anything
    assert boltjson.loads(json.dumps({"child": inner, "v": [1]}), type=whole, repair=True) == Count(v=1, child=inner)
    assert boltjson.loads(json.dumps({"child": inner, "v": 1}), type=whole) == Count(v=1, child=inner)


def test_frozen_classes():
    calls = []

    @dataclasses.dataclass(frozen=True)
    class Plain:
        a: int
        b: list = dataclasses.field(default_factory=list)

    @dataclasses.dataclass(frozen=True)
    class After:
        a: int

        def __post_init__(self):
            object.__setattr__(self, "a", self.a * 2)

    class Watched:
        @property
        def a(self):
            return "from the base"

        @a.setter
        def a(self, value):
            calls.append(value)

    @dataclasses.dataclass(frozen=True)
    class Child(Watched):
        a: int = dataclasses.field()

    class Doubled:
        def __get__(self, one, owner=None):
            return self if one is None else one.__dict__["twice"]

        def __set__(self, one, value):
            one.__dict__["twice"] = value * 2

    class Twice:
        a = Doubled()

    @dataclasses.dataclass(frozen=True)
    class ChildOfTwice(Twice):
        a: int = dataclasses.field()

    assert boltjson.loads('[{"a": 1}, {"a": 4}]', type=list[ChildOfTwice])[1].a == ChildOfTwice(4).a == 8

    @dataclasses.dataclass(frozen=True)
    class Filled:
        a: int
        b: list = dataclasses.field(init=False, default_factory=list)

    for kind in (Plain, After, dataclasses.make_dataclass("Slots", [("a", int)], frozen=True, slots=True), Child, Filled):
        for _ in range(5):
            result = boltjson.loads('[{"a": 1}, {"a": 1}, {"a": 2}]', type=list[kind])
            assert result == [kind(1), kind(1), kind(2)] and len({hash(one.a) for one in result}) == (1 if kind is Child else 2)
            with pytest.raises(dataclasses.FrozenInstanceError):
                result[0].a = 5
    for kind in (Plain, Filled):
        assert len({id(one.b) for one in boltjson.loads('[{"a": 1}, {"a": 1}, {"a": 1}]', type=list[kind])}) == 3


def test_other_named_tuples():
    old = collections.namedtuple("old", "x y", defaults=[5])
    assert boltjson.loads('[{"x": "a"}, [1, [2]], {"y": 1, "x": null}]', type=list[old]) == [old("a", 5), old(1, [2]), old(None, 1)]


def test_typed_dicts():
    class Base(typing.TypedDict, total=False):
        a: int
        b: "newer.Required[str]"

    class Child(Base):
        c: "newer.NotRequired[int]"
        d: typing.Annotated[int, "how many"]

    for kind, missing in [(Base, "b"), (Child, "bd")]:
        whole = {"a": 1, "b": "x", "c": 2, "d": 3}
        whole = {name: value for name, value in whole.items() if name in typing.get_type_hints(kind)}
        assert boltjson.loads(boltjson.dumps(whole), type=kind) == whole
        for name in whole:
            text = boltjson.dumps({other: value for other, value in whole.items() if other != name})
            if name in missing:
                with pytest.raises(boltjson.ValidationError, match=f"^{name} is missing"):
                    boltjson.loads(text, type=kind)
            else:
                assert name not in boltjson.loads(text, type=kind)


def test_typed_dicts_that_say_what_other_members_are():
    """Members that a class does not know are left out. But these say that they know all of them."""
    count = 0
    for name in ("typing", "typing_extensions"):
        try:
            base = importlib.import_module(name).TypedDict
            more = base("More", {"a": int}, extra_items=int)
        except (ImportError, TypeError):
            continue  # This is new in Python 3.15.

        class Child(more):
            b: int

        T = typing.TypeVar("T")

        class Open(base, typing.Generic[T], extra_items=int):
            a: T

        class OfOpen(Open[int]):
            b: int

        closed, usual = base("Closed", {"a": int}, closed=True), base("Usual", {"a": int})
        for kind, called in [(more, "More"), (Child, "Child"), (list[more], "More"), (dict[str, Child | None], "Child"), (Open[int], "Open"), (OfOpen, "OfOpen")]:
            for repair in (False, True):
                with pytest.raises(TypeError, match=f"^boltjson cannot read the type .*{called}, because of its extra_items$"):
                    boltjson.loads("5", type=kind, repair=repair)
        for kind in (closed, usual):
            assert boltjson.loads('{"a": 5, "b": 6}', type=kind) == boltjson.loads('{"a": 5, "b": 6, }', type=kind, repair=True) == {"a": 5}
        count += 1
    assert count or sys.version_info < (3, 15)


def test_enums():
    class Shade(enum.Enum):
        RED = "red"

        @classmethod
        def _missing_(cls, value):
            return cls.RED if str(value).lower() in ("red", "7", "7.0", "true") else None

    class Rights(enum.IntFlag):
        READ = 1
        WRITE = 2

    class Mixed(enum.Enum):
        A = 1
        B = "b"
        C = None
        D = 1.5
        E = True
        F = (1, 2)

    @dataclasses.dataclass
    class First:
        shade: Shade
        x: int

    @dataclasses.dataclass
    class Second:
        shade: typing.Literal["blue"]
        y: int

    assert boltjson.loads('["red", "Red", 7, 7.0, true]', type=list[Shade]) == [Shade.RED] * 5
    # A class with such a member can be meant, also if nobody knows the value yet.
    assert boltjson.loads('[{"shade": "Red", "x": 1}, {"shade": "blue", "y": 1}]', type=list[First | Second]) == [First(Shade.RED, 1), Second("blue", 1)]
    assert boltjson.loads("[1, 3]", type=list[Rights]) == [Rights.READ, Rights.READ | Rights.WRITE]
    # In JSON, all names are texts, so these can also stand for something else.
    assert boltjson.loads('{"red": 1, "Red": 2, "7": 3, "7.0": 4, "true": 5}', type=dict[Shade, int]) == {Shade.RED: 5}
    assert boltjson.loads('{"1": 1, "3": 2}', type=dict[Rights, int]) == {Rights.READ: 1, Rights.READ | Rights.WRITE: 2}
    for name, message in [("8", "8 is not a valid"), ("x", "'x' is not a valid"), ("8.5", "8.5 is not a valid")]:
        with pytest.raises(boltjson.ValidationError, match=message):
            boltjson.loads(f'{{"{name}": 1}}', type=dict[Shade, int])
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads('["red", "blue"]', type=list[Shade])
    assert caught.value.path == (1,) and type(caught.value.__cause__) is ValueError
    # In Python, 1 and True are the same, so the first one of them wins there.
    assert boltjson.loads('["b", null, 1.5]', type=list[Mixed]) == [Mixed.B, Mixed.C, Mixed.D]
    assert boltjson.loads("1", type=Mixed) is Mixed.A


def test_own_kinds_of_values():
    class Id(int):
        pass

    class Name(str):
        def __new__(cls, text):
            if not text:
                raise ValueError("a name cannot be empty")
            return super().__new__(cls, text.title())

    class Share(float):
        pass

    class Started(int):
        def __init__(self, value):
            self.twice = value * 2

    UserId = typing.NewType("UserId", int)
    bound = typing.TypeVar("bound", bound=int)
    one_of = typing.TypeVar("one_of", int, str)
    some = typing.TypeVar("some", bound=typing.Union[Color, typing.Literal["green"]])
    assert boltjson.loads("5", type=Started).twice == 10
    assert boltjson.loads('["green", 5, "red"]', type=list[typing.Union[some, int]]) == ["green", 5, Color.RED]
    result = boltjson.loads('[5, "ann", 1, 6, "7", 8]', type=tuple[Id, Name, Share, UserId, one_of, bound])
    assert result == (5, "Ann", 1.0, 6, "7", 8) and [type(value) for value in result] == [Id, Name, Share, int, str, int]
    # Each one is an object of its own, because they could have attributes.
    names = boltjson.loads('[{"x": "ann"}, {"x": "ann"}, {"x": "ann"}, {"x": "ann"}, {"x": "ann"}, {"x": "ann"}]', type=list[dict[str, Name]])
    assert len({id(one["x"]) for one in names}) == 6
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads('{"x": ""}', type=dict[str, Name])
    assert caught.value.msg == "x: a name cannot be empty" and type(caught.value.__cause__) is ValueError


MOMENTS = [
    "2026-12-24T18:30:05.25+05:30", "2026-12-24 18:30:05Z", "2026-12-24T18:30", "2026-12-24t18:30:05,1234567-0330", "2024-02-29T23:59:59.999999+01", "0001-01-01T00:00:00z",
]


def nearly(text, letters="0579:-+.,TtZz _a"):
    """The same text, but one character of it is missing, too much or another one, or some of the signs in it are missing."""
    for at in range(len(text) + 1):
        yield text[:at] + text[at + 1:]
        for letter in letters:
            yield text[:at] + letter + text[at:]
            yield text[:at] + letter + text[at + 1:]
    signs = [at for at, letter in enumerate(text) if not letter.isdigit()]
    for count in range(2, len(signs) + 1):
        for missing in itertools.combinations(signs, count):
            yield "".join(letter for at, letter in enumerate(text) if at not in missing)


def by_a_pattern(text, kind):
    """What is this text as a date or a time? These are the rules of boltjson, but in a simple and slow way. If it is none, there is nothing."""
    day, clock = r"(\d{4})-(\d\d)-(\d\d)", r"(\d\d):(\d\d)(?::(\d\d)(?:[.,](\d+))?)?(?:([Zz])|([+-])(\d\d)(?::?([0-5]\d))?)?"
    found = re.fullmatch({datetime.date: day, datetime.time: clock, datetime.datetime: f"{day}[Tt ]{clock}"}[kind], text, re.ASCII)
    if not found:
        return None
    count = 0 if kind is datetime.time else 3
    numbers, zone = [int(one) for one in found.groups()[:count]], {}
    try:
        if kind is not datetime.date:
            hour, minute, second, part, utc, sign, hours, minutes = found.groups()[count:]
            # Python has no more than six digits here.
            numbers += [int(hour), int(minute), int(second or 0), int((part or "0")[:6].ljust(6, "0"))]
            away = datetime.timedelta(hours=int(hours or 0), minutes=int(minutes or 0))
            zone = {"tzinfo": datetime.timezone(-away if sign == "-" else away)} if utc or sign else {}
        return kind(*numbers, **zone)
    except ValueError:
        return None


@pytest.mark.parametrize("kind", [datetime.date, datetime.time, datetime.datetime], ids=lambda kind: kind.__name__)
def test_texts_that_are_nearly_a_date_or_a_time(kind):
    count = 0
    for moment in MOMENTS:
        moment = moment[{datetime.date: slice(10), datetime.time: slice(11, None), datetime.datetime: slice(None)}[kind]]
        assert by_a_pattern(moment, kind) is not None
        for text in nearly(moment):
            right, found = by_a_pattern(text, kind), outcome(boltjson.loads, json.dumps(text), type=kind)
            if right is None:
                assert found == "ValidationError", text
                count += 1
                continue
            for value in (found, boltjson.loads(json.dumps(text), type=kind, repair=True), *boltjson.loads(json.dumps({text: 1}), type=dict[kind, int])):
                assert value == right and value.isoformat() == right.isoformat() and type(value) is kind, text
    assert count > 500


def test_a_class_that_says_itself_what_is_missing():
    @dataclasses.dataclass
    class Own:
        a: int
        b: int

        def __new__(cls, **members):
            if members.get("a") == 0:
                raise ValueError("it needs more than nothing")
            return super().__new__(cls)
    assert boltjson.loads('{"a": 1, "b": 2}', type=Own) == Own(a=1, b=2)
    for text, message in [('{"a": 1}', "b is missing"), ('{"a": 0}', "the document: it needs more than nothing"), ('{"b": 1}', "a is missing")]:
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads(text, type=Own)
        assert caught.value.msg == message


class Odd(Exception):
    pass


@pytest.mark.parametrize("error, is_about_value", [
    (ValueError("too large"), True), (TypeError("too large"), True), (ZeroDivisionError("too large"), True), (AssertionError("too large"), False),
    (KeyError("too large"), False), (Odd("too large"), False), (KeyboardInterrupt(), False), (SystemExit(), False), (MemoryError(), False),
])
def test_errors_of_the_user(error, is_about_value):
    @dataclasses.dataclass
    class Small:
        size: int

        def __post_init__(self):
            if self.size > 5:
                raise error

    for text, path in [('{"size": 9}', ()), ('[{"size": 1}, {"size": 9}]', (1,)), ('{"a": {"size": 1}, "b c": {"size": 9}}', ("b c",))]:
        kind = Small if not path else list[Small] if path == (1,) else dict[str, Small]
        for repair in (False, True):
            with pytest.raises(BaseException) as caught:
                boltjson.loads(text, type=kind, repair=repair)
            if not is_about_value:
                assert caught.value is error
                continue
            place = {0: "the document", 1: "[1]", "b c": '["b c"]'}[path[0] if path else 0]
            assert type(caught.value) is boltjson.ValidationError and caught.value.__cause__ is error
            assert (caught.value.msg, caught.value.path) == (f"{place}: too large", path)


def test_the_object_around_a_better_class():
    """`2026-02-30` is no date. So `x` is for the second class, which is possible in both of the classes around it, and then `y` tells which one that is."""
    first, second, fourth = a_class("First", a=int, b=datetime.date, c=datetime.date), a_class("Second", a=int), a_class("Fourth", a=int)
    one, two, cell = a_class("One", x=first | second, y=datetime.date), a_class("Two", x=fourth, y=str), a_class("Cell", a=int, b=str)
    odd = a_class("Odd", x=cell, y=str)
    small, big = a_class("Small", v=one | two), a_class("Big", v=odd)
    text = '{"v": {"x": {"a": 1, "b": "2026-02-30", "c": "2026-02-03"}, "y": "abc"}}'
    for kind in (small | big, big | small):
        for repair in (False, True):
            assert boltjson.loads(text, type=kind, repair=repair) == big(odd(cell(1, "2026-02-30"), "abc"))


@pytest.mark.parametrize("other", [dict[str, typing.Any], a_class("Other", z=(int, 0))], ids=["a dict", "a class"])
def test_the_same_name_twice_in_an_object_that_tells_the_class(other):
    """The first `c` is no number, so `x` is not for the class that knows `c`. Then `Two` knows as much as `One`, and in `Two` something would get lost or be only a dict."""
    one, two = a_class("One", c=(typing.Any, None)), a_class("Two", x=(a_class("Number", c=(int, 0)) | other, None))
    for kind in (one | two, two | one):
        for text in ('{"x": {"c": "5", "c": 49}, "c": 97}', '{"c": 97, "x": {"c": "5", "c": 49}}', '{"x": {"c": 49, "c": "5"}, "c": 97}'):
            assert boltjson.loads(text, type=kind) == one(c=97), (text, kind)
        assert boltjson.loads('{"x": {"c": 5, "c": 49}, "c": 97}', type=kind).x.c == 49, kind


def test_the_same_classes_in_an_object_that_is_not_decided():
    """`2026-02-30` is no date. So `x` is for a class that knows only one of the names, and then the other class around it is better. Before that is clear, another object for the same classes comes to its end."""
    first, second, other = a_class("First", a=int, b=datetime.date, c=datetime.date), a_class("Second", a=int), a_class("Other", a=int, b=str)

    @dataclasses.dataclass
    class One:
        x: first | second
        n: int | None = None
        more: "One | Two | None" = None

    @dataclasses.dataclass
    class Two:
        x: other
        n: int | str | None = None
        more: "One | Two | None" = None

    members = ['"x": {"a": 1, "b": "2026-02-30", "c": "2026-02-03"}', '"n": 1', '"more": {"x": {"a": 5, "b": "q"}, "n": "s"}']
    right = Two(other(1, "2026-02-30"), 1, Two(other(5, "q"), "s"))
    for some in itertools.permutations(members):
        text = "{" + ", ".join(some) + "}"
        for document, value in (text, right), (f'{{"x": {{"a": 6, "b": "z"}}, "n": "t", "more": {text}}}', Two(other(6, "z"), "t", right)):
            for kind in (One | Two, Two | One):
                for repair in (False, True):
                    assert boltjson.loads(document, type=kind, repair=repair) == value, (document, kind)


def test_the_error_is_about_the_class_that_seemed_to_fit():
    """Something in the first item is wrong for the first class, and nothing in the second one. So it is no better than the other class, although it knows more."""
    item = a_class("Item", a=int)
    first, second = a_class("First", x=list[item], n=str, m=int), a_class("Second", x=list[object], n=datetime.date)
    for kind in (first | second, second | first):
        for x in ('[{"a": "x"}, {"a": 5}]', '[{"a": 5}, {"a": "x"}]', '[{"a": "x"}]'):
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(f'{{"x": {x}, "n": "2026-02-30", "m": 1}}', type=kind)
            assert caught.value.path == ("n",), x


def test_errors_in_the_names_of_a_dict():
    """If the function of an enum fails, that says nothing about the document."""
    class Strange(enum.Enum):
        A = "a"

        @classmethod
        def _missing_(cls, value):
            raise KeyError(value)

    for repair in (False, True):
        assert boltjson.loads('{"a": 1}', type=dict[Strange, int], repair=repair) == {Strange.A: 1}
        for text, kind in [('{"b": 1}', dict[Strange, int]), ('[{"b": 1}]', list[dict[Strange, int]]), ('{"b": 1}', User | dict[Strange, int])]:
            with pytest.raises(KeyError, match="^'b'$"):
                boltjson.loads(text, type=kind, repair=repair)


def test_errors_about_another_document():
    """The code of the user can read JSON as well. What it says about a place there would only be confusing if it was about this document."""
    @dataclasses.dataclass
    class Packed:
        text: str

        def __post_init__(self):
            self.value = work(self.text)

    for work, inside, message in [
        (json.loads, '{"a": }', "Expecting value: line 1 column 7 (char 6)"), (boltjson.loads, '{"a": }', "there should be a value here: line 1 column 7 (char 6)"),
        (functools.partial(boltjson.loads, type=dict[str, int]), '{"a": "x"}', 'a should be an int, but this is "x"'),
    ]:
        for repair in (False, True):
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(f'[{{"text": {json.dumps(inside)}}}]', type=list[Packed], repair=repair)
            assert (caught.value.msg, caught.value.path, caught.value.pos) == (f"[0]: {message}", (0,), 1)
            assert caught.value.__cause__.pos == 6


@pytest.mark.parametrize("error", [KeyError("size"), Odd("size"), MemoryError(), KeyboardInterrupt()], ids=lambda error: type(error).__name__)
def test_errors_that_are_not_about_a_value_end_everything(error):
    """They come out as they are, and nobody tries to read the same object again."""
    calls = []

    @dataclasses.dataclass
    class Small:
        size: int

        def __post_init__(self):
            calls.append(self.size)
            if self.size > 5:
                raise error

    fine = '{"size": 9}'
    texts = [fine, '{"size": "9"}', '{"Size": 9}', '{"size": 9,}', "{size: 9}", f"Look:\n```json\n{fine}\n```", '{"result": {"size": 9}}', json.dumps(fine), json.dumps("{size: 9}"), '{"size": 9, "a": [}']
    for text in texts:
        for kind, around in ((Small, "%s"), (Small | list[int], "%s"), (Small | User, "%s"), (list[Small], "[%s]"), (list[Small | User], "[%s]"), (dict[str, Small], '{"a": %s}')):
            for repair in (False, True)[text != fine:]:
                calls.clear()
                with pytest.raises(type(error)) as caught:
                    boltjson.loads(around % text if text[0] != "L" else text, type=kind if text[0] != "L" else Small, repair=repair)
                assert caught.value is error and calls == [9], text


def test_numbers_that_are_too_large():
    """This is valid JSON, but there is no such float."""
    for kind in (float, User | float, typing.Any, dict[str, typing.Any], list[float], User, User | Account, User | Easy, Easy | Calm | dict[str, float], list[User | Account]):
        for text in ("1e400", "[-1e400]", '{"a": 1e400}', '{"id": 1, "name": "Ann", "x": 1e400}', '[{"id": 1, "name": "Ann", "x": 1e400}]'):
            plain, typed = outcome(boltjson.loads, text), outcome(boltjson.loads, text, type=kind)
            assert "ValidationError" in str(typed) or typed == plain, (kind, text)
    assert boltjson.loads("[1e400, 5]", type=list[decimal.Decimal]) == [decimal.Decimal("1e400"), 5]
    # This is too large for all of them, and infinity would be wrong.
    huge = "1e1000000000000000000"
    for kind in (float, float | None):
        with pytest.raises(boltjson.JSONDecodeError):
            boltjson.loads(huge, type=kind)
    # Some builds of Python have no `Decimal` in C, and the one in Python has no limit.
    try:
        right = decimal.Decimal(huge)
    except decimal.InvalidOperation:
        right = None
    for kind in (decimal.Decimal, float | decimal.Decimal):
        if right is None:
            with pytest.raises(boltjson.JSONDecodeError):
                boltjson.loads(huge, type=kind)
        else:
            assert boltjson.loads(huge, type=kind) == right


@pytest.mark.parametrize("length", [0, 1, 2, 3, 4, 5])
def test_many_numbers(length):
    """Many numbers one after the other are read at once, and also many short lists of them, like places on a map."""
    rng = random.Random(length)
    for digits, count in itertools.product((0, 1, 6), (3, 40, 300)):
        rows = [[rng.randrange(-10**6, 10**6) / 10**digits if digits else rng.randrange(-1000, 10**6) for _ in range(length or 1)] for _ in range(count)]
        rows = rows if length else [row[0] for row in rows]
        for text in (json.dumps(rows), json.dumps(rows, separators=(",", ":")), json.dumps(rows, indent=2)):
            def many(kind, make=list):
                return (list[make[kind] if make is not tuple else tuple[kind, ...]], lambda row: make(map(to[kind], row))) if length else (make[kind] if make is not tuple else tuple[kind, ...], to[kind])

            to = {float: float, int: int, typing.Any: lambda number: number, int | float: lambda number: number, float | None: float, decimal.Decimal: lambda number: decimal.Decimal(repr(number)), int | str: int}
            for kind, make in [many(float), many(typing.Any), many(int | float), many(float | None), many(decimal.Decimal), many(float, set), many(float, tuple)] + [many(int), many(int, frozenset), many(int | str)] * (digits == 0):
                assert difference(list(boltjson.loads(text, type=kind)) if length else sorted(boltjson.loads(text, type=kind)), [make(row) for row in rows] if length else sorted({*map(make, rows)} if kind in (set[float], frozenset[int]) else map(make, rows))) is None, kind
            if digits:
                with pytest.raises(boltjson.ValidationError, match="should be an int, but this is a number with a fraction|should be an int, but this is -?[0-9.]+") as caught:
                    boltjson.loads(text, type=many(int)[0])
                assert caught.value.path == ((0, 0) if length else (0,))
        if not length:
            continue
        # One of them is something else. Then it has to be clear where that one is.
        for at in {0, 1, count // 2, count - 1}:
            for odd, message in [("null", "should be a float, but this is null"), ('"5"', 'should be a float, but this is "5"'), ("[]", "should be a float, but this is a list"), ("true", "should be a float, but this is true"), ("1e999", None), ("12345678901234567890", ""), ("5", "")]:
                texts = [json.dumps(row) for row in rows]
                texts[at] = json.dumps(rows[at][:-1] + ["odd"]).replace('"odd"', odd)
                text, right = f"[{', '.join(texts)}]", [[float(number) for number in row] for row in rows]
                if message == "":
                    right[at][-1] = float(odd)
                    assert difference(boltjson.loads(text, type=list[list[float]]), right) is None
                    continue
                with pytest.raises(boltjson.JSONDecodeError if message is None else boltjson.ValidationError) as caught:
                    boltjson.loads(text, type=list[list[float]])
                if message is not None:
                    assert caught.value.path == (at, length - 1) and caught.value.msg.endswith(message)


def test_many_numbers_that_nobody_wants():
    """Places on a map are often in a member that is not used. These are also read many at once."""
    point, other = a_class("Point", x=int), a_class("Other", y=int)
    for row in ("1", "1.5", "[1, 2]", "[1.5, 2]", "[1.5, 2.5]", "[1, 2, 3]", "[1.5, 2.5, 3.5]", "[1, 2, 3, 4]", "[1.5, 2.5, 3.5, 4.5]"):
        for count in (1, 7, 8, 40, 300):
            rows = ", ".join([row] * count)
            text = f'{{"zz": [{rows}], "x": 5, "more": {{"a": [{rows}], "b": [[{rows}]]}}}}'
            for kind in (point, point | None, point | other):
                for repair in (False, True):
                    assert boltjson.loads(text, type=kind, repair=repair) == point(5)
                    assert boltjson.loads(f"[{text}, {text}, {text}]", type=list[kind], repair=repair) == [point(5)] * 3
            with pytest.raises(boltjson.JSONDecodeError):
                boltjson.loads(text.replace("]", ", 1e999]", 1), type=point)


def test_the_way_numbers_are_written_tells_classes_apart():
    @dataclasses.dataclass
    class First:
        size: int

    @dataclasses.dataclass
    class Second:
        size: float

    for text, value in [("5", First(5)), ("5.5", Second(5.5)), ("5.0", Second(5.0)), ("1e2", Second(100.0)), ("1E2", Second(100.0)), ("-7", First(-7))]:
        assert difference(boltjson.loads(f'{{"size": {text}}}', type=First | Second), value) is None


def test_what_a_class_needs_tells_them_apart():
    @dataclasses.dataclass
    class First:
        a: int
        b: int = 0

    @dataclasses.dataclass
    class Second:
        a: int
        c: int

    @dataclasses.dataclass
    class Third:
        kind: typing.Literal["a"]

    @dataclasses.dataclass
    class Fourth:
        kind: int

    for repair in (False, True):
        assert boltjson.loads('[{"a": 1}, {"a": 1, "c": 2}, {"a": 1, "b": 2}]', type=list[First | Second], repair=repair) == [First(1), Second(1, 2), First(1, 2)]
        assert boltjson.loads('[{"kind": 5}, {"kind": "a"}]', type=list[Third | Fourth], repair=repair) == [Fourth(5), Third("a")]


def test_values_without_a_hash():
    with pytest.raises(boltjson.ValidationError, match=re.escape("[1]: ")) as caught:
        boltjson.loads('[[], [[1]]]', type=list[set[typing.Any]])
    assert caught.value.path == (1,) and type(caught.value.__cause__) is TypeError


# Types

class Loose:
    pass


class Untyped:
    def __init__(self, a, b: int):
        pass


@dataclasses.dataclass
class Photo:
    data: bytes


@dataclasses.dataclass
class Album:
    photos: list[Photo]


@dataclasses.dataclass(init=False)
class Strange:
    a: int

    def __init__(self, a, other):
        pass


class Half:
    def __init__(self, a: int, b=5):
        pass


class Words(dict):
    pass


class Once(type):
    def __call__(cls, *args):
        return super().__call__(*args)


class Single(metaclass=Once):
    def __init__(self, a: int):
        pass


class Pairs(enum.Enum):
    A = (1, 2)


class Old:
    """This is what a model of pydantic 1 looks like."""
    __get_validators__ = None

    def __init__(self, **data):
        pass


class NotSoOld(Old):
    """And this is one of pydantic 2.0 to 2.9."""
    __pydantic_validator__ = None


@pytest.mark.parametrize("kind, message", [
    (bytes, "boltjson cannot read the type bytes"), (list[complex], "boltjson cannot read the type complex"), (5, "boltjson cannot read the type 5"),
    (Loose, "boltjson cannot read the type Loose"), (Untyped, "boltjson cannot read the type Untyped, because its __init__ does not say what `a` is"), (type, "boltjson cannot read the type type"),
    (typing.Callable[[int], int], "boltjson cannot read the type typing.Callable[[int], int]"), (datetime.timedelta, "boltjson cannot read the type timedelta"),
    (Album, "Photo.data: boltjson cannot read the type bytes"), (list[Album] | None, "Photo.data: boltjson cannot read the type bytes"),
    (Strange, "boltjson cannot read the type Strange, because its __init__ does not say what `other` is"),
    (Half, "boltjson cannot read the type Half, because its __init__ does not say what `b` is"), (Single, "boltjson cannot read the type Single"), (Words, "boltjson cannot read the type Words"),
    (collections.Counter, "boltjson cannot read the type Counter"), (collections.defaultdict[str, int], "boltjson cannot read the type collections.defaultdict[str, int]"),
    (Pairs, "boltjson cannot read the type Pairs, because its values are no JSON"),
    (list[int] | set[int], "boltjson cannot read the type list[int] | set[int], because nobody can tell which kind of list is meant"),
    (dict[str, int] | dict[str, str], "boltjson cannot read the type dict[str, int] | dict[str, str], because nobody can tell which kind of dict is meant"),
    ("User", "the type has to be a class, not only its name: 'User'"),
    (list[Old], "boltjson cannot read the type Old, because it was made with pydantic 1"),
    (dict[str, NotSoOld], "boltjson cannot read the type NotSoOld, because that needs pydantic 2.10 or a newer one"),
])
def test_types_that_cannot_be_read(kind, message):
    for text in ("{}", "[", b"\xff"):
        for repair in (False, True):
            with pytest.raises(TypeError) as caught:
                boltjson.loads(text, type=kind, repair=repair)
            assert str(caught.value) == message


def test_names_of_classes_that_do_not_exist():
    @dataclasses.dataclass
    class Wrong:
        a: "Nowhere"  # noqa: F821

    with pytest.raises(NameError, match="Nowhere"):
        boltjson.loads("{}", type=Wrong)


@pytest.mark.skipif(sys.version_info < (3, 11), reason="this is new in Python 3.11")
def test_a_part_of_a_tuple_with_any_length():
    some = (int, *tuple[str, ...])  # Without the brackets, Python 3.10 could not even read this file.
    for kind in (tuple[some], typing.Tuple[some], tuple[int, typing.Unpack[tuple[str, ...]]], dataclasses.make_dataclass("A", [("a", tuple[some])])):
        for repair in (False, True):
            with pytest.raises(TypeError, match="boltjson cannot read the type"):
                boltjson.loads('[1, "a", "b"]', type=kind, repair=repair)


def test_a_type_with_very_many_members():
    for count in (65_534, 65_535):
        kind = typing.TypedDict("Many", {f"member_{i}": int for i in range(count)}, total=False)
        for repair in (False, True):
            if count == 65_534:
                assert boltjson.loads('{"member_65533": 5, "member_0": 1, "member_65534": 7}', type=kind, repair=repair) == {"member_65533": 5, "member_0": 1}
            else:
                with pytest.raises(TypeError, match="boltjson cannot read a type with so many members"):
                    boltjson.loads("{}", type=kind, repair=repair)


def test_types_with_something_that_has_no_hash():
    kind = typing.Annotated[list[int], {"at most": 5}]
    assert boltjson.loads("[1]", type=kind) == [1]
    assert boltjson.loads('{"a": [1]}', type=dict[str, kind]) == {"a": [1]}


def test_without_a_type():
    assert boltjson.loads('{"a": 1}', type=None) == {"a": 1}
    with pytest.raises(TypeError):
        boltjson.loads("5", int)


def test_types_come_and_go():
    """A plan is kept for each type, but not for all times: some programs make new types again and again."""
    alive = []
    for i in range(1500):
        kind = dataclasses.make_dataclass(f"New{i}", [("a", int)])
        assert boltjson.loads('{"a": 5}', type=kind) == kind(5)
        alive.append(weakref.ref(kind))
    del kind
    gc.collect()
    assert sum(one() is not None for one in alive) <= 1024


def test_what_was_learned_for_other_types_does_not_matter():
    """The same documents again and again, each time as something else."""
    text = '[{"id": 1, "name": "Ann", "tags": []}, {"id": 1, "name": "Ann", "tags": []}, {"id": 2, "name": "Bo", "tags": ["a"]}]'

    @dataclasses.dataclass
    class Other:
        name: str
        id: float

    class Third(typing.TypedDict):
        tags: tuple[str, ...]

    whole = boltjson.loads(text)
    right = {None: whole, list[User]: [User(**one) for one in whole], list[Other]: [Other(one["name"], float(one["id"])) for one in whole],
             list[Third]: [{"tags": tuple(one["tags"])} for one in whole], list[dict[str, typing.Any]]: whole, typing.Any: whole}
    for _ in range(12):
        for kind, value in right.items():
            assert difference(boltjson.loads(text, type=kind), value) is None


@dataclasses.dataclass
class Team:
    id: int
    unit: "Group | None"


@dataclasses.dataclass
class Group:
    unit: "Team | None"
    id: int


class Crew(typing.TypedDict):
    unit: "Squad | None"
    id: float


class Squad(typing.TypedDict):
    id: int
    unit: "Crew | None"


def test_hundreds_of_types_with_the_same_names():
    """There is only so much room for what was learned, so some of the types share a place there. If one of them took what is known
    about another one, values would end up in the wrong members. This only happens now and then, so it takes many of them."""
    count = 20
    text = "null"
    for i in range(count):
        text = f'{{"id": {i}, "unit": {text}}}'
    for one, other in ((Team, Group), (Squad, Crew)):
        value = None
        for i in range(count):
            # The outermost one is the last one here.
            value = (one if (count - i) % 2 else other)(id=float(i) if i % 2 == 0 and one is Squad else i, unit=value)
        for i in range(500):
            kind = typing.Annotated[list[one], i]
            for _ in range(3):
                assert repr(boltjson.loads(f"[{text}]", type=kind)) == repr([value])


# Deep values and calls inside of calls

@dataclasses.dataclass
class Leaf:
    value: int


@dataclasses.dataclass
class Branch:
    left: "Leaf | Branch"
    right: "Leaf | Branch | None" = None


@pytest.mark.parametrize("count", [1, 30, 31, 32, 33, 34, 100, 1000])
def test_deep_values(count):
    text = '{"left": ' * count + '{"value": 5}' + ', "right": {"value": 1}}' * count
    for kind in (Branch, Leaf | Branch):
        result = boltjson.loads(text, type=kind)
        for _ in range(count):
            assert result.right == Leaf(1)
            result = result.left
        assert result == Leaf(5)
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads(text.replace("5", '"5"'), type=kind)
        assert caught.value.path == ("left",) * count + ("value",)
        assert boltjson.loads(text, type=kind, repair=True).right == Leaf(1)


def test_limit_for_the_depth():
    boss = '{"id": 1, "name": "Ann", "boss": '
    assert boltjson.loads(boss * 1023 + "null" + "}" * 1023, type=User).boss.name == "Ann"
    for count in (1025, 5000, 100_000):
        for kind in (User, typing.Any, list[typing.Any], dict[str, typing.Any], User | Cat):
            for start, end in ((boss, "}"), ("[", "]"), ('{"x": ', "}")):
                for text in (start * count + "null" + end * count, start * count):
                    with pytest.raises(boltjson.JSONDecodeError):
                        boltjson.loads(text, type=kind)


def test_unions_at_each_level_take_no_time():
    """To find out which class an object is for, it looks at all of its members. If this was done from the start for each of
    the objects in there, it would take minutes here."""
    text = '{"left": ' * 1000 + '{"value": 5}' + ', "right": {"value": 1}}' * 1000
    text = f"[{', '.join([text] * 20)}]"
    start = time.perf_counter()
    assert len(boltjson.loads(text, type=list[Leaf | Branch])) == 20
    assert time.perf_counter() - start < 5 * PATIENCE


@dataclasses.dataclass
class WithDate:
    more: "WithDate | WithId | None"
    at: datetime.date


@dataclasses.dataclass
class WithId:
    more: "WithDate | WithId | None"
    at: uuid.UUID


def test_trying_all_classes_takes_no_time():
    """If nothing remembers which class was tried where, then each level takes twice as long as the one inside of it."""
    start = time.perf_counter()
    for depth in (10, 31, 32, 33, 34, 60, 1000):
        for last in ('"2026-12-24"', f'"{ID}"', '"x"'):
            text = '{"more": ' * depth + "null" + f', "at": {last}}}' + ', "at": "2026-12-24"}' * (depth - 1)
            if last == '"x"':
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(text, type=WithDate | WithId)
                assert caught.value.path == ("more",) * (depth - 1) + ("at",)
            else:
                assert type(boltjson.loads(text, type=WithDate | WithId)) is WithDate
    assert time.perf_counter() - start < 5 * PATIENCE


@dataclasses.dataclass
class WithNumbers:
    more: "WithNumbers | Unknown | None" = None
    of: list[int] = ()


@dataclasses.dataclass
class WithWords:
    more: "WithNumbers | WithWords | None" = None
    of: list[int | str] = ()


def test_what_takes_too_long():
    """Here, it is always the last value in the object that says that it is something else. If there are many objects inside of each other,
    this has to end somewhere, and then the error says so."""
    for depth, is_fine in ((60, True), (100, True), (400, False), (1000, False)):
        text = '{"more": ' * depth + '{"of": ["x"]}' + ', "of": ["y"]}' * depth
        for repair in (False, True):
            start = time.perf_counter()
            if is_fine:
                result = boltjson.loads(text, type=WithNumbers | WithWords, repair=repair)
                assert type(result) is WithWords and result.of == ["y"]
            else:
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(text, type=WithNumbers | WithWords, repair=repair)
                assert caught.value.msg.endswith('.of[0] should be an int, but this is "y", and trying all other classes takes too long')
                assert caught.value.path[-2:] == ("of", 0) and caught.value.doc[caught.value.pos:].startswith('"y"]}')
            assert time.perf_counter() - start < 5 * PATIENCE
    # But the number of classes makes no difference.
    def check(self):
        if self.number != int(type(self).__name__[4:]):
            raise ValueError("another number")

    classes = [dataclasses.make_dataclass(f"Kind{i}", [("text", str), ("number", int)], namespace={"__post_init__": check}) for i in range(150)]
    text = f'{{"text": "{"x" * 3000}", "number": 149}}'
    for repair in (False, True):
        assert type(boltjson.loads(text, type=typing.Union[tuple(classes)], repair=repair)) is classes[149]
        with pytest.raises(boltjson.ValidationError, match="^the document: another number: line 1"):
            boltjson.loads(text.replace("149", "150"), type=typing.Union[tuple(classes)], repair=repair)


def test_choosing_again_takes_no_time():
    """The first class is fine until the end. Then it turns out that something would get lost, and it all starts anew. This only goes
    so many levels deep."""
    start = time.perf_counter()
    for depth, more in [(depth, more) for depth in (3, 30, 31, 33, 60, 1000) for more in ("", ', "of": ["y"]')]:
        if depth < 100 or not more:
            text = '{"more": ' * depth + '{"of": ["x"]}' + f"{more}}}" * depth
            [*_, result] = boltjson.loads(f"[{', '.join([text] * 20)}]", type=list[WithNumbers | WithWords])
            for _ in range(depth if depth < 32 else 0):
                assert type(result) is WithWords
                result = result.more
            assert result == WithWords(None, ["x"]) or depth >= 32
    text = f'{{"more": {{"of": [{", ".join(["5"] * 10_000)}, "x"]}}}}'
    assert boltjson.loads(f"[{', '.join([text] * 20)}]", type=list[WithNumbers | WithWords])[-1].more.of[-1] == "x"
    assert time.perf_counter() - start < 5 * PATIENCE


def test_a_better_class_at_each_of_many_levels():
    """The day does not exist, so each of the objects turns out to be another class at its end. Then it is read again with all that is
    in it. This only goes so far, and after that it stays what it was."""
    large, small, middle = a_class("AllOfIt", a=int, b=str, c=datetime.date), a_class("Less", a=(int, 0)), a_class("Most", a=int, b=str)
    first = dataclasses.make_dataclass("First", [("of", large | small), ("more", "First | Better | None", None)])
    better = dataclasses.make_dataclass("Better", [("of", middle), ("more", "First | Better | None", None)])
    First, Better = first, better  # The names in the types.
    for depth in (1, 5, 30, 31, 32, 33, 100, 300):
        for form in ('{{"more": {1}, "of": {0}}}', '{{"of": {0}, "more": {1}}}'):
            text = "null"
            for i in range(depth):
                text = form.format(f'{{"a": {i}, "b": "x", "c": "2026-02-30"}}', text)
            for repair in (False, True):
                start = time.perf_counter()
                result, classes = boltjson.loads(text, type=First | Better, repair=repair), []
                assert time.perf_counter() - start < 20 * PATIENCE
                for i in reversed(range(depth)):
                    assert result.of == (middle(i, "x") if type(result) is better else small(i))
                    classes.append(type(result))
                    result = result.more
                assert result is None and set(classes[-100:]) == {better}


def test_calls_in_calls():
    @dataclasses.dataclass
    class Outer:
        text: str

        def __post_init__(self):
            self.inside = boltjson.loads(self.text, type=Outer | None)

    text = "null"
    for i in range(12):
        text = boltjson.dumps({"text": text}).decode()
    result = boltjson.loads(text, type=Outer)
    for _ in range(11):
        result = result.inside
    assert result.text == "null" and result.inside is None

    @dataclasses.dataclass
    class Endless:
        text: str = "{}"

        def __post_init__(self):
            boltjson.loads(self.text, type=Endless)

    for repair in (False, True):
        for _ in range(3):
            with pytest.raises(RecursionError):
                boltjson.loads("{}", type=Endless, repair=repair)
    assert boltjson.loads(text, type=Outer).text


# Threads

def test_types_that_all_threads_see_for_the_first_time():
    problems, start = [], threading.Barrier(8)

    def work(kinds):
        try:
            for i, kind in enumerate(kinds):
                start.wait()
                many = boltjson.loads(f'[{{"a": {i}, "b": {{"a": 2}}}}, {{"a": "x"}}]'.replace('{"a": "x"}', '{"a": 7}'), type=list[kind])
                assert many == [kind(i, kind(2)), kind(7)]
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads('{"a": "x"}', type=kind)
        except BaseException as error:
            problems.append(error)
            start.abort()

    kinds = []
    for i in range(100):
        kind = dataclasses.make_dataclass(f"Kind{i}", [("a", int), ("b", object, None)])
        kind.__annotations__["b"] = kind | None
        kinds.append(kind)
    threads = [threading.Thread(target=work, args=(kinds,)) for _ in range(8)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert problems == []


def test_errors_can_be_copied():
    """Those who run things in other processes get the errors from there with pickle."""
    import pickle
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads('{"id": 1, "name": 5}', type=User)
    error = pickle.loads(pickle.dumps(caught.value))
    assert type(error) is boltjson.ValidationError and str(error) == str(caught.value) and error.path == ("name",)
    assert boltjson.ValidationError("message", "text", 0).path == ()
    assert outcome(boltjson.loads, "5") == outcome(boltjson.loads, "5")


class FewWords(enum.Enum):
    RED = "red"
    ONE = 1


MANY = typing.Literal[tuple(f"word {i}" for i in range(300))]
# The first type takes less than the second one, and both take the value.
TAKES_LESS = [
    (tuple[int, int], list[int], "[1, 2]"), (tuple[int, str], list[int | str], '[1, "a"]'), (tuple[int, int], tuple[int, ...], "[1, 2]"),
    (tuple[int, int, int, int], list[int], "[1, 2, 3, 4]"), (tuple[()], list[int], "[]"), (list[int], list[int | None], "[1]"), (list[int], list[typing.Any], "[1]"),
    (list[int], typing.Any, "[1]"), (tuple[int, int], typing.Any, "[1, 2]"), (tuple[list[int], list[int]], list[list[int]], "[[1], [2]]"),
    (tuple[dict[str, int], int], list[typing.Any], '[{"a": 1}, 2]'), (int, float, "1"), (int, int | None, "1"), (int, int | str, "1"),
    (typing.Literal[1, "a", None, True], int | str | None | bool, "1"), (FewWords, int | str, '"red"'), (FewWords, str, '"red"'), (datetime.date, str, '"2026-12-24"'),
    (datetime.date | None, str | None, '"2026-12-24"'), (datetime.date, datetime.date | str, '"2026-12-24"'), (uuid.UUID, str, '"12345678-1234-5678-1234-567812345678"'),
    (datetime.date | datetime.time, str, '"2026-12-24"'), (int, decimal.Decimal, "1"), (dict[int, int], dict[str, int], '{"1": 1}'),
    (dict[float | None, int], dict[str, int], '{"1": 1}'), (dict[datetime.date, int], dict[str, int], '{"2026-12-24": 1}'), (dict[bool | int | float, int], dict[str, int], '{"1": 1}'),
    (dict[str, int], dict[str, int | None], '{"1": 1}'), (dict[str, int], dict[str, typing.Any], '{"1": 1}'), (dict[str, int], typing.Any, '{"1": 1}'),
    (list[tuple[int, int]], list[list[int]], "[[1, 2]]"), (dict[str, tuple[int, int]], dict[str, list[int]], '{"a": [1, 2]}'), (int, typing.Any, "1"),
    (int | str | bool | float | None, typing.Any, "1"), (collections.deque[int], list[int | None], "[1]"), (int | None, float | None, "1"),
    (tuple[int, int] | None, list[int] | None, "[1, 2]"), (set[int], set[int | None], "[1]"), (frozenset[int], frozenset[int | str], "[1]"), (set[int], list[int | str], "[1]"),
    (MANY, str, '"word 7"'), (typing.Literal["a"], typing.Literal["a", "b"], '"a"'), (typing.Literal["word 7"], MANY, '"word 7"'), (FewWords, datetime.date | int | str, '"red"'),
    (list[list[list[int]]], list[list[list[int | None]]], "[[[1]]]"), (dict[str, list[set[int]]], dict[str, list[set[int | None]]], '{"a": [[1]]}'),
    (dict[typing.Literal["a"], int], dict[str, int], '{"a": 1}'), (dict[typing.Literal["a"], int], dict[typing.Literal["a", "b"], int], '{"a": 1}'), (datetime.date, typing.Any, '"2026-12-24"')]


@pytest.mark.parametrize(["less", "more", "text"], TAKES_LESS)
def test_what_takes_less_comes_first(less, more, text):
    """If both classes fit equally well, the order in the union does not matter."""
    first, second = (dataclasses.make_dataclass(name, [("x", kind)]) for name, kind in (("Less", less), ("More", more)))
    assert boltjson.loads(f'{{"x": {text}}}', type=second)
    for kind in first | second, second | first, first | second | None:
        assert type(boltjson.loads(f'{{"x": {text}}}', type=kind)) is first, kind


@dataclasses.dataclass
class Shared:
    """Only `x` is a member."""
    x: int
    bare: typing.ClassVar = 5
    whole: typing.ClassVar[int] = 6
    as_text: "typing.ClassVar[int]" = 7


@dataclasses.dataclass
class LooksLikeOthers:
    """These names mean something for a NamedTuple and a TypedDict, but not here."""
    x: int
    _fields: int = 5
    __required_keys__: int = 6


@dataclasses.dataclass
class MadeInAnotherWay:
    """Its `__new__` can do anything, so this one is called with the names of all members that are there."""
    x: int
    y: int = 5
    z: list = dataclasses.field(default_factory=lambda: [6])
    bare: typing.ClassVar = 7

    def __new__(cls, *args, **named):
        assert not args and "bare" not in named
        return super().__new__(cls)


class OwnTuple(tuple):
    pass


def test_members_that_belong_to_the_class():
    assert boltjson.loads('{"x": 1, "bare": 2, "whole": 3, "as_text": 4}', type=Shared) == Shared(1)
    assert (Shared.bare, Shared.whole, Shared.as_text) == (5, 6, 7)
    assert boltjson.loads('{"x": 1}', type=LooksLikeOthers) == LooksLikeOthers(1)
    assert boltjson.loads('{"x": 1, "_fields": 2}', type=LooksLikeOthers) == LooksLikeOthers(1, 2)
    assert boltjson.loads('{"x": 1, "bare": 2}', type=MadeInAnotherWay) == MadeInAnotherWay(x=1, y=5, z=[6])
    assert boltjson.loads('{"x": 1, "z": [2]}', type=MadeInAnotherWay, repair=True) == MadeInAnotherWay(x=1, y=5, z=[2])
    with pytest.raises(boltjson.ValidationError, match="x is missing"):
        boltjson.loads('{"y": 1}', type=MadeInAnotherWay)
    other = dataclasses.make_dataclass("Other", [("x", int), ("u", int | None)])
    for kind in MadeInAnotherWay | other, other | MadeInAnotherWay:
        # It has defaults, so nothing is missing for it.
        assert boltjson.loads('{"x": 1}', type=kind) == MadeInAnotherWay(x=1)
        assert boltjson.loads('{"x": "1"}', type=kind, repair=True) == MadeInAnotherWay(x=1)
        assert boltjson.loads('{"x": "1", "u": null}', type=kind, repair=True) == other(1, None)
    with pytest.raises(TypeError, match="cannot read the type OwnTuple"):
        boltjson.loads("[1]", type=OwnTuple)


def test_final_members():
    kind = dataclasses.make_dataclass("Kept", [("a", typing.Final[int]), ("b", typing.Final[list[int]], dataclasses.field(default_factory=list))])
    assert boltjson.loads('{"a": 5, "b": [1]}', type=kind) == kind(5, [1])
    assert boltjson.loads('{"a": "5"}', type=kind, repair=True) == kind(5, [])
    with pytest.raises(boltjson.ValidationError, match="a should be an int, but"):
        boltjson.loads('{"a": "5"}', type=kind)


def test_an_init_that_only_looks_like_a_usual_one():
    """The members of a frozen dataclass are put into the object without its `__init__`, but only if that would do the same."""
    class Double:
        def __init__(self, a: int, b: int):
            self.__setattr__("a", b)
            self.__setattr__("b", a)

        def __setattr__(self, name, value):
            super().__setattr__(name, value * 2)

    found = boltjson.loads('{"a": 1, "b": 2}', type=Double)
    assert (found.a, found.b) == (4, 2)

    @dataclasses.dataclass(frozen=True)
    class Made:
        a: int
        b: list = dataclasses.field(init=False, default_factory=list)

    found = boltjson.loads('[{"a": 1}, {"a": 2}]', type=list[Made])
    assert found == [Made(1), Made(2)] and found[0].b == [] and found[0].b is not found[1].b


def test_only_a_dict_inside_tells_which_class_it_is():
    """Any object fits a TypedDict that needs nothing, but the right one is the one that knows its members."""
    first, second = newer.TypedDict("First", {"a": int}, total=False), newer.TypedDict("Second", {"b": int}, total=False)
    one, two = dataclasses.make_dataclass("One", [("x", first)]), dataclasses.make_dataclass("Two", [("x", second)])
    lists = dataclasses.make_dataclass("Ones", [("x", list[first])]), dataclasses.make_dataclass("Twos", [("x", list[second])])
    for repair in False, True:
        for kinds in (one, two), (two, one):
            for name, right in ("a", one), ("b", two):
                assert boltjson.loads(f'{{"x": {{"{name}": 1}}}}', type=typing.Union[kinds], repair=repair) == right({name: 1})
        for kinds in lists, lists[::-1]:
            for name, right in zip("ab", lists):
                assert boltjson.loads(f'{{"x": [{{}}, {{"{name}": 1}}]}}', type=typing.Union[kinds], repair=repair) == right([{}, {name: 1}])
