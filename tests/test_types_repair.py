"""`loads(text, type=..., repair=True)`: answers of language models, whose values are often written in another way than the
type says. What fits already stays as it is, and nothing is ever left out to make something fit."""
import collections
import dataclasses
import datetime
import decimal
import enum
import itertools
import json
import locale
import random
import re
import time
import typing
import uuid

import pytest

import boltjson
import test_types
from test_types import FINE, WRONG, Box, Cat, Circle, Color, Dog, Leaf, Level, Movie, Picky, Point, Rate, Relaxed, Square, User, WithDate, WithId, a_class
from things import PATIENCE, ROUNDS, SEED, difference, newer


class Mood(enum.Enum):
    GOOD = "good"
    NOT_SO_GOOD = "not so good"
    UNKNOWN = "?"


class Size(enum.Enum):
    SMALL = "S"
    LARGE = "L"
    S = "XS"  # The value of the first one is the name of this one.


@dataclasses.dataclass
class Item:
    item_name: str
    price: float
    count: int = 1
    tags: list[str] = dataclasses.field(default_factory=list)


@dataclasses.dataclass
class Order:
    order_id: int
    items: list[Item]
    is_paid: bool
    note: str | None
    mood: Mood = Mood.GOOD


@dataclasses.dataclass
class Tree:
    x: int
    kids: "list[Tree]"


class Person(newer.TypedDict):
    first_name: str
    age: newer.NotRequired[int]
    city: str | None


Ages = typing.Literal["<18", "18-30", ">30"]
Words = typing.Literal["C++", "Java", "in progress", "e-mail", "gpt-4", "v1.2", "-5%", ".5%", "A*", "don't", "=", "Q&A", "café"]


class Language(enum.Enum):
    C = "c"
    CPP = "C++"
    CSHARP = "C#"
    V1_2 = "v1.2"


class Whole(int):
    """Somebody's own kind of number."""


class Share(float):
    """The same for floats."""


@dataclasses.dataclass
class Ring:
    radius: float
    width: float


class Deep:
    """`Deep[kind]` is a list in 39 other lists."""

    def __class_getitem__(cls, kind):
        for _ in range(40):
            kind = list[kind]
        return kind


@dataclasses.dataclass
class Whatever:
    anything: typing.Any
    size: int = 0


ID = "12345678-1234-5678-1234-567812345678"
WORKS = [
    # Numbers in quotes, and the other way round
    ('"5"', int, 5), ('" +5 "', int, 5), ("5.0", int, 5), ('"5.0"', int, 5), ("5e2", int, 500), ("[5]", int, 5), ('"12345678901234567890123"', int, 12345678901234567890123),
    ('"3.14"', float, 3.14), ('" 1e3"', float, 1000.0), ('".5"', float, 0.5), ("5", str, "5"), ("1.10", str, "1.10"), ("1e400", str, "1e400"),
    ("123456789012345678901234567890", str, "123456789012345678901234567890"), ("true", str, "true"), ('["a"]', str, "a"), ('" 1.10 "', decimal.Decimal, decimal.Decimal("1.10")),
    ('"1e400"', decimal.Decimal, decimal.Decimal("1e400")), ('"9007199254740992.0"', int, 2**53), ("-9007199254740992.0", int, -2**53), ('"5.0"', Whole, Whole(5)), ("5e0", Whole, Whole(5)),
    ('"1.5"', Share, Share(1.5)), ('" 2"', Share, Share(2)),
    # Yes and no
    ("1", bool, True), ("0", bool, False), ("1.0", bool, True), ('"Yes"', bool, True), ('" no "', bool, False), ('"TRUE"', bool, True), ('"off"', bool, False), ('"1"', bool, True),
    ('"y"', bool, True), ('"T"', bool, True), ('"on"', bool, True), ('"n"', bool, False), ('"F"', bool, False), ('"0"', bool, False),
    # Nothing
    ('"nil"', int | None, None), ('"undefined"', int | None, None), ('"N/A"', int | None, None), ('""', int | None, None), ('"None"', User | None, None), ('" null "', type(None), None), ("null", list[int], []), ("null", dict[str, int], {}),
    ("null", set[int], set()), ("null", list[int] | None, None), ('"none"', str | None, "none"),
    # One of a few values
    ('"Good"', Mood, Mood.GOOD), ('"NOT_SO_GOOD"', Mood, Mood.NOT_SO_GOOD), ('"not-so-good"', Mood, Mood.NOT_SO_GOOD), ('"unknown"', Mood, Mood.UNKNOWN), ('"high"', Level, Level.HIGH),
    ('"2"', Level, Level.HIGH), ("2.0", Level, Level.HIGH), ('"s"', Size, Size.SMALL), ('"small"', Size, Size.SMALL), ('"xs"', Size, Size.S), ('"1"', typing.Literal[1, 2], 1),
    ("1", typing.Literal["1", "2"], "1"), ('"B"', typing.Literal["a", "b"], "b"), ('"TRUE"', typing.Literal[True, "maybe"], True), ("2", typing.Literal["2.0", "x"], "2.0"),
    ('"< 18"', Ages, "<18"), ('" 18 – 30 "', Ages, "18-30"), ('"18_30"', Ages, "18-30"), ('"c++"', Words, "C++"), ('"C ++"', Words, "C++"), ('"**Java**"', Words, "Java"), ('"`java`."', Words, "Java"),
    ('"In-Progress…"', Words, "in progress"), ('"IN_PROGRESS"', Words, "in progress"), ('"(In progress!)"', Words, "in progress"), ('"* In progress"', Words, "in progress"), ('"Email"', Words, "e-mail"),
    ('"GPT 4"', Words, "gpt-4"), ('"V 1.2"', Words, "v1.2"), ('"−5 %"', Words, "-5%"), ('"(- 5%)"', Words, "-5%"), ('".5 %"', Words, ".5%"), ('"a*"', Words, "A*"), ('"Don’t"', Words, "don't"),
    ('" = "', Words, "="), ('"q & a"', Words, "Q&A"), ('"CAFE\\u0301"', Words, "café"), ('"C"', Language, Language.C), ('"c#"', Language, Language.CSHARP), ('"cpp"', Language, Language.CPP),
    ('"v1_2"', Language, Language.V1_2),
    # All digits of a number count, and it can be a text on one side, but not on both.
    ('"9007199254740993"', typing.Literal[9007199254740993, 9007199254740992], 9007199254740993), ("9007199254740993", typing.Literal["9007199254740992", "9007199254740993"], "9007199254740993"),
    ("3.11", typing.Literal["3.10", "3.11"], "3.11"), ("3.10", typing.Literal["3.10", "3.11"], "3.10"), ("7", typing.Literal["007", "008"], "007"), ("1.0", typing.Literal["1", "x"], "1"),
    ('" 5 "', typing.Literal[5, 6], 5), ('"5e0"', typing.Literal[5, 6], 5), ('"Low"', Rate, Rate.LOW), ('"0.50"', Rate, Rate.LOW), ('"2"', Rate, Rate.TWO), ('"1e0"', Level, Level.LOW),
    ('"Red"', Color | None, Color.RED), ('"Red"', Color | str, "Red"), ("true", typing.Literal["True", "x"], "True"), ("false", typing.Literal["yes", "false"], "false"),
    # Dates and times
    ('"2026/12/24"', datetime.date, datetime.date(2026, 12, 24)), ('"December 24, 2026"', datetime.date, datetime.date(2026, 12, 24)), ('"24 Dec 2026"', datetime.date, datetime.date(2026, 12, 24)),
    ('"2026-12-24T00:00:00Z"', datetime.date, datetime.date(2026, 12, 24)), ('"2026-12-24"', datetime.datetime, datetime.datetime(2026, 12, 24)),
    ('"10:30"', datetime.time, datetime.time(10, 30)), ('"3:30 PM"', datetime.time, datetime.time(15, 30)),
    ('"Dec 24, 2026"', datetime.date, datetime.date(2026, 12, 24)), ('"24 December 2026"', datetime.date, datetime.date(2026, 12, 24)), ('" 24 Dec 2026 "', datetime.datetime, datetime.datetime(2026, 12, 24)),
    ('"9:05"', datetime.time, datetime.time(9, 5)), ('"9:05:07"', datetime.time, datetime.time(9, 5, 7)), ('"3:30:15 pm"', datetime.time, datetime.time(15, 30, 15)), ('"3 PM"', datetime.time, datetime.time(15)),
    ('"Sept. 5th, 2026"', datetime.date, datetime.date(2026, 9, 5)), ('"1st may 2026"', datetime.date, datetime.date(2026, 5, 1)), ('"2026-1-5"', datetime.date, datetime.date(2026, 1, 5)),
    ('"12:30 a.m."', datetime.time, datetime.time(0, 30)), ('"12pm"', datetime.time, datetime.time(12)),
    (f'"{{{ID}}}"', uuid.UUID, uuid.UUID(ID)), (f'"urn:uuid:{ID}"', uuid.UUID, uuid.UUID(ID)),
    # One value where a list should be, and a list with one value
    ('"python"', list[str], ["python"]), ("5", list[int], [5]), ('"5"', list[int], [5]), ('"a"', set[str], {"a"}), ('"1"', tuple[int, ...], (1,)), ('"1"', collections.deque[int], collections.deque([1])),
    ('{"a": 1}', list[dict], [{"a": 1}]), ('[{"a": "1"}]', dict[str, int], {"a": 1}), ('{"x": 1}', list[Point], [Point(1)]), ('{"a": 5}', list[dict[str, int]], [{"a": 5}]),
    ("5", list[int | None], [5]), ('"red"', list[Color], [Color.RED]), ('["1", 2.0]', Point, Point(1, 2)), ('["1", "2"]', tuple[int, str], (1, "2")), ("[[5]]", int, 5), ("true", list[bool], [True]),
    ('{"a": "1"}', dict[str, int] | list[dict[str, int]], {"a": 1}), ('{"a": "5"}', list[typing.OrderedDict[str, int]], [collections.OrderedDict(a=5)]),
    # Something around it that nobody has asked for
    ('{"numbers": [1, "2"]}', list[int], [1, 2]), ('{"r": [{"a": 1}]}', list[dict], [{"a": 1}]), ('{"item": {"Item Name": "x", "price": 2}}', Item, Item("x", 2.0)),
    ('{"items": [{"item_name": "x", "price": 2}, {"item_name": "y", "price": "3"}]}', list[Item], [Item("x", 2.0), Item("y", 3.0)]),
    ('{"result": {"order": {"item": {"item_name": "x", "price": 2}}}}', Item, Item("x", 2.0)), ('[{"item_name": "x", "price": 2}]', Item, Item("x", 2.0)),
    ('{"pet": {"kind": "cat", "lives": 9}}', Cat | Dog, Cat("cat", 9)),
    # JSON in strings
    ('"[1, 2]"', list[int], [1, 2]), ('"{\\"a\\": 1}"', dict[str, int], {"a": 1}), ('"{\\"x\\": \\"1\\"}"', Point, Point(1)), ('"{x: 1,}"', Point, Point(1)), ('"[draft] text"', list[str], ["[draft] text"]), ('"{draft} text"', list[str], ["{draft} text"]),
    ('"[5]"', str, "[5]"), ('{"numbers": "[1, 2]"}', list[int], [1, 2]), ('{"item": "{\\"item_name\\": \\"x\\", \\"price\\": 2}"}', Item, Item("x", 2.0)),
    # Names in another style, and members that are missing or null
    ('{"itemName": "x", "Price": 2, "count": null, "tags": "new"}', Item, Item("x", 2.0, 1, ["new"])), ('{"ITEM-NAME": "x", "price": "2.50", "tags": null}', Item, Item("x", 2.5)),
    ('{"itemName": "wrong", "item_name": "x", "price": 1}', Item, Item("x", 1.0)), ('{"item_name": "x", "itemName": "wrong", "price": 1}', Item, Item("x", 1.0)),
    ('{"itemName": "wrong", "ItemName": "x", "price": 1}', Item, Item("x", 1.0)), ('{"itemName": "wrong", "item_name": "x", "ITEM_NAME": "wrong", "Price": 1}', Item, Item("x", 1.0)),
    ('{"firstName": "wrong", "FirstName": "Ann"}', Person, {"first_name": "Ann", "city": None}), ('{"firstName": "wrong", "first_name": "Ann", "FirstName": "wrong"}', Person, {"first_name": "Ann", "city": None}),
    ('{"firstName": "Ann", "age": null}', Person, {"first_name": "Ann", "city": None}), ('{"first_name": "Ann", "age": "5", "city": "Gdynia"}', Person, {"first_name": "Ann", "age": 5, "city": "Gdynia"}),
    ('{"X": "1", "Y": null}', Point, Point(1)), ('{"x": 1, "kids": {"x": "2", "kids": null}}', Tree, Tree(1, [Tree(2, [])])), ('{"Inside": "5"}', Box[int], Box(5)),
    # Which class it is
    ('{"kind": "Dog", "age": "3"}', Cat | Dog, Dog("dog", 3)), ('{"Kind": "PUPPY", "age": 3}', Cat | Dog, Dog("puppy", 3)), ('{"age": 1, "friends": {"kind": "cat"}, "kind": "dog"}', Cat | Dog, Dog("dog", 1, [Cat("cat")])),
    ('[{"kind": "Dog", "age": "3"}, {"kind": "cat", "lives": 9.0}]', list[Cat | Dog], [Dog("dog", 3), Cat("cat", 9)]), ('{"Radius": "1"}', Circle | Square, Circle(1.0)), ('{"Radius": "1"}', Ring | Circle, Circle(1.0)), ('{"Radius": "1", "width": 2}', Circle | Ring, Ring(1.0, 2.0)),
    ('{"side": "1", "Color": 5}', Circle | Square, Square(1.0, "5")), ('{"title": "Up", "year": "2009"}', Circle | Movie, {"title": "Up", "year": 2009}),
    ('{"radius": "wide"}', Circle | dict[str, str], {"radius": "wide"}), ('{"radius": "1"}', Circle | dict[str, int], Circle(1.0)),
    # More than one kind of value
    ("1e400", float | str, "1e400"), ("[1e400, 1.5]", list[float | str], ["1e400", 1.5]), ("[1e400, 1]", list, ["1e400", 1]), ('{"a": 1e400}', dict[str, typing.Any], {"a": "1e400"}),
    ('"5"', int | list[int], 5), ("5.5", int | str, "5.5"), ('"5"', float | None, 5.0), ('"5.5"', int | float, 5.5), ('"yes"', bool | None, True), ("[1]", int | None, 1), ('"x"', int | list[str], ["x"]),
    # Broken JSON as well
    ('Sure! ```json\n{"orderId": "7", "items": {"itemName": "a", "price": 1,}, "isPaid": "yes", mood: "Not so good"}\n``` Anything else?', Order,
     Order(7, [Item("a", 1.0)], True, None, Mood.NOT_SO_GOOD)),
    ('{"order_id": 7, "items": "[{\\"item_name\\": \\"a\\", \\"price\\": 1}]", "is_paid": 1}', Order, Order(7, [Item("a", 1.0)], True, None)),
    ("{'x': 1, 'kids': [{'x': 2, 'kids': [", Tree, Tree(1, [Tree(2, [])])), ("[1, 2, 3", list[int], [1, 2, 3]), ('{"x": 0x10}', dict[str, int], {"x": 16}), ("[1e400]", list[decimal.Decimal], [decimal.Decimal("1e400")]),
    # Only the answer, and no JSON at all
    ('Here it is:\n```json\n"Good"\n```\nAnything else?', Mood, Mood.GOOD), ('The answer:\n```json\n"42"\n```\nIt is 6 * 7.', int, 42), ("Sure!\n```\nTrue\n```", bool, True),
    ("Good.", Mood, Mood.GOOD), ("not so good", Mood, Mood.NOT_SO_GOOD), ("no idea", str, "no idea"), (" Yes\n", bool, True), ("December 24, 2026", datetime.date, datetime.date(2026, 12, 24)),
]


@pytest.mark.parametrize("text, kind, value", WORKS)
def test_what_becomes_of_it(text, kind, value):
    for data in [text, text.encode()] * 2:
        assert difference(boltjson.loads(data, type=kind, repair=True), value) is None
    # Without `repair=True`, all of this is an error, or it means what it says.
    try:
        assert type(boltjson.loads(text, type=kind)) is type(value)
    except boltjson.JSONDecodeError:
        pass


STAYS_WRONG = [
    # The text, the type, what is wrong, and the path to it
    ("5.5", int, "the document should be an int, but this is 5.5", ()), ('"five"', int, 'the document should be an int, but this is "five"', ()),
    ('"9007199254740994.0"', int, 'the document should be an int, but this is "9007199254740994.0"', ()), ('"five"', Whole, 'the document should be an int, but this is "five"', ()),
    ('"25:99"', datetime.time, 'the document should be a time, but this is "25:99"', ()), ('"!!"', Mood, 'the document should be one of "good", "not so good", "?", but this is "!!"', ()),
    *((f'"{text}"', Ages, f'the document should be one of "<18", "18-30", ">30", but this is "{text}"', ()) for text in ["18+", "18", ">=30", "1830", "18-30-40", "=<18"]),
    *((f'"{text}"', Words, 'the document should be one of ' + ", ".join(f'"{word}"' for word in typing.get_args(Words)[:12]) + f', ..., but this is "{text}"', ())
      for text in ["C", "C#", "v12", "v1,2", "5%", "+5%", "0.5%", "A", "!=", "==", "QA", "!Java", "Java*", "gpt-4.1"]),
    ('"C+"', Language, 'the document should be one of "c", "C++", "C#", "v1.2", but this is "C+"', ()),
    # Texts that look like a number: another version, another code, and numbers that would be the same as a float
    ('"3.1"', typing.Literal["3.10", "3.11"], 'the document should be one of "3.10", "3.11", but this is "3.1"', ()), ('"7"', typing.Literal["007", "008"], 'the document should be one of "007", "008", but this is "7"', ()),
    ('"12345678901234567891"', typing.Literal["12345678901234567890"], 'the document should be "12345678901234567890", but this is "12345678901234567891"', ()),
    ("12345678901234567891", typing.Literal["12345678901234567890"], 'the document should be "12345678901234567890", but this is 12345678901234567891', ()),
    ('"9007199254740993"', typing.Literal[9007199254740992], 'the document should be 9007199254740992, but this is "9007199254740993"', ()),
    ("9007199254740993", typing.Literal["9007199254740992"], 'the document should be "9007199254740992", but this is 9007199254740993', ()),
    ("3.1", typing.Literal["3.1", "3.10"], 'the document should be one of "3.1", "3.10", but this is 3.1', ()), ('"1e1000000000000000000"', typing.Literal[1, 2], 'the document should be one of 1, 2, but this is "1e1000000000000000000"', ()),
    ('"Feb 30, 2026"', datetime.date, 'the document should be a date, but this is "Feb 30, 2026"', ()), ('"Ma 5, 2026"', datetime.date, 'the document should be a date, but this is "Ma 5, 2026"', ()),
    ('"Octember 5, 2026"', datetime.date, 'the document should be a date, but this is "Octember 5, 2026"', ()), ('"2026-12/24"', datetime.date, 'the document should be a date, but this is "2026-12/24"', ()),
    ('"13:30 PM"', datetime.time, 'the document should be a time, but this is "13:30 PM"', ()), ('"0 AM"', datetime.time, 'the document should be a time, but this is "0 AM"', ()),
    ('"15"', datetime.time, 'the document should be a time, but this is "15"', ()),
    ('"A B"', typing.Literal["a-b", "a_b"], 'the document should be one of "a-b", "a_b", but this is "A B"', ()),
    ('"1,000"', int, 'the document should be an int, but this is "1,000"', ()), ("1e30", int, "the document should be an int, but this is 1e30", ()),
    ("[5, 6]", int, "the document should be an int, but this is a list", ()), ('"$5"', float, 'the document should be a float, but this is "$5"', ()),
    ('"nan"', float, 'the document should be a float, but this is "nan"', ()), ('"1e400"', float, 'the document should be a float, but this is "1e400"', ()),
    ("2", bool, "the document should be a bool, but this is 2", ()), ('"maybe"', bool, 'the document should be a bool, but this is "maybe"', ()),
    ("null", str, "the document should be a str, but this is null", ()), ('{"a": 1}', str, "the document should be a str, but this is an object", ()), ("{}", int, "the document should be an int, but this is an object", ()),
    ('"bad"', Mood, 'the document should be one of "good", "not so good", "?", but this is "bad"', ()), ("3", Level, "the document should be one of 1, 2, but this is 3", ()),
    ('"-1"', typing.Literal[1, 2], 'the document should be one of 1, 2, but this is "-1"', ()), ('"soon"', datetime.date, 'the document should be a date, but this is "soon"', ()),
    ('"2026-12-24T10:00:00"', datetime.date, 'the document should be a date, but this is "2026-12-24T10:00:00"', ()), ('"12/24/2026"', datetime.date, 'the document should be a date, but this is "12/24/2026"', ()),
    ('"x"', uuid.UUID, 'the document should be a UUID, but this is "x"', ()), ('{"a": 1, "b": 2}', list[int], "the document should be a list, but this is an object", ()),
    ('{"a": 1}', list[int], "the document should be a list, but this is an object", ()),
    ('{"item_name": "x"}', Item, "price is missing", ("price",)), ('{"item_name": "x", "price": null}', Item, "price should be a float, but this is null", ("price",)),
    ('{"order_id": 7, "items": [{"item_name": "a", "price": "cheap"}], "is_paid": 1}', Order, 'items[0].price should be a float, but this is "cheap"', ("items", 0, "price")),
    ('{"age": 3}', Cat | Dog, "kind is missing", ("kind",)), ('{"kind": "cow"}', Cat | Dog, 'kind should be one of "cat", "dog", "puppy", but this is "cow"', ("kind",)), ('{"age": 5}', Person, "first_name is missing", ("first_name",)),
    ('[["a", "b"], 5]', list[int], '[0][0] should be an int, but this is "a"', (0, 0)), ("[[1, 2], 5]", list[int], "[0] should be an int, but this is a list", (0,)),
    *((f'"{text}"', decimal.Decimal, f'the document should be a number, but this is "{text}"', ()) for text in ["NaN", "Infinity", "1_000", "1,000"]),
    # The names in a dict could be important, so nothing is taken out of it.
    ('{"result": {"a": 1}}', dict[str, int], "result should be an int, but this is an object", ("result",)), ('{"Size": 5}', Whatever, "anything is missing", ("anything",)),
    ('{"note": "[draft]"}', list[str], "the document should be a list, but this is an object", ()), ('"[5]"', int, 'the document should be an int, but this is "[5]"', ()),
]


@pytest.mark.parametrize("text, kind, message, path", STAYS_WRONG)
def test_what_cannot_be_saved(text, kind, message, path):
    for data in [text, text.encode()] * 2:
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads(data, type=kind, repair=True)
        assert (caught.value.msg, caught.value.path, caught.value.doc) == (message, path, text)


@pytest.mark.parametrize("text, kind, message, path, place", WRONG)
def test_errors_are_right_or_there_are_none(text, kind, message, path, place):
    """Those of the strict mode: now it either works, or there still is a good reason."""
    try:
        boltjson.loads(text, type=kind, repair=True)
    except boltjson.ValidationError as error:
        assert error.path[:len(path)] == path or len(error.path) < len(path)


@pytest.mark.parametrize("text", ["", " \n", "I do not know", "Sorry, but no."])
def test_there_is_no_json_at_all(text):
    for kind in (User, list[str], dict, Cat | Dog):
        with pytest.raises(boltjson.JSONDecodeError, match="there is no JSON in this text") as caught:
            boltjson.loads(text, type=kind, repair=True)
        assert type(caught.value) is boltjson.JSONDecodeError
    for kind in (int, bool, Mood, datetime.date, *([] if text.strip() else [str, str | None])):
        with pytest.raises(boltjson.JSONDecodeError):
            boltjson.loads(text, type=kind, repair=True)


def test_other_errors_end_everything():
    """If the code of a class fails in a way that is not about the value, then nothing else is tried."""
    calls = []

    @dataclasses.dataclass
    class Odd:
        a: int

        def __post_init__(self):
            calls.append(self.a)
            raise [KeyError, MemoryError, ValueError][self.a]

    for number, error in [(0, KeyError), (1, MemoryError), (2, boltjson.ValidationError)]:
        for text in (f'{{"a": {number}}}', f'{{"A": "{number}"}}'):
            calls.clear()
            with pytest.raises(error):
                boltjson.loads(text, type=Odd, repair=True)
            assert calls == [number] or number == 2


def test_values_that_fit_never_change():
    """Something else in the document has to be repaired. This must not make any difference for all of the others."""
    for text, kind, value in FINE:
        for before, after, others, right in [("", ', "5"', (int,), (5,)), ('"5", ', "", (int,), (5,)), ("", ", 1,", (int,), (1,)), ("", ', {"firstName": "Ann"}', (Person,), ({"first_name": "Ann", "city": None},))]:
            order = (kind, *others) if after else (*others, kind)
            result = boltjson.loads(f"[{before}{text}{after}]", type=tuple[order], repair=True)
            assert difference(result, (value, *right) if after else (*right, value)) is None


@dataclasses.dataclass
class Total:
    """Nothing has to be there, so any object would be fine."""
    number: str | None = None
    total: float | None = None


@dataclasses.dataclass(init=False)
class OwnTotal:
    """The same, but only calling the class can make one."""
    number: str | None
    total: float | None

    def __new__(cls, number=None, total=None):
        self = super().__new__(cls)
        self.number, self.total = number, total
        return self

    def __init__(self, number: str | None = None, total: float | None = None):
        pass


class NamedTotal(typing.NamedTuple):
    number: str | None = None
    total: float | None = None


class DictTotal(newer.TypedDict, total=False):
    number: str | None
    total: float | None


@pytest.mark.parametrize("kind", [Total, OwnTotal, NamedTotal, DictTotal])
def test_nothing_in_an_object_is_known(kind):
    """Maybe there is another one in it, and that is the right one."""
    def make(**members):
        return members if kind is DictTotal else kind(**members)

    for text, right in [
        ('{"invoice": {"number": "A1", "total": 5}}', make(number="A1", total=5.0)), ('{"invoice": {"Number": "A1", "total": "5"}}', make(number="A1", total=5.0)),
        ('{"result": {"invoice": {"total": 5}}}', make(total=5.0)), ('{"other": {"x": 5}}', make()), ('{"other": 5}', make()), ("{}", make()), ('{"number": 5}', make(number="5")), ('{"TOTAL": 5}', make(total=5.0)),
    ]:
        # Also after the first ones, when it is known what comes.
        for _ in range(20):
            assert difference(boltjson.loads(text, type=kind, repair=True), right) is None, text
        # Many of them in a row are read in a faster way.
        many = f'[{", ".join(["{}", *[text] * 9, *["{}"] * 3])}]'
        assert difference(boltjson.loads(many, type=list[kind], repair=True), [make(), *[right] * 9, *[make()] * 3]) is None, text
    # Without `repair=True`, members that nobody knows are left out.
    assert boltjson.loads('{"invoice": {"number": "A1"}}', type=kind) == ({} if kind is DictTotal else kind())


def in_places(text, kind, value):
    """The same value alone, and inside of something else."""
    holder = dataclasses.make_dataclass("Holder", [("x", kind), ("n", int, 0)])
    return [(text, kind, value), (f"[{text}, {text}]", list[kind], [value] * 2), (f'{{"k": {text}}}', dict[str, kind], {"k": value}), (f'{{"X": {text}, "n": "5"}}', holder, holder(value, 5)), (f"Sure: {text}", kind, value)]


@pytest.mark.parametrize("kind", [Total, OwnTotal, NamedTotal, DictTotal])
def test_an_object_for_a_list(kind):
    """An object can stand for a list with nothing else in it. But if nothing in it is known, then all of it would be gone."""
    def make(**members):
        return members if kind is DictTotal else kind(**members)

    for text, right in [
        ('{"number": "A1", "total": 5}', [make(number="A1", total=5.0)]), ('{"Total": "5", "zz": 1}', [make(total=5.0)]), ("{}", [make()]), ('{"invoices": [{"total": "5"}, {}]}', [make(total=5.0), make()]), ('{"invoices": []}', []),
    ]:
        for document, whole, value in in_places(text, list[kind], right):
            assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document
    for text in ('{"zz": 1}', '{"invoice": {"total": 5}}', '{"zz": 1, "y": {}}', '{"a": [{}], "b": 1}'):
        for whole, form in ((list[kind], "{}"), (dict[str, list[kind]], '{{"k": {}}}'), (list[kind] | None, "{}"), (list[list[kind]], "[{}]")):
            for _ in range(3):
                with pytest.raises(boltjson.ValidationError, match="should be a list( or null)?, but this is an object"):
                    boltjson.loads(form.format(text), type=whole, repair=True)
    # A dict loses nothing.
    assert boltjson.loads('{"zz": 1}', type=list[kind | dict[str, int]], repair=True) == [{"zz": 1}]


def test_the_only_member_has_a_name_that_is_known():
    """Then the object is for the class that knows it, whatever is in this member."""
    @dataclasses.dataclass
    class User:
        name: str = ""
        user: str | None = None

    for text, right in [('{"person": {"name": "x"}}', User("x")), ('{"person": {"user": "x"}}', User(user="x")), ('{"user": "x"}', User(user="x")), ('{"User": ["x"]}', User(user="x"))]:
        for document, whole, value in in_places(text, User, right):
            assert boltjson.loads(document, type=whole, repair=True) == value, document
    for name in ("user", "User"):
        for whole, form in ((User, "{}"), (list[User], "[{}]"), (list[User], "{}")):
            with pytest.raises(boltjson.ValidationError, match="user should be a str or null, but this is an object|User should be a str or null, but this is an object"):
                boltjson.loads(form.format(f'{{"{name}": {{"name": "x"}}}}'), type=whole, repair=True)


def test_wrapped_and_wrong():
    """The object has nothing for the class, only one with the right names is in it. Without `repair=True`, nobody looks at
    that. But if somebody wants to have it, it must not get lost only because there is something wrong with it."""
    @dataclasses.dataclass
    class Settings:
        is_new: bool = False
        size: int = 5

    for text in ('{"settings": {"size": "large"}}', '{"settings": {"isNew": [1, 2], "size": 7}}'):
        assert boltjson.loads(text, type=Settings) == Settings()
        with pytest.raises(boltjson.ValidationError, match="^settings"):
            boltjson.loads(text, type=Settings, repair=True)
    for text in ('{"settings": {"length": "large"}}', '{"settings": {}}', '{"settings": 5}', "{}"):
        assert boltjson.loads(text, type=Settings) == boltjson.loads(text, type=Settings, repair=True) == Settings()


def test_the_class_that_knows_more():
    @dataclasses.dataclass
    class First:
        text: str = ""
        first_size: int = 0

    @dataclasses.dataclass
    class Second:
        text: str = ""
        second_size: int = 0

    @dataclasses.dataclass
    class Fine:
        status: str
        data: dict

    @dataclasses.dataclass
    class Broken:
        status: str
        data: None
        error: str

    for text, kind, value in [
        # All that `First` knows is exactly right, but it does not know the size. That must not get lost.
        ('{"text": "x", "secondSize": 1}', First | Second, Second("x", 1)), ('{"text": "x", "second_size": "1"}', First | Second, Second("x", 1)), ('{"text": "x", "firstSize": 1}', Second | First, First("x", 1)),
        ('{"text": "x", "second_size": 1}', First | Second, Second("x", 1)), ('{"text": 5, "SecondSize": "1"}', First | Second, Second("5", 1)),
        # Here, the class that knows more is not possible.
        ('{"status": "ok", "data": {"a": 1}, "error": null}', Fine | Broken, Fine("ok", {"a": 1})), ('{"status": "no", "data": null, "error": "x"}', Fine | Broken, Broken("no", None, "x")),
        ('{"Status": "ok", "data": {"a": 1}, "error": null}', Fine | Broken, Fine("ok", {"a": 1})),
    ]:
        for kind, text, value in [(kind, text, value), (list[kind], f"[{text}, {text}]", [value] * 2), (dict[str, kind], f'{{"a": {text}}}', {"a": value})]:
            assert difference(boltjson.loads(text, type=kind, repair=True), value) is None, text


# A kind of dict, an object for it whose values are written in another way, and what becomes of it.
ONLY_A_DICT = [
    (dict[str, int], '{"a": "1", "b": 2}', {"a": 1, "b": 2}), (dict[str, int], '{"a": 1, "b": 2}', {"a": 1, "b": 2}), (dict[int, int], '{"1": "5"}', {1: 5}), (dict[str, list[int]], '{"a": [1, "2"]}', {"a": [1, 2]}),
    (dict[str, datetime.date], '{"a": "December 24, 2026"}', {"a": datetime.date(2026, 12, 24)}), (dict[str, str], '{"a": 5}', {"a": "5"}), (dict[str, str | None], '{"a": null, "b": 5}', {"a": None, "b": "5"}),
    (dict[str, bool], '{"a": "yes", "b": "no"}', {"a": True, "b": False}), (dict[str, Point], '{"a": {"X": "1"}}', {"a": Point(1)}), (dict[str, typing.Any], '{"a": [1, {}]}', {"a": [1, {}]}),
]


@pytest.mark.parametrize("kind, text, value", ONLY_A_DICT, ids=str)
def test_a_class_that_knows_nothing_or_a_dict(kind, text, value):
    """Any object is fine for a class that needs nothing. But it knows nothing of this one, so all of it would be lost, and the dict loses nothing."""
    first = dataclasses.make_dataclass("First", [("title", str, "")])
    second = dataclasses.make_dataclass("Second", [("size", int, 0), ("text", str, "")])
    for union in (first | kind, kind | first, first | second | kind, second | kind | first | None):
        holder = dataclasses.make_dataclass("Holder", [("x", union), ("n", int, 0)])
        for document, whole, right in [
            (text, union, value), (f"[{text}, {text}]", list[union], [value] * 2), (f'{{"k": {text}}}', dict[str, union], {"k": value}), (f'{{"x": {text}, "n": "5"}}', holder, holder(value, 5)),
            (f'{{"X": {text}}}', holder, holder(value)), (f"Sure!\n```json\n{text}\n```", union, value), (text[:-1] + ",}", union, value),
        ]:
            assert difference(boltjson.loads(document, type=whole, repair=True), right) is None, (document, union)
        # What a class knows must not get lost either. And if it cannot be a dict, there is only the class.
        for document, right in [('{"title": "x", "zz": "5"}', first("x")), ('{"Title": "x"}', first("x")), ('{"zz": "?", "title": "5"}', first("5"))]:
            if kind not in (dict[str, str], dict[str, str | None], dict[str, typing.Any]):
                assert boltjson.loads(document, type=union, repair=True) == right, (document, union)
    if kind == dict[str, int]:
        assert boltjson.loads('{"a": "one"}', type=first | kind, repair=True) == boltjson.loads('{"a": "one"}', type=first | kind) == first()


@pytest.mark.parametrize("kind, text, value", ONLY_A_DICT, ids=str)
def test_a_class_without_any_members_or_a_dict(kind, text, value):
    """The same with a class that never knows anything: it would take the object, and nothing would be left of it."""
    second = dataclasses.make_dataclass("Second", [("size", int, 0), ("text", str, "")])
    for nothing in (dataclasses.make_dataclass("Nothing", []), typing.NamedTuple("Nothing", []), newer.TypedDict("Nothing", {})):
        for union in (nothing | kind, kind | nothing, nothing | second | kind, kind | second | nothing | None):
            for document, whole, right in in_places(text, union, value):
                assert difference(boltjson.loads(document, type=whole, repair=True), right) is None, (document, union)
            for repair in (False, True):
                assert type(boltjson.loads("{}", type=union, repair=repair)) in (dict, nothing, second), union


def test_a_class_and_a_dict_that_need_as_many_changes():
    """What the class knows is more than what a dict takes."""
    @dataclasses.dataclass
    class Numbers:
        x: list[int]

    for kind in (Numbers | dict[str, list[int]], dict[str, list[int]] | Numbers):
        for text, right in [('{"x": ["5"]}', Numbers([5])), ('{"x": ["5", 6, "7"]}', Numbers([5, 6, 7])), ('{"y": ["5"]}', {"y": [5]}), ('{"x": ["5"], "y": ["6"]}', Numbers([5]))]:
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document


def test_a_class_or_a_dict_that_need_changes():
    """The one that needs fewer of them is better, and if it is the same, then it is the class. But a dict that does not even take such a value is only there
    if no class fits."""
    numbers, holder, number, easy = a_class("Numbers", x=list[int]), a_class("Holder", x=Point), a_class("Number", x=int), a_class("Easy", other=(int, 0))
    for kinds, text, right in [
        ((numbers, dict[str, list[str]]), '{"x": ["5", "6", 7]}', {"x": ["5", "6", "7"]}), ((numbers, dict[str, list[str]]), '{"x": ["5", 6]}', numbers([5, 6])),
        ((numbers, dict[str, list[str]]), '{"X": ["5", 6]}', {"X": ["5", "6"]}), ((numbers, dict[str, list[str]]), '{"X": [5, 6]}', numbers([5, 6])),
        ((holder, dict[str, Point]), '{"X": {"x": "5"}}', {"X": Point(5)}), ((holder, dict[str, Point]), '{"x": {"x": "5"}}', holder(Point(5))),
        ((number, dict[str, str]), '{"X": 5.0}', number(5)), ((number, dict[str, str]), '{"X": "5", "y": 6}', number(5)),
        # Another class knows nothing of the object. That is no reason for the dict.
        ((easy, numbers, dict[str, list[int]]), '{"x": ["5"]}', numbers([5])), ((easy, numbers, dict[str, list[int]]), '{"X": ["5"]}', {"X": [5]}),
    ]:
        for some in itertools.permutations(kinds):
            kind = typing.Union[some]
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, kind)


def test_leaving_out_a_wrapper_is_a_change():
    """So something else that takes the object as it is needs one change less. The number next to it has to be changed for both of them."""
    user = a_class("User", user_id=int)
    for item, text, other, value in [
        (user, '{"result": {"user_id": 5}}', dict[str, typing.Any], {"result": {"user_id": 5}}), (user, '{"result": {"user_id": 5}}', typing.Any, {"result": {"user_id": 5}}),
        (user | Circle, '{"result": {"user_id": 5}}', dict[str, dict[str, int]], {"result": {"user_id": 5}}), (list[user], '{"result": {"user_id": 5}}', dict[str, dict[str, int]], {"result": {"user_id": 5}}),
        # Here, both need another one, and nobody can see from the outside that a list for an object is one as well.
        (list[user], '{"result": [{"user_id": 5}]}', dict[str, dict[str, int]], {"result": {"user_id": 5}}),
        # A class that needs nothing would be fine with the object around it, but here it has to be a list.
        (list[Inner], '{"result": {"user_id": 5}}', dict[str, dict[str, int]], {"result": {"user_id": 5}}), (list[Inner], '{"result": [{"user_id": 5}]}', dict[str, dict[str, int]], {"result": {"user_id": 5}}),
    ]:
        one, two = a_class("One", x=item, n=int), a_class("Two", x=other, n=int)
        for kind in (one | two, two | one):
            for n in ("7", '"7"'):
                for document, whole, right in in_places(f'{{"x": {text}, "n": {n}}}', kind, two(value, 7)):
                    assert difference(boltjson.loads(document, type=whole, repair=True), right) is None, (document, kind)


def test_what_takes_anything_after_a_class_did_not_fit():
    """It counts as much as the class that the object in it could be for. But if nobody wants that one any more, then another class knows more."""
    pair, half = a_class("Pair", a=str, b=int), a_class("Half", a=str)
    for wanted, fits, value, right in ((bool, int, '"7"', 7), (list[bool], list[int], '["7"]', [7]), (datetime.date, int, '"8"', 8)):
        for anything in (typing.Any, dict[str, typing.Any]):
            one, two, three = a_class("One", m=pair, n=wanted), a_class("Two", m=anything, n=fits), a_class("Three", m=half, n=fits)
            for kinds in itertools.permutations([one, two, three]):
                kind = typing.Union[kinds]
                for text in (f'{{"m": {{"a": "x", "b": 5}}, "n": {value}}}', f'{{"n": {value}, "M": {{"b": 5, "a": "x"}}}}'):
                    for document, whole, result in in_places(text, kind, three(half("x"), right)):
                        assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, (document, kind)


def test_the_member_that_tells_the_class_is_there_twice():
    """The first one says it. So the second one is wrong, with or without `repair=True`."""
    for kind in (Cat | Dog, Dog | Cat):
        for text in ('{"kind": "cat", "kind": "dog", "lives": 7}', '{"kind": "cat", "lives": 7, "kind": "dog"}'):
            for repair in (False, True):
                with pytest.raises(boltjson.ValidationError, match='kind should be "cat", but this is "dog"') as caught:
                    boltjson.loads(text, type=kind, repair=repair)
                assert caught.value.path == ("kind",) and caught.value.pos == text.index('"dog"'), text
        assert boltjson.loads('{"kind": "cat", "kind": "cat", "lives": "7"}', type=kind, repair=True) == Cat("cat", 7)


def test_a_name_like_the_one_that_tells_the_class():
    """If an object fits as it is, it stays what it is. A name in another style is only a name in a dict then."""
    for text, value in [('{"Kind": "cat", "lives": 7}', {"Kind": "cat", "lives": 7}), ('{"Kind": "cat"}', {"Kind": "cat"}), ('{"kind": "cat", "lives": 7}', Cat("cat", 7)), ('{"kind": "cat", "lives": "7"}', Cat("cat", 7))]:
        for kind in (Cat | Dog | dict[str, object], dict[str, object] | Dog | Cat):
            assert difference(boltjson.loads(text, type=kind, repair=True), value) is None, text
            assert difference(boltjson.loads(f"[{text}, ]", type=list[kind], repair=True), [value]) is None, text
    # But there is no number in this one.
    assert boltjson.loads('{"Kind": "cat", "lives": "7"}', type=Cat | Dog | dict[str, int], repair=True) == Cat("cat", 7)


def test_a_name_like_the_one_that_tells_the_class_and_nothing_is_needed():
    """The class would be fine with nothing at all. But then `Kind` would be gone, and nothing says that it is one of its members. So it is a dict."""
    one, two = a_class("One", kind=(typing.Literal["one"], "one"), x=(int, 0)), a_class("Two", kind=(typing.Literal["two"], "two"), y=(int, 0))
    for kinds in itertools.permutations([one, two, dict[str, typing.Any]]):
        kind = typing.Union[kinds]
        for value in ({"Kind": "one"}, {"Kind": "two"}, {"Kind": "three"}, {"KIND": "one", "z": 5}):
            for repair in (False, True):
                assert difference(boltjson.loads(json.dumps(value), type=kind, repair=repair), value) is None, (value, kind)
                assert difference(boltjson.loads(json.dumps([value]), type=list[kind], repair=repair), [value]) is None, (value, kind)


def test_an_object_in_a_list_or_in_an_object():
    """Only one of these brackets can be left out: for a single object in a list with nothing else in it. What is in an object with another name is not for `x`."""
    point = a_class("Point", a=int)
    first, second = a_class("First", x=a_class("Around", c=point)), a_class("Second", x=a_class("Easy", a=(int, 0), b=(int, 0)))
    for some in ([first, second], [second, first]):
        kind = typing.Union[tuple(some)]
        assert boltjson.loads('{"x": {"c": [{"a": 1, "b": 1}]}}', type=kind, repair=True).x.c == point(1), kind
        assert boltjson.loads('{"x": {"c": {"a": 1, "b": 1}}}', type=kind, repair=True).x.c == point(1), kind


def test_the_class_is_told_and_there_is_also_a_dict():
    """An object that says `cat` is a cat or an error, also if a dict would take it. The dict is for all others. If that is written in another style, it says nothing
    without `repair=True`. So if the dict takes it as it is, then it also stays that with it."""
    anything, numbers = dict[str, object], dict[str, int]
    for text, other, *rights in [
        # The text, the type of the dict, and what becomes of it without and with `repair=True`. A string means that this member is wrong.
        ('{"kind": "cat", "lives": 7}', anything, Cat("cat", 7), Cat("cat", 7)), ('{"kind": "cat", "lives": "7"}', anything, "lives", Cat("cat", 7)), ('{"kind": "cat", "lives": "x"}', anything, "lives", "lives"),
        ('{"kind": "cat"}', anything, Cat("cat"), Cat("cat")), ('{"lives": 7}', anything, dict, dict), ('{"lives": "7"}', anything, dict, dict), ("{}", anything, dict, dict), ('{"kind": null}', anything, dict, dict), ('{"kind": 5}', anything, dict, dict),
        ('{"kind": "bird", "lives": "7"}', anything, dict, dict), ('{"kind": "Cat", "lives": 7}', anything, dict, dict), ('{"Kind": "cat", "lives": 7}', anything, dict, dict), ('{"kind": "Cat", "lives": "7"}', anything, dict, dict),
        ('{"kind": "cat", "lives": 7}', numbers, Cat("cat", 7), Cat("cat", 7)), ('{"kind": "cat", "lives": "7"}', numbers, "lives", Cat("cat", 7)), ('{"kind": "cat"}', numbers, Cat("cat"), Cat("cat")), ('{"lives": 7}', numbers, dict, dict),
        ('{"lives": "7"}', numbers, "lives", {"lives": 7}), ('{"kind": 5, "lives": 7}', numbers, dict, dict), ('{"kind": null, "lives": 7}', numbers, "kind", "kind"), ('{"kind": "bird", "lives": 7}', numbers, "kind", "kind"),
        ('{"kind": "Cat", "lives": 7}', numbers, "kind", Cat("cat", 7)), ('{"Kind": "cat", "lives": "7"}', numbers, "Kind", Cat("cat", 7)), ("{}", numbers, dict, dict),
    ]:
        right, repaired = (json.loads(text) if right is dict else right for right in rights)
        for kinds in itertools.permutations([Cat, Dog, other]):
            kind = typing.Union[kinds]
            if isinstance(right, str):
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(text, type=kind)
                assert caught.value.path == (right,), text
            else:
                assert difference(boltjson.loads(text, type=kind), right) is None, text
            for document, whole, value in in_places(text, kind, repaired):
                if isinstance(repaired, str):
                    with pytest.raises(boltjson.ValidationError) as caught:
                        boltjson.loads(document, type=whole, repair=True)
                    assert caught.value.path[-1] == repaired, document
                else:
                    assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document


def test_a_dict_that_nobody_has_to_change():
    """`Needs` knows more of the names, but only with changes. `Other` knows one of them, and then its value is for somebody else. In the dict, nothing gets lost."""
    small, large = a_class("Small", b=int), a_class("Large", b=int, more=str)
    needs, other = a_class("Needs", c=str, x=(small | None, None)), a_class("Other", x=(large | None, None), c=(str, ""))
    for value in {"C": "x", "x": {"b": 99}}, {"C": "x", "x": {}}, {"C": "x", "x": {"b": "z"}}:
        for kinds in itertools.permutations([needs, other, dict[str, typing.Any]]):
            kind = typing.Union[kinds]
            for repair in (False, True):
                assert difference(boltjson.loads(json.dumps(value), type=kind, repair=repair), value) is None, (value, kind)
                assert difference(boltjson.loads(json.dumps([{"zz": {}}, value]), type=list[kind], repair=repair), [{"zz": {}}, value]) is None, (value, kind)


def test_what_a_union_inside_of_a_union_became():
    """The dict inside has everything, so nothing is lost for the class around it, although others know the names in there."""
    inner = a_class("Inner", c=(int, 0))
    one, two = a_class("One", x=(inner | dict[str, typing.Any], None)), a_class("Two", x=(dict[str, typing.Any], None), d=(int, 0))
    first, second = a_class("First", y=one | two), a_class("Second", y=a_class("Three", x=a_class("Four", a=(int, 0), b=(int, 0), c=(int, 0))))
    third = a_class("Third", y=typing.Any)
    for inside in {"a": 61, "c": "8"}, {"c": "8", "B": 32}, {"a": "61", "c": "8", "B": 32}:
        text = json.dumps({"y": {"x": inside}})
        for kind in first | second, second | first, first | second | third, first | second | dict[str, int]:
            for repair in (False, True):
                assert difference(boltjson.loads(text, type=kind, repair=repair), first(one(inside))) is None, (text, kind)


def test_a_list_stays_a_list_if_somebody_takes_it():
    """The list could stand for the only object in it, but there is a class that takes it as it is."""
    anything, dicts = a_class("Anything", d=(typing.Any, None), c=(int, 0)), a_class("Dicts", d=(dict[str, dict[str, typing.Any]] | None, None), c=(int, 0))
    for kind in anything | dicts, dicts | anything:
        for name, (more, count) in itertools.product(("d", "D"), [("", 0), (', "c": "5"', 5), (', "c": 5', 5)]):
            for value, right in [([{"zz": {}}], anything), ({"zz": {}}, dicts), (5, anything), ({"zz": {"a": 1}}, dicts)]:
                text = f'{{"{name}": {json.dumps(value)}{more}}}'
                assert difference(boltjson.loads(text, type=kind, repair=True), right(value, count)) is None, (text, kind)


def test_another_class_is_only_better_if_something_gets_lost():
    """One class fits, and another one knows more of the names, but it only fits with changes. As long as nothing of the object gets lost, it stays what it is."""
    person, name = a_class("Person", name=str, age=int), a_class("Name", name=str)
    people, names = a_class("People", items=list[person], title=(str, "")), a_class("Names", items=list[name], title=(str, ""))
    anything, some = a_class("Anything", items=list[typing.Any], title=(str, "")), a_class("Some", items=list[dict[str, str]])
    several = a_class("Several", items=list[name | dict[str, object]])
    typed = newer.TypedDict("Typed", {"items": newer.NotRequired[typing.Any]})
    persons = [("x", "5"), ("y", 6)]
    text = json.dumps({"items": [{"name": name, "age": age} for name, age in persons]})
    as_it_is, right = json.loads(text), people([person(name, int(age)) for name, age in persons])
    for first, value in [
        (anything, anything(as_it_is["items"])), (typed, as_it_is), (names, right), (several, right), (dict[str, object], as_it_is), (a_class("Holder", items=(list[name] | dict[str, int] | None, None)), right),
        (a_class("Holder", items=(list[dict[str, str | int]] | None, None)), None), (some, right),
    ]:
        for kinds in ([first, people], [people, first], [first, people, name]):
            kind = typing.Union[tuple(kinds)]
            one = first(as_it_is["items"]) if value is None else value
            for document, whole, result in in_places(text, kind, one):
                assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, (document, whole)
            if one is not right:
                assert difference(boltjson.loads(text, type=kind), one) is None
    # Here, the dict is the only one that nothing has to be changed for.
    row = typing.NamedTuple("Row", [("y", bool), ("kind", list[str])])
    others = [newer.TypedDict("Cats", {"kind": typing.Literal["cat"]}), newer.TypedDict("Dogs", {"kind": typing.Literal["dog"]}), dict[str, typing.Any]]
    first, second = a_class("First", data=typing.Union[a_class("Nothing"), row]), newer.TypedDict("Second", {"data": typing.Union[tuple(others)]})
    for text in ('{"data": {"y": "yes", "kind": [5]}}', '{"data": {"y": "yes", "kind": ["a"]}}', '{"data": {"y": true, "kind": [5]}}'):
        for document, whole, result in in_places(text, typing.Union[first, second], json.loads(text)):
            assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, document
    # The same if it is about the members of the object itself.
    more, less = a_class("More", a=int, b=int), a_class("Less", a=int)
    for text, right in [('{"a": 1, "b": "2"}', more(1, 2)), ('{"a": 1, "c": "2"}', less(1)), ('{"a": 1, "B": 2}', more(1, 2)), ('{"a": 1}', less(1))]:
        for document, whole, result in in_places(text, less | more, right):
            assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, document


class Shade(enum.Enum):
    RED = "red"
    DARK = "dark blue"
    CRIMSON = "red"  # Another name for the first one.
    NAVY = "dark blue"


@dataclasses.dataclass
class WithShade:
    shade: Shade
    size: int = 0


@dataclasses.dataclass
class WithLevel:
    shade: Level
    size: int = 0


def test_two_names_for_the_value_that_tells_the_class():
    """These names are for the same value, so there is no doubt about what is meant."""
    for text, value in [("red", Shade.RED), ("Red.", Shade.RED), ("RED", Shade.RED), ("crimson", Shade.RED), ("Crimson", Shade.RED), ("Dark Blue", Shade.DARK), ("dark_blue", Shade.DARK), ("DARK", Shade.DARK), ("navy", Shade.DARK),
                        ("Low", Level.LOW), ("1", Level.LOW), ("HIGH.", Level.HIGH)]:
        right = (WithShade if type(value) is Shade else WithLevel)(value, 5)
        for kind in (WithShade | WithLevel, WithLevel | WithShade, WithShade | WithLevel | dict[str, int], type(right)):
            for name in ("shade", "Shade"):
                document = json.dumps({name: text, "size": "5"})
                assert difference(boltjson.loads(document, type=kind, repair=True), right) is None, (document, kind)
                assert difference(boltjson.loads(json.dumps([document]), type=list[kind], repair=True), [right]) is None, (document, kind)
    for text in ("green", "", "dark", "blue", "3"):
        if text != "dark":  # That is a name.
            with pytest.raises(boltjson.ValidationError, match="shade should be one of .*, but this is"):
                boltjson.loads(json.dumps({"shade": text}), type=WithShade | WithLevel, repair=True)


def test_values_that_tell_the_class_in_a_list():
    """If a list has only one value in it, it can stand for this value. That is also true for the one that says which class this is."""
    def one(name, *values):
        return dataclasses.make_dataclass(name, [("kind", typing.Literal[values]), ("size", int, 0)])

    first, second, third = one("First", "a", None), one("Second", "null", 5), one("Third", "none", True, 1.5)
    for text, value in [("null", first(None)), ('"a"', first("a")), ('"null"', second("null")), ("5", second(5)), ('"none"', third("none")), ("true", third(True)), ("1.5", third(1.5))]:
        for kind in (first | second | third, third | second | first, type(value)):
            for form in ("{}", "[{}]", "[ [{}] ]"):
                document = f'{{"kind": {form.format(text)}, "size": "7"}}'
                assert difference(boltjson.loads(document, type=kind, repair=True), type(value)(value.kind, 7)) is None, (document, kind)
    for text, kind in [("[null]", second | third), ('["a", "a"]', first | second), ("[[]]", first | second), ("[{}]", first | second), ("[6]", first | second)]:
        with pytest.raises(boltjson.ValidationError, match="kind should be one of"):
            boltjson.loads(f'{{"kind": {text}}}', type=kind, repair=True)


@pytest.mark.parametrize("before", [0, 1, 2, 3, 4, 5, 9, 30])
def test_null_after_many_other_values(before):
    """Objects that look like the ones before them are read in a faster way. There, null has to become the default as well."""
    @dataclasses.dataclass
    class Usual:
        x: int
        size: int = 7
        tags: list[str] = dataclasses.field(default_factory=lambda: ["none"])

    @dataclasses.dataclass(frozen=True, slots=True)
    class Frozen:
        x: int
        size: int = 7
        tags: list[str] = dataclasses.field(default_factory=lambda: ["none"])

    class Tuple(typing.NamedTuple):
        x: int
        size: int = 7
        tags: tuple[str, ...] = ("none",)

    class Dict(newer.TypedDict):
        x: int
        size: newer.NotRequired[int]
        tags: newer.NotRequired[list[str]]

    for kind in Usual, Frozen, Tuple, Dict:
        for after in 1, 2, 5:
            many = [{"x": i % 3, "size": i % 2, "tags": ["a", "b"][i % 2:]} for i in range(before)] + [{"x": 1, "size": None, "tags": None}] * after + [{"x": 2, "size": 5, "tags": None}, {"x": "3"}]
            right = [kind(**{**one, "tags": tuple(one["tags"]) if kind is Tuple else one["tags"]}) for one in many[:before]] + [kind(x=1)] * after + [kind(x=2, size=5), kind(x=3)]
            assert difference(boltjson.loads(json.dumps(many), type=list[kind], repair=True), right) is None


def test_dates_do_not_depend_on_the_language_of_the_computer():
    old, count = locale.setlocale(locale.LC_TIME), 0
    try:
        for name in "pl_PL.UTF-8", "de_DE.UTF-8", "fr_FR.UTF-8":
            try:
                locale.setlocale(locale.LC_TIME, name)
            except locale.Error:
                continue  # This one is not installed.
            count += 1
            assert boltjson.loads('"December 24, 2026"', type=datetime.date, repair=True) == datetime.date(2026, 12, 24)
            assert boltjson.loads('"3:30 PM"', type=datetime.time, repair=True) == datetime.time(15, 30)
    finally:
        locale.setlocale(locale.LC_TIME, old)
    if not count:
        pytest.skip("no other languages")


def test_names_that_are_nearly_the_same():
    @dataclasses.dataclass
    class Both:
        a_b: int = 0
        aB: int = 0
        c: int = 0

    # Nobody can tell which one of them is meant, so this is an unknown name.
    assert boltjson.loads('{"a_b": 1, "aB": 2, "a-b": 3, "C": "4"}', type=Both, repair=True) == Both(1, 2, 4)
    assert boltjson.loads('{"a-b": 3, "c": 4}', type=Both, repair=True) == Both(c=4)
    # Only its style is another one, but the values fit. Without `repair=True`, this is an unknown name.
    assert boltjson.loads('{"C": 4}', type=Both, repair=True) == Both(c=4)
    assert boltjson.loads('{"C": 4}', type=Both) == Both()


class WithInit:
    def __init__(self, user_id: int, name: str = "x"):
        self.values = user_id, name

    def __repr__(self):
        return f"WithInit{self.values}"


@dataclasses.dataclass
class WithName:
    user_id: int
    name: str = "x"


@dataclasses.dataclass
class Tagged:
    kind: typing.Literal["a"]
    user_id: int = 0


@dataclasses.dataclass
class AlsoTagged:
    kind: typing.Literal["b"]
    user_id: str = ""


class NamedWithName(typing.NamedTuple):
    user_id: int
    name: str = "x"


@pytest.mark.parametrize("kind", [WithName, WithInit, NamedWithName, newer.TypedDict("Kind", {"user_id": int}), WithName | Circle, Circle | WithInit, WithName | dict[str, typing.Any]], ids=str)
def test_the_right_name_is_there_as_well(kind):
    """Then it counts, and the others are like any other name that nobody knows, whatever comes with them."""
    count = 0
    for others in [{"userId": "abc"}, {"userId": None}, {"userId": 7}, {"userId": [{"userId": 1}]}, {"UserId": 7, "userId": {"a": 1}}, {"USER-ID": "x", "Name": 6, "name": "y"}]:
        for order in itertools.permutations([("user_id", 5), *others.items()]):
            one = "{" + ", ".join(f"{json.dumps(name)}: {json.dumps(value)}" for name, value in order) + "}"
            # Those before and after it have no such names, or only such names.
            other = '{"user_id": 1, "name": "z"}'
            for text, whole in [(one, kind), (f"[{one}]", list[kind]), (f"[{', '.join([other, one] * 5 + [other])}]", list[kind]), (f'{{"a": {one}}}', dict[str, kind]),
                                ("[" * 40 + one + "]" * 40, Deep[kind])]:
                assert repr(boltjson.loads(text, type=whole, repair=True)) == repr(boltjson.loads(text, type=whole)), text
                count += 1
    assert count == 5 * (4 * 2 + 6 + 24)


def test_a_name_in_another_style_after_others_without_it():
    """What is known about the first objects is not enough to say what a name means in the last one."""
    alike = ['{"userId": 1, "name": "a"}'] * 12
    for last, value in [('{"userId": "abc", "user_id": 5}', WithName(5)), ('{"userId": "7"}', WithName(7)), ('{"userId": 1, "name": "a", "user_id": 2}', WithName(2, "a")),
                        ('{"\\u0075serId": "abc", "\\u0075ser_id": 5}', WithName(5)), ('{"\\u0075serId": 6}', WithName(6))]:
        assert boltjson.loads(f"[{', '.join([*alike, last, last])}]", type=list[WithName], repair=True) == [WithName(1, "a")] * 12 + [value] * 2
        both = ['{"userId": "x", "user_id": 1}'] * 12
        assert boltjson.loads(f"[{', '.join([*both, last, last])}]", type=list[WithName], repair=True) == [WithName(1)] * 12 + [value] * 2


@pytest.mark.parametrize("text, value", [
    ('{"kind": "a", "user_id": 5, "Kind": "b"}', Tagged("a", 5)), ('{"Kind": "b", "kind": "a", "user_id": 5}', Tagged("a", 5)), ('{"Kind": "huh", "kind": "a"}', Tagged("a")),
    ('{"Kind": "b", "user_id": 5}', AlsoTagged("b", "5")), ('{"KIND": "a", "Kind": "B", "user_id": 5}', None), ('{"Kind": "a", "KIND": "a", "userId": "5"}', Tagged("a", 5)), ('{"Kind": "huh"}', None),
])
def test_names_that_tell_the_class_in_another_style(text, value):
    if value is None:
        with pytest.raises(boltjson.ValidationError, match="should be"):
            boltjson.loads(text, type=Tagged | AlsoTagged, repair=True)
    else:
        assert boltjson.loads(text, type=Tagged | AlsoTagged, repair=True) == value


# Two types and a value for the second one. With some changes, it would also be one for the first one.
ALIKE = [
    (datetime.date, str, "December 24, 2026"), (datetime.datetime, datetime.date, "2026-12-24"), (list[int], list[str], ["5"]), (list[int], list[float], [5.0]), (list[bool], list[int], [1, 0]),
    (list[typing.Literal["a"]], list[str], ["A"]), (dict[str, int], dict[str, str], {"a": "5"}), (list[int], list[int | None], [None, 1]), (list[datetime.date], list[str], ["2026/12/24"]),
    (list[str], list[typing.Any], [5]), (tuple[int, int], list[str], ["1", "2"]), (list[Point], list[dict[str, str]], [{"X": "5"}]),
]


def in_other_words(text, kind, value):
    """Documents with this one inside. Something else is wrong in each of them."""
    holder = dataclasses.make_dataclass("Holder", [("x", kind), ("n", int)])
    return [
        (f"Here you are:\n```json\n{text}\n```\nAnything else?", kind, value), (text[:-1] + ",}", kind, value), (f'[{text}, "5"]', tuple[kind, int], (value, 5)), (f'{{"x": {text}, "N": 5}}', holder, holder(value, 5)),
        (f'{{"n": "5", "X": {text}}}', holder, holder(value, 5)), (f'{{"result": {text}}}', kind, value), (text, list[kind], [value]), (json.dumps(text), kind, value), (f"[{text}]", kind, value),
        (f"[{', '.join([text] * 40)}, null]", list[kind | None], [value] * 40 + [None]), (f'{{"a b": {text}, "c": {json.dumps(text)}}}', dict[str, kind], {"a b": value, "c": value}),
    ]


@pytest.mark.parametrize("first, second, value", ALIKE, ids=str)
def test_what_is_fine_stays_what_it_is(first, second, value):
    """If values may be changed, both classes could take this object. But one of them can take it as it is."""
    one, other = (dataclasses.make_dataclass(name, [("a", kind), ("b", int, 0)]) for name, kind in (("One", first), ("Other", second)))
    for kind in (one | other, other | one):
        for text in (json.dumps({"a": value}), json.dumps({"b": 7, "a": value})):
            right = boltjson.loads(text, type=kind)
            assert type(right) is other
            for document, whole, result in in_other_words(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, document
    # The same goes for a dict.
    if value != {"a": "5"}:
        text, kind = json.dumps({"a": value}), one | dict[str, second]
        right = boltjson.loads(text, type=kind)
        assert type(right) is dict
        for document, whole, result in in_other_words(text, kind, right):
            if not document.startswith('{"result"'):  # Any name can be in a dict, so this is not something around it.
                assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, document


def test_small_unions_where_everything_is_fine():
    """The smallest forms of some random documents that became something else with `repair=True`."""
    empty, other, some, number = a_class("Empty"), a_class("Other"), a_class("Some", kind=int, a=str), a_class("Number", n=int)
    dog, cat = (a_class(name, name=(int, None), kind=(typing.Literal[name], None)) for name in ("dog", "cat"))
    anything = dict[str, typing.Any]
    for kinds, text in [
        ((a_class("One", x=(typing.Any, None)), a_class("Two", x=(some | anything, None), y=(int, None))), '{"x": {"a": "1", "kind": "5"}}'),
        ((a_class("One", x=(empty | other, None), y=(number, None)), a_class("Two", y=(list[typing.Any], None)), anything), '{"x": {}, "y": {}}'),
        ((a_class("One", b=None, x=(dog | anything, None)), a_class("Two", x=(cat | anything, None))), '{"x": {"kind": 1, "name": 1}}'),
    ]:
        for some in itertools.permutations(kinds):
            kind = typing.Union[some]
            right = boltjson.loads(text, type=kind)
            for document, whole, value in [(text, kind, right), *in_other_words(text, kind, right)]:
                if not document.startswith('{"result"'):
                    assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, some)


@pytest.mark.parametrize("others", [[], ["Other"]], ids=["one class", "two classes"])
def test_a_dict_of_classes_loses_something(others):
    """A dict takes all names. But if its values are classes, then these can leave out something that another class knows."""
    few, many = a_class("Few", n=(int, 0)), a_class("Many", n=(int, 0), m=(int, 0))
    holds, others = a_class("Holds", b=many), [a_class(name, c=int) for name in others]
    for text, right in [
        ('{"b": {"n": 1, "m": "2"}}', holds(many(1, 2))), ('{"b": {"n": 1, "M": 2}}', holds(many(1, 2))), ('{"b": {"m": "2"}}', holds(many(0, 2))), ('{"b": {"n": "1", "m": 2}}', holds(many(1, 2))),
        # Here, nobody can do any better.
        ('{"b": {"n": 1, "m": "two"}}', {"b": few(1)}), ('{"a": {"n": 1, "m": "2"}}', {"a": few(1)}), ('{"b": {"n": 1, "k": "2"}}', holds(many(1, 0))), ('{"b": {}, "a": {"n": 1}}', holds(many(0, 0))),
    ]:
        for some in itertools.permutations([holds, *others, dict[str, few]]):
            kind = typing.Union[some]
            for document, whole, value in [(text, kind, right), *in_other_words(text, kind, right)]:
                if not document.startswith('{"result"'):
                    assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, some)


def test_a_kind_that_only_the_dict_takes():
    """None of the classes is for this kind, so it can only be the dict. If something in there is wrong, it is put right, or the error is about that."""
    cat, dog = a_class("TheCat", kind=typing.Literal["cat"], lives=(int, 9)), a_class("TheDog", kind=typing.Literal["dog"], name=(str, ""))
    easy = a_class("Easy", max_size=int)
    for kinds in itertools.permutations([cat, dog, dict[str, str | easy]]):
        kind = typing.Union[kinds]
        for text, right in [('{"kind": "Fish", "x": {"maxSize": 5}}', {"kind": "Fish", "x": easy(5)}), ('{"x": {"max_size": "5"}, "kind": "bird"}', {"x": easy(5), "kind": "bird"})]:
            with pytest.raises(boltjson.ValidationError):
                boltjson.loads(text, type=kind)
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document
        for wrong in ('{"wrong": 1}', '{"max_size": "five"}'):
            for text in (f'{{"kind": "bird", "x": {wrong}}}', f'{{"x": {wrong}, "kind": "bird"}}'):
                for repair in (False, True):
                    with pytest.raises(boltjson.ValidationError) as caught:
                        boltjson.loads(text, type=kind, repair=repair)
                    assert caught.value.path == ("x", "max_size"), (text, kinds)


def test_names_of_a_dict_that_are_numbers():
    """In JSON, all names are texts. So if the names of a dict should be numbers, a text with a number is exactly right, and that is no change."""
    one, two = (dataclasses.make_dataclass(name, [("names", dict[kind, int]), ("b", int, 0)]) for name, kind in (("One", int), ("Two", str)))
    half, also = (dataclasses.make_dataclass(name, [("names", dict[kind, int]), ("b", int, 0)]) for name, kind in (("Half", float), ("Also", bool)))
    for kinds, text, value in [
        ((one, two), '{"names": {"1": 1, "2": 2}}', one({1: 1, 2: 2})), ((one, two), '{"names": {"1": 1, "x": 2}}', two({"1": 1, "x": 2})), ((one, two), '{"names": {"1.0": 1}}', two({"1.0": 1})),
        ((one, half), '{"names": {"1": 1}}', one({1: 1})), ((one, half), '{"names": {"1": 1, "2.5": 2}}', half({1.0: 1, 2.5: 2})), ((also, two), '{"names": {"true": 1}}', also({True: 1})), ((also, two), '{"names": {"yes": 1}}', two({"yes": 1})),
    ]:
        for kind in (kinds[0] | kinds[1], kinds[1] | kinds[0]):
            assert difference(boltjson.loads(text, type=kind), value) is None
            for document, whole, result in in_other_words(text, kind, value):
                assert difference(boltjson.loads(document, type=whole, repair=True), result) is None, document
    # For numbers, this name would have to be changed.
    assert boltjson.loads('{"names": {"1.0": 1}, "b": "5"}', type=one | two, repair=True) == two({"1.0": 1}, 5)
    assert boltjson.loads('{"names": {"1.0": 1}}', type=one, repair=True) == one({1: 1})
    # It is still no change if there is something else to change, and if the names can be of several kinds.
    for names, text, name in [
        (int, "1", 1), (int | None, "1", 1), (int | float, "1", 1), (int | float, "1.5", 1.5), (float | None, "1", 1.0), (bool | int, "true", True), (bool | int, "1", 1), (typing.Literal[1, "a"], "1", 1),
    ]:
        first = dataclasses.make_dataclass("First", [("names", dict[names, int]), ("b", int)])
        for kind in (first | two, two | first):
            for document, whole, value in in_places(f'{{"names": {{"{text}": 1}}, "b": "5"}}', kind, first({name: 1}, 5)):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, names)


def test_a_class_or_a_list():
    @dataclasses.dataclass
    class Numbers:
        items: list[int]

    for kind in (Numbers | list[int], list[int] | Numbers | None):
        for text, value in [
            ('{"items": [1, 2]}', Numbers([1, 2])), ('{"items": [1, "2"]}', Numbers([1, 2])), ('{"Items": 5}', Numbers([5])), ('{"result": {"items": ["1"]}}', Numbers([1])),
            ('[1, "2"]', [1, 2]), ('"5"', [5]), ('{"items": null, "x": 1}', Numbers([])), ('{"zz": 1}', None), ('{"zz": 1, "y": 2}', None), ("{}", None),
        ]:
            if value is not None:
                assert boltjson.loads(text, type=kind, repair=True) == value, text
                continue
            for repair in (False, True):
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(text, type=kind, repair=repair)
                assert caught.value.msg == "items is missing", text


def test_the_class_inside_that_comes_first_does_not_fit():
    """Then the other ones in there are tried, before the class around it is given up."""
    first, second = dataclasses.make_dataclass("First", [("a", int), ("b", int)]), dataclasses.make_dataclass("Second", [("a", str)])
    both = first | second
    for one, two, text, value in [
        # The number is written as a text, so the first class would need a change. But the text in there is no number at all.
        ([("u", both), ("n", int)], [("u", both), ("n", str)], '{"u": {"a": "x1", "b": 5}, "n": "5"}', lambda one, two: two(second("x1"), "5")),
        ([("u", both), ("n", str)], [("u", second), ("n", int)], '{"u": {"b": "5", "a": "x1"}, "n": "5"}', lambda one, two: one(second("x1"), "5")),
        ([("u", both), ("n", str)], [("u", second), ("n", int)], '{"u": {"b": "5", "a": "7"}, "n": "5"}', lambda one, two: one(first(7, 5), "5")),
        # Something in there would get lost without the change.
        ([("u", second), ("n", int, 0)], [("u", first), ("n", str, "")], '{"u": {"a": 1, "b": 2}, "n": 5}', lambda one, two: two(first(1, 2), "5")),
    ]:
        one, two = dataclasses.make_dataclass("One", one), dataclasses.make_dataclass("Two", two)
        for kind in (one | two, two | one):
            for document, whole, result in in_other_words(text, kind, value(one, two)):
                assert boltjson.loads(document, type=whole, repair=True) == result, document
    # If only one of the names is known, the values can still tell which class it is.
    one = dataclasses.make_dataclass("One", [("user_id", int), ("name", typing.Literal["zz"])])
    two = dataclasses.make_dataclass("Two", [("name", str), ("user_id", int)])
    for text in ('{"userId": 1, "name": "x"}', '{"name": "x", "userId": 1}', '{"userId": "1", "Name": "x"}'):
        for kind in (one | two, two | one):
            assert boltjson.loads(text, type=kind, repair=True) == two("x", 1)


def test_a_class_inside_that_does_not_fit_with_repair():
    """The class around it was only the best one because of that. So the others get another chance."""
    unknown = dataclasses.make_dataclass("Unknown", [])
    item = dataclasses.make_dataclass("Item", [("m", typing.Any, None), ("y", int, 0)])
    leaf = dataclasses.make_dataclass("Leaf", [("y", typing.Any, None)])
    middle = dataclasses.make_dataclass("Middle", [("m", list[leaf], None)])
    pair = dataclasses.make_dataclass("Pair", [("l", tuple[dict[str, unknown], unknown], None)])
    for members, text, right in [
        ([typing.Any, unknown | dict[str, item]], '{"m": {"m": [{"c": 1}, {}], "y": {}}}', 0),
        ([typing.Any, unknown | dict[str, item]], '{"m": {"a": {"y": 5}}}', 1),
        ([list[unknown | dict[str, unknown]], list[middle]], '{"m": [{"x": {}, "m": [{}, {"y": {}}]}, {"z": 1}]}', 1),
        ([list[unknown | dict[str, unknown]], list[middle]], '{"m": [{"m": [{"y": {}}]}, {"z": 1}]}', 1),
        ([typing.Any, list[pair | unknown]], '{"m": [{"l": [{"b": 1}, {}]}, {}]}', 0),
        ([typing.Any, list[pair | unknown]], '{"m": [{"l": [{"b": {}}, {}]}, {}]}', 1),
    ]:
        classes = [dataclasses.make_dataclass(name, [("m", kind)]) for name, kind in zip(("One", "Two"), members)]
        for kind in (classes[0] | classes[1], classes[1] | classes[0]):
            value = boltjson.loads(text, type=kind)
            assert type(value) is classes[right], text
            for document, whole, result in in_places(text, kind, value):
                assert boltjson.loads(document, type=whole, repair=True) == result, document
            # Something else in the document has to be repaired.
            whole = dataclasses.make_dataclass("Whole", [("n", int), ("all", list[kind])])
            assert boltjson.loads(f'{{"n": "5", "all": [{text}, {text}]}}', type=whole, repair=True) == whole(5, [value, value]), text


def test_values_that_nobody_can_repair():
    for text, kind, messages in [
        ('[5, "x"]', int, ["the document should be an int, but this is a list"]), ('{"a": [5, "x"]}', dict[str, int], ["a should be an int, but this is a list"]), ('{"a": [[5, 6]]}', dict[str, int], ["a[0] should be an int, but this is a list"]),
        # The order of the values makes no difference.
        ('{"Kind": "huh"}', Tagged | AlsoTagged, [f'Kind should be one of {values}, but this is "huh"' for values in ('"a", "b"', '"b", "a"')]),
        ('[{"user_id": 5, "KIND": 7}]', list[Tagged | AlsoTagged], [f"[0].KIND should be one of {values}, but this is 7" for values in ('"a", "b"', '"b", "a"')]),
    ]:
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads(text, type=kind, repair=True)
        assert caught.value.msg in messages
    # This is not even JSON, and it would be wrong to say that it is no number.
    for text in ("[" * 3000, '{"a": ' * 3000, "", " \n"):
        for kind in (int, str, Color, list[int]):
            with pytest.raises(boltjson.JSONDecodeError) as caught:
                boltjson.loads(text, type=kind, repair=True)
            assert type(caught.value) is boltjson.JSONDecodeError


def test_text_that_is_no_utf8():
    """With `repair=True`, each byte that is wrong becomes a sign that says so."""
    for text, kind, value in [
        (b'{"user_id": 5, "\xff": 2}', WithName, WithName(5)), (b'{"user_id": 5, "name": "a\xffb"}', WithName, WithName(5, "a\ufffdb")), (b'{"userId": "5", "name": "\xc3\xa9\xff"}', WithName, WithName(5, "\xe9\ufffd")),
        (b'"\xff"', str, "\ufffd"), (b"\xff", str, "\ufffd"), (b'["\xe9", "a"]', list[str], ["\ufffd", "a"]), (b'{"kind": "a", "\xff": "b"}', Tagged | AlsoTagged, Tagged("a")),
    ]:
        with pytest.raises(boltjson.JSONDecodeError, match="the text is not valid UTF-8"):
            boltjson.loads(text, type=kind)
        assert boltjson.loads(text, type=kind, repair=True) == value


class Raises(enum.Enum):
    A = 1

    @classmethod
    def _missing_(cls, value):
        raise (KeyError if value == 5 else ValueError)("nobody knows this")


@pytest.mark.parametrize("holder", [Raises, dataclasses.make_dataclass("Holder", [("x", Raises)]), Raises | None, dataclasses.make_dataclass("Holder", [("x", Raises)]) | WithName], ids=str)
def test_errors_of_an_enum(holder):
    form, get = ("%s", lambda it: it) if holder in (Raises, Raises | None) else ('{"X": %s}', lambda it: it.x)
    for text in ("1", '"1"', "1.0", '"A"', "[1]"):
        assert get(boltjson.loads(form % text, type=holder, repair=True)) is Raises.A, text
    for text in ("5", "5.0"):
        with pytest.raises(KeyError, match="nobody knows this"):
            boltjson.loads(form % text, type=holder, repair=True)
    for text in ("6", '"x"', '"6"', "true and false"[:4] + "x"):
        with pytest.raises(boltjson.ValidationError, match="nobody knows this") as caught:
            boltjson.loads(form % text, type=holder, repair=True)
        assert type(caught.value.__cause__) is ValueError


@pytest.mark.parametrize("around, forms", [
    (lambda kind: list[kind], ["[{0}]", '{{"items": [{0}]}}', "{0}"]), (lambda kind: kind, ["{0}", '{{"item": {0}}}', "[{0}]"]),
    (lambda kind: dict[str, kind], ['{{"k": {0}}}', '{{"k": {{"item": {0}}}}}', '{{"k": [{0}]}}']),
], ids=["a list", "the member", "a dict"])
def test_what_is_in_a_wrapper_tells_which_class_it_is(around, forms):
    """The same objects as in test_types.py, but there is something around them that nobody asked for."""
    user, admin = dataclasses.make_dataclass("User", [("id", int), ("name", str, "x")]), dataclasses.make_dataclass("Admin", [("id", int), ("rights", list[str])])
    for names in (("One", "Two"), ("Two", "One")):
        users, admins = (dataclasses.make_dataclass(name, [("data", around(kind)), ("last", int, 0)]) for name, kind in zip(names, (user, admin)))
        whatever = dataclasses.make_dataclass("Whatever", [("data", typing.Any)])
        for form, member, kind in itertools.product(forms, ("data", "Data"), (users | admins, admins | users, users | admins | whatever, whatever | admins | users)):
            for inside, right in [('{"id": 1, "name": "y"}', users), ('{"id": "1", "rights": ["a"], "zz": {"a": {"b": 1}}}', admins)]:
                text = f'{{"{member}": {form.format(inside)}, "last": 5}}'
                assert type(boltjson.loads(text, type=kind, repair=True)) is right, text


def test_an_error_that_is_not_about_the_value():
    """It comes from somebody's own function, so it ends everything. Nothing else is tried after it, even if that would work."""
    class Kind(enum.Enum):
        RED = "red"
        ONE = 1

        @classmethod
        def _missing_(cls, value):
            if value in ("Red", "1"):
                raise KeyError(value)

    for kind, document in [(Kind, '"Red"'), (list[Kind], '["red", "Red"]'), (list[Kind], '"Red"'), (dict[Kind, int], '{"Red": 5}'), (dict[Kind, int], '{"1": 5}')]:
        for repair in (False, True):
            if repair or document != '"Red"' or kind is Kind:
                with pytest.raises(KeyError, match="Red|1"):
                    boltjson.loads(document, type=kind, repair=repair)
    assert boltjson.loads('["RED", "1.0"]', type=list[Kind], repair=True) == [Kind.RED, Kind.ONE]


def test_the_error_is_about_the_closest_type():
    """The number has a point, so it is none for the class. Then the text is what is wrong, because the dict could take all the rest."""
    whole = a_class("Whole", x=int)
    for number in ("1.5", "15e-1", "15E-1"):
        for document in (f'{{"kind": "move", "x": {number}}}', f'{{"x": {number}, "kind": "move"}}'):
            for kind in (whole | dict[str, float], dict[str, float] | whole):
                with pytest.raises(boltjson.ValidationError, match='^kind should be a float, but this is "move"'):
                    boltjson.loads(document, type=kind)
    with pytest.raises(boltjson.ValidationError, match='^x should be an int, but this is "a"'):
        boltjson.loads('{"x": "a"}', type=whole)


def test_an_object_with_two_members_is_no_wrapper():
    """The first class knows what is in `w`. But this is not all there is, so it is not what was meant, and the size would get lost."""
    one, two = a_class("One", x=a_class("Point", a=(int, 0), b=(int, 0))), a_class("Two", x=(size := a_class("Size", size=(int, 0))))
    for kinds in (one | two, two | one):
        for text in ('{"x": {"size": "1", "w": {"a": 1, "b": 2}}}', '{"x": {"w": {"a": 1, "b": 2}, "size": "1"}}'):
            for document, whole, value in in_places(text, kinds, two(size(1))):
                assert boltjson.loads(document, type=whole, repair=True) == value, (document, kinds)


@dataclasses.dataclass
class Search:
    query: str
    max_results: int = 10


@dataclasses.dataclass
class Fetch:
    url: str
    with_images: bool = False


@pytest.mark.parametrize("around, form", [(lambda kind: kind, "{}"), (lambda kind: list[kind], '[{{"user_id": 7}}, {}]'), (lambda kind: dict[str, kind], '{{"k": {}}}')], ids=["the member", "a list", "a dict"])
def test_a_class_that_needs_nothing_or_anything(around, form):
    """Such a class would be fine with any object, so something that takes anything is only better if the class knows nothing of it. It
    knows an object that is in another one as well, but that alone is no reason to take something else."""
    one, whatever = dataclasses.make_dataclass("One", [("data", around(Inner))]), dataclasses.make_dataclass("Whatever", [("data", typing.Any)])
    for other in (whatever, dict[str, typing.Any]):
        for kind in (one | other, other | one):
            for inside, number in [('{"user_id": 5}', 5), ('{"user_id": "5"}', 5), ('{"UserId": 5}', 5), ('{"UserId": "5"}', 5), ('{"zz": 5}', 0), ('{"zz": 5, "y": 6}', 0), ('{"zz": {}}', 0), ('{"zz": {"user_id": 5}}', 5), ('{"zz": [{}, {}]}', 0), ("{}", 0)]:
                text = f'{{"data": {form.format(inside)}}}'
                usual, value = (boltjson.loads(text, type=kind, repair=repair) for repair in (False, True))
                if type(usual) is not one:
                    assert difference(value, usual) is None, text
                    continue
                last = value.data[-1] if type(value.data) is list else value.data["k"] if type(value.data) is dict else value.data
                assert type(value) is one and last == Inner(number), text


@pytest.mark.parametrize("has_name", [True, False], ids=["a name", "no name"])
def test_tool_calls(has_name):
    """That is what they look like: the name of a tool, and then an object that is another one for each tool."""
    easy, calm = test_types.Easy, test_types.Calm
    for first, second, arguments, right, number in [
        (Search, Fetch, '{"query": "x", "maxResults": 5}', Search("x", 5), 1), (Fetch, Search, '{"query": "x", "maxResults": "5"}', Search("x", 5), 2), (Search, Fetch, '{"Url": "x", "withImages": "yes"}', Fetch("x", True), 2),
        (easy, calm, '{"maxResults": 5}', easy(5), 1), (easy, calm, '{"withImages": true}', calm(True), 2), (easy, calm, '{"result": {"max_results": 5}}', easy(5), 1), (easy, str, '{"maxResults": 5}', easy(5), 1),
        (list[easy], list[calm], '[{"max_results": 4}, {"maxResults": 5}]', [easy(4), easy(5)], 1), (list[easy], calm, '{"with_images": true, "max_results": 5}', calm(True), 2), (easy | None, calm, "null", None, 1),
        (dict[str, easy], dict[str, calm], '{"a": {"maxResults": 5}}', {"a": easy(5)}, 1), (tuple[int, easy], tuple[int, calm], '[1, {"withImages": 1}]', (1, calm(True)), 2), (easy, dict[str, int], '{"maxResults": 5}', {"maxResults": 5}, 2),
    ]:
        names = [[("name", typing.Literal[name])] if has_name else [] for name in ("first", "second")]
        one, two = dataclasses.make_dataclass("One", [*names[0], ("arguments", first)]), dataclasses.make_dataclass("Two", [*names[1], ("arguments", second)])
        name = '"name": "' + ("first", "second")[number - 1] + '", ' if has_name else ""
        for kind in (one | two, two | one):
            for text in (f'{{{name}"arguments": {arguments}}}', f'{{"arguments": {arguments}, {name}"id": "call_1"}}', f'{{{name}"Arguments": {arguments}}}'):
                for document, whole, get in [
                    (text, kind, lambda it: it), (f"[{text}, {text}]", list[kind], lambda it: it[1]), (f"Sure!\n```json\n{text}\n```", kind, lambda it: it), (text[:-1] + ",}", kind, lambda it: it), (f'{{"result": {text}}}', kind, lambda it: it),
                ]:
                    result = get(boltjson.loads(document, type=whole, repair=True))
                    assert type(result) is (one, two)[number - 1] and difference(result.arguments, right) is None, (document, kind, result)


@dataclasses.dataclass
class Inner:
    user_id: int = 0


@dataclasses.dataclass
class OtherStyle:
    userId: int = 0


@dataclasses.dataclass
class MaybeInner:
    user_id: int | None = 0


@dataclasses.dataclass
class NeedsNote:
    user_id: int
    note: str | None


@dataclasses.dataclass
class Around:
    inner: Inner


@dataclasses.dataclass
class NeedsNothing:
    user_id: int = 0


# Two types and the text of a value. The second type needs fewer changes for it, mostly none at all.
FEWER = [
    (list[int], list[str], '["5"]'), (list[int], list[float], "[5.0]"), (list[bool], list[int], "[1]"), (list[str], list[int], "[1, 2, 3, 4, 5, 6, 7, 8, 9]"), (list[Color], list[str], '["RED"]'),
    (dict[Color, int], dict[str, int], '{"RED": 1}'), (list[list[int]], list[int], "[5]"), (list[int], list[list[int]], "[[5]]"), (list[list[int]], list[list[str]], '["5"]'),
    (list[list[int]], list[str], '["[5]"]'), (list[Inner], list[str], '["{\\"user_id\\": 5}"]'), (list[list[Inner]], list[Inner], '[{"user_id": 5}]'), (list[Inner], list[Around], '[{"inner": {"user_id": 5}}]'),
    (list[list[int]], list[dict[str, list[int]]], '[{"all": [5]}]'), (list[list[NeedsNothing]], list[dict[str, list[NeedsNothing]]], '[{"all": [{"user_id": 5}]}]'),
    (list[Inner], list[dict[str, int]], '[{"other": 5}]'), (list[Inner], list[OtherStyle], '[{"userId": 5}]'),
    (list[NeedsNote], list[Inner], '[{"user_id": 5}]'), (list[Inner], list[MaybeInner], '[{"user_id": null}]'), (list[list[int]], list[list[int] | None], "[null]"),
    (list[dict[str, int]], list[dict[str, int] | None], "[null]"), (list[Tagged | AlsoTagged], list[dict[str, str]], '[{"kind": "A"}]'), (list[datetime.date], list[str], '["May 17, 1994"]'),
    (list[tuple[int, str]], list[tuple[int, int]], "[[5, 6]]"), (list[Inner | OtherStyle], list[Inner | OtherStyle | dict[str, str]], '[{"other": "x"}]'),
]


@pytest.mark.parametrize("inner", [WithName, WithInit, NamedWithName, newer.TypedDict("Kind", {"user_id": int})], ids=lambda kind: kind.__name__)
@pytest.mark.parametrize("first, second, value", FEWER, ids=str)
def test_the_class_that_needs_the_fewest_changes(first, second, value, inner):
    """Something else in the object has to be changed for both classes. The first one has fewer other members, so without counting
    the changes, it would seem to be the better one."""
    one = dataclasses.make_dataclass("One", [("a", first), ("m", inner)])
    two = dataclasses.make_dataclass("Two", [("a", second), ("m", inner), ("more", int, 0)])
    for other in ('{"userId": 5}', '{"user_id": "5"}', '{"result": {"user_id": 5}}'):
        for text in (f'{{"a": {value}, "m": {other}}}', f'{{"m": {other}, "a": {value}}}'):
            assert type(boltjson.loads(text, type=one, repair=True)) is one
            right = boltjson.loads(text, type=two, repair=True)
            for kind in (one | two, two | one):
                for document, whole, result in in_other_words(text, kind, right):
                    assert repr(boltjson.loads(document, type=whole, repair=True)) == repr(result), document


def test_the_last_class_needs_the_fewest_changes():
    """One of them needs more changes than another one before it. But this is not the end: the best one can still come after that."""
    two, three, one = (a_class(name, **{member: int if member in numbers else str for member in "xyz"}) for name, numbers in (("Two", "xy"), ("Three", "xyz"), ("One", "x")))
    for kinds in itertools.permutations([two, three, one]):
        for text in ('{"x": "5", "y": "6", "z": "7"}', '{"z": "7", "x": "5", "y": "6"}'):
            for document, whole, value in in_places(text, typing.Union[kinds], one(5, "6", "7")):
                assert boltjson.loads(document, type=whole, repair=True) == value, (document, kinds)


def test_an_object_for_a_list_is_a_change_for_what_is_around_it():
    """So a class that takes the object as it is needs one change less. That is the same if the object can be for several classes."""
    first, second = a_class("First", p=int), a_class("Second", q=int)
    for item in (first, first | second, first | second | dict[str, int]):
        listed, alone = a_class("Listed", x=list[item], n=int), a_class("Alone", x=item, n=int | bool | None)
        for kind in (listed | alone, alone | listed):
            for text, right in (
                ('{"x": {"p": 1}, "n": "5"}', alone(first(1), 5)), ('{"n": "5", "x": {"p": 1}}', alone(first(1), 5)), ('{"x": [{"p": 1}], "n": "5"}', listed([first(1)], 5)),
            ):
                for document, whole, value in in_places(text, kind, right):
                    assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_a_class_that_was_only_worse_can_still_be_taken():
    """It needs two changes, so the other class is tried as well. That one seems to fit, but it does not."""
    first, second, third = a_class("First", max_size=int, a=int), a_class("Second", max_size=str, a=int), a_class("Third", max_size=str, a=bool)
    one, two = (a_class(name, opts=(inside | None, None), n=(int, 0)) for name, inside in (("One", first | second), ("Two", third)))
    for name, other in itertools.product(("max_size", "maxSize"), ('"n": 1', '"N": "1"')):
        for text in (f'{{"opts": {{"{name}": "x", "a": "5"}}, {other}}}', f'{{{other}, "opts": {{"a": "5", "{name}": "x"}}}}'):
            for kind in (one | two, two | one):
                for document, whole, value in in_places(text, kind, one(second("x", 5), 1)):
                    assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_a_class_inside_fails_and_then_two_are_just_as_good():
    """First, it seems that only the first class knows all of the names. But what knows them does not fit, and then the one with the fewest changes is best."""
    numbers, texts, other = a_class("Numbers", a=int, b=str), a_class("Texts", b=str), a_class("Other", b=str)
    for wanted, fits, value, right in (
        (list[int], list[str], '["7"]', ["7"]), (list[bool], list[int], "[1]", [1]), (list[str], list[int], "[7, 8]", [7, 8]), (list[list[int]], list[int], "[7]", [7]),
        (dict[str, list[int]], dict[str, list[str]], '{"k": ["7"]}', {"k": ["7"]}),
    ):
        one, two = a_class("One", p=numbers | texts, n=wanted), a_class("Two", p=other, n=fits)
        for kind in (one | two, two | one):
            for p in ('{"b": "5", "a": "x"}', '{"a": "x", "b": "5"}'):
                for text in (f'{{"p": {p}, "n": {value}}}', f'{{"n": {value}, "p": {p}}}'):
                    assert boltjson.loads(text, type=kind) == two(other("5"), right), text
                    for document, whole, result in in_places(text, kind, two(other("5"), right)):
                        found = boltjson.loads(document, type=whole, repair=True)
                        assert difference(found, result) is None, document


def test_a_dict_inside_that_takes_the_object_as_it_is():
    """The first class does not fit, but the dict does, and it loses nothing. Next to it, there is a number to put right."""
    first, small = a_class("First", a=int, b=int), a_class("Small", b=str)
    one, two = a_class("One", p=first | dict[str, str], n=int), a_class("Two", p=small, n=str)
    for text in ('{"p": {"b": "5", "a": "x"}, "n": "7"}', '{"n": "7", "p": {"a": "x", "b": "5"}}'):
        for kind in (one | two, two | one):
            for document, whole, value in in_places(text, kind, one({"a": "x", "b": "5"}, 7)):
                assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_a_needed_member_with_its_name_in_another_style():
    """A class that does not need the member is fine without it, so nothing has to be changed for that one. And if both of them need it, then what is changed in it
    counts as well."""
    needs, easy = a_class("Needs", a=int, c=(int, 0)), a_class("NeedsNoneOfIt", a=(int, 0), c=(int, 0))
    numbers, texts = a_class("Numbers", a=int, b=(int, 0)), a_class("Texts", a=str, b=(str, ""))
    for first, second, text, right in [
        (needs, easy, '{"A": 92, "C": 6}', easy(92, 6)), (needs, easy, '{"C": 6, "A": 92}', easy(92, 6)),
        (numbers, texts, '{"A": "5", "B": 5}', texts("5", "5")), (numbers, texts, '{"B": "5", "A": 5}', numbers(5, 5)),
    ]:
        for kind in (first | second, second | first):
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, kind)


def test_changes_that_get_lost_or_that_count_twice():
    """How much is changed in an object also counts for those around it, whatever happens inside of it."""
    day, text, nothing, holder = a_class("Day", a=datetime.date, c=int), a_class("Text", a=str, c=int), a_class("Nothing", z=(int, 0)), {"n": int, "m": int}
    first, other = a_class("First", p=day | text, **holder), a_class("Other", p=nothing, **holder)
    better = a_class("Better", p=text, n=int, m=str)
    # The date in here is none, so the class inside of the first one is another one in the end. But the class around it stays what it is, and it needs three changes.
    one, two, inner = a_class("One", i=first | other, k=int), a_class("Two", i=better, k=int), '{"p": {"a": "2024-13-45", "c": "7"}, "n": "5", "m": "6"}'
    cases = [(one, two, f'{{"i": {inner}, "k": 7}}', two(better(text("2024-13-45", 7), 5, "6"), 7)), (one, two, f'{{"k": "7", "i": {inner}}}', two(better(text("2024-13-45", 7), 5, "6"), 7))]
    # The first class does not fit because of a member that it does not need. For the second one, two changes are needed.
    small, large, better = a_class("Small", n=int, m=int, max_size=(int, 0)), a_class("Large", n=int, m=int, max_size=(str, "")), a_class("Better", n=int, m=str, max_size=(str, ""))
    one, two = a_class("One", item=small | large, k=int), a_class("Two", item=better, k=int)
    for name in ("Item", "item"):
        for inner in ('{"maxSize": "x", "n": "5", "m": "6"}', '{"n": "5", "maxSize": "x", "m": "6"}', '{"n": "5", "m": "6", "maxSize": "x"}'):
            cases.append((one, two, f'{{"{name}": {inner}, "k": 7}}', two(better(5, "6", "x"), 7)))
    # The first class needs two changes before it turns out that it does not fit. They do not count for the second one.
    day, less = a_class("Day", a=int, c=int, b=datetime.date), a_class("Less", a=int, c=int)
    one, two = a_class("One", item=day | less, k=int), a_class("Two", item=day | less, k=str)
    inner = '{"a": "5", "c": "6", "b": "2024-13-45"}'
    cases += [(one, two, f'{{"item": {inner}, "k": 7}}', one(less(5, 6), 7)), (one, two, f'{{"k": 7, "item": {inner}}}', one(less(5, 6), 7)), (one, two, f'{{"item": {inner}, "k": "x7"}}', two(less(5, 6), "x7"))]
    for first, second, text, right in cases:
        for kind in (first | second, second | first):
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, kind)


def test_the_closer_class_if_as_many_changes_are_needed():
    """A value that is none of the known ones does not fit, and neither does a class if one of its members is missing. If both of them need one change, then it is the class
    whose own values all fit, and after that the one with fewer members that are not there."""
    a, letter = int | None, typing.Literal["a"]
    one, two = a_class("One", a=a, x=(str, "")), a_class("Two", x=letter, p=(int, 0), q=(int, 0))
    cases = [(one, two, '{"x": "A"}', one(None, "A")), (one, two, '{"x": "A", "y": 1}', one(None, "A")), (one, two, '{"x": "a"}', two("a"))]
    one, two = a_class("One", a=a, x=(str, ""), b=(int, 0)), a_class("Two", x=letter)
    cases += [(one, two, '{"x": "A"}', two("a")), (one, two, '{"x": "A", "y": 1}', two("a")), (one, two, '{"x": "5"}', one(None, "5"))]
    texts, numbers = a_class("Texts", z=str), a_class("Numbers", z=int)
    for first, second, inner, left, right in [
        (texts, numbers, '{"z": "5"}', texts("5"), numbers(5)), (list[texts], list[numbers], '[{"z": "5"}]', [texts("5")], [numbers(5)]), (list[str], list[int], '["5"]', ["5"], [5]),
    ]:
        for name in ("max_size", "maxSize"):
            one, two = a_class("One", c=first, b=int, max_size=(int, 0)), a_class("Two", c=second, b=str, max_size=(int, 0))
            cases += [(one, two, f'{{"c": {inner}, "b": "6", "{name}": 1}}', two(right, "6", 1)), (one, two, f'{{"{name}": 1, "b": "6", "c": {inner}}}', two(right, "6", 1))]
            cases += [(one, two, f'{{"b": 6, "c": {inner}, "{name}": 1}}', one(left, 6, 1))]
    for first, second, text, right in cases:
        for kind in (first | second, second | first):
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, kind)


def test_a_dict_comes_after_all_classes():
    """The class that knows the most does not fit. Then the one that knows less is next, although a dict would keep all of it."""
    big, small = a_class("Big", a=int, b=datetime.date), a_class("Small", a=int)
    for kinds in itertools.permutations([big, small, dict[str, object]]):
        kind = typing.Union[kinds]
        for text, right in [('{"a": 5, "b": "2024-13-45"}', small(5)), ('{"b": "2024-13-45", "a": 5}', small(5)), ('{"a": "5", "b": "2024-13-45"}', {"a": "5", "b": "2024-13-45"}), ('{"a": 5, "b": "2024-12-24"}', big(5, datetime.date(2024, 12, 24)))]:
            for document, whole, value in in_places(text, kind, right):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, kind)


def test_all_changes_count_if_as_many_are_needed():
    """What is in a member that nobody needs does not have to be changed, because without the member, the class would fit as well. But if that is the same for both
    classes, then the one that leaves more as it is is better."""
    numbers, texts = a_class("Numbers", max_size=str, a=int), a_class("Texts", max_size=str, a=str)
    for first, second, form in ((numbers, texts, "{}"), (numbers | Circle, texts, "{}"), (list[numbers], list[texts], "[{}]"), (dict[str, numbers], dict[str, texts], '{{"k": {}}}')):
        one, two = a_class("One", opts=(first | None, None), n=(int, 0)), a_class("Two", opts=(second | None, None), n=(int, 0))
        for name, size in itertools.product(("Opts", "opts"), ("maxSize", "max_size")):
            for inner, best in ((f'{{"{size}": "x", "a": "5"}}', two), (f'{{"a": 5, "{size}": "x"}}', one)):
                for text in (f'{{"{name}": {form.format(inner)}, "n": 1}}', f'{{"n": "1", "{name}": {form.format(inner)}}}'):
                    right = boltjson.loads(text, type=best, repair=True)
                    for kind in (one | two, two | one):
                        for document, whole, value in in_places(text, kind, right):
                            assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, (document, kind)


def test_a_dict_is_not_better_because_less_is_changed():
    """It takes all names as they are, so it always needs fewer changes than a class. That says nothing."""
    inner, one, two = a_class("Inner", user_id=(int, 0)), a_class("One", user_id=(str, ""), max_size=(str, "")), a_class("Two", user_id=(int, 0), max_size=(int, 0))
    cat, dog = (a_class(name, kind=(typing.Literal[name.lower()], name.lower()), max_lives=(int, 9)) for name in ("Cat", "Dog"))
    known = a_class("Known", max_results=(two | None, None))
    for kind, text, right in [
        # The kind says what it is, and nothing has to be changed for that class.
        (cat | dog | dict[str, inner | str | int], '{"Kind": "cat", "maxLives": 5, "r": {"userId": 5}}', cat("cat", 5)), (dog | cat | dict[str, inner | str | int], '{"r": {"userId": 5}, "MaxLives": 5, "Kind": "cat"}', cat("cat", 5)),
        # But if something has to be, then it can also be a dict.
        (cat | dog | dict[str, inner | str | int], '{"Kind": "cat", "max_lives": "5", "r": {"userId": 5}}', {"Kind": "cat", "max_lives": "5", "r": inner(5)}),
        # Without any changes, this could only be a dict. So it stays one, also if there is more to change in it.
        (known | dict[str, one], '{"maxResults": {"userId": 5, "maxSize": 6}}', {"maxResults": one("5", "6")}), (dict[str, one] | known, '{"maxResults": {"userId": 5}}', {"maxResults": one("5")}),
        (known | dict[str, one], '{"max_results": {"userId": 5, "maxSize": 6}}', known(two(5, 6))),
    ]:
        for document, whole, value in in_places(text, kind, right):
            assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document


def test_a_name_in_another_style_inside_that_does_not_count():
    """Both classes want the same there, but for one of them, the right name is there as well. So it knows nothing of all this."""
    @dataclasses.dataclass
    class Size:
        width: int = 0
        height: int = 0

    first = dataclasses.make_dataclass("First", [("max_size", Size | int | None, None)])
    second = dataclasses.make_dataclass("Second", [("maxSize", Size | int | None, None)])
    for around, form in ((lambda kind: kind, "{}"), (lambda kind: list[kind], "[{}]"), (lambda kind: dict[str, kind], '{{"k": {}}}')):
        one, two = dataclasses.make_dataclass("One", [("m", around(first))]), dataclasses.make_dataclass("Two", [("m", around(second))])
        for width, repair in (("1", False), ("1", True), ('"1"', True)):
            for text in (f'{{"maxSize": {{"width": {width}, "height": 2}}, "max_size": 5}}', f'{{"max_size": 5, "maxSize": {{"width": {width}, "height": 2}}}}'):
                for kind in (first | second, second | first):
                    assert boltjson.loads(text, type=kind, repair=repair) == second(Size(1, 2)), text
                for kind in (one | two, two | one):
                    assert type(boltjson.loads(f'{{"m": {form.format(text)}}}', type=kind, repair=repair)) is two, text


def test_an_object_for_an_empty_list_inside():
    """Nothing is known in there. But this does not mean that it cannot be for the class."""
    row = dataclasses.make_dataclass("Row", [("size", int)])
    small = dataclasses.make_dataclass("Small", [("total", int, 0)])
    for around, empty in ((list, []), (lambda kind: tuple[kind, ...], ()), (set, set())):
        page = dataclasses.make_dataclass("Page", [("rows", around[row] if around in (list, set) else around(row)), ("total", int)])
        for text in ('{"rows": {"items": []}, "total": 1}', '{"Rows": {"items": []}, "total": "1"}', '{"total": 1, "Rows": []}', '{"rows": null, "total": 1}'):
            for kind in (page | small, small | page):
                for document, whole, value in in_places(text, kind, page(empty, 1)):
                    assert boltjson.loads(document, type=whole, repair=True) == value, document
        # Here, it is no such object.
        for text in ('{"rows": {"items": [{}]}, "total": 1}', '{"rows": {"items": [], "more": 1}, "total": 1}', '{"rows": {"items": {}}, "total": 1}'):
            for kind in (page | small, small | page):
                for document, whole, value in in_places(text, kind, small(1)):
                    assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_nobody_knows_if_a_value_can_be_put_right():
    """A list with one thing in it can stand for this thing, and a text for a number. But it is not clear if that is possible
    here. So a class that would need this is no reason to take another one than without `repair=True`."""
    count, empty = dataclasses.make_dataclass("Count", [("b", int, None)]), dataclasses.make_dataclass("Empty", [])
    first = dataclasses.make_dataclass("First", [("c", int, None), ("d", dict[str, count], None)])
    anything = dataclasses.make_dataclass("Anything", [("c", typing.Any, None), ("d", typing.Any, None)])
    numbers = dataclasses.make_dataclass("Numbers", [("d", dict[str, empty | dict[str, int]], None)])
    for more in ("[{}, {}]", "[{}]", "[]", "[1]", '"x"', '"5"', "null", "{}", "true"):
        text = f'{{"d": {{"a": {{"c": 1}}, "k": {{"b": 1, "m": {more}}}}}, "c": 1}}'
        for kinds in itertools.permutations([first, anything, numbers]):
            kind, right = typing.Union[kinds], first(1, {"a": count(None), "k": count(1)})
            assert boltjson.loads(text, type=kind) == right, text
            for document, whole, value in in_places(text, kind, right):
                assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_a_dict_is_only_for_what_no_class_knows():
    """Without `repair=True`, the first class takes this object, so it is not for the dict. With it, the second class knows more."""
    one, two = dataclasses.make_dataclass("One", [("name", str, "")]), dataclasses.make_dataclass("Two", [("max_size", int), ("name", str, "")])
    for kinds in itertools.permutations([one, two, dict[str, typing.Any]]):
        kind = typing.Union[kinds]
        for text in ('{"name": "x", "maxSize": 5}', '{"MaxSize": 5, "name": "x"}'):
            assert boltjson.loads(text, type=kind) == one("x")
            for document, whole, value in in_places(text, kind, two(5, "x")):
                assert boltjson.loads(document, type=whole, repair=True) == value, document
        # Here, no class knows anything of it. And here, the second one could not even take what it knows.
        for text, right in (('{"zz": "x", "Zz": 5}', {"zz": "x", "Zz": 5}), ('{"name": "x", "maxSize": "large"}', one("x"))):
            for document, whole, value in in_places(text, kind, right):
                assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_the_dict_stays_if_the_class_would_need_a_change():
    """The class knows some of it, but not as it is. The dict takes all of it. That is the same if something else has to be changed, even right next to it."""
    row = typing.NamedTuple("Row", [("the_items", bool)])
    one, two = dataclasses.make_dataclass("One", [("c", int), ("l", typing.Any)]), dataclasses.make_dataclass("Two", [("l", tuple[row, row]), ("n", int, 0)])
    for text in ('{"c": "5", "l": [{}, {}]}', '{"c": "5", "l": [{}, 5]}', '{"c": 5.0, "l": [{"the_items": 1}, [true]]}', '{"c": null, "l": 1}', '{"c": "5"}'):
        for kinds in itertools.permutations([one, two, dict[str, typing.Any]]):
            kind = typing.Union[kinds]
            assert difference(boltjson.loads(text, type=kind), json.loads(text)) is None, text
            for document, whole, value in in_places(text, kind, json.loads(text)):
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document
            # Here, the first object is fine, and only the second one has to be changed.
            [fine, other] = boltjson.loads(f'[{text}, {{"C": "5", "l": [], "n": "x"}}]', type=tuple[kind, one], repair=True)
            assert difference(fine, json.loads(text)) is None and other == one(5, [])


def test_other_errors_are_never_hidden():
    """If a name is in another style, everything is read again with `repair=True`. But an error that is not about a value ends everything at once."""
    made = []

    def is_made(self):
        made.append(self.max_size)
        if self.max_size in (1, 2):
            raise [KeyError, KeyboardInterrupt][self.max_size - 1]("this is not about the value")

    stops = dataclasses.make_dataclass("Stops", [("max_size", int, 0)], namespace={"__post_init__": is_made})
    for size, error in ((1, KeyError), (2, KeyboardInterrupt)):
        for kind in (stops | Cat, stops | dict[str, bool], stops | Cat | Dog):
            del made[:]
            with pytest.raises(error, match="this is not about the value"):
                boltjson.loads(f'[{{"maxSize": 5}}, {{"max_size": {size}}}]', type=list[kind], repair=True)
            assert made.count(size) == 1
    assert boltjson.loads('[{"maxSize": 5}, {"max_size": 3}]', type=list[stops | Cat], repair=True) == [stops(5), stops(3)]


def test_what_is_there_in_the_right_way_as_well_can_be_anything():
    """A name in another style does not count then. So its value says nothing about the class, wherever the object is."""
    row = dataclasses.make_dataclass("Row", [("max_size", int), ("name", str, "")])
    page, small = dataclasses.make_dataclass("Page", [("rows", list[row]), ("total", int)]), dataclasses.make_dataclass("Small", [("total", int, 0)])
    for other in ("{}", "[1, 2]", "null", '"x"', '{"a": 1}', "[[]]"):
        # If both are in another style, the last one counts, but the other one has to be right as well.
        for item, right in [
            (f'{{"max_size": 5, "maxSize": {other}}}', page([row(5)], 1)), (f'{{"maxSize": {other}, "max_size": 5}}', page([row(5)], 1)),
            (f'{{"max_size": 5, "MaxSize": {other}, "maxSize": 6}}', page([row(5)], 1)), ('{"MaxSize": 4, "maxSize": "5"}', page([row(5)], 1)),
            (f'{{"MaxSize": {other}, "maxSize": "5"}}', small(1)), (f'{{"maxSize": "5", "MaxSize": {other}}}', small(1)),
        ]:
            for name in ("rows", "Rows"):
                for kind in (page | small, small | page):
                    for document, whole, value in in_places(f'{{"{name}": [{item}], "total": 1}}', kind, right):
                        assert boltjson.loads(document, type=whole, repair=True) == value, document


def test_changes_are_counted_again_for_each_object():
    """All others before and after an object, and those inside of it, make no difference."""
    @dataclasses.dataclass
    class One:
        a: list[int]
        m: Inner
        next: "list[One | Two]"

    @dataclasses.dataclass
    class Two:
        a: list[str]
        m: Inner
        next: "list[One | Two]"
        more: int = 0

    globals().update(One=One, Two=Two)
    rng = random.Random(5)

    def pair(depth, count=None):
        """An object as text and what it is."""
        inside = [pair(depth - 1, count) for _ in range((count or rng.randrange(4)) if depth else 0)]
        kind, value = rng.choice([(One, [5, 6]), (Two, ["5", "6"])])
        members = [f'"a": {json.dumps(value)}', '"m": ' + rng.choice(['{"userId": 7}', '{"user_id": "7"}', '{"user_id": 7}']), f'"next": [{", ".join(text for text, _ in inside)}]']
        rng.shuffle(members)
        return "{" + ", ".join(members) + "}", kind(value, Inner(7), [value for _, value in inside])

    for _ in range(100 * ROUNDS):
        text, value = pair(3)
        for kind in (One | Two, Two | One):
            assert difference(boltjson.loads(text, type=kind, repair=True), value) is None, text
        assert difference(boltjson.loads(f"[{text}, {text}, ]", type=list[One | Two], repair=True), [value, value]) is None, text
    # However deep an object is inside of others, it is only compared once. Otherwise there would be no time for this many.
    for _ in range(10 * ROUNDS):
        text, value = pair(30, 1)
        assert difference(boltjson.loads(text, type=One | Two, repair=True), value) is None, text


def test_something_is_wrong_in_what_is_around_it():
    """The object is read twice, once for each class. Nothing must get lost the second time."""
    one, two = (dataclasses.make_dataclass(name, [("a", kind), ("m", Inner)]) for name, kind in (("One", list[int]), ("Two", list[str])))
    for kind in (one | two, two | one, one, two):
        for value in ("[]", "[5]", '["5"]', '["x"]'):
            for text in (f'{{"a": {value}, "m": {{"more": {{"user_id": "five"}}}}}}', f'{{"m": {{"more": {{"user_id": "five"}}}}, "a": {value}}}'):
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads(text, type=kind, repair=True)


def test_only_what_could_be_better_is_made():
    made = []

    def is_made(self):
        made.append(type(self).__name__)

    kinds = [list[bool], list[str], list[int], list[float], list[typing.Any]]
    all = [dataclasses.make_dataclass(name, [("a", kind), ("m", Inner)], namespace={"__post_init__": is_made}) for name, kind in zip("ABCDE", kinds)]
    kind = typing.Union[tuple(all)]
    assert repr(boltjson.loads('{"a": [1, 0], "m": {"userId": 5}}', type=kind, repair=True)) == "C(a=[1, 0], m=Inner(user_id=5))"
    # At first, it is read as it is, and only then it is clear that something has to be changed. A whole number needs no change to be a float, so the last two are not
    # better, and the third one is known by then.
    assert made[0] == made[-1] == "C" and len(made) - 1 == len(set(made[1:])) and not {"D", "E"} & set(made)
    del made[:]
    assert repr(boltjson.loads('{"a": [1, 0], "m": {"user_id": 5}, }', type=kind, repair=True)) == "C(a=[1, 0], m=Inner(user_id=5))"
    assert made == ["C"]


def test_code_of_the_user_while_classes_are_compared():
    kind = list[Picky | Relaxed]
    fine = [Picky(1), Relaxed(8, []), Relaxed(7, [Picky(1)])]
    del test_types.made[:]
    assert boltjson.loads('[{"a": 1}, {"a": 8, "b": []}, {"a": 7, "b": [{"a": 1}]},]', type=kind, repair=True) == fine
    assert boltjson.loads('[{"a": 1}, {"a": 8, "b": []}, {"a": 7, "b": [{"a": 1}]}, {"A": 1}]', type=kind, repair=True) == [*fine, Picky(1)]
    # If that is no error about a value, it ends everything.
    for text in ('[{"a": -1, "b": []},]', '[{"a": -1, "b": []}, {"A": 1}]'):
        del test_types.made[:]
        with pytest.raises(KeyError, match="this is not about the value"):
            boltjson.loads(text, type=kind, repair=True)
        assert set(test_types.made) == {-1}


def test_comparing_classes_takes_no_time():
    """Each of these objects has all others inside, and none of them is fine as it is."""
    start = time.perf_counter()
    for depth in (10, 33, 1000):
        for last, is_fine in (('"December 24, 2026"', True), ('"2026-12-24"', True), ('"x"', False)):
            text = '{"more": ' * depth + "null" + f', "at": {last}}}' + ', "at": "2026-12-24"}' * (depth - 1)
            for document in (text, text + "]"):
                if is_fine:
                    result = boltjson.loads(document, type=WithDate | WithId, repair=True)
                    for _ in range(depth):
                        assert type(result) is WithDate and result.at == datetime.date(2026, 12, 24)
                        result = result.more
                else:
                    with pytest.raises(boltjson.ValidationError) as caught:
                        boltjson.loads(document, type=WithDate | WithId, repair=True)
                    assert caught.value.path == ("more",) * (depth - 1) + ("at",)
    assert time.perf_counter() - start < 10 * PATIENCE


@dataclasses.dataclass
class HasList:
    v: typing.Any = None
    child: "list[HasList | HasOne]" = dataclasses.field(default_factory=list)


@dataclasses.dataclass
class HasOne:
    v: float = 0
    child: "HasList | HasOne | None" = None


def test_a_tie_is_settled_only_once():
    """The object needs two changes for each of the classes, wherever it is: `HasList` needs a list, and `HasOne` a number."""
    text = '{"child": {"child": {"wX": 5}, "v": ["5"], "z": {}, "W": "5"}, "v": ["5"], "z": {}, "W": "5"}'
    value = HasList(["5"], [HasOne(5.0, HasOne())])
    for form, whole in (("%s", value), ('{"v": 5, "child": %s}', HasOne(5.0, value)), ('{"z": 5, "w_x": 5, "V": 5, "Child": %s}', HasOne(5.0, value))):
        document = form.replace("%s", text)
        assert difference(boltjson.loads(document, type=HasList | HasOne, repair=True), whole) is None, document


@dataclasses.dataclass
class InDict:
    node_id: int
    items: list[int]
    child: "dict[str, InDict | AsItIs | Named | InList]" = None


@dataclasses.dataclass
class AsItIs:
    items: list[int] = dataclasses.field(default_factory=list)
    value: typing.Any = None
    child: "InDict | AsItIs | Named | InList | dict[str, typing.Any] | None" = None


@dataclasses.dataclass
class Named:
    value: str = ""
    child: "InDict | AsItIs | Named | InList | None" = None


@dataclasses.dataclass
class InList:
    value: int = 0
    child: "list[InDict | AsItIs | Named | InList]" = dataclasses.field(default_factory=list)


def test_other_kinds_of_the_same_member_take_no_time():
    """Each class wants something else for `child`, so all that is inside is read again for each of them, at each level."""
    start = time.perf_counter()
    for last in ("null", '{"u": 5}', '{"nodeId": 5, "items": []}', '{"value": "x"}'):
        inside = last
        for depth in range(1, 101):
            text = f'{{"child": {inside}, "items": ["5"]}}'
            if depth in (2, 3, 100):
                result = boltjson.loads(text, type=InDict | AsItIs | Named | InList, repair=True)
                assert type(result) is AsItIs and result.items == [5]
                assert difference(result.child, json.loads(inside)) is None
            inside = text
    assert time.perf_counter() - start < 5 * PATIENCE


def test_many_names_in_another_style_take_no_time():
    """For each of them, it has to be known if the right name is in the same object."""
    @dataclasses.dataclass
    class Node:
        node_id: int = 0
        next_node: "Node | None" = None

    start = time.perf_counter()
    count = 30_000
    assert boltjson.loads("{" + ", ".join(f'"nodeId": {i}' for i in range(count)) + "}", type=Node, repair=True) == Node(count - 1)
    assert boltjson.loads("{" + ", ".join(f'"nodeId": "x{i}", "node_id": {i}' for i in range(count)) + "}", type=Node, repair=True) == Node(count - 1)
    assert boltjson.loads("{" + ", ".join(f'"nextNode": {{"nodeId": {i}}}' for i in range(count)) + "}", type=Node, repair=True) == Node(0, Node(count - 1))
    result = boltjson.loads('{"x": "' + "y" * 1000 + '", "nextNode": ' + ('{"nextNode": ' * 900 + "null" + ', "nodeId": 5}' * 900) + "}", type=Node, repair=True)
    assert result.next_node.next_node.node_id == 5
    assert time.perf_counter() - start < 5 * PATIENCE


@pytest.mark.parametrize("before", [3, 5, 12, 30, 80])
def test_another_value_after_many_that_are_the_same(before):
    """What was the same in all objects so far is remembered. That must not count more than what is written now."""
    rng = random.Random(before)
    for name, note in [("item_name", "note"), ("itemName", "Note"), ("Item-Name", "NOTE")]:
        written, values = [], []
        for i in range(before * 3):
            # At first only one of the members changes, then sometimes also the others.
            others = [rng.choice([default, i]) if i >= before else default for default in (5, 7)]
            written.append(f'{{"{name}": "x{others[0]}", "price": "{i}", "Count": "{others[1]}"}}')
            values.append(Item(f"x{others[0]}", float(i), others[1]))
        text = f"[{', '.join(written)}]"
        assert boltjson.loads(text, type=list[Item], repair=True) == values
        kind = newer.TypedDict("Kind", {"item_name": str, "price": float, "count": int})
        assert boltjson.loads(text, type=list[kind], repair=True) == [{"item_name": item.item_name, "price": item.price, "count": item.count} for item in values]


def test_many_names_in_another_style():
    """The last one counts, but the exact one always wins."""
    count = 130
    kind = dataclasses.make_dataclass("Many", [(f"member_{i}", int) for i in range(count)])
    for style in ('"Member-{0}": 5, "MEMBER_{0}": "{0}"', '"Member-{0}": 5, "member_{0}": {0}, "MEMBER_{0}": 7', '"member_{0}": "{0}", "MEMBER_{0}": 7'):
        text = "{" + ", ".join(style.format(i) for i in range(count)) + "}"
        assert boltjson.loads(text, type=kind, repair=True) == kind(*range(count))


def test_names_that_are_only_signs():
    kind = typing.TypedDict("kind", {"_": int, "__": int, "a": int}, total=False)
    assert boltjson.loads('{"_": 1, "-": 2, "": 3, "A": "4"}', type=kind, repair=True) == {"_": 1, "a": 4}
    kind = typing.TypedDict("kind", {"_": int, "a": int}, total=False)
    assert boltjson.loads('{"-": 2, "": 3, "a": 4}', type=kind, repair=True) == {"a": 4}


def test_no_object_is_used_twice():
    """What always is the same is only made once, but not if it could be changed later."""
    text = f'[{", ".join([json.dumps({"item_name": "x", "price": 1, "tags": json.dumps(["a"])})] * 100)}]'
    items = boltjson.loads(text, type=list[Item], repair=True)
    assert items == [Item("x", 1.0, 1, ["a"])] * 100 and len({id(item.tags) for item in items}) == 100


def test_errors_in_strings_with_json():
    text = json.dumps({"order_id": 1, "items": json.dumps([{"item_name": "a", "price": "cheap"}]), "is_paid": True})
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads(text, type=Order, repair=True)
    assert caught.value.msg == 'items: [0].price should be a float, but this is "cheap"' and caught.value.path == ("items",)
    # It is clear what this should be, so it doesn't become the only item of a list.
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads('"[1, {}]"', type=list[str], repair=True)
    assert caught.value.msg == "the document: [1] should be a str, but this is an object" and caught.value.path == ()


def test_strings_in_strings():
    """This must neither take all of the stack nor all of the time."""
    deep = '{"x": 1, "kids": ' * 300 + "[]" + "}" * 300
    for _ in range(3):
        deep = json.dumps({"x": 1, "kids": deep})
    result, count = boltjson.loads(deep, type=Tree, repair=True), 0
    while result.kids:
        [result], count = result.kids, count + 1
    assert count == 302


def test_types_inside_of_themselves():
    text = '{"left": ' * 200 + '{"Value": "5"}' + "}" * 200
    branch = dataclasses.make_dataclass("branch", [("left", object)])
    branch.__annotations__["left"] = branch | Leaf
    branch.__dataclass_fields__["left"].type = branch | Leaf
    result = boltjson.loads(text, type=branch, repair=True)
    for _ in range(200):
        result = result.left
    assert result == Leaf(5)


def test_words_that_nobody_has_said():
    """Only what somebody has really written down is one of the values."""
    wrong = [
        (typing.Literal["a"], ['"None"', '"none"', '"null"']), (typing.Literal["-", "x"], ['"?"', '"_"', '""', '" "', '"..."']), (typing.Literal["a", ""], ['"?"', '"-"']),
        (typing.Literal[1000, "x"], ['"1_000"', '"1,000"', '"1 000"', '"\uff11000"', '"1e"', '"0x3e8"']), (typing.Literal["inf", 1], ['"Infinity"']),
        (typing.Literal["3.1", 5], ['"3.10"', "3.10001", '"5.1"']), (typing.Literal["a b c", 1], ['"a *b* c d"', '"*a* b"']), (typing.Literal["a*b*c", 1], ['"a c"', '"abc*"', '"abc"']),
        (typing.Literal["say *hi* now", 1], ['"say hi now"'])]
    for kind, texts in wrong:
        for text in texts:
            for whole, document in (kind, text), (list[kind], f"[{text}]"), (typing.TypedDict("Told", {"x": kind}), f'{{"x": {text}}}'):
                with pytest.raises(boltjson.ValidationError):
                    print(kind, text, boltjson.loads(document, type=whole, repair=True))
    right = [
        (typing.Literal["-", "x"], '"-"', "-"), (typing.Literal["a", ""], '""', ""), (typing.Literal[1000, "x"], '"1000.0"', 1000), (typing.Literal[1000, "x"], '"1e3"', 1000),
        (typing.Literal["a b", 1], '"**A b**"', "a b"), (typing.Literal["a*b*c", 1], '"A*b*c"', "a*b*c"), (typing.Literal["None", 1], '"none"', "None")]
    for kind, text, result in right:
        assert boltjson.loads(text, type=kind, repair=True) == result, (kind, text)


def test_texts_for_a_time_that_are_none():
    for text in "abc", "", ":", "7", "25:00", "13 pm", "0 am", "7:5", "7:60", "10:20:61", "7 xm", "10:20 tomorrow":
        with pytest.raises(boltjson.ValidationError):
            print(text, boltjson.loads(json.dumps(text), type=datetime.time, repair=True))
    for text, right in ("7 pm", (19, 0)), ("12 am", (0, 0)), ("12:30 p.m.", (12, 30)), ("07:05", (7, 5)), (" 7:05:09 ", (7, 5, 9)), ("11:59 AM", (11, 59)):
        assert boltjson.loads(json.dumps(text), type=datetime.time, repair=True) == datetime.time(*right), text


@pytest.mark.parametrize("anything", [typing.Any, object, typing.Annotated[object, "for people"], typing.NewType("Whatever", object)], ids=str)
def test_a_member_that_can_be_anything_has_to_be_there(anything):
    """`null` would be fine for it, but nobody has said that."""
    row = dataclasses.make_dataclass("Row", [("a", anything), ("b", int, 0)])
    told = typing.TypedDict("Told", {"a": anything})
    pair = typing.NamedTuple("Pair", [("a", anything)])
    for kind in row, told, pair, list[row], row | None, dict[str, told]:
        for text in "{}", '{"b": "5"}', '[{"b": 5}]', '{"k": {"b": 5}}':
            for repair in False, True:
                if text[0] == "[" and kind is pair:
                    continue  # As a list, it is there.
                try:
                    result = boltjson.loads(text, type=kind, repair=repair)
                except boltjson.ValidationError:
                    continue
                assert result in ({}, ), (kind, text, result)
    for text, right in ('{"a": null}', None), ('{"A": [1]}', [1]), ('{"a": {"b": "5"}, "b": "5"}', {"b": "5"}):
        assert boltjson.loads(text, type=row, repair=True).a == boltjson.loads(text, type=told, repair=True)["a"] == right


@dataclasses.dataclass
class HoldsMany:
    v: bool = False
    child: "dict[str, HoldsMany | HoldsOne]" = None


@dataclasses.dataclass
class HoldsOne:
    v: int = 0
    z: list[int] = None
    child: "HoldsMany | HoldsOne | None" = None


@dataclasses.dataclass
class HoldsAnything:
    v: str = ""
    child: "HoldsAnything | HoldsAnother | HoldsNumber | dict[str, typing.Any] | None" = None


@dataclasses.dataclass
class HoldsAnother:
    v: str = ""
    other: "HoldsAnything | HoldsAnother | HoldsNumber | None" = None


@dataclasses.dataclass
class HoldsNumber:
    v: int = 0
    child: "HoldsAnything | HoldsAnother | HoldsNumber | None" = None
    other: "HoldsAnything | HoldsAnother | HoldsNumber | None" = None


@dataclasses.dataclass
class HoldsText:
    v: str = ""
    child: "HoldsText | HoldsWidth | HoldsList | None" = None


@dataclasses.dataclass
class HoldsWidth:
    w_x: int = 0
    child: "HoldsList | None" = None


@dataclasses.dataclass
class HoldsList:
    v: list[int] = None
    other: "HoldsText | HoldsWidth | HoldsList | None" = None


def in_all_orders(*kinds):
    return [typing.Union[order] for order in itertools.permutations(kinds)]


def test_the_most_is_kept_deep_inside():
    """An empty object loses nothing, so the best place for it is the one where its name is kept."""
    for kind in in_all_orders(HoldsMany, HoldsOne):
        assert boltjson.loads('{"Child": {"child": {"a": {}}}}', type=kind, repair=True) == HoldsOne(child=HoldsMany(child={"a": HoldsMany()}))
        assert boltjson.loads('{"child": {"child": {"a": {}}}, "v": "1"}', type=kind, repair=True) == HoldsOne(1, None, HoldsMany(child={"a": HoldsMany()}))


def test_a_dict_does_not_win_only_because_it_changes_nothing():
    """It takes whatever comes, so it says nothing if fewer names and values are changed in it."""
    right = HoldsAnything(child=HoldsAnything(child=HoldsAnything("1", {"wX": 1})))
    for kind in in_all_orders(HoldsAnything, HoldsAnother, HoldsNumber):
        assert boltjson.loads('{"child": {"child": {"child": {"wX": 1}, "V": 1}}}', type=kind, repair=True) == right


def test_the_name_of_what_is_only_around_a_value_is_no_loss():
    """`HoldsWidth` would also fit, but then its child would lose everything. Only in a dict, `a` could be a name that somebody wants."""
    for kind in in_all_orders(HoldsText, HoldsWidth, HoldsList):
        for text in '{"w_x": 1, "child": {"a": {"wX": 5}}}', '{"w_x": 1, "child": {"a": {"w_x": 5}}}':
            assert boltjson.loads(text, type=kind, repair=True) == HoldsText(child=HoldsWidth(5)), text
        assert boltjson.loads('{"child": {"w_x": 1, "child": {"a": {"wX": 5}}}}', type=kind, repair=True) == HoldsText(child=HoldsText(child=HoldsWidth(5)))


@dataclasses.dataclass
class TakesText:
    v: typing.Any = None
    w: str = ""
    child: "TakesBoth | None" = None


@dataclasses.dataclass
class TakesOther:
    other: "TakesText | TakesOther | TakesBoth | None"
    v: int = 0
    child: "TakesText | TakesOther | TakesBoth | dict[str, typing.Any] | None" = None


@dataclasses.dataclass
class TakesBoth:
    v: float = 0
    w_x: int = 0
    child: "TakesText | TakesOther | TakesBoth | dict[str, typing.Any] | None" = None


def test_a_dict_keeps_at_least_as_much_as_a_class():
    """One `w` gets lost here in any case. But in the dict, everything else stays what it is."""
    inner = {"w": 1, "w_x": None, "child": {"a": {"v": 1}}}
    for kind in in_all_orders(TakesText, TakesOther, TakesBoth):
        for child in inner, [inner]:
            assert boltjson.loads(boltjson.dumps({"W": 1, "child": child}), type=kind, repair=True) == TakesBoth(child=inner), (kind, child)


def test_a_wrapper_next_to_a_dict():
    """`{"result": {...}}` is for the class in there, if the dict of the union cannot take it. Nothing gets lost silently."""
    make = dataclasses.make_dataclass
    one, two = make("One", [("x", int, None), ("s", int, 0)]), make("Two", [("x", int), ("t", int)])
    numbers, texts, nested, anything = dict[str, int], dict[str, str], dict[str, dict[str, int]], dict[str, typing.Any]

    def outcome(kind, value):
        results = []
        for given, take in (value, kind), ([value, value], list[kind]), ({"child": value, "n": "5"}, make("Holds", [("child", kind), ("n", int)])):
            try:
                result = boltjson.loads(boltjson.dumps(given), type=take, repair=True)
                results.append(result[0] if type(result) is list else getattr(result, "child", result))
            except boltjson.ValidationError:
                results.append("an error")
        assert results[1:] == results[:-1], (kind, value)
        return results[0]

    for other in numbers, texts:
        for kind in in_all_orders(one, other):
            for inner in {"x": 1, "s": 5}, {"x": "1", "S": 5}:
                assert outcome(kind, {"result": inner}) == one(1, 5), (kind, inner)
            # It is the same as without the wrapper then, and that can also be a dict.
            for inner in {"x": "a"}, {"x": "a", "s": "b"}, {"x": 1, "s": None}, {"x": 1, "s": [2]}:
                assert outcome(kind, {"result": inner}) == outcome(kind, inner), (kind, inner)
            assert outcome(kind, {"result": 7}) == {"result": 7 if other is numbers else "7"}
        for kind in in_all_orders(two, other):
            assert outcome(kind, {"result": {"x": 1, "t": 2}}) == two(1, 2)
            # The names in a dict are data, and nobody knows these.
            assert outcome(kind, {"result": {"a": 1}}) == "an error"
    for kind in in_all_orders(one, nested):
        # This is a dict already.
        assert outcome(kind, {"result": {"x": 1, "s": 5}}) == {"result": {"x": 1, "s": 5}}
    for kind in in_all_orders(one, anything):
        assert outcome(kind, {"result": {"x": 1, "s": 5}}) == {"result": {"x": 1, "s": 5}}
    with_list = make("WithList", [("x", list[int], None), ("s", int, 0)])
    for kind in in_all_orders(with_list, nested):
        # It could be one, but then something in there does not fit.
        assert outcome(kind, {"result": {"x": [1, 2], "s": 5}}) == with_list([1, 2], 5)


def test_what_was_read_before_does_not_matter():
    """The reader remembers what objects look like and which values are often the same. This is only there to be faster. So the
    result has to be the same as with new classes, that nobody knows anything about."""
    def new_kinds():
        make = dataclasses.make_dataclass
        first, second = make("First", [("p", int, 0), ("q", str, "")]), make("Second", [("p", str, ""), ("q", int, 0)])
        third = make("Third", [("p", int), ("q", int), ("r", bool, False)])
        inner = first | second | third
        one, two = make("One", [("i", inner, None), ("k", int, 0)]), make("Two", [("i", inner, None), ("k", list[int], None), ("m", str, "")])
        kind = one | two | make("Three", [("i", third | None, None), ("k", str, "")])
        return kind, list[kind], make("Whole", [("o", kind, None), ("w", int, 0)]) | make("Other", [("o", kind, None), ("w", str, "")])

    def result_of(kind, value):
        try:
            return repr(boltjson.loads(boltjson.dumps(value), type=kind, repair=True))
        except boltjson.ValidationError:
            return "an error"

    insides = [{"p": 1, "q": q, **r} for q in (1, "1", "x", True) for r in ({}, {"r": "yes"}, {"r": "x"}, {"R": True})]
    others = [{}, {"k": "5"}, {"k": ["5"]}, {"k": "x"}, {"k": 5, "m": 5}, {"K": "5"}]
    values = [value for i, other in itertools.product(insides, others) for value in ({"i": i, **other}, {**other, "i": i})]
    values = [one for value in values for one in ((0, value), (1, [value, value]), (2, {"o": value, "w": "7"}), (2, {"w": "x", "O": value}))]
    results = [result_of(new_kinds()[which], value) for which, value in values]
    known = new_kinds()
    for (which, value), right in zip(values, results):
        assert result_of(known[which], value) == right, value


def test_a_list_with_several_objects_is_not_for_one_of_them():
    """Only a list with one thing in it can stand for that. Here, there are two of them, so the list is what is wanted."""
    make = dataclasses.make_dataclass
    item, value = make("Item", [("a", int, None)]), make("Value", [("a", str, None)])
    anything, items, dicts = make("Anything", [("l", typing.Any, None)]), make("Items", [("l", list[item], None), ("b", str, None)]), make("Dicts", [("l", list[dict[str, value]], None)])
    for kind in in_all_orders(anything, items, dicts):
        for text, right in [
            ('{"b": 1, "l": {"l": [{}, {"a": 1}]}}', items([item(), item(1)], "1")), ('{"b": 1, "l": {"data": [{"a": 1}, {"a": "2"}]}}', items([item(1), item(2)], "1")),
            ('{"b": "1", "L": {"l": [{"a": 1}, {}]}}', items([item(1), item()], "1")),
        ]:
            assert boltjson.loads(text, type=kind, repair=True) == right, (kind, text)
    for kind in anything | items, items | dicts, items:
        assert boltjson.loads('{"b": 1, "l": {"l": [{"a": 1}]}}', type=kind, repair=True) == items([item(1)], "1"), kind


def test_something_around_a_class_or_a_list():
    """It could be around a list or around the class. What is in there tells which one it is."""
    make = dataclasses.make_dataclass
    one, needs, other = make("One", [("a", int, None)]), make("Needs", [("b", int)]), make("Other", [("x", dict[str, int])])
    for inner in one | list[needs], list[needs] | one:
        holder = make("Holder", [("x", inner, None)])
        for kind in holder | other, other | holder, holder:
            for text in '{"x": {"items": {"c": 2, "a": 1}}}', '{"x": {"items": {"a": "1"}}}', '{"X": {"items": {"A": 1}}}':
                assert boltjson.loads(text, type=kind, repair=True) == holder(one(1)), (kind, text)


def test_a_failed_attempt_does_not_count_for_what_is_around_it():
    """`More` comes first because it knows more members, but one of them has a wrong value. So it is not that. Then only the
    changes for `Less` count, and those are the same for both classes around it: the first one stays the best one."""
    make = dataclasses.make_dataclass
    more, less = make("More", [("n_x", int), ("c", int), ("d", int)]), make("Less", [("c", int), ("d", int)])
    members = [("o_x", more | less | None, None)]
    one, two = make("One", [("a", int), ("b", str), *members]), make("Two", [("a", str), ("b", int), *members])
    values = ['{"nX": "x", "c": "5", "d": "5"}', '{"c": "5", "nX": "x", "d": "5"}', '{"c": "5", "d": "5", "nX": "x"}', '{"nX": "x", "c": 5, "d": 5}']
    for value in values:
        for text in f'{{"a": "5", "b": "5", "oX": {value}}}', f'{{"oX": {value}, "a": "5", "b": "5"}}':
            assert boltjson.loads(text, type=one | two, repair=True) == one(5, "5", less(5, 5)), text
            assert boltjson.loads(text, type=two | one, repair=True) == two("5", 5, less(5, 5)), text
            assert boltjson.loads(f"[{text}, {text}]", type=list[two | one], repair=True) == [two("5", 5, less(5, 5))] * 2, text


class Name(str):
    pass


class Meters(float):
    pass


class Count(int):
    pass


def test_values_for_own_kinds_of_texts_and_numbers():
    rows = [
        (str, "true", "true"), (str, "false", "false"), (str, "1.50", "1.50"), (str, "1E2", "1E2"), (Name, "5", Name("5")), (Name, "1.50", Name("1.50")), (Name, '"a"', Name("a")),
        (Meters, "1.5", Meters(1.5)), (Meters, "2", Meters(2)), (Meters, '"1.5"', Meters(1.5)), (Meters, '" 2 "', Meters(2)), (Count, "2.0", Count(2)), (Count, '"2"', Count(2)), (Count, '"2.0"', Count(2))]
    for kind, text, right in rows:
        for whole, document, get in [(kind, text, lambda it: it), (list[kind], f"[{text}]", lambda it: it[0]), (kind | None, text, lambda it: it), (dict[str, kind], f'{{"a": {text}}}', lambda it: it["a"])]:
            result = get(boltjson.loads(document, type=whole, repair=True))
            assert (type(result), result) == (type(right), right), (kind, text)
    for kind, text in (Name, "1"), (Meters, '"1"'), (Count, "2.0"), (Count, '"2"'):
        with pytest.raises(boltjson.ValidationError):
            boltjson.loads(text, type=kind)
    assert type(boltjson.loads("1.5", type=Meters)) is type(boltjson.loads("1", type=Meters)) is Meters


def scramble(value, rng):
    """Writes a value like a careless language model does. What it means stays the same."""
    # Models of pydantic come here as well.
    fields = getattr(value, "__pydantic_fields__", None) or getattr(value, "__dataclass_fields__", None)
    if fields:
        members = [(name, getattr(value, name)) for name in fields]
        rng.shuffle(members)
        parts = []
        for name, inside in members:
            if inside is None and rng.random() < 0.3:
                continue
            if rng.random() < 0.3:
                name = rng.choice([re.sub("_(.)", lambda found: found[1].upper(), name), name.upper(), name.replace("_", "-"), name.replace("_", " ").title()])
            parts.append(f"{json.dumps(name)}: {scramble(inside, rng)}")
        text = f"{{{', '.join(parts)}}}"
        return json.dumps(text) if rng.random() < 0.05 else text
    if isinstance(value, list):
        if len(value) == 1 and rng.random() < 0.3 and not isinstance(value[0], list):
            return scramble(value[0], rng)
        return f"[{', '.join(scramble(one, rng) for one in value)}]"
    if value is None:
        return rng.choice(["null", '"null"', '"N/A"', '""'])
    if isinstance(value, bool):
        return rng.choice(["true", "1", '"yes"', '"True"'] if value else ["false", "0", '"no"', '"False"'])
    if isinstance(value, enum.Enum):
        return json.dumps(rng.choice([value.value, value.name, value.value.title(), value.value.upper()]))
    if isinstance(value, int):
        return rng.choice([f"{value}", f'"{value}"', f"{value}.0", f'" {value}"'])
    if isinstance(value, float):
        return rng.choice([repr(value), f'"{value!r}"', f"[{value!r}]"])
    return json.dumps(value, ensure_ascii=rng.random() < 0.5)


@dataclasses.dataclass
class Report:
    report_id: int
    is_final: bool
    total_price: float
    title_text: str
    mood: Mood
    orders: list[Item]
    best_item: Item | None
    how_many: int | None
    more_reports: "list[Report]"


def random_report(rng, depth=0):
    item = lambda: Item(rng.choice(["a", "żółw", "x y"]), rng.choice([1.5, 0.0, -2.25]), rng.randrange(100), rng.choice([[], ["new"], ["a", "b"]]))  # noqa: E731
    return Report(rng.randrange(10**12), rng.random() < 0.5, rng.uniform(-10, 10), rng.choice(["Hi", 'a "quote"', "漢字"]), rng.choice([Mood.GOOD, Mood.NOT_SO_GOOD]),
                  [item() for _ in range(rng.randrange(4))], rng.choice([None, item()]), rng.choice([None, 5]),
                  [random_report(rng, depth + 1) for _ in range(rng.randrange(3) if depth < 3 else 0)])


@pytest.mark.parametrize("part", range(8))
def test_careless_answers(part):
    rng = random.Random(SEED * 1000 + part)
    for _ in range(60 * ROUNDS):
        report = random_report(rng)
        text = scramble(report, rng)
        around = rng.choice(["{}", "Here you are:\n```json\n{}\n```\nBye", '{{"report": {}}}', "[{}]"])
        text = around.replace("{{", "{").replace("}}", "}").replace("{}", text) if "{{" in around else around.replace("{}", text)
        assert difference(boltjson.loads(text, type=Report, repair=True), report) is None, text
