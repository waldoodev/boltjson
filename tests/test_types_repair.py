"""`loads(text, type=..., repair=True)`: answers of language models, whose values are often written in another way than the
type says. What fits already stays as it is, and nothing is ever left out to make something fit."""
import collections
import dataclasses
import datetime
import decimal
import enum
import json
import locale
import random
import re
import typing
import uuid

import pytest

import boltjson
from test_types import FINE, WRONG, Box, Cat, Circle, Color, Dog, Leaf, Level, Movie, Point, Square, User
from things import ROUNDS, SEED, difference, newer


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
