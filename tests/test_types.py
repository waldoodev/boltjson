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
import itertools
import re
import sys
import threading
import time
import typing
import uuid
import weakref

import pytest

import boltjson
from things import difference, newer, outcome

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
    ('{"5": 1, "1.5": 2}', dict[float, int], {5.0: 1, 1.5: 2}), ('{"true": 1}', dict[bool, int], {True: 1}),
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
    assert error.value.msg == 'size should be one of 38, 45, "S", "L", but this is 39'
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


@pytest.mark.parametrize("name", ["list", "dict", "set", "tuple", "Sequence", "Set", "Mapping", "deque", "OrderedDict", "date", "UUID", "Decimal"])
def test_classes_with_the_name_of_something_else(name):
    kind = dataclasses.make_dataclass(name, [("a", int)])
    assert boltjson.loads('{"a": 1}', type=kind) == kind(1)
    assert boltjson.loads('[{"a": "1"}]', type=list[kind], repair=True) == [kind(1)]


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


def test_numbers_that_are_too_large():
    """This is valid JSON, but there is no such float."""
    for kind in (float, User | float, typing.Any, dict[str, typing.Any], list[float], User):
        for text in ("1e400", "[-1e400]", '{"a": 1e400}', '{"id": 1, "name": "Ann", "x": 1e400}'):
            plain, typed = outcome(boltjson.loads, text), outcome(boltjson.loads, text, type=kind)
            assert "ValidationError" in str(typed) or typed == plain, (kind, text)
    assert boltjson.loads("[1e400, 5]", type=list[decimal.Decimal]) == [decimal.Decimal("1e400"), 5]
    # This is too large for all of them, and infinity would be wrong.
    for kind in (float, decimal.Decimal, float | decimal.Decimal, float | None):
        with pytest.raises(boltjson.JSONDecodeError):
            boltjson.loads("1e1000000000000000000", type=kind)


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
    assert time.perf_counter() - start < 5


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
