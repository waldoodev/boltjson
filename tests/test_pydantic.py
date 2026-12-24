"""Models of pydantic. Without `repair=True`, a model is exactly what `model_validate_json` makes of the same text. With it,
names and values are put right first, and pydantic still has the last word."""
import dataclasses
import datetime
import decimal
import enum
import gc
import json
import random
import threading
import typing

import pytest

import boltjson
from test_collector import LARGE, is_locked, leave_it_as_it_was  # noqa: F401
from test_leaks import nothing_stays
from test_types_repair import Mood, scramble
from things import ROUNDS, SEED, difference, newer

pydantic = pytest.importorskip("pydantic", minversion="2.10")
from pydantic import (  # noqa: E402
    AfterValidator, AliasChoices, AliasPath, AwareDatetime, BaseModel, BeforeValidator, ConfigDict, Discriminator, Field, HttpUrl, Json, PastDate,
    PlainSerializer, RootModel, SecretStr, Tag, TypeAdapter)
from pydantic.alias_generators import to_camel  # noqa: E402
from pydantic.dataclasses import dataclass as checked_dataclass  # noqa: E402

from test_pydantic_random import is_made_here  # noqa: E402

U = typing.TypeVar("U")
T = typing.TypeVar("T")


class Item(BaseModel):
    item_name: str
    price: decimal.Decimal
    made: datetime.date | None = None


class Order(BaseModel):
    id: int
    items: list[Item] = Field(default_factory=list, alias="orderItems")
    note: str = Field(default="", max_length=5)


class Review(BaseModel):
    stars: int
    mood: Mood
    tags: list[str]
    items: list[Item] = []
    would_buy_again: bool | None = None
    link: HttpUrl | None = None
    wait: datetime.timedelta | None = None


class Names(RootModel[list[str]]):
    pass


class Prices(RootModel[dict[str, Item]]):
    pass


class Several(RootModel[int | list[Item]]):
    pass


class Pair(RootModel[tuple[int, Item]]):
    pass


class Page(BaseModel, typing.Generic[T]):
    content: T
    next_page: int | None = None


class Cat(BaseModel):
    kind: typing.Literal["cat"]
    lives: int


class Dog(BaseModel):
    kind: typing.Literal["dog"]
    age: int
    friends: list["Cat | Dog"] = []


class Home(BaseModel):
    pet: Cat | Dog = Field(discriminator="kind")
    others: dict[str, Cat | Dog] = {}


class Pet(RootModel[Cat | Dog]):
    pass


class PartA(BaseModel):
    type: str = "a"
    a_size: int = 0


class PartB(BaseModel):
    type: str = "b"
    b_size: int = 0


class Parts(BaseModel):
    parts: list[PartA | PartB]


def which(value):
    return value.get("type", "a") if isinstance(value, dict) else getattr(value, "type", "a")


class Tagged(BaseModel):
    parts: list[typing.Annotated[typing.Annotated[PartA, Tag("a")] | typing.Annotated[PartB, Tag("b")], Discriminator(which)]]


@checked_dataclass
class Row:
    row_id: int
    tags: list[str] = Field(default_factory=list)
    amount: typing.Annotated[int, Field(gt=0)] = 1


@dataclasses.dataclass
class Around:
    order: Order
    more_items: list[Item] = dataclasses.field(default_factory=list)


class Total(BaseModel):
    number: str | None = None
    total: float | None = None


class Split(BaseModel):
    """Has functions that get a value before anybody else does."""
    tags: typing.Annotated[list[str], BeforeValidator(lambda value: value.split(",") if isinstance(value, str) else value)]
    names: list[str] = []
    count: int = 0

    @pydantic.field_validator("names", mode="before")
    @classmethod
    def split(cls, value):
        return value.split(",") if isinstance(value, str) else value


class Early(BaseModel):
    """The same for all of it."""
    a: int

    @pydantic.model_validator(mode="before")
    @classmethod
    def first(cls, values):
        return {"a": values["b"]} if isinstance(values, dict) and "b" in values else values


class Later(BaseModel):
    """These functions only get a value when it is right already."""
    is_new: typing.Annotated[bool, AfterValidator(lambda value: value)]
    price: typing.Annotated[float, PlainSerializer(str)] = 0.0
    born: PastDate | None = None
    seen: AwareDatetime | None = None

    @pydantic.field_validator("price")
    @classmethod
    def positive(cls, value):
        if value < 0:
            raise ValueError("a price is never negative")
        return value


class Aliases(BaseModel):
    a: int = Field(alias="theA")
    b: int = Field(validation_alias=AliasChoices("b1", "b2"), default=0)
    c: int | None = Field(validation_alias=AliasPath("c", 0), default=None)


class Camel(BaseModel):
    model_config = ConfigDict(alias_generator=to_camel)
    user_name: str
    is_new: bool = False


class BothNames(BaseModel):
    model_config = ConfigDict(alias_generator=to_camel, populate_by_name=True, extra="forbid")
    user_name: str
    is_new: bool = False


class Keeps(BaseModel):
    model_config = ConfigDict(extra="allow")
    user_id: int


class Strict(BaseModel):
    model_config = ConfigDict(strict=True)
    number: int
    when: datetime.date
    price: decimal.Decimal
    kinds: tuple[int, ...] = ()
    names: set[str] = set()


class Large(BaseModel):
    number: int
    other: float = 0
    exact: decimal.Decimal | None = None
    anything: typing.Any = None


class Secret(BaseModel):
    """Has types that only pydantic knows."""
    word: SecretStr
    more: Json[list[int]] = []
    raw: bytes = b""


class Point(typing.NamedTuple):
    x: int
    y: str = "x"


class Person(typing.TypedDict):
    first_name: str
    age: int


@dataclasses.dataclass
class Plain:
    x_size: int
    tags: list[str] = dataclasses.field(default_factory=list)


class Mixed(BaseModel):
    pair: Point
    person: Person
    plain: Plain
    by_number: dict[int, Plain] = {}
    by_day: dict[datetime.date, int] = {}


class First(BaseModel):
    value: int
    second: "Second | None" = None


class Second(BaseModel):
    first: First | None = None


ITEM = {"item_name": "x", "price": 1.5, "made": "2026-12-24"}
CAT, DOG = {"kind": "cat", "lives": 9}, {"kind": "dog", "age": 3, "friends": [{"kind": "cat", "lives": 1}]}
# Documents that are fine. Others are made of them.
DOCUMENTS = [
    (Order, {"id": 1, "orderItems": [ITEM, {"item_name": "é", "price": "2.50"}], "note": "abc"}),
    (Review, {"stars": 4, "mood": "good", "tags": ["a", "b"], "items": [ITEM], "would_buy_again": True, "link": "http://a.b", "wait": "PT5S"}),
    (Names, ["a", "b", "c"]), (Prices, {"a": ITEM, "b": ITEM}), (Several, [ITEM, ITEM]), (Several, 5), (Pair, [1, ITEM]), (Pet, CAT), (Pet, DOG),
    (Page[int], {"content": 5, "next_page": 2}), (Page[list[int]], {"content": [1, 2, 3, 4, 5, 6, 7, 8]}), (Page[Item | None], {"content": ITEM, "next_page": None}),
    (Home, {"pet": DOG, "others": {"a": CAT, "b": DOG}}), (Parts, {"parts": [{"type": "a", "a_size": 1}, {"type": "b", "b_size": 2}]}),
    (Tagged, {"parts": [{"type": "a", "a_size": 1}, {"type": "b", "b_size": 2}]}), (Row, {"row_id": 1, "tags": ["a"], "amount": 5}),
    (Total, {"number": "A1", "total": 5}), (Split, {"tags": "a,b", "names": "c,d", "count": 5}), (Early, {"b": 5}), (Early, {"a": 5}),
    (Later, {"is_new": True, "price": 1.5, "born": "1994-05-17", "seen": "2026-12-24T10:00:00Z"}), (Aliases, {"theA": 5, "b2": 6, "c": [7, 8]}),
    (Camel, {"userName": "Ann", "isNew": True}), (BothNames, {"userName": "Ann", "isNew": True}), (Keeps, {"user_id": 5, "x": {"a": [1]}}),
    (Strict, {"number": 1, "when": "2026-12-24", "price": "1.5", "kinds": [1, 2], "names": ["a"]}),
    (Large, {"number": 10**30, "other": 10**30, "exact": 0.1, "anything": [2**64, {"a": None}]}), (Secret, {"word": "abc", "more": "[1, 2]", "raw": "xyz"}),
    (Mixed, {"pair": [1, "b"], "person": {"first_name": "Ann", "age": 5}, "plain": {"x_size": 1}, "by_number": {"5": {"x_size": 2}}, "by_day": {"2026-12-24": 1}}),
    (First, {"value": 1, "second": {"first": {"value": 2, "second": {}}}}),
]
OTHERS = [None, True, False, 0, 1, -5, 2.5, 1.0, 10**20, "", "a", "5", "2.5", "true", "2026-12-24", "http://a.b", "good", "cat", "x" * 50, [], {}, [1], ["a"], {"a": 1}, [[]]]


def around(kind, value, rng):
    """Puts a model into something that is not of pydantic."""
    return rng.choice([
        lambda: (kind, value), lambda: (kind, value), lambda: (list[kind], [value, value]), lambda: (dict[str, kind], {"a": value, "é": value}),
        lambda: (tuple[int, kind], [1, value]), lambda: (list[kind | None], [None, value, None])])()


def changed(value, rng):
    """The same document, but some values are other ones, or they are gone."""
    if rng.random() < 0.06:
        return rng.choice(OTHERS)
    if isinstance(value, dict):
        names = list(value)
        if rng.random() < 0.2:
            rng.shuffle(names)
        new = {name: changed(value[name], rng) for name in names if rng.random() > 0.05}
        if rng.random() < 0.1:
            new["nobody"] = rng.choice(OTHERS)
        return new
    if isinstance(value, list):
        new = [changed(one, rng) for one in value]
        return new if rng.random() > 0.05 else [*new, rng.choice(OTHERS)]
    return value


def outcome(function, *args, **named):
    try:
        return function(*args, **named)
    except ValueError as error:
        return error


def in_json(value, rng):
    return json.dumps(value, ensure_ascii=rng.random() < 0.5, indent=rng.choice([None, None, 2]))


@pytest.mark.parametrize("part", range(8))
def test_the_same_as_pydantic(part):
    rng, fine = random.Random(SEED * 100 + part), 0
    for _ in range(400 * ROUNDS):
        kind, value = rng.choice(DOCUMENTS)
        kind, value = around(kind, changed(value, rng) if rng.random() < 0.8 else value, rng)
        text = in_json(value, rng)
        right = outcome(TypeAdapter(kind).validate_json, text)
        result = outcome(boltjson.loads, text if rng.random() < 0.5 else text.encode(), type=kind)
        if isinstance(right, ValueError):
            assert type(result) is boltjson.ValidationError, (kind, text, result)
        else:
            assert difference(result, right) is None, (kind, text, result)
            fine += 1
        # Something that is fine already does not become anything else. What is not fine can still be saved, or there is a
        # good reason why not.
        repaired = outcome(boltjson.loads, text, type=kind, repair=True)
        if isinstance(right, ValueError):
            assert not isinstance(repaired, ValueError) or type(repaired) is boltjson.ValidationError, (kind, text, repaired)
        elif '": {' not in text or "nobody" not in text:
            # There may be an object that is only around another one, see below.
            assert difference(repaired, right) is None, (kind, text, repaired)
    assert fine > 100


# Here, the way to a value is the same for pydantic, because there are no unions with models.
SIMPLE = (Order, Page[int], Row, Strict, Large, Mixed, Prices, Names, Pair)


@pytest.mark.parametrize("part", range(4))
def test_where_it_is_wrong(part):
    rng, wrong = random.Random(SEED * 1000 + part), 0
    documents = [(kind, value) for kind, value in DOCUMENTS if kind in SIMPLE]
    for _ in range(400 * ROUNDS):
        kind, value = rng.choice(documents)
        kind, value = rng.choice([lambda: (kind, changed(value, rng)), lambda: (list[kind], [value, changed(value, rng)])])()
        text = in_json(value, rng)
        right = outcome(TypeAdapter(kind).validate_json, text)
        if not isinstance(right, ValueError):
            continue
        wrong += 1
        first, error = right.errors()[0], outcome(boltjson.loads, text, type=kind)
        way, is_missing = tuple(first["loc"]), first["type"].startswith("missing")
        # Names that are not a name in this dict have a last step that says so.
        way = way[:-1] if way[-1:] == ("[key]",) else way
        assert error.path == way, (kind, text, error, first)
        assert error.msg.endswith("is missing" if is_missing else first["msg"]) or "should be" in error.msg, (text, error, first)
        assert error.doc == text
        if not is_missing and error.__cause__ is not None and first["loc"] == way:
            found, _ = json.JSONDecoder().raw_decode(text, error.pos)
            assert difference(found, first["input"]) is None, (text, error, first)
    assert wrong > 50


ANSWER = '''Sure! Here is the review:
```json
{"stars": "4", "mood": "Good", "tags": "cheap", "wouldBuyAgain": "yes",}
'''
WORKS = [
    (ANSWER, Review, Review(stars=4, mood=Mood.GOOD, tags=["cheap"], would_buy_again=True)),
    ('{"Stars": 4.0, "mood": "NOT_SO_GOOD", "tags": null, "link": "http://a.b", "wait": "PT5S"}', Review,
     Review(stars=4, mood=Mood.NOT_SO_GOOD, tags=[], link="http://a.b", wait=datetime.timedelta(seconds=5))),
    ('{"review": {"stars": 4, "mood": "good", "tags": []}}', Review, Review(stars=4, mood=Mood.GOOD, tags=[])),
    ('[{"stars": 4, "mood": "good", "tags": []}]', Review, Review(stars=4, mood=Mood.GOOD, tags=[])),
    ('{"stars": 4, "mood": "good", "tags": []}', list[Review], [Review(stars=4, mood=Mood.GOOD, tags=[])]),
    ('{"reviews": [{"stars": 4, "mood": "good", "tags": []}]}', list[Review], [Review(stars=4, mood=Mood.GOOD, tags=[])]),
    ('"{\\"stars\\": 4, \\"mood\\": \\"good\\", \\"tags\\": []}"', Review, Review(stars=4, mood=Mood.GOOD, tags=[])),
    ('{"stars": 4, "mood": "good"}', Order | Review | None, ValueError), ('{"stars": 4, "mood": "good", "tags": [], "items": {"itemName": "x", "price": "1.10", "made": "December 24, 2026"}}', Review,
     Review(stars=4, mood=Mood.GOOD, tags=[], items=[Item(item_name="x", price="1.10", made="2026-12-24")])),
    ('{"stars": 4, "mood": "good", "tags": [], "items": "[{\\"itemName\\": \\"x\\", \\"price\\": 1, \\"made\\": \\"N/A\\"}]"}', Review,
     Review(stars=4, mood=Mood.GOOD, tags=[], items=[Item(item_name="x", price=1)])),
    ('{"id": 1, "order_items": [{"item name": 5, "Price": 2}]}', Order, Order(id=1, orderItems=[Item(item_name="5", price=2)])),
    ('{"order": {"id": "1", "OrderItems": []}, "moreItems": {"item_name": "x", "price": 1}}', Around, Around(Order(id=1), [Item(item_name="x", price=1)])),
    # Nothing has to be there, so any object would be fine
    ('{"invoice": {"number": "A1", "total": 5}}', Total, Total(number="A1", total=5)), ('{"other": {"x": 5}}', Total, Total()), ('{"other": 5}', Total, Total()), ("{}", Total, Total()),
    ('{"number": 5, "total": null}', Total, Total(number="5")),
    ('[{"number": 5}, {"invoice": {"total": 5}}, {"TOTAL": 5}, {}]', list[Total], [Total(number="5"), Total(total=5), Total(total=5), Total()]),
    # One of several models
    ('{"kind": "Dog", "age": "3", "Friends": [{"kind": "cat", "lives": "9"}, {"kind": "dog", "age": 1.0}]}', Cat | Dog,
     Dog(kind="dog", age=3, friends=[Cat(kind="cat", lives=9), Dog(kind="dog", age=1)])),
    ('{"pet": {"kind": "dog", "AGE": 3}, "others": {"x": {"kind": "cat", "Lives": "9"}}}', Home, Home(pet=Dog(kind="dog", age=3), others={"x": Cat(kind="cat", lives=9)})),
    ('{"parts": [{"type": "b", "bSize": 1}, {"type": "a", "a_size": "2"}]}', Parts, Parts(parts=[PartB(b_size=1), PartA(a_size=2)])), ('{"type": "b", "bSize": 1}', PartA | PartB, PartB(b_size=1)),
    ('{"parts": [{"type": "b", "bSize": 1}, {"type": "a", "a_size": "2"}]}', Tagged, Tagged(parts=[PartB(b_size=1), PartA(a_size=2)])), ('{"Kind": "CAT", "lives": 1}', Pet, Pet(Cat(kind="cat", lives=1))),
    ('{"itemName": "x", "price": 1}', Item | Plain, Item(item_name="x", price=1)), ('{"xSize": 1}', Item | Plain, Plain(1)), ('{"xSize": 1}', Prices | Plain, Plain(1)),
    # Root models
    ('"a"', Names, Names(["a"])), ("[1, null]", Names, ValueError), ('{"names": ["a", 5]}', Names, Names(["a", "5"])), ("null", Names, Names([])), ('"[\\"a\\"]"', Names, Names(["a"])), ("5.10", Names, Names(["5.10"])),
    ('{"a": {"itemName": "x", "price": "1"}}', Prices, Prices({"a": Item(item_name="x", price=1)})), ("null", Prices, Prices({})), ('{"itemName": "x", "price": 1}', Several, Several([Item(item_name="x", price=1)])),
    ('"5"', Several, Several(5)), ('["5", {"itemName": "x", "price": 1}]', Pair, Pair((5, Item(item_name="x", price=1)))), ('[5, {"a": {"Item-Name": "x", "price": "1"}}]', tuple[Several, Prices], (Several(5), Prices({"a": Item(item_name="x", price=1)}))),
    ('[{"names": ["a"]}, ["b"]]', list[Names], [Names(["a"]), Names(["b"])]), ('{"Content": {"names": ["a"]}}', Page[Names], Page[Names](content=Names(["a"]))),
    # Those of pydantic that do more with a value
    ('{"tags": "a,b", "names": "c,d", "Count": "5"}', Split, Split(tags=["a", "b"], names=["c", "d"], count=5)), ('{"b": "5",}', Early, Early(a=5)), ('{"b": 5}', list[Early], [Early(a=5)]), ('{"A": 5}', Early, ValueError),
    ('{"isNew": "Yes", "price": "1.5", "born": "May 17, 1994", "seen": "N/A"}', Later, Later(is_new=True, price=1.5, born="1994-05-17")), ('{"is_new": 1, "Price": -1}', Later, ValueError),
    # Names
    ('{"the_a": 5, "B2": "6", "c": [7]}', Aliases, Aliases(theA=5, b2=6, c=[7])), ('{"user_name": "Ann", "is_new": "yes"}', Camel, Camel(userName="Ann", isNew=True)),
    ('{"UserName": "Ann", "is_new": "yes"}', BothNames, BothNames(user_name="Ann", is_new=True)), ('{"user_name": "Ann", "IsNew": "yes"}', BothNames, BothNames(user_name="Ann", is_new=True)),
    ('{"userName": "Ann", "other": 5}', BothNames, ValueError), ('{"user_id": "5", "userId": 7}', Keeps, Keeps(user_id=5, userId=7)), ('{"userId": 7}', Keeps, Keeps(user_id=7)), ('{"user_id": 7, "x": {"a": 1},}', Keeps, Keeps(user_id=7, x={"a": 1})),
    # Values
    ('{"number": "1", "when": "2026/12/24", "price": 1.5, "kinds": "1", "names": ["a"]}', Strict, Strict(number=1, when=datetime.date(2026, 12, 24), price=decimal.Decimal("1.5"), kinds=(1,), names={"a"})),
    (f'{{"Number": "{10**30}", "Other": {10**30}, "exact": "{10**30}.5", "anything": {10**30}}}', Large, Large(number=10**30, other=1e30, exact=f"{10**30}.5", anything=10**30)),
    ('{"Word": "abc", "more": "[1, 2]", "raw": "xyz"}', Secret, Secret(word="abc", more="[1, 2]", raw="xyz")),
    ('{"Pair": ["1", "b"], "person": {"firstName": "Ann", "age": "5"}, "plain": {"xSize": "1", "tags": "a"}, "byNumber": {"5": {"X Size": 2}}, "by_day": {"2026-12-24": "1"}}', Mixed,
     Mixed(pair=(1, "b"), person={"first_name": "Ann", "age": 5}, plain=Plain(1, ["a"]), by_number={5: Plain(2)}, by_day={datetime.date(2026, 12, 24): 1})),
    ('{"Value": "1", "second": {"First": {"value": "2"}}}', First, First(value=1, second=Second(first=First(value=2)))),
    ('[{"value": 1}, "a", null, 5]', list[First | str | None], [First(value=1), "a", None, "5"]), ('{"value": 1}', First | list[First], First(value=1)),
]


@pytest.mark.parametrize("text, kind, value", WORKS)
def test_what_becomes_of_it(text, kind, value):
    for data in [text, text.encode()] * 2:
        if value is ValueError:
            with pytest.raises(boltjson.ValidationError):
                boltjson.loads(data, type=kind, repair=True)
        else:
            assert difference(boltjson.loads(data, type=kind, repair=True), value) is None


STAYS_WRONG = [
    # The text, the type, what is wrong, the path to it, and the text that starts there
    ('{"stars": "about 4", "mood": "good", "tags": []}', Review, "stars: Input should be a valid integer, unable to parse string as an integer", ("stars",), '"about'),
    ('{"stars": 4, "mood": "good", "tags": [], "items": [{"itemName": "x", "price": "cheap"}]}', Review, "items[0].price: Input should be a valid decimal", ("items", 0, "price"), '"cheap"'),
    ('{"stars": 4, "mood": "good"}', Review, "tags is missing", ("tags",), "{"), ('{"pet": {"kind": "cow", "AGE": 3}}', Home, 'pet.kind should be one of "cat", "dog", but this is "cow"', ("pet", "kind"), "{"),
    ('{"id": 1, "note": "too long for it"}', Order, "note: String should have at most 5 characters", ("note",), '"too'), ('{"is_new": true, "price": -1}', Later, "price: Value error, a price is never negative", ("price",), "-1"),
    ('{"userName": "Ann", "other": 5}', BothNames, "other: Extra inputs are not permitted", ("other",), "5"), ('{"user_name": "Ann", "is_new": 5}', Camel, "is_new: Input should be a valid boolean, unable to interpret input", ("is_new",), "5"),
    ('[["a"], [5, {}]]', list[Names], "[1][1] should be a str, but this is an object", (1, 1), "{"), ('{"a": {"itemName": "x"}}', Prices, "a.price is missing", ("a", "price"), "{"),
    ("[1, 2]", Order, "[0] should be an object (Order), but this is 1", (0,), "1"), ("5", Order, "the document should be an object (Order), but this is 5", (), "5"),
]


@pytest.mark.parametrize("text, kind, message, path, start", STAYS_WRONG)
def test_what_cannot_be_saved(text, kind, message, path, start):
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads(text, type=kind, repair=True)
    error = caught.value
    assert error.path == path and error.msg.startswith(message), error
    assert error.doc[error.pos:].startswith(start), error
    # What pydantic says about it is there as well.
    assert "should be" in message or isinstance(error.__cause__, pydantic.ValidationError)


def test_it_has_to_be_json_first():
    for text in ('{"value": 1', '{"value": 1,}', '{"value": NaN}', "{'value': 1}", '{"value": 1} 2', ""):
        with pytest.raises(boltjson.JSONDecodeError) as caught:
            boltjson.loads(text, type=First)
        assert type(caught.value) is boltjson.JSONDecodeError
    with pytest.raises(boltjson.JSONDecodeError):
        boltjson.loads(b'{"value": 1, "x": "\xff"}', type=First)
    with pytest.raises(boltjson.JSONDecodeError, match="there is no JSON in this text"):
        boltjson.loads("I do not know.", type=First, repair=True)


def test_types_that_were_not_there_yet():
    """Pydantic looks for them where a model is used first."""
    class A(BaseModel):
        value: int
        b: "B | None" = None

    with pytest.raises(pydantic.errors.PydanticUserError, match="`A` is not fully defined"):
        boltjson.loads('{"value": 1}', type=A)
    with pytest.raises(pydantic.errors.PydanticUserError, match="`A` is not fully defined"):
        boltjson.loads('{"value": 1}', type=A, repair=True)

    class B(BaseModel):
        a: A | None = None
        some_value: int

    assert boltjson.loads('{"value": 1, "b": {"some_value": 2}}', type=A) == A(value=1, b=B(some_value=2))
    assert boltjson.loads('{"value": 1, "b": {"someValue": "2"}}', type=A, repair=True) == A(value=1, b=B(some_value=2))

    @checked_dataclass
    class C:
        d: "D"

    @checked_dataclass
    class D:
        some_value: int

    assert boltjson.loads('{"d": {"someValue": "2"}}', type=C, repair=True) == C(D(2))
    assert boltjson.loads('{"d": {"some_value": 2}}', type=C) == C(D(2))


def test_nothing_that_pydantic_does_is_left_out():
    seen = []

    class Watched(BaseModel):
        value: int
        _own: int = pydantic.PrivateAttr(default=3)

        def model_post_init(self, context):
            seen.append(self.value)

        @pydantic.computed_field
        @property
        def double(self) -> int:
            return 2 * self.value

    [one, two] = boltjson.loads('[{"value": 1}, {"Value": "2"}]', type=list[Watched], repair=True)
    assert (one._own, two.double, two.model_fields_set) == (3, 4, {"value"})
    assert seen[-2:] == [1, 2]


def test_deep_documents():
    """Pydantic has a limit of its own. That must not end the whole program. Models that boltjson makes itself can be deeper."""
    for depth in (50, 150, 250, 900):
        for text in ('{"content": ' * depth + "5" + "}" * depth, '{"content": ' + "[" * depth + "]" * depth + "}"):
            right = outcome(Page[typing.Any].model_validate_json, text)
            result = outcome(boltjson.loads, text, type=Page[typing.Any])
            if isinstance(right, ValueError):
                assert depth > 200
                right = Page[typing.Any](content=boltjson.loads(text)["content"])
            assert repr(result) == repr(right)
            outcome(boltjson.loads, text.replace("content", "Content"), type=Page[typing.Any], repair=True)
            assert isinstance(outcome(boltjson.loads, text, type=Page[int]), ValueError) == (text[-3:] != "5}}" or depth > 1)
    text = '{"value": 1, "second": {"first": ' * 40 + '{"Value": "5"}' + "}}" * 40
    result = boltjson.loads(text, type=First, repair=True)
    for _ in range(40):
        result = result.second.first
    assert result == First(value=5)
    for depth in (30, 100, 400):
        text = '{"value": 1, "second": {"first": ' * depth + '{"value": 5}' + "}}" * depth
        result = boltjson.loads(text, type=First)
        for _ in range(depth):
            result = result.second.first
        assert result == First(value=5)


# With one member of these types, a model still is so simple that boltjson makes it. Pydantic may still have to read the member.
SIMPLE_MEMBERS = [
    int, float, str, bool, None, typing.Any, int | None, int | str, list[int], dict[str, float], tuple[int, str], tuple[int, ...], set[str], Mood, typing.Literal["a", 1], datetime.date, datetime.datetime, decimal.Decimal,
    HttpUrl, SecretStr, Json[list[int]], Item, Item | None, list[Item], dict[str, Item], Cat | Dog, typing.Annotated[Cat | Dog, Field(discriminator="kind")], Page[Item], Row, Names, Plain, Point, Person, Keeps, Early,
    typing.Annotated[int, Field(gt=0)], typing.Annotated[str, Field(max_length=5)], typing.Annotated[str, Field(pattern="a+")], typing.Annotated[str, AfterValidator(str.upper)], typing.Annotated[str, BeforeValidator(str)],
]


@pytest.mark.parametrize("kind", SIMPLE_MEMBERS)
def test_these_are_made_here(kind):
    assert is_made_here(pydantic.create_model("New", x=(kind, ...)))
    assert is_made_here(pydantic.create_model("New", x=(kind, Field(None, alias="y")), z=(int, 5)))


class Open(BaseModel):
    """This function gets any kind of value, and it makes the right one of it."""
    a: int

    @pydantic.model_validator(mode="before")
    @classmethod
    def first(cls, value):
        return value if isinstance(value, dict) else {"a": len(value) if hasattr(value, "__len__") else value}


OUTSIDE = [
    Open, Open | None, Open | int, Open | list[int], list[Open], dict[str, Open], Names | None, Names | int, Names | list[int],
    pydantic.PositiveInt, list[pydantic.PositiveInt], typing.Annotated[int, Field(gt=0)], typing.Annotated[int, Field(gt=0)] | None,
    typing.Annotated[str, Field(max_length=3)], typing.Annotated[list[int], Field(min_length=1)], HttpUrl, PastDate, Json[list[int]],
    typing.Annotated[int, AfterValidator(lambda value: value + 1)],
]


@pytest.mark.parametrize("kind", OUTSIDE)
def test_outside_of_models(kind):
    """What is written for pydantic is read by pydantic, wherever it is. A limit must never be ignored silently."""
    adapter = pydantic.TypeAdapter(kind)
    for text in ("5", "-5", "2.5", "true", "null", '"abc"', '"abcdef"', '"5"', "[]", '["a"]', "[1, 2]", "[-1]", '"[1, 2]"',
                 '{"a": 5}', '{"x": "abc"}', '"http://a.b"', '"2020-01-01"'):
        right, result = outcome(adapter.validate_json, text), outcome(boltjson.loads, text, type=kind)
        if isinstance(right, ValueError):
            assert isinstance(result, ValueError), (text, result)
        else:
            assert difference(result, right) is None, (text, result, right)
            assert difference(outcome(boltjson.loads, text, type=kind, repair=True), right) is None, text


@checked_dataclass
class Box(typing.Generic[T]):
    inside: T
    more_of_it: list[T] = Field(default_factory=list)


@checked_dataclass
class IntBox(Box[int], typing.Generic[U]):
    other: U | None = None


@dataclasses.dataclass
class Shelf(typing.Generic[T]):
    box: Box[T]
    page: Page[T]


@pydantic.with_config(ConfigDict(str_to_lower=True))
class Lower(newer.TypedDict):
    first_name: str


@pytest.mark.parametrize("kind, text, careless", [
    (Box[int], '{"inside": 5, "more_of_it": [1]}', '{"Inside": "5", "moreOfIt": 1}'), (Box, '{"inside": "x"}', '{"Inside": "x"}'),
    (Box[Box[int]], '{"inside": {"inside": 1}}', '{"inside": {"Inside": "1.0"}}'), (list[Box[str]], '[{"inside": "5"}]', '{"Inside": 5}'),
    (IntBox[str], '{"inside": 5, "other": "5"}', '{"inside": "5", "Other": 5}'), (Page[Box[int]], '{"content": {"inside": 5}}', '{"Content": {"Inside": "5"}}'),
    (Shelf[int], '{"box": {"inside": 5}, "page": {"content": 5}}', '{"Box": {"Inside": "5"}, "Page": {"Content": "5"}}'),
    (Lower, '{"first_name": "ANN"}', '{"firstName": "ANN"}'), (list[Lower] | None, '[{"first_name": "Ann"}]', '{"FirstName": "Ann"}'),
])
def test_other_classes_for_pydantic(kind, text, careless):
    """These have no reader of their own, or only for all types together."""
    right = pydantic.TypeAdapter(kind).validate_json(text)
    assert difference(boltjson.loads(text, type=kind), right) is None
    assert difference(boltjson.loads(text, type=kind, repair=True), right) is None
    assert difference(boltjson.loads(careless, type=kind, repair=True), right) is None or "more_of_it" in text
    with pytest.raises(boltjson.ValidationError):
        boltjson.loads("{}", type=kind)


class NumberModel(RootModel[int]):
    pass


class SameAsItem(Item):
    pass


class BothOrders(BaseModel):
    a: Item | SameAsItem
    b: SameAsItem | Item


@dataclasses.dataclass
class BothOrdersPlain:
    a: Item | SameAsItem
    b: SameAsItem | Item


def test_the_order_of_a_union():
    """If two types are just as good, pydantic takes the first one. But for Python, `A | B` is the same as `B | A`."""
    item = json.dumps(ITEM)
    kinds = {
        item: [Item | SameAsItem, SameAsItem | Item, typing.Union[Item, SameAsItem, None], typing.Union[None, SameAsItem, Item]],
        "5": [NumberModel | int, int | NumberModel, NumberModel | str, str | NumberModel, float | NumberModel, NumberModel | float],
        f"[{item}, {item}]": [list[Item | SameAsItem], list[SameAsItem | Item], tuple[Item | SameAsItem, SameAsItem | Item]],
        f'{{"a": {item}, "b": {item}}}': [BothOrders, BothOrdersPlain, dict[str, Item | SameAsItem], dict[str, SameAsItem | Item]],
    }
    for text, kinds in kinds.items():
        for kind in (*kinds, *reversed(kinds)):
            right = pydantic.TypeAdapter(kind).validate_json(text)
            for repair in (False, True):
                result = boltjson.loads(text, type=kind, repair=repair)
                assert difference(result, right) is None and repr(result) == repr(right), (kind, repair)


def with_info():
    class New(BaseModel):
        a: int
        b: int

        @pydantic.field_validator("b")
        @classmethod
        def check(cls, value, info):
            return value + info.data["a"]
    return New


def with_own_init():
    class New(BaseModel):
        a: int

        def __init__(self, **values):
            super().__init__(**{name: value * 2 for name, value in values.items()})
    return New


def with_own_reader():
    class New(BaseModel):
        a: int

        @classmethod
        def model_validate_json(cls, text, **options):
            return cls(a=len(text))
    return New


@pytest.mark.parametrize("kind", [Names, Row, Keeps, Early, Aliases, with_info(), with_own_init(), with_own_reader(), int, Plain])
def test_these_are_not(kind):
    assert not is_made_here(kind)
    for text in ('{"a": 1, "b": 2}', '{"b": 2, "a": 1}', '{"theA": 1, "c": [5]}', '["a"]', '{"row_id": 5}', '{"user_id": 5, "x": [1]}'):
        if hasattr(kind, "model_validate_json"):
            right = outcome(kind.model_validate_json, text)
            assert difference(outcome(boltjson.loads, text, type=kind), right) is None or isinstance(right, ValueError)


def test_other_names_for_a_model():
    """Pydantic decides which one of several models is meant, whatever they are called here."""
    names = typing.Annotated[Item, "something"], typing.NewType("NewItem", Item), newer.TypeAliasType("SameItem", Item)
    for name in names:
        for repair in (False, True):
            assert boltjson.loads('{"item_name": "a", "price": 1}', type=name, repair=repair) == Item(item_name="a", price=1)
            assert boltjson.loads('[{"item_name": "a", "price": 1}, {"kind": "cat", "lives": 1}]', type=list[typing.Union[name, Cat]], repair=repair) == [Item(item_name="a", price=1), Cat(kind="cat", lives=1)]


def test_a_model_can_become_another_one():
    """That is what `model_rebuild` does. Others where it is inside stay as they are until this is done for them as well."""
    def compare():
        for number in ("5", '"a"', "null"):
            for kind, text in ((Inner, f'{{"value": {number}}}'), (Outer, f'{{"inner": {{"value": {number}}}, "more": [{{"value": {number}}}]}}'), (Lazy, f'{{"inner": {{"value": {number}}}}}')):
                right = outcome(kind.model_validate_json, text)
                for repair in (False, True) if not isinstance(right, ValueError) else (False,):
                    result = outcome(boltjson.loads, text, type=kind, repair=repair)
                    assert isinstance(result, ValueError) if isinstance(right, ValueError) else difference(result, right) is None, (kind, text, result, right)
                in_a_list = outcome(boltjson.loads, f"[{text}]", type=list[kind])
                assert isinstance(in_a_list, ValueError) if isinstance(right, ValueError) else difference(in_a_list, [right]) is None

    class Inner(BaseModel):
        value: int

    class Outer(BaseModel):
        inner: Inner
        more: list[Inner] = []

    class Lazy(BaseModel):
        model_config = ConfigDict(defer_build=True)
        inner: Inner

    compare()
    for kind in (str, int | None, str | None, int):
        Inner.model_fields["value"].annotation = kind
        Inner.model_rebuild(force=True)
        compare()
        Outer.model_rebuild(force=True)
        compare()
    Inner.model_config["extra"] = "forbid"
    Inner.model_rebuild(force=True)
    compare()
    with pytest.raises(boltjson.ValidationError):
        boltjson.loads('{"value": 1, "x": 2}', type=Inner)


def test_functions_are_called_once():
    """If a document is fine, everything is done exactly once."""
    calls = []

    def seen(name):
        return AfterValidator(lambda value: calls.append(name) or value)

    class Part(BaseModel):
        a: typing.Annotated[int, seen("a")]
        b: typing.Annotated[list[typing.Annotated[str, seen("item")]], seen("b")] = Field(default_factory=lambda: calls.append("made") or [])

        def model_post_init(self, context):
            calls.append("done")

        @pydantic.model_validator(mode="after")
        def check(self):
            calls.append("checked")
            return self

    class All(BaseModel):
        parts: list[Part]
        one: Part | None = None
        day: typing.Annotated[datetime.date, seen("day")]

    assert is_made_here(All) and is_made_here(Part)
    text = '{"parts": [{"a": 1, "b": ["x", "y"]}, {"a": 2}, {"a": 3}], "one": {"a": 1}, "day": "2026-12-24"}'
    for repair in (False, True):
        for _ in range(3):
            calls.clear()
            result = boltjson.loads(text, type=All, repair=repair)
            ours = list(calls)
            calls.clear()
            assert difference(result, All.model_validate_json(text)) is None
            assert ours == calls


def test_plugins(monkeypatch):
    """Something like logfire wants to see each document that a model gets."""
    loader = pytest.importorskip("pydantic.plugin._loader")
    seen = []

    class Handler:
        def on_enter(self, data, **options):
            seen.append(data)

        def on_success(self, result):
            seen.append(result)

        def on_error(self, error):
            seen.append(type(error))

        def on_exception(self, error):
            seen.append(type(error))

    class Plugin:
        def new_schema_validator(self, *about):
            return None, Handler(), None

    monkeypatch.setattr(loader, "_plugins", {"one": Plugin()})

    class Watched(BaseModel):
        a: int

    assert not is_made_here(Watched)
    assert boltjson.loads('{"a": 1}', type=Watched) == Watched(a=1)
    assert seen == [b'{"a": 1}', Watched(a=1)]


def models_with_code(work):
    """All ways in which code of the user can run while a simple model is made."""
    class Late(BaseModel):
        id: typing.Annotated[int, AfterValidator(lambda value: work() or value)]

    class LateList(BaseModel):
        tags: typing.Annotated[list, AfterValidator(lambda value: work() or value)]

    class Before(BaseModel):
        id: typing.Annotated[int, BeforeValidator(lambda value: work() or value)]

    class After(BaseModel):
        id: int

        def model_post_init(self, context):
            work()

    class Checked(BaseModel):
        id: int

        @pydantic.model_validator(mode="after")
        def check(self):
            work()
            return self

    class Factory(BaseModel):
        id: int
        x: typing.Any = Field(default_factory=work)

    class Hidden(BaseModel):
        id: int
        _x: typing.Any = pydantic.PrivateAttr(default_factory=work)

    class Missing(enum.Enum):
        A = "a"

        @classmethod
        def _missing_(cls, value):
            work()
            return cls.A

    class Enumerated(BaseModel):
        id: Missing

    class Default:
        __hash__ = None

        def __deepcopy__(self, memo):
            work()
            return self

    class Copied(BaseModel):
        id: int
        x: typing.Any = Default()

    class Inside(BaseModel):
        id: int
        x: Before = Field(default_factory=lambda: Before(id=5))

    return [Late, LateList, Before, After, Checked, Factory, Hidden, Enumerated, Copied, Inside]


def test_the_garbage_collector_and_code_of_the_user():
    """The same as in `test_collector.py`."""
    seen = []
    for kind in models_with_code(lambda: seen.append(gc.isenabled())):
        assert is_made_here(kind)
        seen.clear()
        boltjson.loads(LARGE, type=list[kind])
        assert seen == [True] * 20_000, kind
    for kind in models_with_code(lambda: gc.disable()):
        boltjson.loads(LARGE, type=list[kind])
        assert not gc.isenabled(), kind
        gc.enable()


def test_there_are_no_collections_meanwhile():
    if not is_locked():
        pytest.skip("others could need it meanwhile")

    class Simple(BaseModel):
        id: int
        tags: list
        when: datetime.date = datetime.date(2026, 12, 24)
        more: list[str] = []

    kept, phases = boltjson.loads(LARGE, type=list[Simple]), []
    gc.collect()
    for _ in range(2):
        kept = boltjson.loads(LARGE, type=list[Simple])
    gc.callbacks.append(lambda phase, info: phases.append(phase))
    try:
        for _ in range(5):
            kept = boltjson.loads(LARGE, type=list[Simple])
            during = len(phases)
        assert during == 0
    finally:
        gc.callbacks.pop()
    assert len(kept) == 20_000


ORDERS = json.dumps([{"id": i, "orderItems": [{**ITEM, "price": i}] * (i % 12), "note": str(i % 5)} for i in range(100)]).encode()
NOT_KEPT = typing.Annotated[list[Order | None], {}]


def read_anew():
    """If there are more objects of the same shape, that is remembered for some time. See "new plans" in `test_leaks.py`."""
    Order.model_rebuild(force=True)
    boltjson.loads(ORDERS[:300], type=list[Order], repair=True)


WORK = {
    "models": lambda: boltjson.loads(ORDERS, type=list[Order]),
    "repair": lambda: boltjson.loads(ORDERS.replace(b"orderItems", b"order_items"), type=list[Order], repair=True),
    "wrong": lambda: [outcome(boltjson.loads, ORDERS.replace(b'"id": %d,' % i, b'"id": "x",'), type=list[Order], repair=i % 2 == 0) for i in range(5)],
    "error of a function": lambda: outcome(boltjson.loads, '[{"is_new": true}, {"is_new": true, "price": -1}]', type=list[Later]),
    "functions": lambda: boltjson.loads(b'[%s]' % b", ".join([b'{"is_new": true, "price": 1, "born": "1994-05-17"}'] * 50), type=list[Later]),
    "several models": lambda: boltjson.loads(json.dumps([DOG, CAT] * 50), type=list[Pet]),
    "one of several": lambda: boltjson.loads(json.dumps([{"pet": CAT, "others": {"a": DOG}}] * 50), type=list[Home]),
    "aliases": lambda: boltjson.loads('[{"theA": 1, "b1": 2}, {"theA": 1, "b1": 2, "b2": 3}]', type=list[Aliases]),
    # These have no hash, or are other ones each time, so they are worked out again.
    "new plans": lambda: [boltjson.loads(ORDERS[:0] + b"[null]", type=NOT_KEPT, repair=repair) for repair in (False, True) for _ in range(5)],
    "a model that changes": read_anew,
}


@pytest.mark.parametrize("name", WORK)
def test_nothing_stays(name):
    nothing_stays(WORK[name])


def test_many_threads_with_a_new_model():
    """All of them ask at the same time what this model looks like."""
    for _ in range(20 * ROUNDS):
        class New(BaseModel):
            some_value: int
            others: list["New"] = []

        results, start = [], threading.Barrier(8)

        def work():
            start.wait()
            results.append(boltjson.loads('{"someValue": "1", "others": {"some_value": 2}}', type=New, repair=True))
            results.append(boltjson.loads('{"some_value": 1, "others": [{"some_value": 2}]}', type=New))
        threads = [threading.Thread(target=work) for _ in range(8)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        assert results == [New(some_value=1, others=[New(some_value=2)])] * 16


class Article(BaseModel):
    item_name: str
    price: float
    count: int = 1
    tags: list[str] = []


class Report(BaseModel):
    report_id: int
    is_final: bool
    total_price: float
    title_text: str
    mood: Mood
    orders: list[Article]
    best_item: Article | None
    how_many: int | None
    more_reports: list["Report"]


def random_report(rng, depth=0):
    def article():
        return Article(item_name=rng.choice(["a", "żółw", "x y"]), price=rng.choice([1.5, 0.0, -2.25]), count=rng.randrange(100), tags=rng.choice([[], ["new"], ["a", "b"]]))
    return Report(report_id=rng.randrange(10**12), is_final=rng.random() < 0.5, total_price=rng.uniform(-10, 10), title_text=rng.choice(["Hi", 'a "quote"', "漢字"]),
                  mood=rng.choice([Mood.GOOD, Mood.NOT_SO_GOOD]), orders=[article() for _ in range(rng.randrange(4))], best_item=rng.choice([None, article()]),
                  how_many=rng.choice([None, 5]), more_reports=[random_report(rng, depth + 1) for _ in range(rng.randrange(3) if depth < 3 else 0)])


@pytest.mark.parametrize("part", range(4))
def test_careless_answers(part):
    """The same as for dataclasses."""
    rng = random.Random(SEED * 1000 + part)
    for _ in range(40 * ROUNDS):
        report = random_report(rng)
        text = scramble(report, rng)
        way = rng.randrange(5)
        if way == 0:
            text = f"Here you are:\n```json\n{text}\n```\nBye"
        kind, right = (RootModel[Report], RootModel[Report](report)) if way == 1 else (Report, report)
        kind, right = (list[Report], [report]) if way == 2 else (kind, right)
        assert difference(boltjson.loads(text, type=kind, repair=True), right) is None, text


class Shape(enum.Enum):
    ROUND = "round"


def test_types_that_cannot_be_read():
    class Holder(BaseModel):
        shape: Shape
        names: Names | None = None

    # Without a model in it, there can be only one kind of list in a union.
    with pytest.raises(TypeError, match="nobody can tell which kind of list is meant"):
        boltjson.loads("[]", type=list[str] | list[int])
    # But with one, pydantic can tell.
    assert boltjson.loads('["a"]', type=Names | list[int]) == Names(["a"])
    assert boltjson.loads("[1]", type=Names | list[int]) == [1]
    assert boltjson.loads('{"a": 5}', type=Prices | dict[str, int]) == {"a": 5}
    assert boltjson.loads('{"a": 5}', type=Prices | dict[str, int], repair=True) == {"a": 5}
    assert boltjson.loads('{"Shape": "Round", "names": "a"}', type=Holder, repair=True) == Holder(shape=Shape.ROUND, names=Names(["a"]))
