"""Models of pydantic. Without `repair=True`, a model is exactly what `model_validate_json` makes of the same text. With it,
names and values are put right first, and pydantic still has the last word."""
import collections
import dataclasses
import datetime
import decimal
import enum
import gc
import ipaddress
import itertools
import json
import pickle
import random
import re
import threading
import time
import typing
import uuid

import pytest

import boltjson
from boltjson._typed import describe
from boltjson._typed.models import can_make, Core
from boltjson._typed.plan import Plan
from test_collector import LARGE, is_locked, leave_it_as_it_was  # noqa: F401
from test_leaks import nothing_stays
from test_types import MOMENTS, nearly
from test_types_repair import Mood, scramble
from things import PATIENCE, ROUNDS, SEED, difference, newer

pydantic = pytest.importorskip("pydantic", minversion="2.10")
from pydantic import (  # noqa: E402
    AfterValidator, AliasChoices, AliasPath, AwareDatetime, BaseModel, BeforeValidator, ConfigDict, Discriminator, Field, HttpUrl, Json, PastDate,
    PlainSerializer, RootModel, SecretStr, Tag, TypeAdapter)
from pydantic.alias_generators import to_camel  # noqa: E402
from pydantic.dataclasses import dataclass as checked_dataclass  # noqa: E402
import pydantic_core  # noqa: E402

from test_pydantic_random import is_made_here  # noqa: E402


def keeps_what_comes(text):
    """What a model with the member `a`, that is called `b` in the JSON, keeps of a text."""
    return pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow"), a=(int, Field(0, alias="b"))).model_validate_json(text).model_extra


PYDANTIC = tuple(map(int, pydantic.VERSION.split(".")[:2]))
# In 2.13, a model does not keep what comes with the name of a member if that is called something else in the JSON.
KEEPS_UNUSED = keeps_what_comes('{"a": 1}') == {"a": 1}
# In some versions like 2.13.4, all that a model keeps counts as something that it knows. This is about which class of a union is the best one.
COUNTS_OTHERS = type(TypeAdapter(typing.Union[
    pydantic.create_model("Knows", a=(int, 0)), pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow"), a=(int, 0)),
]).validate_json('{"a": 1, "b": 1}')).__name__ == "Keeps"
# Before 2.13, nobody else can take the last step to a model, so pydantic reads all of them itself. That is the same, but slower.
MAKES_MODELS = can_make()
only_if_made_here = pytest.mark.skipif(not MAKES_MODELS, reason="this version of pydantic reads all models itself")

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


class Person(newer.TypedDict):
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
    except TypeError as error:
        if "unhashable" not in str(error):
            raise
        return ValueError(error)  # This is what pydantic 2.10 says if there is a list in a set.


def lost(value, made):
    """So many names of a document are not there any more in what was made of it."""
    def names(it):
        inside = it.values() if isinstance(it, dict) else it if isinstance(it, list) else []
        return sum(map(names, inside), collections.Counter(list(it) if isinstance(it, dict) else []))

    return (names(value) - names(pydantic_core.to_jsonable_python(made, by_alias=True))).total()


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
            # There may be an object that is only around another one, see below. And if the class that fits does not know all of an
            # object, then another one can know more of it, only that one of its values has to be put right first.
            assert difference(repaired, right) is None or lost(value, repaired) < lost(value, right), (kind, text, repaired)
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


@pytest.mark.parametrize("text, path, start", [
    ('{"price": 1, "item_name": "x", "price": "cheap"}', ("price",), '"cheap"'), ('{"price": "low", "item_name": "x", "price": "cheap"}', ("price",), '"cheap"'),
    ('{"price": "low", "item_name": 7, "price": 1}', ("item_name",), "7"), ('{"tags": ["a", 5], "item_name": "x", "price": 1, "tags": ["a", "b", 6]}', ("tags", 2), "6"),
])
def test_where_it_is_if_a_name_is_there_twice(text, path, start):
    """For pydantic, the last one of them counts, so the error is about that one."""
    class Thing(BaseModel):
        item_name: str
        price: float
        tags: list[str] = []

    for kind in (Thing, read_by_pydantic(Thing)):
        for repair in (False, True):
            wrong = '"item_name": 7' in text
            if repair and (wrong or "tags" in text):
                continue  # A number can become a text then.
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(text, type=kind, repair=repair)
            assert caught.value.path == path and caught.value.__cause__.errors()[0]["loc"] == path
            assert text[caught.value.pos:].startswith(start), caught.value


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
                right = Page[typing.Any](content=boltjson.loads(text)["content"]) if MAKES_MODELS else result
            assert repr(result) == repr(right) and isinstance(result, ValueError) == (depth > 200 and not MAKES_MODELS)
            outcome(boltjson.loads, text.replace("content", "Content"), type=Page[typing.Any], repair=True)
            assert isinstance(outcome(boltjson.loads, text, type=Page[int]), ValueError) == (text[-3:] != "5}}" or depth > 1)
    text = '{"value": 1, "second": {"first": ' * 40 + '{"Value": "5"}' + "}}" * 40
    result = boltjson.loads(text, type=First, repair=True)
    for _ in range(40):
        result = result.second.first
    assert result == First(value=5)
    for depth in (30, 90, 400) if MAKES_MODELS else (30, 90):
        text = '{"value": 1, "second": {"first": ' * depth + '{"value": 5}' + "}}" * depth
        result = boltjson.loads(text, type=First)
        for _ in range(depth):
            result = result.second.first
        assert result == First(value=5)


# With one member of these types, a model still is so simple that boltjson makes it. Pydantic may still have to read the member.
SIMPLE_MEMBERS = [
    int, float, str, bool, type(None), typing.Any, int | None, int | str, list[int], dict[str, float], tuple[int, str], tuple[int, ...], set[str], Mood, typing.Literal["a", 1], datetime.date, datetime.datetime, decimal.Decimal,
    HttpUrl, SecretStr, Json[list[int]], Item, Item | None, list[Item], dict[str, Item], Cat | Dog, typing.Annotated[Cat | Dog, Field(discriminator="kind")], Page[Item], Row, Names, Plain, Point, Person, Keeps, Early,
    typing.Annotated[int, Field(gt=0)], typing.Annotated[str, Field(max_length=5)], typing.Annotated[str, Field(pattern="a+")], typing.Annotated[str, AfterValidator(str.upper)], typing.Annotated[str, BeforeValidator(str)],
]


@only_if_made_here
@pytest.mark.parametrize("kind", SIMPLE_MEMBERS)
def test_these_are_made_here(kind):
    is_for_pydantic = hasattr(kind, "__pydantic_validator__") or "Annotated" in str(kind)
    assert is_made_here(kind) or kind in (Row, Early) or not is_for_pydantic or "BeforeValidator" in str(kind)
    assert is_made_here(pydantic.create_model("New", x=(kind, ...)))
    assert is_made_here(pydantic.create_model("New", x=(kind, Field(None, alias="y")), z=(int, 5)))


# Kinds of members, also those with limits that are odd.
class Rate(enum.Enum):
    LOW = 1.0
    HIGH = 2.5


class Odd(enum.Enum):
    YES = True
    NOTHING = None
    PAIR = (1, 2)
    WORD = "a"


class Step(enum.IntEnum):
    ONE = 1
    TWO = 2


class Shade(enum.Enum):
    RED = "a"

    @classmethod
    def _missing_(cls, value):
        return cls.RED if value in ("A", 5) else None


MEMBERS = [
    bool, int, float, str, bytes, type(None), typing.Any, decimal.Decimal, uuid.UUID, datetime.date, datetime.datetime, datetime.time, datetime.timedelta, Mood, Rate, Odd, Step, Shade,
    typing.Literal[True], typing.Literal[False, 1], typing.Literal[None, "a"], typing.Literal[1, "1", 2], typing.Literal["a", "b"], typing.Literal[Step.ONE, "a"], typing.Literal[2**64, -1],
    pydantic.StrictBool, pydantic.StrictInt, pydantic.StrictFloat, pydantic.StrictStr, pydantic.UUID1, pydantic.UUID4, getattr(pydantic, "UUID7", pydantic.UUID5), AwareDatetime, pydantic.NaiveDatetime, PastDate,
    *(typing.Annotated[int, Field(**limits)] for limits in ({"ge": 1}, {"gt": 1}, {"le": 1}, {"lt": 1}, {"ge": 1, "gt": 2}, {"le": 5, "lt": 2}, {"gt": -2, "lt": 2}, {"multiple_of": 5}, {"ge": 2**63}, {"lt": 2**65}, {"gt": -2**63})),
    *(typing.Annotated[float, Field(**limits)] for limits in ({"ge": 1}, {"gt": 1}, {"le": 1}, {"lt": 1}, {"ge": 1, "gt": 2}, {"le": 5, "lt": 2.5}, {"gt": -1, "lt": 2.5}, {"multiple_of": 0.5}, {"allow_inf_nan": False}, {"strict": True})),
    *(typing.Annotated[str, Field(**limits)] for limits in ({"min_length": 1}, {"max_length": 1}, {"min_length": 1, "max_length": 2}, {"pattern": "a"}, {"strict": True})),
    typing.Annotated[str, pydantic.StringConstraints(strip_whitespace=True, to_upper=True)], typing.Annotated[bool, pydantic.Strict()], typing.Annotated[datetime.date, pydantic.Strict()],
    *(typing.Annotated[kind, Field(**limits)] for limits in ({"min_length": 1}, {"max_length": 1}, {"min_length": 1, "max_length": 2}) for kind in (list[int], set[int], frozenset[int], dict[str, typing.Any], tuple[int, ...])),
    list, dict, set, tuple, list[int], list[typing.Any], set[str], frozenset[int], tuple[int, str], tuple[()], tuple[int, ...], dict[str, int], dict[int, int], dict[typing.Literal["a"], int], dict[Mood, int], typing.Sequence[int],
    typing.Iterable[int], typing.Mapping[str, int], collections.deque[int], collections.OrderedDict[str, int], collections.defaultdict[str, int], list[int] | set[int], dict[str, int] | dict[str, str],
    bool | int, int | bool, int | float, float | int, float | bool, str | int, str | float | bool, Mood | str, str | Mood, Mood | int, Step | int, int | Step, Step | bool, typing.Literal[1] | bool, bool | typing.Literal[1], typing.Literal["a"] | Mood,
    typing.Literal[5] | float, float | typing.Literal[5], datetime.date | str, str | datetime.date, datetime.datetime | datetime.date, datetime.date | datetime.datetime, uuid.UUID | str, int | list[int], typing.Any | int, int | typing.Any,
    typing.Annotated[int, Field(gt=1)] | str, typing.Annotated[int, Field(gt=1)] | float, typing.Annotated[int, AfterValidator(abs)], typing.Annotated[int | str, AfterValidator(str)], typing.Annotated[list[int], AfterValidator(sum)],
    typing.Annotated[int, PlainSerializer(str)], typing.Annotated[int | None, BeforeValidator(lambda value: value or None)],
]
VALUES = [
    "null", "true", "false", "0", "1", "-1", "2", "5", "10", "1.0", "2.5", "5.0", "-0.0", "1e2", "0.1", "9223372036854775807", "9223372036854775808", "-9223372036854775809", "18446744073709551616", "1" + "0" * 40,
    '""', '"a"', '"A"', '"b"', '"ab"', '"abc"', '" a "', '"good"', '"1"', '"5"', '"-1"', '"2.5"', '"5.0"', '"1e2"', '"true"', '"yes"', '"nan"', '"inf"', '"null"', r'"\u0061"', '"é"', '"PT5S"', '"10:30"', '"10:30:00"',
    '"2026-12-24"', '"2020-01-01"', '"2026-12-24T10:00:00"', '"2026-12-24T10:00:00Z"', '"2026-12-24T10:00:00+01:00"', '"2026-12-24T00:00:00"', '"1735000000"', "1735000000",
    '"12345678-1234-1234-8234-123456789012"', '"12345678-1234-4234-8234-123456789012"', '"12345678-1234-7234-8234-123456789012"', '"12345678-1234-4234-0234-123456789012"',
    "[]", "[1]", "[1, 1]", "[1, 2]", "[1, 2, 3]", '["a"]', '["1", 2.0]', '[1, "a"]', '[1, "a", "b"]', "[null]", "[[]]", "[1, [2]]", "{}", '{"a": 1}', '{"a": "1"}', '{"a": "x"}', '{"1": 1}', '{"good": 1}', '{"a": 1, "b": 2, "c": 3}', '{"a": null}',
]


@pytest.mark.parametrize("kind", MEMBERS, ids=str)
def test_each_kind_of_value_for_each_kind_of_member(kind):
    alone, maybe = pydantic.create_model("Alone", x=(kind, ...)), pydantic.create_model("Maybe", x=(typing.Optional[kind], 5))
    many, pair = pydantic.create_model("Many", x=(list[kind], ...)), pydantic.create_model("Pair", x=(tuple[kind, kind], ...), y=(dict[str, kind], ...))
    for text in VALUES:
        for model, document in [(alone, f'{{"x": {text}}}'), (maybe, f'{{"x": {text}}}'), (many, f'{{"x": [{text}, {text}]}}'), (pair, f'{{"x": [{text}, {text}], "y": {{"a": {text}}}}}')]:
            right, result = outcome(model.model_validate_json, document), outcome(boltjson.loads, document, type=model)
            if isinstance(right, ValueError):
                assert isinstance(result, boltjson.ValidationError), (document, result)
            elif "Iterable" in str(kind):
                assert not isinstance(result, ValueError)  # This is only read when somebody needs it.
            else:
                repaired = outcome(boltjson.loads, document, type=model, repair=True)
                assert repr(result) == repr(repaired) == repr(right), (document, result, repaired, right)
                # NaN is never the same as itself.
                assert "nan" in text or difference(result, right) is difference(repaired, right) is None, document


def is_read_here(plan, number, value):
    """Does boltjson read this value itself? Or does pydantic get its text?"""
    node = plan.nodes[number]
    if isinstance(value, dict):
        how, *rest = node.object
        if how == "same":
            return is_read_here(plan, rest[0], value)
        if how == "tagged":
            return is_read_here(plan, dict(rest[1])[json.dumps(value[rest[0]])], value)
        places = dict(rest[1]) if how == "model" else {name: rest[0] for name in value} if how == "dict" else {}
        return value.keys() <= places.keys() and all(is_read_here(plan, places[name], one) for name, one in value.items())
    if isinstance(value, list):
        how, items, *_ = node.list
        return how != "raw" and all(map(is_read_here, itertools.repeat(plan), items if how == "row" else itertools.repeat(items), value))
    way = getattr(node, {bool: "boolean", int: "whole", float: "float", str: "string"}.get(type(value), "null"))
    while way[0] in ("first", "then"):
        way = way[1][0] if way[0] == "first" else way[1]
    return way[0] != "json"


class Simple(BaseModel):
    size: int
    kind: typing.Literal["simple"] = "simple"


class Around1(BaseModel):
    """Has a member of a type that is inside of itself."""
    simple: Simple | None = None
    more: "list[Around1]" = []


ID = "12345678-1234-4234-8234-123456789012"
READ_HERE = [
    (None, None), (typing.Any, {"a": [1, None]}), (bool, True), (int, 5), (int, -5), (float, 5.5), (float, 5), (str, "a"), (datetime.datetime, "2026-12-24T10:00:00Z"), (datetime.datetime, "2026-12-24T10:00:00"), (datetime.datetime, "2026-12-24T10:00:00.5+01:00"),
    (datetime.datetime, "2026-12-24T10:00:00.123456-05:30"), (datetime.date, "2026-12-24"), (uuid.UUID, ID),
    *((typing.Annotated[int, Field(**limits)], 5) for limits in ({"ge": 5}, {"gt": 4}, {"le": 5}, {"lt": 6}, {"ge": 1, "lt": 9}, {"ge": 5, "gt": 4, "le": 5, "lt": 6}, {"gt": 2 - 2**63, "lt": 2**63 - 2}, {"description": "how many"})),
    *((typing.Annotated[float, Field(**limits)], value) for limits in ({"ge": 5}, {"gt": 4.5}, {"le": 5.5}, {"lt": 6}, {"ge": 1, "lt": 9}, {"allow_inf_nan": True}) for value in (5, 5.5)), (pydantic.StrictFloat, 5.5),
    *((typing.Annotated[str, Field(**limits)], "abc") for limits in ({"min_length": 3}, {"max_length": 3}, {"min_length": 1, "max_length": 3})), (pydantic.StrictStr, "a"), (pydantic.StrictInt, 5), (pydantic.StrictBool, False),
    (typing.Literal["a", 1], "a"), (typing.Literal["a", 1], 1), (Mood, "good"), (Step, 2), (Shade, "a"), (int | None, None), (int | None, 5), (str | None, "a"), (Simple | None, None), (Simple | None, {"size": 5}),
    (int | str, 5), (int | str, "a"), (str | int, 5), (float | str, 5.5), (int | float, 5), (int | float, 5.5), (bool | int, True), (bool | int, 5), (bool | str, "a"), (typing.Literal["a"] | int, 5), (typing.Literal["a"] | int, "a"), (int | list[int], [5]), (int | list[int], 5),
    (int | Simple, {"size": 5}), (typing.Annotated[int, Field(gt=1)] | str, 5), (Mood | None, "good"), (datetime.date | None, "2026-12-24"),
    (list, [1]), (list[int], [5, 6]), (typing.Annotated[list[int], Field(max_length=3)], [5]), (typing.Annotated[list[int], Field(min_length=1)], [5]), (set[int], [5]), (set, [5]), (frozenset[str], ["a"]), (tuple[int, str], [1, "a"]), (tuple[int, ...], [1, 2]), (tuple[()], []),
    (dict, {"a": 1}), (dict[str, float], {"a": 1.5}), (typing.Annotated[dict[str, int], Field(min_length=1)], {"a": 1}), (dict[str, list[Simple]], {"a": [{"size": 5}]}),
    (Simple, {"size": 5, "kind": "simple"}), (list[Simple], [{"size": 5}]), (list[Simple | None], [{"size": 5}, None]), (Page[Simple], {"content": {"size": 5}}), (Page[int], {"content": 5}), (Around1, {"simple": {"size": 5}, "more": [{"more": []}]}),
    (Cat | Dog, CAT), (Cat | Dog, DOG), (typing.Annotated[Cat | Dog, Field(discriminator="kind")], DOG), (list[Cat | Dog], [CAT, DOG]), (Names, ["a"]), (list[Names], [["a"]]), (Names | None, ["a"]), (RootModel[int], 5), (RootModel[dict[str, int]], {"a": 5}),
    (typing.Annotated[int, AfterValidator(abs)], 5), (typing.Annotated[list[int], AfterValidator(sum)], [5]), (typing.Annotated[dict[str, int], AfterValidator(len)], {"a": 5}), (typing.Annotated[str, AfterValidator(str.upper)], "a"), (typing.Annotated[int, PlainSerializer(str)], 5),
]


@pytest.fixture
def asked(monkeypatch):
    """The texts that pydantic gets to read, for all types that nobody has used before."""
    types, texts = boltjson._with_types(), []
    describe = types.describe

    def counted(part):
        if type(part) not in (tuple, list):
            return part
        part = type(part)(map(counted, part))
        if len(part) > 1 and type(part[0]) is str and part[0] in ("json", "raw") and callable(part[1]):
            return (part[0], lambda text: texts.append(bytes(text)) or part[1](text), *part[2:])
        return part

    monkeypatch.setattr(types, "describe", lambda *given: counted(describe(*given)))
    return texts


@only_if_made_here
@pytest.mark.parametrize("kind, value", READ_HERE, ids=str)
def test_usual_values_are_read_here(kind, value, asked):
    """Pydantic would do that as well, but a lot slower. Nobody else would tell if this did not work any more."""
    for model in pydantic.create_model("New", x=(kind, ...)), pydantic.create_model("New", x=(kind, Field(None, alias="x")), y=(int, 5)):
        plan = Plan("strict", False)
        assert is_read_here(plan, plan.add(model), {"x": value})
        document = json.dumps({"x": value})
        right = model.model_validate_json(document)
        assert difference(boltjson.loads(document, type=model), right) is None
        assert difference(boltjson.loads(f"[{document}, {document}]", type=list[model]), [right, right]) is None
        assert asked == []
    # And this is what it looks like if it does not work.
    plan, odd = Plan("strict", False), pydantic.create_model("New", x=(decimal.Decimal, ...))
    assert not is_read_here(plan, plan.add(odd), {"x": 5})
    assert boltjson.loads('{"x": 5}', type=odd) == odd(x=5) and asked == [b"5"]


FILTER = {"op": "and", "filters": [{"op": "is", "field": "a", "value": 1}, {"op": "not", "filter": {"op": "or", "filters": [
    {"op": "is", "field": "b", "value": "x"}, {"op": "and", "filters": []}]}}]}


@pytest.mark.parametrize("is_tagged", [False, True])
@pytest.mark.parametrize("first", range(4))
def test_models_that_know_each_other_by_name(first, is_tagged):
    """That is the usual way to write something like this. Such models are not complete before somebody needs them, and none of
    them can be left to pydantic only because it is not this one's turn yet."""
    class Is(BaseModel):
        op: typing.Literal["is"]
        field: str
        value: str | int

    class And(BaseModel):
        op: typing.Literal["and"]
        filters: list["Filter"]

    class Or(BaseModel):
        op: typing.Literal["or"]
        filters: list["Filter"]

    class Not(BaseModel):
        op: typing.Literal["not"]
        filter: "Filter"

    kinds = [Is, And, Or, Not]
    Filter = typing.Union[tuple(kinds[first:] + kinds[:first])]
    if is_tagged:
        Filter = typing.Annotated[Filter, Field(discriminator="op")]
    assert [kind.__pydantic_complete__ for kind in kinds] == [True, False, False, False]
    plan = Plan("strict", False)
    assert is_read_here(plan, plan.add(Filter), FILTER) == MAKES_MODELS
    assert not MAKES_MODELS or all(kind.__pydantic_complete__ for kind in kinds)
    for kind in kinds:
        kind.model_rebuild()  # This has to be done where the names are, and `outcome` does not know them.
    adapter = TypeAdapter(Filter)
    # The same goes for boltjson if Python 3.10 leaves the name in `list["Filter"]` as it is. So this has to come first.
    wrong = json.dumps(FILTER).replace('"field"', '"Field"').replace('"or"', '"OR"')
    assert boltjson.loads(wrong, type=Filter, repair=True) == adapter.validate_python(FILTER)
    for value in FILTER, FILTER["filters"][0], FILTER["filters"][1], {"op": "and", "filters": 5}, {"op": "xor"}:
        text, right = json.dumps(value), outcome(adapter.validate_json, json.dumps(value))
        assert is_the_same(outcome(boltjson.loads, text, type=Filter), right), text
        assert is_the_same(outcome(boltjson.loads, text, type=Filter, repair=True), right), text


@pytest.mark.skipif(PYDANTIC < (2, 11), reason="the inner model is also complete then")
def test_a_name_that_only_the_outer_model_knows():
    """Pydantic has found it when it has made the outer model. Nobody else can, but this is no reason for an error."""
    def make():
        class Inner(BaseModel):
            value: "Hidden"

        class Hidden(BaseModel):
            size: int

        class Outer(BaseModel):
            inner: Inner
            other: int = 0

        Outer.model_rebuild(_types_namespace={"Hidden": Hidden, "Inner": Inner})
        return Outer, Inner

    Outer, Inner = make()
    assert Outer.__pydantic_complete__ and not Inner.__pydantic_complete__
    for text in ('{"inner": {"value": {"size": 5}}}', '{"inner": {"value": {"size": "5"}}, "other": 1}', '{"inner": {"value": 5}}'):
        right = outcome(Outer.model_validate_json, text)
        assert is_the_same(outcome(boltjson.loads, text, type=Outer), right), text
        assert is_the_same(outcome(boltjson.loads, text, type=Outer, repair=True), right), text
    assert not Inner.__pydantic_complete__


@pytest.mark.parametrize("repair", [False, True])
def test_names_in_a_function(repair):
    """Pydantic looks for them in the function where it is called, and here, that is the one that calls boltjson."""
    class Holder(BaseModel):
        model_config = ConfigDict(str_strip_whitespace=True)
        inner: "Inner"
        more: "list[Inner] | dict[str, Inner]" = []

    @dataclasses.dataclass
    class Inner:
        name: str
        next: "Inner | None" = None

    class Names(RootModel["list[Holder]"]):
        pass

    @checked_dataclass
    class Checked:
        holders: "dict[str, Holder]"

    text = '{"inner": {"name": " a ", "next": {"name": "b "}}, "more": {"x": {"name": " c"}}}'
    if repair:
        text = text.replace('"next"', '"Next"').replace('"more"', '"MORE"')
    right = Holder(inner=Inner("a", Inner("b")), more={"x": Inner("c")})
    # The first one of these has to find everything.
    for kind, document, value in [
        (list[typing.Annotated[Holder, Field(description="nothing to check")]], f"[{text}]", [right]),
        (typing.Annotated[list[Holder], Field(min_length=1)], f"[{text}]", [right]), (Names, f"[{text}]", Names([right])), (Holder, text, right),
        (Checked, f'{{"holders": {{"x": {text}}}}}', Checked({"x": right})),
    ]:
        assert boltjson.loads(document, type=kind, repair=repair) == value


@pytest.mark.parametrize("repair", [False, True])
def test_names_in_a_function_with_a_rule_first(repair):
    """Here, the first type is one that only pydantic knows how to read."""
    class Holder(BaseModel):
        inner: "Inner"

    class Inner(BaseModel):
        size: "Size"

    Size = typing.Annotated[int, Field(gt=1)]
    assert boltjson.loads('[{"inner": {"size": 5}}]', type=typing.Annotated[list[Holder], Field(min_length=1)], repair=repair) == [Holder(inner=Inner(size=5))]
    with pytest.raises(boltjson.ValidationError):
        boltjson.loads('[{"inner": {"size": 1}}]', type=typing.Annotated[list[Holder], Field(min_length=1)], repair=repair)


SETTINGS = [
    {}, {"validate_default": True}, {"use_enum_values": True}, {"str_strip_whitespace": True}, {"str_to_upper": True}, {"str_to_lower": True}, {"str_max_length": 2}, {"str_min_length": 1}, {"strict": True}, {"allow_inf_nan": False},
    {"coerce_numbers_to_str": True}, {"extra": "forbid"}, {"extra": "allow"}, {"frozen": True}, {"validate_assignment": True}, {"revalidate_instances": "always"}, {"hide_input_in_errors": True}, {"defer_build": True}, {"val_json_bytes": "base64"},
    {"regex_engine": "python-re"}, {"str_strip_whitespace": False, "strict": False}, {"title": "Other"}, {"use_attribute_docstrings": True}, {"from_attributes": True}, {"loc_by_alias": False},
]


@pytest.mark.parametrize("settings", SETTINGS, ids=str)
def test_settings(settings):
    class New(BaseModel):
        model_config = ConfigDict(**settings)
        number: int = "5"  # Pydantic only looks at these if it is told to.
        word: str = " a "
        mood: Mood = "good"
        words: list[str] = [1, " b "]
        # Both of them get this value.
        one: int = Field(0, alias="same")
        other: typing.Any = Field(None, alias="same")
        checked: int = Field("7", validate_default=True)

    class Around(BaseModel):
        inside: New
        more: list[New] = []

    for value in ['"number": 6', '"number": "6"', '"word": " B "', '"word": ""', '"word": 5', '"mood": "good"', '"words": [" C ", ""]', '"same": 5', '"same": "5"', '"checked": 1', '"unknown": 5', '"one": 5', ""]:
        for more in ("", '"words": []', '"word": "abc"'):
            inside = f"{{{', '.join(filter(None, [value, more]))}}}"
            for kind, text in (New, inside), (Around, f'{{"inside": {inside}, "more": [{{}}, {inside}]}}'), (list[New], f"[{inside}, {{}}]"):
                right, result = outcome(TypeAdapter(kind).validate_json, text), outcome(boltjson.loads, text, type=kind)
                if isinstance(right, ValueError):
                    assert isinstance(result, boltjson.ValidationError), (text, result)
                else:
                    assert difference(result, right) is None and repr(result) == repr(right), (text, result, right)
                    assert difference(outcome(boltjson.loads, text, type=kind, repair=True), right) is None, text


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


class Fox(BaseModel):
    kind: typing.Literal["fox", "żółw"] = "fox"
    cat: Cat | None = None


class Hen(BaseModel, populate_by_name=True):
    kind: typing.Literal["hen"] = Field(alias="type")


class HenByAlias(BaseModel):
    of_kind: typing.Literal["hen"] = Field(alias="kind")


class Egg(BaseModel):
    kind: str
    size: int = 1


class Two(BaseModel):
    one: Cat | Dog
    more: list[Cat | Fox] = []


TAGGED = [
    Cat | Dog, Cat | Dog | None, Dog | Cat | Fox, Cat | Hen, Cat | HenByAlias, Cat | Egg, Egg | Cat, Cat | Fox | Egg, Cat | dict[str, int], Cat | Plain,
    Cat | int | str | Dog, Fox | list[Cat | Dog], typing.Annotated[Cat | Dog, Field(description="only for people")], typing.Annotated[Cat | Dog | Fox, Field(discriminator="kind")],
    typing.Annotated[Cat | typing.Annotated[Dog | Fox, Field(discriminator="kind")], Field(discriminator="kind")], Two, Names | Cat | Dog,
]


@pytest.mark.parametrize("kind", TAGGED)
def test_a_member_can_say_which_model_it_is(kind):
    """Nobody has to tell pydantic that. It tries all of them, so what comes out has to be the same."""
    validate = pydantic.TypeAdapter(kind).validate_json
    cat, others = '"kind": "cat"', ['"lives": 5', '"age": 5', '"kind": "dog"', '"kind": "fox"', '"kind": null', '"Kind": "dog"', '"type": "hen"', r'"k\u0069nd": "dog"', r'"kind": "do\u0067"', '"size": "7"', '"cat": {"kind": "cat", "lives": 1}']
    parts = [[cat], [cat, others[0]], [others[0], cat], [cat, cat, others[0]], *([one] for one in others), *([cat, others[0], one] for one in others), *([one, others[0], cat] for one in others), *([others[2], others[1], one] for one in others)]
    documents = ["{" + ", ".join(part) + "}" for part in parts]
    documents += [f'{{"one": {one}, "more": [{one}, {documents[1]}, {one}]}}' for one in documents] + ["{}", "[]", "5", '"cat"', "null", "[" + ", ".join(documents) + "]"]
    for text in documents:
        # Which one of two equal names counts in 2.10 depends on the order of the members.
        is_unclear = "Kind" in text or "type" in text or PYDANTIC < (2, 11) and len(re.findall(r'"k(?:i|\\u0069)nd"', text)) > 1
        right, result = outcome(validate, text), outcome(boltjson.loads, text, type=kind)
        if isinstance(right, ValueError):
            assert isinstance(result, boltjson.ValidationError), (text, result)
        else:
            assert difference(result, right) is None and repr(result) == repr(right), (text, result, right)
            assert is_unclear or difference(outcome(boltjson.loads, text, type=kind, repair=True), right) is None, text


def test_why_it_is_none_of_the_models():
    """Pydantic takes each of these for something else than what they look like, or for nothing at all. The error says what is wrong with the class that comes closest. And
    a name that was put right for one of the models never becomes a name in a dict."""
    small = typing.Annotated[int, Field(le=3)]
    both, large, one = class_of("models", "Both", max_size=(small, 0), min_size=(int, 0)), class_of("models", "Large", max_size=(int, 0), min_size=(int, 0)), class_of("models", "One", max_size=(small, 0))
    anything, too_large, no_number = dict[str, typing.Any], "Input should be less than or equal to 3", "Input should be a valid integer"
    for kind, size, right in [
        (both | one | anything, 9, ("maxSize", too_large)), (one | both | anything, 9, ("maxSize", too_large)), (large | one | anything, 9, ("minSize", no_number)), (large | one, 9, ("minSize", no_number)), (both | one, 9, ("maxSize", too_large)),
        (both | one | anything, 2, ("minSize", no_number)), (large | one | anything, 2, ("minSize", no_number)), (both | one, 2, ("minSize", no_number)), (one | both, 2, one(max_size=2)), (one | both | anything, 2, one(max_size=2)),
    ]:
        text = f'{{"maxSize": {size}, "minSize": "zz"}}'
        around = class_of("models", "Around", it=kind)
        for document, whole, path in [(text, kind, ()), (f'{{"it": {text}}}', around, ("it",)), (f'[{{"it": {text}}}]', list[around], (0, "it"))]:
            assert difference(boltjson.loads(document, type=whole), pydantic.TypeAdapter(whole).validate_json(document)) is None
            if isinstance(right, BaseModel):
                value = boltjson.loads(document, type=whole, repair=True)
                for step in path:
                    value = value[step] if step == 0 else getattr(value, step)
                assert difference(value, right) is None, (kind, document)
                continue
            with pytest.raises(boltjson.ValidationError, match=right[1]) as caught:
                boltjson.loads(document, type=whole, repair=True)
            assert caught.value.path == (*path, right[0]), (kind, document)
            assert document[caught.value.pos:].startswith(("9", '"zz"')), (kind, document)


def test_pydantic_takes_another_one_for_the_same_text():
    """The numbers are fine for the first model, but in JSON, the names of a dict are always texts. So pydantic rather takes the dict, where nothing has to be changed. There is nothing
    that `repair=True` could do about it, so it stays what it is without it."""
    numbers, other, anything = class_of("models", "Numbers", y=dict[int, str]), class_of("models", "Other", z=(int, 0)), dict[str, typing.Any]
    for text in ('{"y": {"2": 5}}', '{"y": [{"2": "b"}]}'):
        for kind, right in [(numbers | other | anything, other()), (numbers | other, numbers(y=json.loads('{"2": "5"}' if "5" in text else '{"2": "b"}')))]:
            assert difference(boltjson.loads(text, type=kind), other()) is None
            assert difference(boltjson.loads(text, type=kind, repair=True), right) is None


class Group(BaseModel):
    group_name: str
    the_items: "list[Group | AnyGroup | Words | dict[str, int]]" = []


class AnyGroup(BaseModel):
    group_name: str
    the_items: list[typing.Any] = []


class Words(BaseModel):
    words: str


def test_there_is_no_time_to_ask_about_all_models():
    """Each of the objects has to be read again by pydantic with everything in it. This only goes so far, and then an error is better than a guess."""
    def groups(depth):
        text = '{"Words": "y"}'
        for _ in range(depth):
            text = f'{{"groupName": "x", "theItems": [{text}, {{"Words": "x"}}, {{"a": 1}}]}}'
        return text

    value = boltjson.loads(groups(20), type=Group | AnyGroup | Words, repair=True)
    for _ in range(20):
        assert type(value) is Group
        value, words, other = value.the_items
        assert words == Words(words="x") and other == {"a": 1}
    assert value == Words(words="y")
    with pytest.raises(boltjson.ValidationError, match="looks like an object .(Group|AnyGroup|Words)., but asking pydantic about it takes too long"):
        boltjson.loads(groups(85), type=Group | AnyGroup | Words, repair=True)


class Moments(BaseModel):
    at: datetime.datetime | None


class Days(BaseModel):
    at: datetime.date


@pytest.mark.parametrize("day", ["2026-12-24", "2024-02-29", "2025-02-29", "0001-01-01", "9999-12-31", "0000-01-01", "2026-1-05", "20261224", "+2026-12-24", "2026/12/24"])
def test_dates(day):
    """The usual ones are read by boltjson. What comes out is the same as from pydantic, with the same kind of time zone."""
    times = ["", "18:30:00", "18:30", "00:00:00", "23:59:59", "24:00:00", "18:60:00", "18:30:60", "8:30:00", "18.30.00"]
    parts = ["", ".5", ".123456", ".000001", ".1234567", ".", ",5", ".5x"]
    zones = ["", "Z", "z", "+00:00", "-00:00", "+01:00", "-05:30", "+23:59", "-23:59", "+24:00", "+0100", "+01", "+1:00", " Z", "Z ", "UTC", "+01:60", "\u221205:00"]
    for between in "T", "t", " ", "_", "":
        for text in (day + between + time + part + zone for time in times for part in parts for zone in zones):
            for kind in Moments, Days:
                document = f'{{"at": "{text}"}}'
                right, result = outcome(kind.model_validate_json, document), outcome(boltjson.loads, document, type=kind)
                if isinstance(right, ValueError):
                    assert isinstance(result, boltjson.ValidationError), (text, result)
                else:
                    assert repr(result) == repr(right) and result == right, (text, result, right)
                    assert type(getattr(result.at, "tzinfo", None)) is type(getattr(right.at, "tzinfo", None))


class WithId(BaseModel):
    id: uuid.UUID


@pytest.mark.parametrize("text", [
    "12345678-1234-4234-8234-123456789abc", "12345678-1234-4234-8234-123456789ABC", "123456781234423482341234567890aB", "00000000-0000-0000-0000-000000000000", "ffffffff-ffff-ffff-ffff-ffffffffffff",
    "{12345678-1234-4234-8234-123456789012}", "urn:uuid:12345678-1234-4234-8234-123456789012", "12345678-1234-4234-8234-12345678901", "12345678-1234-4234-8234-1234567890123", "12345678-1234-4234-82341-23456789012",
    "12345678_1234_4234_8234_123456789012", "g2345678-1234-4234-8234-123456789012", "1234567812344234-8234-12345678901200", "", "5", " 2345678-1234-4234-8234-123456789012", "+2345678-1234-4234-8234-123456789012", "12345678-1234-4234-8234-12345678901\u0663",
])
def test_uuids(text):
    document = f'{{"id": "{text}"}}'
    right = outcome(WithId.model_validate_json, document)
    for kind in WithId, dataclasses.make_dataclass("WithId", [("id", uuid.UUID)]):
        result = outcome(boltjson.loads, document, type=kind)
        if isinstance(right, ValueError) or kind is not WithId and len(text) not in (32, 36):
            assert isinstance(result, boltjson.ValidationError)
            continue
        # Before 2.13, pydantic says of all of them that they are safe. Python says that it does not know.
        is_safe = right.id.is_safe if kind is WithId else uuid.UUID(text).is_safe
        assert repr(result.id) == repr(right.id) and hash(result.id) == hash(right.id) and result.id.is_safe is is_safe
        assert (result.id.version, result.id.hex, pickle.loads(pickle.dumps(result.id))) == (right.id.version, right.id.hex, right.id)


class Usual(BaseModel):
    price: float
    item_count: int = 1


class WithInfo(Usual):
    @pydantic.field_validator("price")
    @classmethod
    def check(cls, value, info):
        return value


class WithInit(Usual):
    def __init__(self, **values):
        super().__init__(**values)


class WithPath(Usual):
    other: int = Field(0, validation_alias=AliasPath("a", 0))


class WithEarly(Usual):
    price: typing.Annotated[float, BeforeValidator(lambda value: value)]


class WithBefore(Usual):
    @pydantic.model_validator(mode="before")
    @classmethod
    def check(cls, values):
        return values


class WithWrap(Usual):
    @pydantic.model_validator(mode="wrap")
    @classmethod
    def check(cls, values, handler):
        return handler(values)


def test_something_around_a_model_that_keeps_all_members():
    class Keeps(BaseModel, extra="allow"):
        size: int = 5

    class Needs(Keeps):
        name: str

    class Early(Keeps):
        """Only pydantic can read this one, so nobody else knows what it needs."""
        name: str

        @pydantic.model_validator(mode="before")
        def early(cls, data):
            return data

    text = '{"result": {"name": "x", "size": "7"}}'
    # It takes any name, so this fits already.
    assert boltjson.loads(text, type=Keeps, repair=True) == Keeps(result={"name": "x", "size": "7"})
    # But this one cannot be made of the outer object, because it needs a name.
    assert boltjson.loads(text, type=Needs, repair=True) == Needs(name="x", size=7)
    assert boltjson.loads(text, type=Needs | None, repair=True) == Needs(name="x", size=7)
    assert boltjson.loads('{"Name": "x", "more": {"name": "y"}}', type=Needs, repair=True) == Needs(name="x", more={"name": "y"})
    for kind, message in (Needs, "name is missing"), (Early, "name is missing"):
        with pytest.raises(boltjson.ValidationError, match=message):
            boltjson.loads('{"result": {"title": "x"}}', type=kind, repair=True)
    with pytest.raises(boltjson.ValidationError, match="name is missing"):
        boltjson.loads(text, type=Early, repair=True)


@pytest.mark.parametrize("kind", [Usual, WithInfo, WithInit, WithPath, WithEarly, WithBefore, WithWrap])
def test_repair_if_pydantic_reads_the_model(kind):
    """A function that comes before all others may be waiting for the names and values just as they are."""
    assert boltjson.loads("{price: 9.5, 'item_count': 2", type=kind, repair=True) == kind(price=9.5, item_count=2)
    if kind in (WithBefore, WithWrap):
        with pytest.raises(boltjson.ValidationError, match="price is missing"):
            boltjson.loads('{"Price": 9.5, "itemCount": 2}', type=kind, repair=True)
    else:
        assert boltjson.loads('{"Price": "9.5 ", "itemCount": "2"}', type=kind, repair=True) == kind(price=9.5, item_count=2)


class Sees(RootModel[typing.Annotated[int, AfterValidator(lambda value, info: (value, sorted(info.data or ())))]]):
    pass


class SeesAsWell(RootModel[list[Sees]]):
    pass


@pytest.mark.parametrize("part", [Sees, Sees | None, Sees | str, list[Sees], dict[str, Sees], SeesAsWell, SeesAsWell | int])
def test_a_root_model_sees_the_members_around_it(part):
    """It has none of its own."""
    kind = pydantic.create_model("Around", a=(int, 1), b=(part, None), c=(part, None))
    assert not is_made_here(kind)
    values = ["5", "[5, 6]", '{"x": 5}', '"5"', "null"]
    for one, other in itertools.product(values, repeat=2):
        for text in (f'{{"a": 1, "b": {one}, "c": {other}}}', f'{{"c": {one}, "b": {other}}}', f'{{"b": {one}}}'):
            right = outcome(kind.model_validate_json, text)
            for repair in False, True:
                result = outcome(boltjson.loads, text, type=kind, repair=repair)
                if not isinstance(right, Exception):
                    assert repr(result) == repr(right), text
                elif not repair:
                    assert isinstance(result, boltjson.ValidationError)


def test_names_in_another_style_where_pydantic_reads():
    """Pydantic would not say anything about them, so somebody has to notice that they are there."""
    class First(BaseModel):
        a: int = 0

    class Second(BaseModel):
        big_name: int = 0

    class Pair(RootModel[tuple[First, Second]]):
        pass

    class Both(BaseModel):
        # These are the same in another style, but it is the same member.
        big_name: int = Field(0, validation_alias=AliasChoices("bigName", "big_name"))
        other: int = 0

    for text, kind, value in [
        ('[{"a": 1}, {"BigName": 2}]', Pair, Pair((First(a=1), Second(big_name=2)))),
        ('[{"A": 1}, {"big_name": 2}]', Pair, Pair((First(a=1), Second(big_name=2)))),
        ('[{"BigName": 1}, {"big_name": 2}]', Pair, Pair((First(), Second(big_name=2)))),
        ('{"BigName": 2}', Both, Both(bigName=2)), ('[{"BigName": 2}, {"big_name": 3}]', list[Both], [Both(bigName=2), Both(bigName=3)]),
        ('{"BigName": 2, "other": 5}', Both, Both(bigName=2, other=5)),
    ]:
        assert boltjson.loads(text, type=kind, repair=True) == value


class ByOtherNames(BaseModel):
    user_id: int = Field(validation_alias=AliasChoices("uid", "user_id", "ident"))


class ByBothNames(BaseModel, populate_by_name=True):
    user_id: int = Field(alias="userId")


class WithExtra(BaseModel, extra="allow"):
    user_id: int
    name: str = "x"


class WithoutExtra(BaseModel, extra="forbid"):
    user_id: int
    name: str = "x"


def read_by_pydantic(kind):
    """The same model, but only pydantic can make it."""
    return type(kind.__name__, (kind,), {"__module__": __name__, "same": pydantic.model_validator(mode="after")(lambda self, info: self)})


class WithName(BaseModel):
    user_id: int
    name: str = "x"


BY_NAME = [WithName, ByOtherNames, ByBothNames, WithExtra]


@pytest.mark.parametrize("kind", [*BY_NAME, *map(read_by_pydantic, BY_NAME), WithName | Item, read_by_pydantic(WithName) | Item | None, list[ByOtherNames | ByBothNames]], ids=str)
def test_the_right_name_is_there_as_well(kind):
    """A document that is fine for pydantic stays what it is, also if there are other names in it that are nearly the same."""
    read, count = TypeAdapter(kind).validate_json, 0
    for right in ("user_id", "userId", "uid"):
        for others in [{"UserId": "abc"}, {"userId": 7}, {"USER-ID": None}, {"UserId": [{"UserId": 1}]}, {"UserId": 7, "User_Id": {"a": 1}}, {"Uid": "x", "USER-ID": "y", "name": "z"}, {"ident": 8, "UID": "x"}]:
            for order in itertools.permutations([(right, 5), *(pair for pair in others.items() if pair[0] != right)]):
                text = "{" + ", ".join(f"{json.dumps(name)}: {json.dumps(value)}" for name, value in order) + "}"
                text = f"[{text}, {text}]" if typing.get_origin(kind) is list else text
                value = outcome(read, text)
                if not isinstance(value, ValueError):
                    assert difference(boltjson.loads(text, type=kind, repair=True), value) is None, text
                    count += 1
    assert count > 10


@pytest.mark.parametrize("kind", [WithoutExtra, read_by_pydantic(WithoutExtra), list[WithoutExtra]], ids=str)
def test_the_right_name_is_there_as_well_but_others_are_forbidden(kind):
    """Then the other one is just one more name that must not be there. If it is the only one, it is fine."""
    around = "[%s]" if typing.get_origin(kind) is list else "%s"
    for text in ('{"user_id": 5, "userId": 5}', '{"userId": 5, "user_id": 5}', '{"UserId": "x", "user_id": 5}', '{"user_id": 5, "Name": "x", "name": "x"}'):
        with pytest.raises(boltjson.ValidationError, match="(userId|UserId|Name): Extra inputs are not permitted"):
            boltjson.loads(around % text, type=kind, repair=True)
    for text in ('{"userId": 5}', '{"UserId": "5", "Name": "x"}', '{"user_id": 5}'):
        value = boltjson.loads(around % text, type=kind, repair=True)
        assert (value[0] if around != "%s" else value).user_id == 5


# Two types and a value for the second one, as in test_types_repair.py. The rules of pydantic are different, so there are others.
ALIKE = [
    (list[int], list[str], '["5"]'), (list[bool], list[int], "[1]"), (list[typing.Literal["a"]], list[str], '["A"]'), (dict[str, bool], dict[str, str], '{"a": "yes"}'),
    (datetime.datetime, datetime.date, '"2026-12-24"'), (list[datetime.date], list[str], '["2026/12/24"]'), (list[str], list[int], "[5]"), (list[int], list[decimal.Decimal], "[1.10, 5]"),
    (list[Usual], list[dict[str, str]], '[{"UserId": "5"}]'),
]


@pytest.mark.parametrize("base", [BaseModel, None], ids=["models", "dataclasses"])
@pytest.mark.parametrize("first, second, value", ALIKE, ids=str)
def test_what_is_fine_stays_what_it_is(base, first, second, value):
    """If values may be changed, both of them could take this object. But one of them can take it as it is."""
    def make(name, kind):
        if base:
            return pydantic.create_model(name, a=(kind, ...), b=(int, 0))
        return dataclasses.make_dataclass(name, [("a", kind), ("b", int, 0)])

    one, other = make("One", first), make("Other", second)
    for kind in (one | other, other | one):
        for whole in (pydantic.create_model("Holder", x=(kind, ...), n=(int, ...)), pydantic.create_model("Many", x=(list[kind], ...), n=(int, ...))):
            for inside in (f'{{"a": {value}}}', f'{{"b": 7, "a": {value}}}'):
                many = f"[{inside}, {inside}]" if whole.__name__ == "Many" else inside
                right = whole.model_validate_json(f'{{"x": {many}, "n": 5}}')
                assert type(right.x[0] if whole.__name__ == "Many" else right.x) is other
                for text in (f'{{"x": {many}, "N": 5}}', f'{{"x": {many}, "n": " 5 ",}}', f'{{"X": {many}, "n": 5}}', f'{{"result": {{"x": {many}, "n": 5}}}}', f'{{"x": {json.dumps(many)}, "n": 5}}'):
                    assert difference(boltjson.loads(text, type=whole, repair=True), right) is None, text
        if base:
            text = f'{{"a": {value}}}'
            right = TypeAdapter(kind).validate_json(text)
            for document, result in ((f'[{text}, "5"]', (right, 5)), (f"Look: [{text}, 5]!", (right, 5)), (f'[{json.dumps(text)}, 5]', (right, 5))):
                assert difference(boltjson.loads(document, type=tuple[kind, int], repair=True), result) is None, document


class Bits(enum.Flag):
    A = 1
    B = 2
    C = 4


class TakesAll(enum.Enum):
    A = 1
    B = "x"

    @classmethod
    def _missing_(cls, value):
        return cls.A


class NoFloats(enum.Enum):
    A = 1

    @classmethod
    def _missing_(cls, value):
        if isinstance(value, float):
            raise TypeError  # A `Flag` does this in Python 3.10, and it does not mean that there is no such value.


class Extra(BaseModel):
    first_name: str = ""


ONE_VALUE = [int, float, str, bool, datetime.date, datetime.timedelta, decimal.Decimal, typing.Literal[1], Bits, TakesAll, NoFloats, typing.Annotated[int, Field(gt=2)]]


@pytest.mark.parametrize("first", ONE_VALUE, ids=str)
def test_a_value_for_several_types_stays_as_it_is(first):
    """Pydantic has its own rules for the type that a value is meant for. For `float | int`, "3" is 3.0, and for `int | Bits`, -3 is no Bits.
    This stays the same if something else in the document is not as it should be."""
    count = 0
    for second in ONE_VALUE[:ONE_VALUE.index(first)] + ONE_VALUE[ONE_VALUE.index(first) + 1:]:
        union = typing.Union[first, second]
        for kind, options, form in [
            (union, {}, "{0}"), (list[union], {}, "[{0}]"), (dict[str, union], {}, '{{"k": {0}}}'), (typing.Annotated[union, pydantic.Strict()], {}, "{0}"),
            (union, {"config": {"strict": True}}, "{0}"), (union, {"config": {"coerce_numbers_to_str": True}}, "{0}"), (typing.Annotated[union, Field(union_mode="left_to_right")], {}, "{0}"),
            (union, {"base": ModelInit}, "{0}"),
        ]:
            base = {"__base__": options["base"]} if "base" in options else {"__config__": options.get("config")}
            try:
                model = pydantic.create_model("Holder", value=(kind, ...), more=(Extra, ...), **base)
            except RuntimeError:
                continue  # Some types cannot be strict.
            for value in ("-3", "1", "7", "1.5", "2.0", '"x"', '"3"', '"1"', "true", '"yes"', '"2026-12-24"', '"P1D"', "1735084800", '""'):
                text = f'{{"value": {form.format(value)}, "more": {{"first_name": "x"}}}}'
                try:
                    right = model.model_validate_json(text)
                except (ValueError, TypeError):
                    continue  # In Python 3.10, it is a TypeError if a `Flag` gets 1.5.
                assert difference(boltjson.loads(text.replace("first_name", "firstName"), type=model, repair=True), right) is None, (kind, text)
                count += 1
    assert count > 300


def test_a_whole_number_for_a_float_or_something_else():
    """Pydantic gets it as it is. But before 2.12, a very large one has to be a float already."""
    union = typing.Annotated[float | Mood, Field(description="only for people")]
    for kind in (float, float | Mood, union, union | None, union | bool):
        holder = pydantic.create_model("Holder", x=(kind, ...))
        for value, right in ("5", 5.0), ('["5"]', 5.0), ("[5]", 5.0), (str(10 ** 30), 1e30):
            assert difference(boltjson.loads(f'{{"X": {value}}}', type=holder, repair=True).x, right) is None, (kind, value)


class ModelInside(BaseModel):
    user_id: int = 0


@dataclasses.dataclass
class PlainInside:
    user_id: int = 0


class KeepsAll(BaseModel, extra="allow"):
    user_id: int = 0


@pytest.mark.parametrize("inner", [ModelInside, PlainInside, newer.TypedDict("DictInside", {"user_id": int}, total=False), PlainInside | Usual], ids=str)
def test_an_object_that_is_one_level_too_deep(inner):
    """Such a class needs no member at all, so pydantic would be happy with any object. But then, what is in there would get lost."""
    @dataclasses.dataclass
    class Plain:
        x: inner

    class Made(BaseModel):
        x: inner

    class NotMadeHere(Made):
        """Only pydantic can make this one."""
        def __init__(self, **values):
            super().__init__(**values)

    class Twice(BaseModel):
        y: Made | None

    right = boltjson.loads('{"user_id": 5}', type=inner)
    for text in ('{"result": {"user_id": 5}}', '{"result": {"userId": "5"}}', '{"a": {"b": {"user_id": 5}}}'):
        for kind, document, get in [
            (inner, text, lambda it: it), (Plain, f'{{"x": {text}}}', lambda it: it.x), (Made, f'{{"x": {text}}}', lambda it: it.x), (NotMadeHere, f'{{"x": {text}}}', lambda it: it.x),
            (pydantic.create_model("InList", x=(list[inner], ...)), f'{{"x": [{text}, {{"user_id": 1}}]}}', lambda it: it.x[0]), (Twice, f'{{"y": {{"x": {text}}}}}', lambda it: it.y.x),
            (pydantic.create_model("InDict", x=(dict[str, inner | None], ...)), f'{{"x": {{"a": null, "b": {text}}}}}', lambda it: it.x["b"]), (RootModel[list[inner]], f"[{text}]", lambda it: it.root[0]),
        ]:
            assert difference(get(boltjson.loads(document, type=kind, repair=True)), right) is None, (kind, document)
    # If there is nothing in it that this could be for, it is the same as without `repair=True`.
    for text in ("{}", '{"a": 1}', '{"a": {}}', '{"a": {"b": 1}}', '{"a": 1, "b": {"user_id": 5}}', '{"a": [{"user_id": 5}]}', '{"user_id": 7, "a": {"user_id": 5}}', '{"a": {"user_id": 5}, "user_id": 7}'):
        for kind in (Made, NotMadeHere):
            assert difference(boltjson.loads(f'{{"x": {text}}}', type=kind, repair=True), boltjson.loads(f'{{"x": {text}}}', type=kind)) is None, text


def test_models_that_keep_all_members():
    """There is a place for each of them, so nothing gets lost."""
    text = '{"x": {"result": {"user_id": 5}}}'
    for kind in KeepsAll, KeepsAll | None:
        holder = pydantic.create_model("Holder", x=(kind, ...))
        assert difference(boltjson.loads(text, type=holder, repair=True), holder.model_validate_json(text)) is None
    # Pydantic takes the first one of these two. If that is the class, then the 5 would be gone.
    for kind, usual, repaired in (
        (PlainInside | dict[str, typing.Any], PlainInside(0), PlainInside(5)),
        (dict[str, typing.Any] | PlainInside, {"result": {"user_id": 5}}, {"result": {"user_id": 5}}),
    ):
        holder = pydantic.create_model("Holder", x=(kind, ...))
        assert holder.model_validate_json(text).x == boltjson.loads(text, type=holder).x == usual
        assert boltjson.loads(text, type=holder, repair=True).x == repaired


def made_or_not(text, kind, repair):
    try:
        return boltjson.loads(text, type=kind, repair=repair)
    except boltjson.ValidationError:
        return None


@pytest.mark.parametrize("inner", [ModelInside, PlainInside, newer.TypedDict("DictInside", {"user_id": int})], ids=lambda kind: kind.__name__)
@pytest.mark.parametrize("base", [BaseModel, None], ids=["models", "dataclasses"])
@pytest.mark.parametrize("first, second, value", [
    (list[int], list[str], '["5"]'), (list[int], list[float], "[5.0]"), (list[bool], list[int], "[1]"), (dict[str, int], dict[str, str], '{"a": "5"}'), (list[Mood], list[str], '["Good"]'),
    (int, list[str], '["5"]'), (list[list[int]], list[int], "[5]"), (list[datetime.date], list[str], '["May 17, 1994"]'), (list[uuid.UUID], list[str], '["x"]'),
    (list[decimal.Decimal], list[str], '["1,250.50"]'), (list[datetime.date], list[decimal.Decimal], "[1.5]"),
], ids=str)
def test_the_class_that_needs_the_fewest_changes(first, second, value, base, inner):
    """The value needs no change for the second one. Something else in the object can be in doubt, but that is the same for both."""
    def make(name, **members):
        if base:
            return pydantic.create_model(name, **{name: (kind, ...) for name, kind in members.items()})
        return dataclasses.make_dataclass(name, members.items())

    one, two, count = make("One", a=first, m=inner), make("Two", a=second, m=inner), 0
    fine_as_they_are = ["{}", '{"user_id": 5}', '{"user_id": "5"}', '{"user_id": 5, "userId": 7}']
    others = ['{"userId": 5}', '{"result": {"user_id": 5}}', '{"result": {"userId": "5"}}', '{"more": {"user_id": "five"}}']
    only = {some: pydantic.create_model("Only", x=(some, ...)) for some in (one, two)}
    for kind in (one | two, two | one):
        holder, many, named = (pydantic.create_model(name, x=(whole, ...)) for name, whole in (("Holder", kind), ("Many", list[kind]), ("Named", dict[str, kind])))
        for other in fine_as_they_are + others:
            text = f'{{"a": {value}, "m": {other}}}'
            places = [
                (text, kind, lambda it: it), (text, list[kind], lambda it: it[0]), (f"[{text}, ]", tuple[kind], lambda it: it[0]), (f'{{"x": {text}}}', holder, lambda it: it.x),
                (f'{{"x": [{text}, {text}]}}', many, lambda it: it.x[0]), (f'{{"x": {{"y": {text}}}}}', named, lambda it: it.x["y"]),
            ]
            # If nothing has to be put right, pydantic can also take the first one: it takes some values that are written in another way.
            outside, inside = made_or_not(text, kind, False), made_or_not(f'{{"x": {text}}}', holder, False)
            for document, whole, get in places:
                fine = other in fine_as_they_are and (outside if document[:5] != '{"x":' else inside and inside.x)
                expected = made_or_not(f'{{"x": {text}}}', only[one if type(fine) is one else two], True)
                result = made_or_not(document, whole, True)
                assert (result is None) == (expected is None), document
                assert result is None or difference(get(result), expected.x) is None, document
                count += result is not None
    assert count > 70


class ModelNeeds(BaseModel):
    user_id: int


@dataclasses.dataclass
class PlainNeeds:
    user_id: int


def spaced(text):
    """The same document, but with spaces at each place where there can be some."""
    return re.sub(r'("(?:[^"\\]|\\.)*")|([\[\]{}:,])', lambda found: found[1] or f" {found[2]}\n ", text)


def placed(kind):
    """The same kind of value at several places: how a text for it becomes a document, the type of that, and where the value is then."""
    return [
        (lambda text: text, kind, lambda it: it), (lambda text: f"[{text}]", list[kind], lambda it: it[0]), (lambda text: f"Sure!\n```json\n{text}\n```", kind, lambda it: it),
        (lambda text: text[:-1] + ",}", kind, lambda it: it), (lambda text: f"[{text}, 5, ]", tuple[kind, int], lambda it: it[0]), (lambda text: spaced(f"[{text}, 5, ]"), tuple[kind, int], lambda it: it[0]),
        (lambda text: f'{{"x": {text}}}', pydantic.create_model("Holder", x=(kind, ...)), lambda it: it.x), (lambda text: f'{{"n": "5", "X": [{text}]}}', pydantic.create_model("Many", x=(list[kind], ...), n=(int, ...)), lambda it: it.x[0]),
    ]


@pytest.mark.parametrize("inner", [ModelInside, ModelNeeds, PlainInside, PlainNeeds], ids=lambda kind: kind.__name__)
def test_a_class_or_a_dict(inner):
    """The names in a dict are data, so they never become another name. And whatever the class knows must not get lost."""
    needs, is_model = inner in (ModelNeeds, PlainNeeds), issubclass(inner, BaseModel)
    cases = [
        # The text, what it is if the class comes first in the type, and what it is if the dict does. A number means that it is for the class.
        ('{"user_id": 5}', 5, {"user_id": 5}), ('{"user_id": "5"}', 5, {"user_id": 5}), ('{"user_id": 5, "zz": 6}', 5, {"user_id": 5, "zz": 6}), ('{"userId": 5}', {"userId": 5} if needs else 5, {"userId": 5}),
        ('{"userId": "5"}', {"userId": 5} if needs else 5, {"userId": 5}), ('{"zz": "five", "user_id": 5}', 5, 5), ('{"zz": "five", "userId": 5}', 5, 5),
        # Nobody knows this name, so it is what pydantic makes of it if the number is written as one.
        ('{"zz": 5}', {"zz": 5} if needs else 0, {"zz": 5}), ('{"zz": "5"}', {"zz": 5} if needs else 0, {"zz": 5}),
    ]
    kinds = [(kind, placed(kind)) for kind in (inner | dict[str, int], dict[str, int] | inner)]
    for text, *rights in cases:
        for right, (kind, places) in zip(rights, kinds):
            right = inner(user_id=right) if isinstance(right, int) else right
            for form, whole, get in places:
                if not is_model and not hasattr(whole, "model_fields"):
                    continue  # Our own rules count for these, see `test_types.py`.
                result = get(boltjson.loads(form(text), type=whole, repair=True))
                assert difference(result, right) is None, (form(text), kind)
    # What pydantic makes of it as it is stays the same if nothing would get lost.
    for text in ('{"user_id": 5}', '{"user_id": 5, "zz": 6}', '{"zz": 5}', "{}"):
        for _, places in kinds:
            form, whole, get = places[-2]
            assert difference(boltjson.loads(form(text), type=whole, repair=True), whole.model_validate_json(form(text))) is None


def test_values_of_a_dict_in_a_union():
    """They have to become what the type says, whoever makes the class next to it."""
    class NotMadeHere(BaseModel):
        user_id: int
        made: datetime.date

        def __init__(self, **values):
            super().__init__(**values)

    day = datetime.date(1994, 5, 17)
    for inner in (NotMadeHere, ModelNeeds, PlainNeeds):
        for kind in (inner | dict[str, datetime.date], dict[str, datetime.date] | inner):
            for form, whole, get in placed(kind):
                for text in ('{"a": "May 17, 1994"}', '{"a": "1994-05-17"}', '{"user_id": "1994-05-17", "b": "17 May 1994"}'):
                    result = get(boltjson.loads(form(text), type=whole, repair=True))
                    assert result == {name: day for name in result} and list(result) == list(json.loads(text)), (form(text), kind, result)


def class_of(base, called, /, **members):
    """A model or a dataclass with these members. If it has a default, that is a tuple."""
    if base == "models":
        return pydantic.create_model(called, **{name: value if isinstance(value, tuple) else (value, ...) for name, value in members.items()})
    members = sorted(members.items(), key=lambda pair: isinstance(pair[1], tuple))
    return dataclasses.make_dataclass(called, [(name, value[0], dataclasses.field(default=value[1])) if isinstance(value, tuple) else (name, value) for name, value in members])


@pytest.mark.parametrize("has_tag", [True, False], ids=["a name", "no name"])
@pytest.mark.parametrize("inner", ["models", "dataclasses"])
@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_tool_calls(base, inner, has_tag):
    """That is what they look like: the name of a tool, and then an object that is another one for each tool."""
    search, fetch = class_of(inner, "Search", query=str, max_results=(int, 10)), class_of(inner, "Fetch", url=str, with_images=(bool, False))
    easy, calm = class_of(inner, "Easy", max_results=(int, 10)), class_of(inner, "Calm", with_images=(bool, False))
    for first, second, arguments, right, number in [
        (search, fetch, '{"query": "x", "maxResults": 5}', search(query="x", max_results=5), 1), (fetch, search, '{"query": "x", "maxResults": 5}', search(query="x", max_results=5), 2),
        (search, fetch, '{"Url": "x", "withImages": "yes"}', fetch(url="x", with_images=True), 2), (easy, calm, '{"maxResults": 5}', easy(max_results=5), 1), (easy, calm, '{"withImages": true}', calm(with_images=True), 2),
        (easy, calm, '{"result": {"max_results": 5}}', easy(max_results=5), 1), (easy, str, '{"maxResults": 5}', easy(max_results=5), 1), (easy, list[str], '{"maxResults": 5}', easy(max_results=5), 1),
        (list[easy], list[calm], '[{"max_results": 4}, {"maxResults": 5}]', [easy(max_results=4), easy(max_results=5)], 1), (list[easy], calm, '{"with_images": true, "max_results": 5}', calm(with_images=True), 2),
        (dict[str, easy], dict[str, calm], '{"a": {"maxResults": 5}}', {"a": easy(max_results=5)}, 1), (easy | None, calm, '{"maxResults": 5}', easy(max_results=5), 1), (easy | None, calm, "null", None, 1),
    ]:
        tags = [{"name": typing.Literal[tag]} if has_tag else {} for tag in ("first", "second")]
        one, two = class_of(base, "One", arguments=first, **tags[0]), class_of(base, "Two", arguments=second, **tags[1])
        tag = '"name": "' + ("first", "second")[number - 1] + '", ' if has_tag else ""
        for kind in (one | two, two | one):
            for form, whole, get in placed(kind):
                for text in (f'{{{tag}"arguments": {arguments}}}', f'{{"arguments": {arguments}, {tag}"id": "call_1"}}', f'{{{tag}"Arguments": {arguments}}}'):
                    result = get(boltjson.loads(form(text), type=whole, repair=True))
                    assert type(result) is (one, two)[number - 1] and difference(result.arguments, right) is None, (form(text), kind, result)


@pytest.mark.parametrize("around", [
    lambda kind: kind, lambda kind: list[kind], lambda kind: dict[str, kind], lambda kind: kind | None, lambda kind: pydantic.create_model("Inside", more=(kind, ...)), lambda kind: dataclasses.make_dataclass("Inside", [("more", kind)]),
], ids=["the member", "a list", "a dict", "or nothing", "in a model", "in a dataclass"])
def test_what_is_inside_tells_which_model_it_is(around):
    """All of these objects are fine as they are. So `repair=True` must not change which model it is."""
    class User(BaseModel):
        id: int
        name: str

    class Admin(User):
        rights: list[str] | None = None

    class Easy(BaseModel):
        max_results: int = 10

    class Calm(BaseModel):
        with_images: bool = False

    form = {"list": "[{0}, {0}]", "dict": '{{"k": {0}}}', "Inside": '{{"more": {0}}}'}.get(getattr(around(User), "__name__", ""), "{0}")
    for first, second, inside, number in [
        (User, Admin, '{"id": 1, "name": "x", "rights": ["a"]}', 2), (User, Admin, '{"id": 1, "name": "x"}', None), (Easy, Calm, '{"with_images": true}', 2), (Easy, Calm, '{"max_results": 5, "zz": 1}', 1),
        (Easy, dict[str, int], '{"max_results": 5}', None), (Easy, dict[str, int], '{"zz": 5}', None), (Easy, Calm, '{"zz": 5}', None),
    ]:
        one, two = pydantic.create_model("One", data=(around(first), ...)), pydantic.create_model("Two", data=(around(second), ...))
        for kind in (one | two, two | one):
            text = f'{{"data": {form.format(inside)}}}'
            right = TypeAdapter(kind).validate_json(text)
            assert number is None or type(right) is (one, two)[number - 1]
            for repair in (False, True):
                assert difference(boltjson.loads(text, type=kind, repair=repair), right) is None, (text, kind)
                assert boltjson.loads(f"[{', '.join([text] * 30)}]", type=list[kind], repair=repair) == [right] * 30
            for wrong in (text[:-1] + ",}", f"Look: {text}!", f'{{"result": {text}}}', text.replace('"data"', '"Data"')):
                assert difference(boltjson.loads(wrong, type=kind, repair=True), right) is None, (wrong, kind)


class ModelInit(BaseModel):
    def __init__(self, **values):
        super().__init__(**values)


@pytest.mark.parametrize("how", ["simple", "own init", "alias path", "validator", "extra"])
def test_own_classes_with_models_inside(how):
    """Pydantic reads some of these models, but their names still tell for which class an object is."""
    def model(called, **members):
        first = next(iter(members))
        more = {"__base__": ModelInit} if how == "own init" else {"__config__": ConfigDict(extra="allow")} if how == "extra" else {}
        if how == "alias path":
            members[first] = members[first][0], Field(members[first][1], validation_alias=pydantic.AliasChoices(first, pydantic.AliasPath("way", 0)))
        elif how == "validator":
            more["__validators__"] = {"before": pydantic.field_validator(first, mode="wrap")(lambda value, handler: handler(value))}
        return pydantic.create_model(called, **more, **members)

    user, admin = model("User", id=(int, ...), name=(str, "x")), model("Admin", id=(int, ...), name=(str, "x"), rights=(list[str], []))
    easy, calm = model("Easy", max_results=(int, 10)), model("Calm", with_images=(bool, False))
    for around, form in [(lambda kind: kind, "{}"), (lambda kind: list[kind], "[{0}, {0}]"), (lambda kind: dict[str, kind], '{{"k": {}}}'), (lambda kind: kind | None, "{}")]:
        for names in (("One", "Two"), ("Two", "One")):
            for (first, second), inside, number in [((user, admin), '{"id": 1, "name": "x"}', 0), ((user, admin), '{"id": 1, "rights": ["a"]}', 1), ((easy, calm), '{"max_results": 5}', 0), ((easy, calm), '{"with_images": true}', 1)]:
                classes = [dataclasses.make_dataclass(name, [("data", around(kind))]) for name, kind in zip(names, (first, second))]
                text = f'{{"data": {form.format(inside)}}}'
                for kind in (classes[0] | classes[1], classes[1] | classes[0]):
                    for repair in (False, True):
                        assert type(boltjson.loads(text, type=kind, repair=repair)) is classes[number], (text, how, repair)


def test_lists_that_pydantic_reads_tell_which_class_it_is():
    """Each item of a tuple can be something else, also if there is more to say about the whole."""
    def checked(kind):
        return typing.Annotated[kind, AfterValidator(lambda value: value)]

    user, easy, calm = (pydantic.create_model(name, **members) for name, members in (("User", {"id": (int, ...), "name": (str, "x")}), ("Easy", {"max_results": (int, 10)}), ("Calm", {"with_images": (bool, False)})))
    for first, second, cases in [
        (tuple[user, easy], tuple[easy, user], {'[{"id": 1}, {"max_results": 5}]': 0, '[{"max_results": 5}, {"id": 1}]': 1}), (list[easy], list[calm], {'[{"max_results": 5}, {}]': 0, '[{}, {}, {"with_images": true}]': 1}),
        (tuple[easy, ...], tuple[calm, ...], {'[{"zz": 1}, {"max_results": 5}, {}]': 0, '[{"zz": 1}, {}, {"with_images": true}]': 1}), (tuple[int, easy, easy], tuple[int, easy, calm], {'[1, {}, {"max_results": 5}]': 0, '[1, {}, {"with_images": true}]': 1}),
        (dict[str, easy], dict[str, calm], {'{"a": {}, "b": {"max_results": 5}}': 0, '{"a": {}, "b": {"with_images": true}}': 1}), (list[list[easy]], list[list[calm]], {'[[], [{}, {"max_results": 5}]]': 0, '[[{"zz": 1}], [{"with_images": true}]]': 1}),
    ]:
        for names in (("One", "Two"), ("Two", "One")):
            one, two = (dataclasses.make_dataclass(name, [("data", checked(kind)), ("n", int, 0)]) for name, kind in zip(names, (first, second)))
            for kind in (one | two, two | one):
                for document, right in cases.items():
                    value = (one, two)[right](TypeAdapter((first, second)[right]).validate_json(document), 7)
                    for repair in (False, True):
                        assert difference(boltjson.loads(f'{{"data": {document}, "n": 7}}', type=kind, repair=repair), value) is None, (document, kind)
                    for wrong in (f'{{"data": {document}, "n": "7"}}', f'{{"n": 7, "Data": {document}}}', f'{{"n": 7, "data": {document.replace("max_results", "maxResults").replace("with_images", "WithImages")}, }}'):
                        assert difference(boltjson.loads(wrong, type=kind, repair=True), value) is None, (wrong, kind)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_null_for_a_default_or_for_null(base):
    """Both classes know the same members. For one of them, null is a value. For the other one, it can only stand for the default, so that one would need one more change."""
    one, two = class_of(base, "One", x=(int, 1), y=str), class_of(base, "Two", x=(int | None, 1), y=str)
    for kind in (one | two, two | one):
        for form, whole, get in placed(kind):
            for text in ('{"x": null, "y": 5}', '{"y": 5, "x": null}', '{"x": null, "Y": 5}', '{"x": null, "y": "5",}', '{"result": {"x": null, "y": "5"}}'):
                assert difference(get(boltjson.loads(form(text), type=whole, repair=True)), two(x=None, y="5")) is None, (form(text), kind)
            for text in ('{"x": 7, "y": 5}', '{"X": "7", "y": 5}'):
                assert get(boltjson.loads(form(text), type=whole, repair=True)).x == 7
    # Here, both of them can only take the default.
    three = class_of(base, "Three", x=(int, 3), y=str, z=(int, 0))
    for kind in (one | three, three | one):
        for form, whole, get in placed(kind):
            assert difference(get(boltjson.loads(form('{"x": null, "y": 5, "z": 1}'), type=whole, repair=True)), three(x=3, y="5", z=1)) is None


def test_null_for_a_list_or_a_dict_in_a_model():
    """That is an empty one. But if the member can be left out, null stands for what is there then."""
    members, empty = {"tags": list[str], "sizes": dict[str, int]}, {"tags": [], "sizes": {}}
    needed, post = class_of("models", "Needed", **members), class_of("models", "Post", tags=(list[str], ["a"]), sizes=(dict[str, int], {"x": 1}))
    for kind, right in [(needed, needed(**empty)), (post, post()), (newer.TypedDict("DictNeeded", members), empty), (newer.TypedDict("DictPost", members, total=False), {})]:
        for whole, form, get in everywhere(kind):
            for text in ('{"tags": null, "sizes": null}', '{"Sizes": null, "Tags": null}'):
                assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), right) is None, (whole, text)


def test_a_typed_dict_takes_over_settings():
    """A TypedDict forgets what it was made from, but for pydantic, the config of that still counts. Here, this means that `"5"` is no number in `x`, so it has to
    be put right."""
    @dataclasses.dataclass
    class One:
        a: int
        b: int = 0

    @dataclasses.dataclass
    class Two:
        a: float | None
        c: int = 0

    class Strict(newer.TypedDict):
        __pydantic_config__ = ConfigDict(strict=True)
        n: int

    for around, form in [(lambda kind: kind, "{}"), (lambda kind: list[kind], "[{0}, {0}]"), (lambda kind: dict[str, kind], '{{"k": {}}}'), (lambda kind: kind | None, "{}")]:
        both = around(One | Two)

        class Child(Strict):
            x: both

        for kind, whole in [
            (pydantic.create_model("Holder", data=(Child, ...), last=(int, 0)), '{{"data": {}, "last": 7}}'), (list[pydantic.create_model("Holder", data=(Child, ...))], '[{{"data": {0}}}, {{"data": {0}}}]'),
            (RootModel[list[Child]], "[{0}, {0}]"), (RootModel[dict[str, Child]], '{{"k": {}}}'), (RootModel[tuple[Child, int]], "[{}, 1]"), (list[RootModel[list[Child]]], "[[], [{}]]"), (RootModel[list[Child]] | None, "[{}]"),
        ]:
            for text, right in [('{"a": "5"}', '{"a": 5}'), ('{"a": "5", "B": 1}', '{"a": 5, "b": 1}'), ('{"a": "5", "c": 1}', '{"a": 5.0, "c": 1}'), ('{"a": null, "C": "1"}', '{"a": null, "c": 1}'), ('{"a": 5}', '{"a": 5}')]:
                expected = TypeAdapter(kind).validate_json(whole.format(f'{{"x": {form.format(right)}, "n": 1}}'))
                for child in ('{{"x": {}, "n": 1}}', '{{"N": "1", "x": {}}}', '{{"x": {}, "n": 1, }}'):
                    document = whole.format(child.format(form.format(text)))
                    assert difference(boltjson.loads(document, type=kind, repair=True), expected) is None, (document, kind)
            with pytest.raises(boltjson.ValidationError):
                boltjson.loads(whole.format(f'{{"x": {form.format("7")}, "n": 1}}'), type=kind, repair=True)


def test_settings_from_several_others():
    """The order in which they come decides which config counts, also if they are made from others themselves."""
    class Strict(newer.TypedDict):
        __pydantic_config__ = ConfigDict(strict=True)
        a: int

    class Middle(Strict):
        b: newer.NotRequired[int]

    class Closed(newer.TypedDict):
        __pydantic_config__ = ConfigDict(extra="forbid")
        c: newer.NotRequired[int]

    class Open(Closed):
        __pydantic_config__ = ConfigDict(extra="allow", strict=True)

    class First(Middle, Closed):
        pass

    class Second(Closed, Middle):
        d: newer.NotRequired[list[int]]

    class Third(Open, Strict):
        pass

    count = collections.Counter()
    for child in (Middle, Closed, Open, First, Second, Third):
        holder = dataclasses.make_dataclass("Holder", [("x", child)])
        for kind, form in [(pydantic.create_model("Model", x=(child, ...)), '{{"x": {}}}'), (RootModel[list[child]], "[{}]"), (pydantic.create_model("Model", __config__=ConfigDict(extra="forbid"), x=(child | list[int], ...)), '{{"x": {}}}'),
                           (pydantic.create_model("Model", x=(holder, ...)), '{{"x": {{"x": {}}}}}')]:
            for text in ('{"a": 1}', '{"a": "1"}', '{"a": 1, "c": "2"}', '{"a": 1, "zz": 5}', '{"a": 1, "b": 2, "c": 3, "d": ["4"]}', '{"c": 1}', '{"c": "1"}', "{}"):
                document = form.format(text)
                right = outcome(kind.model_validate_json, document)
                assert is_the_same(outcome(boltjson.loads, document, type=kind), right), (document, child)
                count[isinstance(right, ValueError)] += 1
                if not isinstance(right, ValueError):
                    for whole, some in ((kind, document), (list[kind], f"[{document}, ]"), (tuple[kind, int], f'[{document}, "5"]')):
                        result = boltjson.loads(some, type=whole, repair=True)
                        assert difference(result if whole is kind else result[0], right) is None, (some, child)
        if child in (Middle, First, Second):
            assert boltjson.loads('{"x": {"a": "1", "B": "2"}}', type=pydantic.create_model("Model", x=(child, ...)), repair=True).x == {"a": 1, "b": 2}
    assert min(count.values()) > 40


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_what_a_typed_dict_says_about_its_members(base):
    """`NotRequired` and the like are about the member, and not a part of its type. So nobody has to ask pydantic about these."""
    one, two = class_of(base, "One", a=int, b=(int, 0)), class_of(base, "Two", a=str, c=(int, 0))
    hints = [one | two, newer.NotRequired[one | two], newer.Required[one | two], newer.NotRequired[typing.Annotated[one | two, "text"]]]
    if PYDANTIC >= (2, 11):
        hints += [typing.Annotated[newer.NotRequired[one | two], "text"]]
    if PYDANTIC >= (2, 11) and hasattr(newer, "ReadOnly"):
        hints += [newer.ReadOnly[newer.NotRequired[one | two]], newer.NotRequired[newer.ReadOnly[one | two]]]
    for hint in hints:
        kind = newer.TypedDict("Holder", {"x": hint, "n": int})
        for whole, form, get in [(kind, "{}", lambda it: it), (list[kind], "[{}]", lambda it: it[0]), (pydantic.create_model("Model", y=(kind, ...)), '{{"y": {}}}', lambda it: it.y), (dict[str, list[kind]], '{{"k": [{0}, {0}]}}', lambda it: it["k"][1])]:
            for text, right in [('{"x": {"a": 5}, "n": 1}', one(a=5)), ('{"x": {"a": "5", "B": 1}, "n": "1"}', one(a=5, b=1)), ('{"x": {"a": "x"}, "N": 1}', two(a="x")), ('{"x": {"a": "x", "c": "7"}, "n": 1, }', two(a="x", c=7))]:
                assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), {"x": right, "n": 1}) is None, (text, hint)
            missing = outcome(boltjson.loads, form.format('{"n": 1}'), type=whole, repair=True)
            assert isinstance(missing, boltjson.ValidationError) if hint in (hints[0], hints[2]) else get(missing) == {"n": 1}


@pytest.mark.parametrize("config", [{}, {"extra": "allow"}, {"extra": "forbid"}, {"extra": "ignore"}], ids=str)
def test_other_members_in_a_class_inside_of_a_model(config):
    """What a model says about members that it does not know also goes for the classes in it, unless these are models themselves."""
    class Model(BaseModel):
        a: int = 0

    record, data, row = newer.TypedDict("Record", {"a": int}, total=False), class_of("dataclasses", "Data", a=(int, 0)), typing.NamedTuple("Row", [("a", int)])
    other = class_of("dataclasses", "Other", maxSize=int)
    count = 0
    for inner in (Model, record, data, row):
        for member, form in [(inner, "{}"), (list[inner], "[{}]"), (inner | list[int], "{}"), (inner | dict[str, int], "{}"), (inner | dict[str, typing.Any], "{}"), (inner | other, "{}"), (other | inner, "{}"), (dict[str, inner | other], '{{"k": {}}}')]:
            kind = pydantic.create_model("Holder", __config__=config, x=(member, ...), y=(member, None))
            for text in ('{"a": 5, "max_size": 1}', '{"a": 5, "maxSize": 1}', '{"a": 5}', '{"zz": 1}', '{"a": 5, "zz": {"a": "5"}}', '{"a": "5", "zz": "x"}', '{"maxSize": 5}', "{}"):
                document = f'{{"x": {form.format(text)}}}'
                right = outcome(kind.model_validate_json, document)
                assert is_the_same(outcome(boltjson.loads, document, type=kind), right), (document, member)
                if isinstance(right, ValueError) or "maxSize" in text or "max_size" in text or "zz" in text and "zz" not in right.model_dump_json():
                    continue  # With `repair=True`, there can be something better for these.
                for whole, some in ((kind, document), (list[kind], f"[{document}, ]"), (tuple[kind, int], f'[{document}, "5"]')):
                    result = boltjson.loads(some, type=whole, repair=True)
                    assert difference(result if whole is kind else result[0], right) is None, (some, member)
                    count += 1
    assert count > 100


@pytest.mark.parametrize("order", list(itertools.permutations([{}, {"extra": "allow"}, {"extra": "forbid"}])), ids=str)
def test_json_in_a_string_inside_of_different_models(order):
    """The same class is not the same inside of another model. That also goes for JSON in a string."""
    record, data = newer.TypedDict("Record", {"a": int}, total=False), class_of("dataclasses", "Data", a=(int, 0))
    for inner in (record, data, list[record], list[data]):
        text = '[{"a": 5, "zz": 1}]' if typing.get_origin(inner) is list else '{"a": 5, "zz": 1}'
        for config in order:
            kind = pydantic.create_model("Holder", __config__=config, x=(inner, ...))
            right = outcome(boltjson.loads, f'{{"x": {text}}}', type=kind, repair=True)
            result = outcome(boltjson.loads, boltjson.dumps({"x": text}), type=kind, repair=True)
            if config.get("extra") == "forbid":
                assert isinstance(right, boltjson.ValidationError) and isinstance(result, boltjson.ValidationError)
                continue
            assert difference(result, right) is None and difference(right, kind.model_validate_json(f'{{"x": {text}}}')) is None, (inner, config)
            first = right.x[0] if typing.get_origin(inner) is list else right.x
            assert ("zz" in (first if isinstance(first, dict) else vars(first))) == bool(config)
    # `Data` would lose `b_b`, but not if the model around it keeps everything.
    wide = class_of("dataclasses", "Wide", a=(int, 0), bB=(int, 0))
    for config in order:
        kind = pydantic.create_model("Holder", __config__=config, x=(data | wide, ...))
        for text in ('{"x": {"a": 5, "b_b": "1"}}', boltjson.dumps({"x": '{"a": 5, "b_b": "1"}'})):
            result = boltjson.loads(text, type=kind, repair=True).x
            assert vars(result) == ({"a": 5, "b_b": "1"} if config.get("extra") == "allow" else {"a": 5, "bB": 1}), (text, config)


def no_text(value):
    if isinstance(value, str):
        raise ValueError("no text")
    return value


class OwnDate:
    """It looks like a date, but nobody knows how this one is written."""
    def __init__(self, text):
        self.text = text

    def __repr__(self):
        return f"OwnDate({self.text!r})"

    @classmethod
    def __get_pydantic_core_schema__(cls, source, handler):
        return pydantic_core.core_schema.no_info_after_validator_function(cls, pydantic_core.core_schema.str_schema())


class PairOfThem(typing.NamedTuple):
    a: int
    max_size: int = 5
    names: list[str] = []


def test_small_repairs_alone_and_in_a_model():
    """The same has to be put right in both, but inside of a model, the result is JSON for pydantic, and that is another plan. What is next to a value
    does not count, but if something is wrong there, then more is done with the value as well."""
    word, itself = typing.Literal["one two", "b"], AfterValidator(lambda value: value)
    one, two = class_of("models", "One", x=int | None, max_size=str), class_of("models", "Two", x=str, max_size=int)
    told = typing.Annotated[class_of("models", "Told", max_size=int), AfterValidator(lambda value: f"told {value!r}")]
    plain, three = class_of("models", "Plain", max_size=int), class_of("models", "Three", a_b=(int, 0), aB=(int, 0), ab=(int, 0), other=(int, 0))
    kept = pydantic.create_model("Kept", __config__={"extra": "allow"}, max_size=(int, ...))
    easy = pydantic.create_model("Easy", __config__={"extra": "allow"}, a=(int, 0))
    many = class_of("dataclasses", "Many", a=(int | None, None), max_size=(int, 0), names=(str, "x"))
    other = class_of("dataclasses", "Other", max_size=str, names=(int, 0))
    # For Python, true is the same as 1, so this is also fine for pydantic.
    yes, no = (class_of("models", name, kind=typing.Literal[tag], max_size=(int, 0)) for name, tag in (("Yes", True), ("No", False)))
    first, second = (class_of("models", name, kind=typing.Literal[tag], max_size=(int, 0)) for name, tag in (("First", 1), ("Second", 2)))
    deep, number = "[" * 3000 + "]" * 3000, "an error"
    for kind, cases in [
        (typing.Annotated[str | datetime.date, AfterValidator(no_text)], {'"2026/1/5"': number, '"x"': number}), (int | float, {'"5"': "5", '"5.5"': "5.5", '"1,000"': number, '"x"': number}),
        (word | int, {'"One-Two"': "'one two'", '"B"': "'b'", '"7"': "7", '"1,000"': number}), (typing.Annotated[word | int, itself], {'"One-Two"': "'one two'", '"B"': "'b'", '"7"': "7"}),
        (bool | datetime.date, {'"Yes "': "True", '"2026/1/5"': "datetime.date(2026, 1, 5)", "1": "True"}), (pydantic.PastDate, {'"2020/1/5"': "datetime.date(2020, 1, 5)", '"5 January 2020"': "datetime.date(2020, 1, 5)", '"2999/1/5"': number, "1578182400": "datetime.date(2020, 1, 5)", '"1578182400"': "datetime.date(2020, 1, 5)"}),
        (pydantic.AwareDatetime, {'"2020/1/5"': number, '"2020-01-05"': number, '"5 January 2020"': number}), (pydantic.NaiveDatetime, {'"2020-01-05"': "datetime.datetime(2020, 1, 5, 0, 0)"}),
        (pydantic.FutureDate | int, {'"2999/1/5"': "datetime.date(2999, 1, 5)", '"7"': "7"}), (OwnDate, {'"2020/1/5"': "OwnDate('2020/1/5')", '"5 January 2020"': "OwnDate('5 January 2020')", '"yes"': "OwnDate('yes')"}),
        (one | two, {'{"X": "5", "max_size": "6"}': "Two(x='5', max_size=6)", '{"x": "5", "max_size": "6"}': "One(x=5, max_size='6')"}), (two | one, {'{"X": "5", "max_size": "6"}': "Two(x='5', max_size=6)", '{"X": "5", "max_size": "y"}': "One(x=5, max_size='y')"}),
        (PairOfThem, {'{"A": 1}': "PairOfThem(a=1, max_size=5, names=[])", '{"a": 1, "maxSize": null, "names": null}': "PairOfThem(a=1, max_size=5, names=[])", "[1]": "PairOfThem(a=1, max_size=5, names=[])", '{"maxSize": 1}': number}),
        (three, {'{"a_b": 1, "aB": 2, "ab": 3, "OTHER": 4}': "Three(a_b=1, aB=2, ab=3, other=4)", '{"A_B": 1, "OTHER": 4}': "Three(a_b=0, aB=0, ab=0, other=4)"}),
        (yes | no, {f'{{"kind": {tag}, "maxSize": 5}}': f"{name}, max_size=5)" for tags, name in [(("true", "1", "1.0", "[1]", '"True"'), "Yes(kind=True"), (("false", "0", "0.0"), "No(kind=False")] for tag in tags}), (yes | no, {'{"kind": 2, "maxSize": 5}': number}),
        (first | second, {f'{{"kind": {tag}, "maxSize": 5}}': f"{name}, max_size=5)" for tags, name in [(("true", "1", "1.0", "[1]", '"1"'), "First(kind=1"), (("2", "[[2]]"), "Second(kind=2")] for tag in tags}), (first | second, {'{"kind": false, "maxSize": 5}': number, '{"kind": 1e400}': number}),
        (kept, {'{"maxSize": "5", "zz": 1, "yy": [2]}': "Kept(max_size=5, zz=1, yy=[2])"}), (kept | two, {'{"maxSize": "5", "zz": 1, "yy": [2]}': "Kept(max_size=5, zz=1, yy=[2])"}),
        (told | two, {'{"maxSize": 5}': "'told Told(max_size=5)'", '{"X": "5", "maxSize": "6"}': "Two(x='5', max_size=6)"}), (list[told | two], {'{"maxSize": 5}': "['told Told(max_size=5)']", '{"result": [{"maxSize": 5}]}': "['told Told(max_size=5)']"}),
        (list[plain | two], {'{"maxSize": 5}': "[Plain(max_size=5)]", '{"X": "5", "maxSize": "6"}': "[Two(x='5', max_size=6)]", '[{"X": "5", "maxSize": "6"}]': "[Two(x='5', max_size=6)]"}),
        (many | other, {'{"maxSize": null}': "Many(a=None, max_size=0, names='x')", '{"max_size": null, "names": null}': "Many(a=None, max_size=0, names='x')"}), (other | many, {'{"maxSize": null, "names": "y"}': "Many(a=None, max_size=0, names='y')"}),
        (list[str] | dict[str, int], {'"[a, b"': "['[a, b']", '"[1, 2"': "['[1, 2']", json.dumps('{"a": 1'): "{'a': 1}", json.dumps('["a", "b"]'): "['a', 'b']"}), (list[int], {'"[1, 2"': number, '"[1, 2]"': "[1, 2]"}),
        (list[dict[str, list[int]]], {'{"items": [{"a": [1]}]}': number, '{"a": [1]}': "[{'a': [1]}]"}), (list[dict[str, int]], {'{"items": [{"a": 1}]}': "[{'a': 1}]", '{"a": 1}': "[{'a': 1}]", '{"items": {"a": 1}}': number}),
        (list[easy], {'{"items": [{"a": 1}]}': "[Easy(a=0, items=[{'a': 1}])]", '{"a": 1}': "[Easy(a=1)]"}), (easy, {'{"result": {"a": 1}}': "Easy(a=0, result={'a': 1})"}),
        (decimal.Decimal, {"[5]": "Decimal('5')", '["5.50"]': "Decimal('5.50')", '"5"': "Decimal('5')", '["x"]': number}), (uuid.UUID | None, {f'["{uuid.UUID(int=5)}"]': repr(uuid.UUID(int=5)), "[5]": number}),
        (dict[str, list[int]] | None, {f'"{deep}"': number, f'{{"a": "{deep}"}}': number, "null": "None"}), (plain | two, {f'{{"maxSize": "{deep}"}}': number, f'{{"maxSize": 5, "zz": "{deep}"}}': "Plain(max_size=5)"}),
    ]:
        holder, beside = pydantic.create_model("Holder", x=(kind, ...)), pydantic.create_model("Beside", x=(kind, ...), max_size=(int, ...))
        for text, right in cases.items():
            for whole, form in [(kind, "{}"), (list[kind], "[{}]"), (holder, '{{"x": {}}}'), (beside, '{{"x": {}, "maxSize": 5}}')]:
                result = outcome(boltjson.loads, form.format(text), type=whole, repair=True)
                if right == number:
                    assert isinstance(result, boltjson.ValidationError), (kind, form, text[:60], result)
                else:
                    assert repr(result) == {kind: right, holder: f"Holder(x={right})", beside: f"Beside(x={right}, max_size=5)"}.get(whole, f"[{right}]"), (kind, form, text[:60])


@pytest.mark.parametrize("extra", [None, "ignore", "allow", "forbid"])
@pytest.mark.parametrize("is_first", [True, False])
def test_a_typed_dict_that_was_not_meant(extra, is_first):
    """If pydantic keeps everything, a TypedDict could have any name in it, but what it needs has to be there. Otherwise it was the other dict that has
    read the object, and then nothing is lost and it stays as it is."""
    told, called = newer.TypedDict("Told", {"max_size": str}), newer.TypedDict("Called", {"max_size": str, "x": newer.NotRequired[int]})
    for kinds in [(told, dict[str, int]), (called, dict[str, int]), (told, dict[str, int], class_of("models", "Other", b=int))]:
        holder = pydantic.create_model("Holder", __config__={"extra": extra} if extra else None, x=(typing.Union[kinds if is_first else kinds[::-1]], ...))
        for inner in ['{"maxSize": "5", "X": 5}', '{"maxSize": 5, "X": 5}', '{"maxSize": "5"}', '{"max_size": "5"}', '{"maxSize": "5", "x": 5}', '{"k": 5}']:
            text = f'{{"x": {inner}}}'
            assert boltjson.loads(text, type=holder, repair=True).x == holder.model_validate_json(text).x, (kinds, inner)
        assert boltjson.loads('{"x": {"maxSize": "a"}}', type=holder, repair=True).x == {"max_size": "a"}
        right, result = (outcome(boltjson.loads, f'{{"x": {{"{name}": "a", "X": 5}}}}', type=holder, repair=True) for name in ("max_size", "maxSize"))
        if extra == "forbid":
            assert isinstance(result, boltjson.ValidationError) or kinds[0] is called
        else:
            # `X` is only taken for `x` if there is something to put right.
            assert result.x == ({name.lower(): value for name, value in right.x.items()} if kinds[0] is called and extra == "allow" else right.x if kinds[0] is told else {"max_size": "a", "x": 5}), kinds
            assert right.x["max_size"] == "a" and len(result.x) == 1 + (extra == "allow" or kinds[0] is called), kinds


@pytest.mark.parametrize("config", [None, {"extra": "ignore"}, {"extra": "forbid"}, {"extra": "allow"}, {"alias_generator": to_camel}])
def test_dataclasses_with_a_parent_that_is_checked(config):
    """Pydantic has only made the parent, so it doesn't know the members that are new here from the start."""
    T = typing.TypeVar("T")

    @checked_dataclass(config=config)
    class Base:
        a: int = 0

    @dataclasses.dataclass
    class Child(Base):
        max_size: int = 1

    @dataclasses.dataclass
    class Grandchild(Child):
        names: list[str] = dataclasses.field(default_factory=list)

    @checked_dataclass(config=config)
    class Box(typing.Generic[T]):
        a: T | None = None

    @dataclasses.dataclass
    class ChildOfBox(Box[T]):
        max_size: T | None = None

    is_strict = config == {"extra": "forbid"}
    for kind, made in [(Child, Child), (Grandchild, Grandchild), (ChildOfBox[int], ChildOfBox)]:
        holder = pydantic.create_model("Holder", x=(kind, ...))
        for text, right in [('{"max_size": 5}', {"max_size": 5}), ('{"maxSize": 5}', {"max_size": 5}), ('{"A": "1", "maxSize": 5}', {"a": 1, "max_size": 5}), ('{"a": 1, "maxSize": "5"}', {"a": 1, "max_size": 5}), ('{"a": 1, "zz": 5}', None if is_strict else {"a": 1})]:
            for whole, form, get in [(kind, "{}", lambda it: it), (list[kind], "[{}]", lambda it: it[0]), (holder, '{{"x": {}}}', lambda it: it.x), (kind | class_of("models", "Other", b=int), "{}", lambda it: it)]:
                result = outcome(boltjson.loads, form.format(text), type=whole, repair=True)
                if right is None:
                    assert isinstance(result, boltjson.ValidationError), (kind, form, text)
                else:
                    assert difference(get(result), made(**right)) is None, (kind, form, text)
        name = "maxSize" if config and "alias_generator" in config else "max_size"
        assert difference(boltjson.loads(f'{{"{name}": 5}}', type=kind), made(max_size=5)) is None


def test_models_with_a_schema_of_their_own():
    """If a model gets the object first, then nobody else changes its names."""
    class OwnSchema(pydantic.BaseModel):
        max_size: int = 0

        @classmethod
        def __get_pydantic_core_schema__(cls, source, handler):
            double = lambda value: {"max_size": value["maxSize"] * 2} if isinstance(value, dict) and "maxSize" in value else value  # noqa: E731
            return pydantic_core.core_schema.no_info_before_validator_function(double, handler(source))

    beside = pydantic.create_model("Beside", x=(OwnSchema, ...), max_size=(int, ...))
    assert boltjson.loads('{"maxSize": 5}', type=OwnSchema, repair=True).max_size == 10
    assert boltjson.loads('{"x": {"maxSize": 5}, "maxSize": 5}', type=beside, repair=True) == beside(x=OwnSchema(max_size=10), max_size=5)


@pytest.mark.skipif(PYDANTIC < (2, 11), reason="this is new in 2.11")
def test_aliases_that_do_not_count():
    """If a model only takes the names that its members have in Python, then an alias is nothing but an unknown name."""
    kind = pydantic.create_model("ByName", __config__={"validate_by_alias": False, "validate_by_name": True}, max_size=(int, pydantic.Field(0, alias="other")), other_one=(int, pydantic.Field(0, validation_alias="maxSize")))
    for text, right in [('{"MaxSize": 5}', kind(max_size=5)), ('{"maxSize": 5}', kind(max_size=5)), ('{"Other": 5}', kind()), ('{"otherOne": 5}', kind(other_one=5))]:
        assert boltjson.loads(text, type=kind, repair=True) == right, text


@pytest.mark.parametrize("config", [{}, {"alias_generator": to_camel}, {"alias_generator": to_camel, "populate_by_name": True}])
def test_other_names_for_members_inside_of_models(config):
    """A model says what the members of a TypedDict, a dataclass or a NamedTuple in it are called, if those have no config of their own."""
    aliased = typing.Annotated[int, Field(alias="Size-Of")]
    choice = typing.Annotated[int, Field(validation_alias=pydantic.AliasChoices("one", AliasPath("two", 0)))]
    usual, own, several = ("max_size", "maxSize", "MAX_SIZE"), ("Size-Of", "size_of", "SizeOf"), ("one", "One", "ONE")
    kinds = [
        (newer.TypedDict("Told", {"max_size": int, "x": newer.NotRequired[int]}), usual),
        (dataclasses.make_dataclass("Plain", [("max_size", int), ("x", int, 0)]), usual),
        (typing.NamedTuple("Pair", [("max_size", int)]), usual),
        (newer.TypedDict("Told", {"max_size": newer.Required[aliased]}, total=False), own),
        (dataclasses.make_dataclass("Plain", [("max_size", aliased)]), own),
        (dataclasses.make_dataclass("Plain", [("max_size", int, Field(alias="Size-Of"))]), own),
        (dataclasses.make_dataclass("Plain", [("max_size", choice)]), several),
        (typing.NamedTuple("Pair", [("max_size", choice)]), several),
    ]
    if PYDANTIC < (2, 12):
        kinds.pop()  # It does not look for other names in a NamedTuple.
    for kind, names in kinds:
        for whole, form in [(kind, "{}"), (list[kind], "[{}]"), (typing.Optional[kind], "{}"), (typing.Union[kind, class_of("models", "Other", b=int)], "{}")]:
            holder = pydantic.create_model("Holder", __config__=config, it=(whole, ...), beside=(int, 0))
            right, count = None, 0
            for name in names:
                for value in "5", '"5"':
                    inner = form.format(f'{{"{name}": {value}}}')
                    text = f'{{"it": {inner}, "beside": "5"}}'
                    if (strict := outcome(holder.model_validate_json, text)) and isinstance(strict, holder):
                        right, count = strict, count + 1
                        assert boltjson.loads(text, type=holder) == right, (kind, text)
            assert count, (kind, names)
            for name in names:
                for value in "5", '"5"', '"5 "':
                    inner = form.format(f'{{"{name}": {value}}}')
                    for beside in "5", "[5]":
                        text = f'{{"it": {inner}, "beside": {beside}}}'
                        assert boltjson.loads(text, type=holder, repair=True) == right, (kind, text)
            empty = form.format("{}")
            result = outcome(boltjson.loads, f'{{"it": {empty}}}', type=holder, repair=True)
            assert isinstance(result, boltjson.ValidationError), kind
        if names is several:
            holder = pydantic.create_model("Holder", __config__=config, it=(kind, ...))
            assert boltjson.loads('{"it": {"two": [5]}}', type=holder, repair=True) == holder.model_validate_json('{"it": {"two": [5]}}')


@pytest.mark.parametrize("alias", [AliasPath("two", 0), pydantic.AliasChoices("one", AliasPath("two", 0)), pydantic.AliasChoices(AliasPath("two", 0), "one"), AliasPath("two")], ids=str)
def test_a_member_inside_of_another_one_is_not_missing(alias):
    """If something else has to be put right, then a member that is missing can become None. But this one is there."""
    about, is_short = typing.Annotated[int | None, Field(validation_alias=alias)], alias == AliasPath("two")
    kinds = [pydantic.create_model("Model", a=(about, ...)), newer.TypedDict("Told", {"a": about}), dataclasses.make_dataclass("Plain", [("a", about)]), typing.NamedTuple("Pair", [("a", about)])]
    if PYDANTIC < (2, 12):
        kinds.pop()  # It does not look for other names in a NamedTuple.
    for kind in kinds:
        holder = pydantic.create_model("Holder", it=(kind, ...), beside=(int, ...))
        right = holder.model_validate_json(f'{{"it": {{"two": {5 if is_short else [5]}}}, "beside": 5}}')
        for name in "two", "Two":
            for value in "[5]", '["5"]':
                for beside in "5", '"5"', "[5]":
                    assert boltjson.loads(f'{{"it": {{"{name}": {value}}}, "beside": {beside}}}', type=holder, repair=True) == right, (kind, name, beside)


@pytest.mark.parametrize("extra", ["ignore", "allow"])
def test_an_alias_does_not_hide_that_a_member_was_missed(extra):
    """The object is fine as it is, but `X` is the member `x`. That is noticed, although the other member has another name in the dict."""
    told = newer.TypedDict("Told", {"n": typing.Annotated[int, Field(alias="N")], "x": newer.NotRequired[int]})
    for kinds in (told, dict[str, int]), (dict[str, int], told), (told, class_of("models", "Other", b=int)), (told, dict[str, int], class_of("models", "Other", b=int)):
        holder = pydantic.create_model("Holder", __config__={"extra": extra}, it=(typing.Union[kinds], ...))
        right = {"n": 5, "x": 6, **({"b": "a"} if extra == "allow" else {})}
        assert boltjson.loads('{"it": {"N": 5, "X": 6, "b": "a"}}', type=holder, repair=True).it == right, kinds


def class_with_aliases(rng, around, depth, names, is_first):
    """Returns a class with some of these names, and a function that makes an object for it. What the members are called in the JSON is worked
    out here, from the config of the class, or from the one `around` it."""
    # A NamedTuple can also be a list, and nobody can tell for which one of two of them that is.
    how = rng.choice(["model", "typed dict", "dataclass", *["tuple"] * is_first])
    config = rng.choice([{}, {"alias_generator": to_camel}, {"alias_generator": to_camel, "populate_by_name": True}])
    if how == "tuple" or how != "model" and rng.random() < 0.8:
        config = None
    config, own = around if config is None else config, config
    kinds, makes, optional = {}, [], set()
    for name in rng.sample(names, rng.randint(1, min(3, len(names)))):
        what, alias, calls = rng.random(), None, None
        if what < 0.4 and depth:
            kind, make = type_with_aliases(rng, config, depth - 1)
        else:
            kind, one = rng.choice([(int, "5"), (str, '"a"'), (list[int], "[1, 2]"), (int | None, "null"), (dict[str, int], '{"maxSize": 5}')])
            make = lambda rng, style, one=one: one
        what = rng.random()
        if what < 0.2:
            alias = calls = f"{name}_Alias"
        elif what < 0.3:
            alias, calls = pydantic.AliasChoices(f"{name}_One", f"{name}_Two"), f"{name}_{rng.choice(['One', 'Two'])}"
        called = calls or (to_camel(name) if "alias_generator" in config else name)
        if config.get("populate_by_name") and rng.random() < 0.3:
            called = name
        if kinds and how in ("model", "typed dict") and rng.random() < 0.3:
            optional.add(name)
        kinds[name] = kind if alias is None else typing.Annotated[kind, Field(validation_alias=alias)]
        makes.append((called, make, name in optional))
    if how == "model":
        new = pydantic.create_model("Model", __config__=own, **{name: (kind, None if name in optional else ...) for name, kind in kinds.items()})
    elif how == "typed dict":
        new = newer.TypedDict("Told", {name: newer.NotRequired[kind] if name in optional else kind for name, kind in kinds.items()})
    else:
        new = dataclasses.make_dataclass("Plain", kinds.items()) if how == "dataclass" else typing.NamedTuple("Pair", kinds.items())
    if own is not None and how != "model":
        new.__pydantic_config__ = own

    def make(rng, style):
        members = [f'"{style(called)}": {make(rng, style)}' for called, make, can_miss in makes if not can_miss or rng.random() < 0.5]
        rng.shuffle(members)
        return f"{{{', '.join(members)}}}"
    return new, make


def type_with_aliases(rng, around, depth):
    """Such a class, or a union of some that have no name in common, or a list or a dict of them."""
    names = ["max_size", "user_name", "first_item", "last_page", "blue_door", "red_car", "old_house", "new_key"]
    rng.shuffle(names)
    count = rng.choice([1, 1, 2, 3])
    pairs = [class_with_aliases(rng, around, depth, names[i::count], not i) for i in range(count)]
    kind, make = typing.Union[tuple(kind for kind, _ in pairs)], lambda rng, style: rng.choice(pairs)[1](rng, style)
    return rng.choice([
        (kind, make), (kind, make), (list[kind], lambda rng, style: f"[{', '.join(make(rng, style) for _ in range(rng.randint(0, 3)))}]"),
        (dict[str, kind], lambda rng, style: f'{{"aB": {make(rng, style)}}}'), (kind | None, make)])


@pytest.mark.filterwarnings("ignore")
@pytest.mark.parametrize("part", range(6))
def test_random_aliases(part):
    """What pydantic reads has to stay as it is with `repair=True`. The same is true if only the names are in another style."""
    rng, count = random.Random(SEED * 100 + part), 0
    styles = [str.upper, str.lower, lambda name: name.replace("_", "-"), lambda name: name.replace("_", " ").title()]
    for _ in range(30 * ROUNDS):
        config = rng.choice([{}, {"alias_generator": to_camel}, {"alias_generator": to_camel, "populate_by_name": True}])
        kind, make = type_with_aliases(rng, config, 2)
        holder = pydantic.create_model("Holder", __config__=config, it=(kind, ...), beside=(int, 0))
        for _ in range(4):
            seed, style = rng.random(), rng.choice(styles)
            fine, other = (make(random.Random(seed), how) for how in (str, style))
            right = outcome(holder.model_validate_json, f'{{"it": {fine}, "beside": 5}}')
            if isinstance(right, ValueError) and PYDANTIC < (2, 12):
                # In a NamedTuple, it does not find the alias of a member if the model around it makes aliases.
                assert isinstance(outcome(boltjson.loads, f'{{"it": {fine}, "beside": 5}}', type=holder), ValueError)
                continue
            assert boltjson.loads(f'{{"it": {fine}, "beside": 5}}', type=holder) == right, fine
            for text in fine, other:
                for beside in "5", '"5"':
                    result = outcome(boltjson.loads, f'{{"it": {text}, "beside": {beside}}}', type=holder, repair=True)
                    assert difference(result, right) is None, (kind, text, fine, beside, result, right)
            count += fine != other
    assert count > 50 * ROUNDS


def test_a_value_that_can_be_none_is_put_right_too():
    """`X | None` in a model is nothing else than `X`, if there is a value."""
    mixed = enum.Enum("Mixed", {"ONE": 1, "HALF": 2.5, "THREE": 3.0, "TEXT": "a"})
    floats = enum.Enum("Floats", {"THREE": 3.0, "BIG": 1e20})
    values = ["1", "3", "3.0", '"3"', '"3.0"', '"2.5"', '"A"', '"RED"', '"yes"', '" 2026-01-05 "', '"2026-1-5"', '"2026/01/05"', '"2026-01-05 10:20"', '"10:20"',
              '["2026-01-05"]', '["A"]', "[3]", '["3"]', '"[3]"', '{"value": "2026-01-05"}', '{"k": "2026-1-5"}']
    kinds = [int, float, bool, str, datetime.date, datetime.datetime, datetime.time, uuid.UUID, decimal.Decimal, mixed, floats, Mood, typing.Literal["a", 1],
             list[datetime.date], list[mixed], dict[str, datetime.date]]
    right = 0
    for kind in kinds:
        one, *others = [pydantic.create_model("Model", v=(it, ...)) for it in (kind, typing.Optional[kind], typing.Union[None, kind], typing.Union[None, None, kind])]
        for value in values:
            result = outcome(boltjson.loads, f'{{"v": {value}}}', type=one, repair=True)
            right += not isinstance(result, ValueError)
            for other in others:
                same = outcome(boltjson.loads, f'{{"v": {value}}}', type=other, repair=True)
                assert repr(same) == repr(result) or isinstance(same, ValueError) and isinstance(result, ValueError), (kind, value, same, result)
    assert right > 100
    model = pydantic.create_model("Model", v=(mixed | int, ...), w=(int | mixed, ...))
    assert boltjson.loads('{"v": "A", "w": "A"}', type=model, repair=True) == model(v=mixed.TEXT, w=mixed.TEXT)


@pytest.mark.filterwarnings("ignore")
def test_dicts_that_differ_deeper_inside():
    """Pydantic makes a dict for a TypedDict too. Which one of two it was can be something that only the values in it say."""
    whole, text = dict[int, int], dict[str, int]
    aliased = newer.TypedDict("Aliased", {"n": typing.Annotated[whole, Field(alias="N")]})
    pairs = [(whole, text, '{"5": 5}', {"5": 5}), (list[whole], list[text], '[{"5": 5}]', [{"5": 5}]), (tuple[whole, ...], tuple[text, ...], '[{"5": 5}]', ({"5": 5},)),
             (dict[str, list[whole]], dict[str, list[text]], '{"a": [{"5": 5}]}', {"a": [{"5": 5}]})]
    for first, second, value, right in pairs:
        told = newer.TypedDict("Told", {"max_size": first})
        for kinds in [(told, dict[str, second]), (dict[str, second], told), (told, dict[str, second], class_of("models", "Other", b=int))]:
            kind = typing.Union[kinds]
            forms = [(pydantic.create_model("Holder", x=(kind, ...)), '{{"x": {}}}', lambda it: it.x), (kind, "{}", lambda it: it), (list[kind], "[{}]", lambda it: it[0])]
            # Without a model, pydantic has nothing to do with it.
            for whole_kind, form, get in forms if len(kinds) == 3 else forms[:1]:
                document = form.format(f'{{"maxSize": {json.dumps(value)}}}')
                assert get(boltjson.loads(document, type=whole_kind, repair=True)) == {"maxSize": right}, (kinds, document)
    for first, second, value in [(aliased, dict[str, text], '{"N": {}}'), (list[aliased], list[dict[str, text]], '[{"N": {}}]')]:
        told = newer.TypedDict("Told", {"max_size": first})
        kind = typing.Union[told, dict[str, second], class_of("models", "Other", b=int)]
        assert boltjson.loads(f'{{"max_size": {value}}}', type=kind, repair=True) == boltjson.loads(f'{{"max_size": {value}}}', type=kind), value


def other_names(kind):
    """The same type, but written in another way."""
    yield typing.NewType("Other", kind)
    yield typing.Annotated[kind, "only for people"]
    yield typing.NewType("Twice", typing.NewType("Once", kind))
    if hasattr(newer, "TypeAliasType"):
        T = typing.TypeVar("T")
        yield newer.TypeAliasType("Other", kind)
        yield newer.TypeAliasType("Of", typing.Annotated[T, "x"], type_params=(T,))[kind]


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_classes_behind_other_names(base):
    """A class that is called something else is still the same class, also if somebody has to choose between several."""
    one, two = class_of(base, "One", a=(int, 0), max_size=(int, 0)), class_of(base, "Two", name=(str, ""), a=(int, 0))
    told, called = newer.TypedDict("Told", {"max_size": int}), newer.TypedDict("Called", {"max_size": str, "a": newer.NotRequired[list[int]]})
    texts = ['{"maxSize": 5}', '{"max_size": "5"}', '{"MaxSize": "x"}', '{"maxSize": 5, "A": [1]}', '{"maxSize": 5, "a": ["1"]}', '{"Name": "x", "a": 1}', '{"NAME": 5, "max_size": 5}', '{"a": "1"}', '{"k": 5}', "{}", '{"result": {"maxSize": 5}}']
    count = 0
    for kinds in [(one, two), (one, told), (told, called), (called, told), (one, told, called), (two, dict[str, int]), (told, dict[str, int]), (one, called, dict[str, typing.Any])]:
        holder = pydantic.create_model("Holder", x=(typing.Union[kinds], ...))
        rights = [(text, outcome(boltjson.loads, text, type=typing.Union[kinds], repair=True), outcome(boltjson.loads, f'{{"x": {text}}}', type=holder, repair=True)) for text in texts]
        for others in zip(*map(other_names, kinds)):
            held = pydantic.create_model("Holder", x=(typing.Union[others], ...))
            for text, right, inside in rights:
                result = outcome(boltjson.loads, text, type=typing.Union[others], repair=True)
                within = outcome(boltjson.loads, f'{{"x": {text}}}', type=held, repair=True)
                if isinstance(right, Exception):
                    assert type(result) is type(right), (others, text)
                else:
                    assert difference(result, right) is None, (others, text)
                    count += 1
                assert type(within) is type(inside) if isinstance(inside, Exception) else difference(within.x, inside.x) is None, (others, text)
    assert count > 150


def test_generic_classes_with_a_config():
    """What the config says about other members. Pydantic does not find it for a class that is made from `Base[int]`, and then it is the same here."""
    T = typing.TypeVar("T")
    try:
        class Base(newer.TypedDict, typing.Generic[T]):
            a: T

        class Child(Base[int]):
            b: str
    except TypeError:
        pytest.skip("this is new in Python 3.11")

    class Usual(newer.TypedDict):
        a: int
        b: str

    @checked_dataclass(config={"extra": "forbid"})
    class Box(typing.Generic[T]):
        a: T
        b: str = ""

    Base.__pydantic_config__ = {"extra": "forbid"}
    other = class_of("dataclasses", "Other", max_size=int)
    for kind, is_strict in [(Base[int], True), (Child, False), (Box[int], True), (Usual, False)]:
        holder = pydantic.create_model("Holder", x=(kind, ...))
        assert isinstance(outcome(holder.model_validate_json, '{"x": {"a": 5, "b": "x", "zz": 1}}'), ValueError) == is_strict
        needs = '"b": "x"' if kind is not Base[int] else '"a": 5'
        for name, whole, get in [("{}", kind, lambda it: it), ('{{"x": {}}}', holder, lambda it: it.x), ("[{}]", list[kind | other], lambda it: it[0])]:
            for text, is_fine in [(f'{{"a": 5, {needs}}}', True), (f'{{"A": 5, {needs}}}' if kind is not Base[int] else '{"A": 5}', True), (f'{{"a": 5, {needs}, "zz": 1}}', not is_strict)]:
                result = outcome(boltjson.loads, name.format(text), type=whole, repair=True)
                assert isinstance(result, boltjson.ValidationError) == (not is_fine), (kind, name, text, result)
                if is_fine:
                    made = get(result)
                    assert (made if isinstance(made, dict) else vars(made)) == ({"a": 5} if kind is Base[int] else {"a": 5, "b": "x"}), (kind, name, text)


def test_what_a_hint_says_in_a_function():
    """`Tree` can only be found where it was written. Everything else that the hints say still counts."""
    @dataclasses.dataclass
    class Tree:
        size: "typing.Annotated[int, pydantic.Field(gt=3)]"
        more: "list[Tree]" = dataclasses.field(default_factory=list)

    for repair in (False, True):
        assert boltjson.loads('{"size": 4, "more": [{"size": 5}]}', type=Tree, repair=repair) == Tree(4, [Tree(5)])
        for text, path in [('{"size": 3}', ("size",)), ('{"size": 4, "more": [{"size": 3}]}', ("more", 0, "size"))]:
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(text, type=Tree, repair=repair)
            assert caught.value.path == path


def stays(kind, text):
    """What fits stays exactly what it is without `repair=True`, wherever it is and whatever is next to it."""
    right = boltjson.loads(text, type=kind)
    held = pydantic.create_model("Held", x=(kind, ...), max_size=(int, ...))
    for document, whole, get in [
        (text, kind, lambda it: it), (f"[{text}, ]", list[kind], lambda it: it[0]), (f'[{text}, "5", {text}]', tuple[kind, int, kind], lambda it: it[0]), (f'[{text}, "5", {text}]', tuple[kind, int, kind], lambda it: it[2]),
        (f'{{"k": {text}, }}', dict[str, kind], lambda it: it["k"]), (f'{{"maxSize": 5, "x": {text}}}', dataclasses.make_dataclass("Holder", [("x", kind), ("max_size", int)]), lambda it: it.x), (f'{{"X": {text}, "max_size": "5"}}', dataclasses.make_dataclass("Holder", [("x", kind), ("max_size", int)]), lambda it: it.x),
    ]:
        assert difference(get(boltjson.loads(document, type=whole, repair=True)), right) is None, document
    # In a model, pydantic decides, and that can be another class.
    for document in (f'{{"x": {text}, "maxSize": 5}}', f'{{"X": {text}, "max_size": 5}}'):
        fine = document.replace('"maxSize"', '"max_size"').replace('"X"', '"x"')
        assert difference(boltjson.loads(document, type=held, repair=True), held.model_validate_json(fine)) is None, document
    return right


def test_a_doubt_about_something_else_stays():
    """One object has a name in another style, and then there is one that is fine. That says nothing about the first one."""
    one, two = class_of("dataclasses", "OneOfThem", max_size=(int, 0)), class_of("dataclasses", "AnotherOne", n=(int, 0))
    model, some = class_of("models", "Model", name=str, k=int), newer.TypedDict("Some", {"a": int})
    texts = ['{"zz": 5}', '{"zz": {"a": 5}}', '{"a": 5}', '{"a": 5, "b": 6}', '{"a": "x"}', '{"name": "x", "k": 5}', "{}"]
    for text, (first, right), kind in itertools.product(texts, [('{"maxSize": 5}', one(5)), ('{"N": 5}', two(5)), ('{"n": 5, "maxSize": 6}', None)], [one | two, two | one]):
        for fine in (model | some | dict[str, typing.Any], some | model | dict[str, typing.Any], model | dict[str, typing.Any]):
            alone = stays(fine, text)
            if text == '{"a": 5, "b": 6}' and fine != model | dict[str, typing.Any]:
                continue  # Here, something can be better with `repair=True`.
            result = boltjson.loads(f"[{first}, {text}]", type=tuple[kind, fine], repair=True)
            assert difference(result[0], right or boltjson.loads(first, type=kind, repair=True)) is None, (first, text)
            assert difference(result[1], alone) is None, (first, text)
            both = boltjson.loads(f"[{text}, {first}, {text}]", type=tuple[fine, kind, fine], repair=True)
            assert difference(both, (result[1], result[0], result[1])) is None, (first, text)


def test_what_fits_stays_as_it_is():
    """For all of these, another class would be possible if only something was changed. And some of the values are written in a way that only pydantic accepts."""
    forbid = pydantic.create_model("Forbid", __config__={"extra": "forbid"}, kind=(typing.Literal[1], None), a=(typing.Literal["a"], None), x=(list[str], None))
    extra = pydantic.create_model("Extra", __config__={"extra": "allow"}, kind=(typing.Literal[2], None), maxSize=(int, None))
    row = typing.NamedTuple("Row", [("the_items", bool)])
    tagged, model, count = class_of("dataclasses", "Tagged", kind=typing.Literal["c"], b=row), class_of("models", "Model", n=(int, 0)), class_of("models", "Count", n=int)
    one, two = class_of("dataclasses", "One", m=count, k=(int, 0)), class_of("dataclasses", "Two", m=typing.Any, K=(int, 0))
    cat, dog = class_of("models", "TheCat", kind=typing.Literal["cat"], a=int | str), typing.NamedTuple("TheDog", [("kind", typing.Literal["dog"]), ("y", int)])
    keeps = pydantic.create_model("Keeps", __config__={"extra": "allow"}, x=(int | None, None), a=(typing.Any, None))
    lines = newer.TypedDict("Lines", {"color": class_of("dataclasses", "Nothing"), "row": typing.NamedTuple("Row", [("a", float), ("b", bool)])})
    colors = class_of("models", "Colors", color=(class_of("dataclasses", "Color", color=(typing.Literal["red"], None)) | dict, None))
    everything = pydantic.create_model("Everything", __config__={"extra": "allow"})
    typed, second = newer.TypedDict("Typed", {"kind": typing.Literal[1], "y": str | None}), class_of("models", "Second", kind=typing.Literal[2], x=(int, 0))
    only_one = class_of("models", "OnlyOne", color=class_of("dataclasses", "Color", color=(typing.Literal["red"], None)), k=typing.Literal[1])
    whole, more = class_of("models", "Whole", y=class_of("dataclasses", "Inner", kind=typing.Literal["b"], a=list[str]), n=int | None), class_of("models", "MoreOfIt", y=keeps)
    for kinds, text, right in [
        ((forbid, extra, dict[str, int]), '{"kind": "2"}', {"kind": 2}), ((forbid, extra, dict[str, typing.Any]), '{"a": "a", "x": "a"}', extra(a="a", x="a")), ((forbid, extra), '{"a": "a", "x": "a"}', extra(a="a", x="a")),
        ((tagged, model, dict[str, object]), '{"kind": "c", "b": {"the_items": {}}}', None), ((tagged, model, dict[str, object]), '{"kind": "c", "b": {"the_items": true}}', tagged("c", row(True))),
        ((one, two), '{"m": {"n": "1"}, "k": 1}', one(count(n=1), 1)), ((one, two), '{"m": {"n": "x"}, "K": 1}', two({"n": "x"}, 1)), ((one, two, dict[str, typing.Any]), '{"m": {"n": "x"}}', two({"n": "x"})),
        # The value of the member that tells the class is for none of them. Pydantic also takes some texts for numbers.
        ((cat, dog, dict[str, int]), '{"kind": 5, "a": "5"}', {"kind": 5, "a": 5}), ((cat, dog, dict[str, int]), '{"kind": "7", "a": 5.0}', {"kind": 7, "a": 5}), ((cat, dog, dict[str, int]), '{"kind": "7"}', {"kind": 7}),
        # Another class knows more of it, but nothing gets lost.
        ((whole, more), '{"y": {"kind": "b", "a": []}}', more(y=keeps(a=[], kind="b"))), ((whole, more, dict[str, typing.Any]), '{"y": {"kind": "b", "a": []}}', None), ((whole, more), '{"y": {"kind": "b", "a": [], "c": 5}}', None),
        # There is an object inside of this that says nothing to a class, but that is not the one that it is for.
        ((lines, colors, keeps), '{"color": {"a": {}}, "row": {"a": 1, "b": "yes"}}', keeps(color={"a": {}}, row={"a": 1, "b": "yes"}) if COUNTS_OTHERS else None), ((lines, colors, keeps), '{"color": {"a": {}}, "row": {"a": 1}}', None),
        # In the end, this is a dict. A `TypedDict` is one as well, but that does not know all of these names.
        ((typed, second, dict[str, int]), '{"kind": "2", "x": 5}', {"kind": 2, "x": 5}), ((typed, second, dict[str, int]), '{"kind": 1, "y": "z"}', {"kind": 1, "y": "z"}),
        ((everything, only_one), '{"color": {"a": 5}, "k": "1"}', everything(color={"a": 5}, k="1")), ((everything, only_one, dict[str, typing.Any]), '{"color": {"a": 5}, "k": "1"}', None),
    ]:
        for some in itertools.permutations(kinds):
            result = stays(typing.Union[some], text)
            if some == kinds and right is not None:
                assert difference(result, right) is None, text
    # If both know equally much, it is for the first one.
    whatever, easy = class_of("models", "WhateverItIs", m=dict[str, typing.Any], n=(int, 0)), class_of("models", "EasyOne", m=class_of("dataclasses", "Easy", name=(str, "")), n=(int, 0))
    for text, right in [('{"m": {"zz": {"name": "x"}}}', whatever(m={"zz": {"name": "x"}})), ('{"m": {"zz": [{"name": "x"}]}, "n": 5}', whatever(m={"zz": [{"name": "x"}]}, n=5))]:
        assert difference(stays(whatever | easy, text), right) is None, text


def test_small_unions_where_everything_is_fine():
    """The smallest forms of some random documents that became something else with `repair=True`."""
    def model(name, how="ignore", /, **members):
        return pydantic.create_model(name, __config__={"extra": how}, **{name: kind if isinstance(kind, tuple) else (kind, None) for name, kind in members.items()})

    def typed(**members):
        return newer.TypedDict("Typed", {name: newer.NotRequired[kind] for name, kind in members.items()})

    empty, other, nothing, anything = model("Empty"), model("Other"), class_of("dataclasses", "Nothing"), dict[str, typing.Any]
    number, reds = class_of("dataclasses", "Number", n=int), class_of("dataclasses", "Reds", b=(class_of("dataclasses", "Red", b=(typing.Literal["red"], None)), None))
    dog, cat = (model(name, name=int, kind=typing.Literal[name]) for name in ("dog", "cat"))
    for kinds, text in [
        ((class_of("dataclasses", "One", x=typing.Any), class_of("dataclasses", "Two", x=model("Some", "allow", kind=(int, ...)) | anything, y=(int, None))), '{"x": {"a": 1}}'),
        ((class_of("dataclasses", "One", b=None, x=(dog | anything, None)), class_of("dataclasses", "Two", x=(cat | anything, None))), '{"x": {"kind": 1, "name": 1}}'),
        ((model("One", "allow", x=model("Items", items=number) | anything), class_of("dataclasses", "Two", x=(reds, None), b=(list[int], None))), '{"x": {"b": {"b": "RED"}, "items": {"x": []}}, "b": []}'),
        ((typed(kind=empty | other, id=float), model("One", kind=empty), anything), '{"id": "1.5", "kind": {}}'), ((typed(kind=empty | other, id=float), model("One", "forbid", kind=empty), anything), '{"id": "1.5", "kind": {}}'),
        ((typed(x=nothing | empty, y=number), model("One", y=list[typing.Any]), anything), '{"x": {}, "y": {}}'), ((typed(y=float, a=class_of("dataclasses", "Inner", a=(None, None))), empty, typing.Any), '{"y": "1.5", "a": {"y": []}}'),
        ((model("One", y=model("Forbid", "forbid")), typed(y=number), anything), '{"y": {"y": {}}}'), ((model("One", y=model("Forbid", "forbid")), typed(y=number), typing.Any), '{"y": {"y": {}}}'),
        # Pydantic also takes some texts for numbers.
        ((newer.TypedDict("Two", {"y": None}), model("One", kind=typing.Literal[2]), dict[str, int]), '{"kind": "2"}'), ((newer.TypedDict("Two", {"y": typing.Any}), model("One", x=typing.Literal[1, 2]), dict[str, int]), '{"x": "1"}'),
    ]:
        for some in itertools.permutations(kinds):
            stays(typing.Union[some], text)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_dict_of_models_loses_something(base):
    """A dict takes all names. But if its values are models, then these can leave out something that another one knows."""
    few, many = class_of("models", "Few", n=(int, 0)), class_of("models", "Many", n=(int, 0), m=(typing.Literal["x"], "x"), k=(typing.Literal[1, 2], 1))
    holds = class_of(base, "Holds", b=many)
    for text, right in [
        ('{"b": {"n": 1, "m": "X"}}', {"n": 1, "m": "x"}), ('{"b": {"n": 1, "K": 2}}', {"n": 1, "k": 2}), ('{"b": {"k": 2, "m": "X"}}', {"k": 2, "m": "x"}),
        # Here, nobody can do any better.
        ('{"b": {"n": 1, "m": "y"}}', None), ('{"a": {"n": 1, "m": "X"}}', None), ('{"b": {"n": 1, "k": "3"}}', None),
    ]:
        for kind in (holds | dict[str, few], dict[str, few] | holds):
            if right is None:
                stays(kind, text)
                continue
            for document, whole, get in [(text, kind, lambda it: it), (f"[{text}, ]", list[kind], lambda it: it[0]), (f'[{text}, "5"]', tuple[kind, int], lambda it: it[0]), (f'["5", {text}]', tuple[int, kind], lambda it: it[1])]:
                assert difference(get(boltjson.loads(document, type=whole, repair=True)), holds(b=many(**right))) is None, (document, kind)


def test_the_error_is_about_the_member_that_tells_the_model():
    """Its value is for none of the models. There is also a dict, but the object is not fine for that one either."""
    cat, dog = class_of("models", "TheCat", kind=typing.Literal["cat"], a=int), class_of("models", "TheDog", kind=typing.Literal["dog"], y=int)
    for text, name in [('{"kind": 5, "a": "x"}', "kind"), ('{"a": "x", "kind": "bird"}', "kind"), ('{"kind": 5, "a": "1,000"}', "kind"), ('{"kind": "cat", "a": "x"}', "a"), ('{"kind": "Cat", "a": "x"}', "a")]:
        for kinds in itertools.permutations([cat, dog, dict[str, int]]):
            for form, whole in [("{}", typing.Union[kinds]), ('[{}, "5"]', tuple[typing.Union[kinds], int])]:
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(form.format(text), type=whole, repair=True)
                assert caught.value.path[-1] == name, (text, kinds)


@pytest.mark.parametrize("inner", ["models", "dataclasses"])
def test_a_dict_that_takes_the_kind_in_another_way(inner):
    """None of the models is for this kind, and strictly, the dict is not for it either. But for pydantic, a text can also be a number. So this is not what has to be changed."""
    cat, dog = class_of("models", "TheCat", kind=typing.Literal["cat"], lives=(int, 9)), class_of("models", "TheDog", kind=typing.Literal["dog"], name=(str, ""))
    few, many = class_of(inner, "Few", n=int), class_of(inner, "Many", n=int, m=datetime.date)
    for kind in (cat | dog | dict[str, int | few | many], dict[str, int | few | many] | dog | cat):
        text, right = '{"kind": "5", "b": {"n": 1, "m": "December 24, 2026"}}', {"kind": 5, "b": many(n=1, m=datetime.date(2026, 12, 24))}
        assert boltjson.loads(text, type=kind) == {"kind": 5, "b": few(n=1)}
        assert stays(kind, '{"kind": "5", "b": {"n": 1}}') == {"kind": 5, "b": few(n=1)}
        for document, whole, value in [(text, kind, right), (f"[{text}, ]", list[kind], [right]), (f'[{text}, "5"]', tuple[kind, int], (right, 5)), (f'{{"a": {text}, }}', dict[str, kind], {"a": right})]:
            assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads('{"kind": "x", "b": {"n": 1, "m": "December 24, 2026"}}', type=kind, repair=True)
        assert caught.value.path == ("kind",)


@pytest.mark.parametrize("base", [ModelInside.__base__, None], ids=["in a model", "in a dataclass"])
def test_a_typed_dict_with_more_of_the_names_inside(base):
    """What pydantic makes of them are only dicts. So nobody can see what one was made for, only which names it has. The second type fits without any change, but the first one knows more."""
    inner = newer.TypedDict("Inner", {"x": int, "y": int, "day": datetime.date})
    first, second = newer.TypedDict("First", {"a": int, "b": inner}), newer.TypedDict("Second", {"a": int, "c": int})
    text, right = '{"a": 1, "b": {"x": 1, "y": 2, "day": "December 24, 2026"}, "c": 4}', {"a": 1, "b": {"x": 1, "y": 2, "day": datetime.date(2026, 12, 24)}}
    for kind in (first | second, second | first):
        holder = pydantic.create_model("Holder", it=(kind, ...)) if base else checked_dataclass(dataclasses.make_dataclass("Holder", [("it", kind)]))
        assert boltjson.loads(f'{{"it": {text}}}', type=holder).it == {"a": 1, "c": 4}
        assert boltjson.loads(f'{{"it": {text}}}', type=holder, repair=True).it == right
        assert boltjson.loads(f'[{{"it": {text}}}, {{"It": {text}}}]', type=list[holder], repair=True)[1].it == right


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_typed_dict_that_loses_everything(base):
    """Pydantic takes the TypedDict, because an empty one fits exactly. Both are dicts for Python, so the type of the result does not tell which one it is."""
    told = newer.TypedDict("Told", {"kind": typing.Literal[1], "maxSize": bool}, total=False)
    model = class_of(base, "Model", kind=(typing.Literal[2], None), maxSize=(list[str], None))
    model = model if base == "models" else checked_dataclass(model)
    for kinds in itertools.permutations([told, model, dict[str, typing.Any]]):
        kind, is_model = typing.Union[kinds], kinds.index(model) < kinds.index(dict[str, typing.Any])
        for text, right in [('{"MAXSIZE": "a"}', model(maxSize=["a"])), ('{"KIND": "2", "a": true}', model(kind=2))]:
            for document, whole, get in [(text, kind, lambda it: it), (f"[{text}]", list[kind], lambda it: it[0]), (f'{{"x": {text}}}', pydantic.create_model("Holder", x=(kind, ...)), lambda it: it.x)]:
                assert get(boltjson.loads(document, type=whole)) == {}
                if is_model:
                    assert difference(get(boltjson.loads(document, type=whole, repair=True)), right) is None, (kind, document)
                    continue
                # Pydantic would take the dict instead of the model. An error is better than an empty dict.
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads(document, type=whole, repair=True)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_the_fewest_changes_if_the_best_one_was_refused(base):
    """The model that knows the most members does not want the object, and only its validator can tell. After that, it is the one of the others that needs the fewest changes,
    whichever comes first in the union. Pydantic itself would take the first one."""
    def says_no(self):
        raise ValueError("no")

    never = pydantic.create_model("Never", x=(int, ...), y=(int, ...), z=(int, ...), __validators__={"says_no": pydantic.model_validator(mode="after")(says_no)})
    numbers, mixed = class_of(base, "Numbers", x=int, y=int), class_of(base, "Mixed", x=int, y=str)
    for kinds in itertools.permutations([numbers, mixed, never]):
        kind = typing.Union[kinds]
        holder = pydantic.create_model("Holder", v=(kind, ...))
        for text, right in [
            ('{"x": "5", "y": "6", "z": "7"}', mixed(x=5, y="6")), ('{"x": 5, "y": "6", "z": 7}', mixed(x=5, y="6")), ('{"x": "5", "y": 6, "z": 7}', numbers(x=5, y=6)),
            ('{"X": "5", "y": "6", "z": 7}', mixed(x=5, y="6")), ('{"X": "5", "y": 6, "z": 7}', numbers(x=5, y=6)),
        ]:
            assert difference(boltjson.loads(text, type=kind, repair=True), right) is None, (kind, text)
            assert difference(boltjson.loads(f"[{text}]", type=list[kind], repair=True), [right]) is None, (kind, text)
            assert difference(boltjson.loads(f'{{"v": {text}}}', type=holder, repair=True).v, right) is None, (kind, text)


def test_dicts_with_something_that_is_never_equal():
    """What tells which kind of dict it was is what the type alone makes of the same text. But NaN is not equal to NaN, and most objects are only equal to themselves."""
    class Point:
        def __init__(self, x):
            self.x = x

        def __repr__(self):
            return f"Point({self.x!r})"

    def around(value):
        made = {"value": value}
        made["itself"] = [made]
        return made

    number, model, point = itertools.count(), class_of("models", "Model", b=int), typing.Annotated[Point, pydantic.PlainValidator(Point)]
    for kind, text, right in [
        (float, '"NaN"', "nan"), (point, '"x"', "Point('x')"), (list[float], '["NaN", 5]', "[nan, 5.0]"), (dict[float, point | None], '{"NaN": null}', "{nan: None}"),
        (typing.Annotated[str, AfterValidator(around)], '"x"', "{'value': 'x', 'itself': [{...}]}"), (typing.Annotated[str, AfterValidator(lambda value: next(number))], '"x"', None),
    ]:
        told = newer.TypedDict("Told", {"max_size": kind})
        for whole in (told | model | dict[str, int], dict[str, int] | model | told):
            holder = pydantic.create_model("Holder", x=(whole, ...))
            for name in ("max_size", "maxSize"):
                inner = f'{{"{name}": {text}}}'
                found = [boltjson.loads(inner, type=whole, repair=True), boltjson.loads(f"[{inner}]", type=list[whole], repair=True)[0], boltjson.loads(f'{{"x": {inner}}}', type=holder, repair=True).x]
                for one in found:
                    assert list(one) == ["max_size"] and (right is None or repr(one["max_size"]) == right), (whole, name)


def test_a_function_that_makes_something_else_of_a_class():
    """Then the result does not tell what the object was read as. So the names in the text have to do that."""
    one, two = class_of("models", "One", max_size=(int, 0)), class_of("models", "Two", name=(str, ""))
    told = AfterValidator(lambda value: f"<{value!r}>")
    single = pydantic.create_model("Single", it=(typing.Annotated[one | two, told], ...))
    many = pydantic.create_model("Several", it=(typing.Annotated[list[one | two], told], ...))
    for member, name, right in [("maxSize", 5, "One(max_size=5)"), ("Name", '"x"', "Two(name='x')")]:
        assert boltjson.loads(f'{{"it": {{"{member}": {name}}}}}', type=single).it == "<One(max_size=0)>"
        assert boltjson.loads(f'{{"it": {{"{member}": {name}}}}}', type=single, repair=True).it == f"<{right}>"
        assert boltjson.loads(f'{{"it": [{{"{member}": {name}}}]}}', type=many, repair=True).it == f"<[{right}]>"


@pytest.mark.parametrize("made", [lambda kind: kind, read_by_pydantic], ids=["models", "only pydantic"])
def test_the_value_tells_which_class_it_was(made):
    """Without `repair=True`, the day is not there any more, because a class that does not know it takes the object. Only what pydantic has made shows that."""
    day = datetime.date(2026, 12, 24)
    small, big = class_of("models", "Small", a=int), class_of("models", "Big", a=int, b=datetime.date)
    few, many = newer.TypedDict("Few", {"a": int}), newer.TypedDict("Many", {"a": int, "b": datetime.date})
    text = '{"a": 1, "b": "December 24, 2026"}'
    for kind, value, right in [
        (small | big, text, big(a=1, b=day)), (list[small | big], f"[{text}]", [big(a=1, b=day)]), (few | many, text, {"a": 1, "b": day}), (list[few | many], f'[{{"a": 2}}, {text}]', [{"a": 2}, {"a": 1, "b": day}]),
        # The dict of classes looks like the one with names of its own.
        (few | dict[str, small | big], f'{{"k": {text}}}', {"k": big(a=1, b=day)}), (dict[str, small | big] | few, f'{{"k": {text}}}', {"k": big(a=1, b=day)}),
        # The names in there are not those of the text any more.
        (dict[int, small | big], f'{{"1": {{"a": 1, "b": "2026-12-24"}}, "2": {text}}}', {1: big(a=1, b=day), 2: big(a=1, b=day)}),
    ]:
        whole = made(pydantic.create_model("Whole", v=(kind, ...), max_size=(int, 0)))
        assert difference(boltjson.loads(f'{{"v": {value}}}', type=whole).v, right) is not None
        for document in (f'{{"v": {value}}}', f'{{"v": {value}, "maxSize": 5}}', f'{{"V": {value}}}', f'{{"max_size": "5", "v": {value}, }}'):
            assert difference(boltjson.loads(document, type=whole, repair=True).v, right) is None, (kind, document)
        assert difference(boltjson.loads(f'[{{"v": {value}}}]', type=list[whole], repair=True)[0].v, right) is None, kind


@pytest.mark.parametrize("made", [lambda kind: kind, read_by_pydantic], ids=["models", "only pydantic"])
def test_a_name_in_another_style_next_to_a_union(made):
    """The union is fine, and all else that is there is as it should be. But this name is nearly one of the model."""
    small, other = class_of("models", "Small", a=int), class_of("models", "Other", c=int)
    whole = made(pydantic.create_model("Whole", v=(small | other, ...), max_size=(int, 0)))
    for text, right in [('{"v": {"a": 1}, "maxSize": 5}', 5), ('{"maxSize": 5, "v": {"c": 1}}', 5), ('{"v": {"a": 1}, "max_size": 4, "maxSize": 5}', 4), ('{"v": {"a": 1}, "max": 5}', 0)]:
        assert boltjson.loads(text, type=whole, repair=True).max_size == right, text
        assert boltjson.loads(f"[{text}]", type=list[whole], repair=True)[0].max_size == right, text


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_nobody_can_see_what_was_left_out(base):
    """A function can make anything of an object, and a set has no order. Then only the types tell which names are gone."""
    day, five = datetime.date(2026, 12, 24), AfterValidator(lambda value: 5)
    small, other, big = class_of("models", "Small", a=int), class_of("models", "Other", c=int), class_of("models", "Big", a=int, b=datetime.date)
    item = dataclasses.make_dataclass("Item", [("a", int)], frozen=True)
    text, right = '{"a": 1, "b": "December 24, 2026"}', big(a=1, b=day)
    for one, two, value, fine, right in [
        (small | other, big, text, '{"a": 1}', right), (typing.Annotated[small | other, five], big, text, '{"a": 1}', right), (set[item], list[big], f"[{text}]", '[{"a": 1}]', [right]),
        (typing.Annotated[dict[str, small], five], dict[str, big], f'{{"k": {text}}}', '{"k": {"a": 1}}', {"k": right}), (typing.Annotated[list[small], five], list[big], f"[{text}]", '[{"a": 1}]', [right]),
    ]:
        first, second = class_of(base, "First", v=one), class_of(base, "Second", v=two)
        for kind in (first | second, second | first):
            assert type(boltjson.loads(f'{{"v": {value}}}', type=kind)) is first
            assert difference(boltjson.loads(f'{{"v": {value}}}', type=kind, repair=True), second(v=right)) is None, kind
            assert difference(boltjson.loads(f'[{{"v": {value}}}, "5"]', type=tuple[kind, int], repair=True), (second(v=right), 5)) is None, kind
            assert type(stays(kind, f'{{"v": {fine}}}')) is first


def test_what_another_class_has_kept_does_not_count():
    """The first class knows the most and keeps all of it, but then the day does not fit. The second one takes a number of things as they are and loses two of them. That must not be mixed up."""
    big, few, small = class_of("models", "Big", a=int, b=int, d=int), class_of("models", "Few", a=int), dataclasses.make_dataclass("Small", [("a", int)])
    item, day = '{"a": 1, "b": 2, "d": 3}', datetime.date(2026, 12, 24)
    first = class_of("dataclasses", "First", x=big | few, w=big | few, v=big | few, y=datetime.date)
    third, right = class_of("dataclasses", "Third", x=big, w=big, v=big, y=datetime.date, z=int), big(a=1, b=2, d=3)
    members = [f'"x": {item}', f'"w": {item}', f'"v": {item}', '"y": "December 24, 2026"', '"z": "5"']
    documents = ["{" + ", ".join(some) + "}" for some in list(itertools.permutations(members))[::7]]
    for x, w, v in ((small, big | few, small), (big | few, small, small), (small, small, small), (small, big, big), (big, small, big), (big, big, small)):
        second = class_of("dataclasses", "Second", x=x, w=w, v=v, y=str, z=str)
        for some in itertools.permutations([first, second, third]):
            for document, kind in itertools.product(documents, [typing.Union[some]]):
                assert type(boltjson.loads(document, type=kind)) is second
                assert boltjson.loads(document, type=kind, repair=True) == third(x=right, w=right, v=right, y=day, z=5), (document, kind)


def test_the_same_name_twice_in_a_model_inside_of_a_class():
    """Pydantic only looks at the last one. So it does not matter if there is something wrong in the first one."""
    model = class_of("models", "Model", a=class_of("models", "Inner", b=int))
    one, two = class_of("dataclasses", "One", x=model), class_of("dataclasses", "Two", x=dict[str, typing.Any])
    for first in ("{}", '{"c": 1}', '{"b": []}', '{"b": {}}'):
        text = f'{{"x": {{"a": {first}, "a": {{"b": 5}}}}}}'
        for kind in (one | two, two | one):
            for repair in (False, True):
                assert boltjson.loads(text, type=kind, repair=repair) == one(x=model.model_validate_json('{"a": {"b": 5}}')), (text, kind)


def test_unions_of_models_inside_of_classes():
    """Pydantic decides which one of the models it is, but which class is around it depends on how much these know."""
    first, second, third, both = (class_of("models", name.title(), **{member: (int, 0) for member in members}) for name, members in (("first", "a"), ("second", "b"), ("third", "c"), ("both", "ab")))
    one, two = class_of("dataclasses", "One", x=first | second), class_of("dataclasses", "Two", x=both | third)
    for text, right in ('{"x": {"c": 5}}', two(third(c=5))), ('{"x": {"b": 5, "a": 6}}', two(both(a=6, b=5))), ('{"x": {"b": 5, "c": 6, "a": 7}}', two(both(a=7, b=5))):
        for kind in (one | two, two | one):
            for repair in (False, True):
                assert boltjson.loads(text, type=kind, repair=repair) == right, (text, kind)


def test_a_model_that_keeps_everything_without_knowing_it():
    """Nothing gets lost in it, so it is as good as a class that knows all of these names."""
    keeps, small = pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow")), class_of("dataclasses", "Small", a=int, b=int)
    one, two = class_of("dataclasses", "One", x=keeps, y=(int, 0)), class_of("dataclasses", "Two", x=small, z=(int, 0))
    for more, right in ('"y": 1', one(keeps(a=1, b=2), y=1)), ('"z": 1', two(small(1, 2), z=1)):
        for text in (f'{{"x": {{"a": 1, "b": 2}}, {more}}}', f'{{{more}, "x": {{"a": 1, "b": 2}}}}'):
            for kind in (one | two, two | one):
                for repair in (False, True):
                    assert boltjson.loads(text, type=kind, repair=repair) == right, (text, kind)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_what_an_object_has_become_is_not_forgotten(base):
    """`x` looks like the first class, but `2026-02-30` is no date. So it is for the second one, and two names are lost. Another object comes before anybody asks what is lost."""
    first, second = class_of(base, "First", a=int, b=datetime.date, c=datetime.date), class_of(base, "Second", a=int)
    small, other, cell = class_of(base, "Small", a=int), class_of(base, "Other", q=int), class_of(base, "Cell", a=int, b=str, c=str)
    one = class_of("dataclasses", "One", x=first | second, w=small | other, y=str)
    two, day = class_of("dataclasses", "Two", x=cell, w=small, y=datetime.date), datetime.date(2026, 12, 24)
    members = ['"x": {"a": 1, "b": "2026-02-30", "c": "2026-02-03"}', '"w": {"a": 5}', '"y": "December 24, 2026"']
    for some in itertools.permutations(members):
        text = "{" + ", ".join(some) + "}"
        for kind in (one | two, two | one):
            assert boltjson.loads(text, type=kind) == one(x=second(a=1), w=small(a=5), y="December 24, 2026"), (text, kind)
            right = two(x=cell(a=1, b="2026-02-30", c="2026-02-03"), w=small(a=5), y=day)
            assert boltjson.loads(text, type=kind, repair=True) == right, (text, kind)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_an_object_that_became_a_dict_has_lost_nothing(base):
    """`x` looks like the class, which does not know `c`. But `2026-02-30` is no date, so it is a dict, and that one keeps everything."""
    first, cell = class_of(base, "First", a=int, b=datetime.date), class_of(base, "Cell", a=int, b=str, c=str)
    small, other, inside = class_of(base, "Small", a=int), class_of(base, "Other", q=int), {"a": 1, "b": "2026-02-30", "c": "x"}
    one = class_of("dataclasses", "One", x=first | dict[str, typing.Any], w=small | other, y=str)
    two = class_of("dataclasses", "Two", x=cell, w=small, y=datetime.date)
    for some in itertools.permutations([f'"x": {json.dumps(inside)}', '"w": {"a": 5}', '"y": "December 24, 2026"']):
        text = "{" + ", ".join(some) + "}"
        for kind in (one | two, two | one):
            for repair in (False, True):
                assert boltjson.loads(text, type=kind, repair=repair) == one(x=inside, w=small(a=5), y="December 24, 2026"), (text, kind)


@pytest.mark.parametrize("several, value", [(float | bool, "true"), (int | datetime.date, "7"), (int | float, "5")], ids=str)
def test_what_stays_as_it_is_is_no_change(several, value):
    """Pydantic takes this text for `x`, so it is no change. Then the first model needs only one, and the other one needs two."""
    first, second = class_of("models", "First", x=several, y=datetime.date, z=str, w=str), class_of("models", "Second", x=str, y=str, z=datetime.date, w=datetime.date)
    text = f'{{"x": "{value}", "y": "December 24, 2026", "z": "December 25, 2026", "w": "December 26, 2026"}}'
    right = first(x=pydantic.TypeAdapter(several).validate_json(f'"{value}"'), y=datetime.date(2026, 12, 24), z="December 25, 2026", w="December 26, 2026")
    for kind in (first | second, second | first):
        for whole, form, get in everywhere(kind):
            if isinstance(outcome(TypeAdapter(whole).validate_json, form.format(text.replace("December 24, 2026", "2026-12-24"))), ValueError):
                assert PYDANTIC < (2, 11)  # There, a strict model is also strict with the models in it, if there are several.
                continue
            assert get(boltjson.loads(form.format(text), type=whole, repair=True)) == right, whole


def is_old_enough(age):
    if age < 18:
        raise ValueError("too young")
    return age


@pytest.mark.parametrize("text, message, with_repair", [
    ('{"query": "x"}', "query: String should have at least 3 characters", None), ('{"query": "abc", "limit": 100}', "limit: Input should be less than or equal to 50", None),
    ('{"url": "x"}', "url: Input should be a valid URL, relative URL without a base", None), ('{"url": "https://a.b", "retries": 9}', "retries: Input should be less than or equal to 5", None),
    ('{"name": "Ann", "age": 5}', "age: Value error, too young", None), ('{"query": [], "limit": 5}', "query: Input should be a valid string", "query should be a str, but this is a list"),
    # Without `repair=True`, only pydantic knows the models, and it does not say which of them knows the most names.
    ('{"name": "Ann"}', " is missing", "age is missing"), ('{"limit": 5}', " is missing", "query is missing"),
], ids=str)
def test_errors_in_a_union_of_models(text, message, with_repair):
    """They are about the model that comes closest, and they say what is wrong with it, in any order."""
    search = pydantic.create_model("Search", query=(str, Field(min_length=3)), limit=(int, Field(10, le=50)))
    fetch = pydantic.create_model("Fetch", url=(pydantic.HttpUrl, ...), retries=(int, Field(3, le=5)))
    person = pydantic.create_model("Person", name=(str, ...), age=(typing.Annotated[int, AfterValidator(is_old_enough)], ...))
    for kinds in itertools.permutations([search, fetch, person]):
        for whole, form, _ in everywhere(typing.Union[kinds]):
            for repair, right in ((False, message), (True, with_repair or message)):
                found = outcome(boltjson.loads, form.format(text), type=whole, repair=repair)
                assert type(found) is boltjson.ValidationError and found.msg.endswith(right), (found, whole, repair)
                name = found.path[-1]
                assert found.msg.removesuffix(right.removeprefix(name)).endswith(name), (found, found.path, whole, repair)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_the_changes_of_a_class_that_is_told(base):
    """A member says which class `x` is for, and nothing is missing in it. So only `y` has to be changed. In the second class, it is also the day."""
    cat, dog = (class_of(base, name.title(), kind=typing.Literal[name], day=str) for name in ("cat", "dog"))
    first = class_of(base, "First", x=cat | dog, y=datetime.date)
    second, day = class_of(base, "Second", x=class_of(base, "Other", kind=str, day=datetime.date), y=datetime.date), datetime.date(2026, 12, 24)
    text = '{"x": {"kind": "cat", "day": "December 25, 2026"}, "y": "December 24, 2026"}'
    for kind in (first | second, second | first):
        for whole, form, get in everywhere(kind):
            assert get(boltjson.loads(form.format(text), type=whole, repair=True)) == first(x=cat(kind="cat", day="December 25, 2026"), y=day), whole


@pytest.mark.parametrize("base", [BaseModel, ModelInit], ids=["usual", "own init"])
def test_a_model_is_told_but_there_is_also_a_dict(base):
    """`kind` says which model it is, but pydantic still has the last word. If something else does not fit this model, then it is for the dict, and there `maxName` is no name in another style. And from models with an `__init__` of their own, pydantic does not know how well they fit, so it takes the first type that does."""
    move = pydantic.create_model("Move", dx=(int, ...), dy=(int, 0))
    cat, dog = (pydantic.create_model(name.title(), __base__=base, kind=(typing.Literal[name], ...), lives=(int, 9), max_name=(str, ""), move=(move, None)) for name in ("cat", "dog"))
    anything, kinds = dict[str, move | str], set()
    for is_first, kind in enumerate([cat | dog | anything, anything | dog | cat]):
        for whole, form, get in everywhere(kind):
            for lives in ("9", "x"):
                text, read = f'{{{{"kind": "cat", "lives": "{lives}", "{{}}": "a", "move": {{{{"{{}}": 1}}}}}}}}', TypeAdapter(whole).validate_json
                right = read(form.format(text.format("max_name", "dx")))
                if type(get(right)) is dict:
                    right = read(form.format(text.format("maxName", "dx")))
                kinds.add((type(get(right)), lives, is_first if whole is kind else None))
                assert difference(boltjson.loads(form.format(text.format("maxName", "Dx")), type=whole, repair=True), right) is None, (whole, text)
    assert kinds >= {(cat, "9", 0), (dict, "x", 0), (dict, "x", 1), (dict if base is ModelInit else cat, "9", 1)}


def test_another_name_next_to_the_one_that_tells_the_model():
    """The right one counts, and it does not matter which of them comes first."""
    cat, dog = (class_of("models", name.title(), kind=typing.Literal[name], max_lives=(int, 9)) for name in ("cat", "dog"))
    for members in itertools.permutations(['"kind": "cat"', '"Kind": "dog"', '"maxLives": 5']):
        text = "{" + ", ".join(members) + "}"
        for kind in (cat | dog, dog | cat, typing.Annotated[cat | dog, Field(discriminator="kind")], class_of("models", "Holder", it=cat | dog)):
            is_inside = isinstance(kind, type)
            found = boltjson.loads(f'{{"it": {text}}}' if is_inside else text, type=kind, repair=True)
            assert (found.it if is_inside else found) == cat(kind="cat", max_lives=5), (text, kind)


def test_a_model_keeps_what_another_class_knows():
    """Nothing gets lost in the first class. So the object stays that, although the second class has a place for each of the names."""
    keeps = pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow"), max_size=(int, ...))
    for name in ("maxSize", "b"):
        text, other = f'{{"max_size": 1, "{name}": 2}}', class_of("dataclasses", "Other", **{"max_size": int, name: int})
        one, two = class_of("dataclasses", "One", x=keeps, y=str), class_of("dataclasses", "Two", x=other, y=datetime.date)
        for document in (f'{{"x": {text}, "y": "December 24, 2026"}}', f'{{"y": "December 24, 2026", "x": {text}}}'):
            for kind in (one | two, two | one):
                for repair in (False, True):
                    right = one(x=keeps.model_validate_json(text), y="December 24, 2026")
                    assert boltjson.loads(document, type=kind, repair=repair) == right, (document, kind)


def test_a_name_that_pydantic_drops():
    """The model keeps everything that it does not know, but not the own name of a member that has another one in the text."""
    keeps, small = pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow"), size=(int, Field(0, alias="maxSize"))), class_of("dataclasses", "Small", size=int, b=str)
    one, two = class_of("dataclasses", "One", x=keeps), class_of("dataclasses", "Two", x=small)
    dropped, kept = '{"size": 5, "b": 1}', '{"maxSize": 5, "b": 1}'
    assert keeps.model_validate_json(dropped).model_extra == ({"size": 5, "b": 1} if KEEPS_UNUSED else {"b": 1})
    for kind in (one | two, two | one):
        for whole, form, get in [(kind, "{}", lambda it: it), (list[kind], "[{}]", lambda it: it[0]), (dict[str, kind], '{{"k": {}}}', lambda it: it["k"])]:
            # If nothing gets lost, then it stays what pydantic makes of it.
            for text, right in (dropped, one(x=keeps.model_validate_json(dropped)) if KEEPS_UNUSED else two(x=small(size=5, b="1"))), (kept, one(x=keeps.model_validate_json(kept))):
                document = form.format(f'{{"x": {text}}}')
                assert get(boltjson.loads(document, type=whole)) == one(x=keeps.model_validate_json(text)), (document, kind)
                assert get(boltjson.loads(document, type=whole, repair=True)) == right, (document, kind)


@pytest.mark.parametrize("other", [("dataclasses", int, str), ("dataclasses", (int, 0), (int, 0)), ("models", int, str), ("models", (int, 0), (int, 0))], ids=str)
def test_it_does_not_matter_who_reads_a_model_that_keeps_names(other):
    """If it has an `__init__` of its own, pydantic reads it. In both cases, the object stays this model with `repair=True` if all of it is
    there, although the model knows none of the names, and the other class knows all of them."""
    made_here = pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow"), size=(int, Field(0, alias="maxSize")))

    class Keeps(made_here):
        def __init__(self, **values):
            super().__init__(**values)

    base, size, b = other
    two, stay = class_of("dataclasses", "Two", x=class_of(base, "Knows", size=size, b=b)), 0
    for text in ['{"Size": 5, "b": "1"}', '{"SIZE": "5", "B": 1}', '{"result": {"size": 5, "b": 1}}', '{"a": 1}', '{"size": 5, "b": 1, "c": 2}', '{"size": "5", "b": 1}',
                 '{"size": null, "b": 1}', '{"maxSize": 5, "b": 1}', '{"max_size": "5", "b": 1}', "{}", '{"size": "x", "b": []}']:
        for is_first, form in ((True, '{{"x": {}}}'), (False, '{{"x": {}}}'), (True, '{{"x": {}, "y": 5}}')):
            found = []
            for keeps in (made_here, Keeps):
                one = class_of("dataclasses", "One", x=keeps)
                plain, repaired = (boltjson.loads(form.format(text), type=one | two if is_first else two | one, repair=repair) for repair in (False, True))
                found.append((repr(plain), repr(repaired)))
                if type(plain) is one and "max_size" not in text and len(plain.x.model_fields_set) == len(json.loads(text)):
                    assert found[-1][0] == found[-1][1], text
                    stay += 1
            # Some versions of pydantic do not make the same of both.
            assert found[0][0] != found[1][0] or found[0][1] == found[1][1], (text, found)
    assert stay > 20


def test_a_name_in_another_style_in_a_model_next_to_a_union():
    """If pydantic chooses one of the models, only what it has made can tell what gets lost. That is also true for everything next to it."""
    one, two = class_of("models", "One", x=(int, 0)), class_of("models", "Two", y=(int, 0))
    inner = class_of("models", "Inner", max_size=(int, 0), n=(int, 0))
    kind = class_of("models", "Whole", u=one | two, v=inner)
    for whole, form, get in everywhere(kind):
        for text in ('{"u": {"y": 1}, "v": {"n": 2, "maxSize": 5}}', '{"v": {"maxSize": 5, "n": 2}, "u": {"y": 1}}'):
            assert get(boltjson.loads(form.format(text), type=whole)) == kind(u=two(y=1), v=inner(n=2)), whole
            assert get(boltjson.loads(form.format(text), type=whole, repair=True)) == kind(u=two(y=1), v=inner(n=2, max_size=5)), whole


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_model_that_keeps_others_but_has_members_is_no_dict(base):
    """If it knows a name that the other class would lose, then the object is for it. Of course, a name in another style is not one of the others then."""
    small = class_of(base, "Small", a=int)
    # If pydantic does not count what a model keeps, then the model needs `a`, or it knows less than the other class.
    for members in ({"a": (int, ...), "max_size": (int, 0)}, {"a": (int, ...), "max_size": (int, ...)}, {"max_size": (int, 0)})[:3 if COUNTS_OTHERS else 2]:
        keeps = pydantic.create_model("KeepsOthers", __config__=ConfigDict(extra="allow"), **members)
        for kind in (keeps | small, small | keeps):
            # Inside of a model with an `__init__` of its own, no version counts them.
            for whole, form, get in everywhere(kind)[:8] if "a" not in members else everywhere(kind):
                for text in ('{"a": 1, "maxSize": 5}', '{"maxSize": "5", "a": 1}'):
                    assert get(boltjson.loads(form.format(text), type=whole, repair=True)) == keeps(a=1, max_size=5), (whole, text)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_class_without_members_loses_everything(base):
    """It takes any object. But if another class knows a name in there in another style, then the object is for that one."""
    first, second = class_of(base, "First", m=class_of(base, "Nothing")), class_of(base, "Second", m=class_of(base, "Small", size=int))
    for kind in (first | second, second | first):
        for whole, form, get in everywhere(kind):
            value = get(boltjson.loads(form.format('{"m": {"Size": 1}}'), type=whole, repair=True))
            assert type(value) is second and value.m.size == 1, whole


def test_a_class_that_keeps_everything_says_nothing():
    """It takes any object and has no names of its own, just like a dict. So if there is something in the object, it is the other class that comes first,
    whatever the order is."""
    keeps, knows = (pydantic.create_model(name, __config__=ConfigDict(extra="allow"), **members) for name, members in (("KeepsOnly", {}), ("Knows", {"x": (int, 0)})))
    for says_nothing in (keeps, dict[str, typing.Any], typing.Any):
        first, second = class_of("dataclasses", "First", m=says_nothing), class_of("dataclasses", "Second", m=knows)
        for kind in (first | second, second | first):
            for text in ('{"m": {"b": 1}}', '{"m": {"x": 1}}', '{"m": {"b": {}, "c": []}}'):
                for repair in (False, True):
                    assert type(boltjson.loads(text, type=kind, repair=repair)) is second, (kind, text)


def test_the_other_name_of_a_member_is_lost():
    """Pydantic takes the first one of its names. What the other one says is gone, also if it could have been for the same class."""
    word, day = class_of("models", "Word", x=int, y=(str, ""), z=(int, 0)), class_of("models", "Day", x=int, y=datetime.date, z=int)
    first, second = pydantic.create_model("First", m=(word, Field(validation_alias=pydantic.AliasChoices("a", "b")))), class_of("models", "Second", b=day)
    one, two = '"a": {"x": 1}', '"b": {"x": 1, "y": "December 24, 2026", "z": 3}'
    for kind in (first | second, second | first):
        for text in (f"{{{one}, {two}}}", f"{{{two}, {one}}}"):
            assert boltjson.loads(text, type=kind).m == word(x=1)
            assert boltjson.loads(text, type=kind, repair=True) == second(b=day(x=1, y=datetime.date(2026, 12, 24), z=3)), text


@pytest.mark.parametrize("base", ["models", "dataclasses", "typed dicts"])
def test_a_model_without_any_members_in_a_union(base):
    """Any object is fine for it, but it keeps nothing of it. So it has to be what it is if everything is written in the right way. For pydantic, that can still be the model without any members."""
    nothing = newer.TypedDict("Nothing", {}) if base == "typed dicts" else class_of(base, "Nothing")
    needs, one, kinds = class_of("models", "Needs", x=int), class_of("models", "One", a=datetime.date), set()
    for kind, written, right in [
        (nothing | dict[str, int], '{"z": "5"}', '{"z": 5}'), (nothing | dict[str, one], '{"k": {"a": "December 24, 2026"}}', '{"k": {"a": "2026-12-24"}}'), (nothing | one, '{"a": "December 24, 2026"}', '{"a": "2026-12-24"}'),
        (nothing | needs, '{"X": 1}', '{"x": 1}'), (nothing | needs, '{"result": {"x": 1}}', '{"x": 1}'), (nothing | needs, "{}", "{}"), (nothing | dict[str, needs], '{"k": {"X": 1}}', '{"k": {"x": 1}}'),
    ]:
        for union in (kind, typing.Union[typing.get_args(kind)[::-1]]):
            for whole, form, get in everywhere(union):
                expected = get(boltjson.loads(form.format(right), type=whole))
                assert difference(get(boltjson.loads(form.format(written), type=whole, repair=True)), expected) is None, (whole, written)
                kinds.add(type(expected))
    assert kinds == ({dict, needs, one} if base == "typed dicts" else {dict, needs, one, nothing})


@only_if_made_here
def test_each_class_is_only_looked_at_once(monkeypatch):
    """In pydantic's description of a model, there is a copy of another one for each way that leads to it. That can be a lot more than there are models."""
    models = [pydantic.create_model("First", n=(int, 0)), pydantic.create_model("Second", n=(float, 0))]
    for i in range(18):
        models.append(pydantic.create_model(f"Model{i}", one=(models[-1] | None, None), other=(models[-2] | dict[str, int], None), day=(datetime.date, None), many=(dict[str, float], None)))

    def size(schema):
        parts = schema.values() if isinstance(schema, dict) else schema if isinstance(schema, (list, tuple)) else []
        return 1 + sum(map(size, parts))

    count, look_at = 0, Core.look_at

    def counted(*args):
        nonlocal count
        count += 1
        return look_at(*args)

    monkeypatch.setattr(Core, "look_at", counted)
    for mode in ("strict", "careful", "loose"):
        describe(models[-1], mode)
    assert 100 < count < 20_000 < 200_000 < size(models[-1].__pydantic_core_schema__)
    text = '{"one": {"one": null, "other": {"a": "5"}}, "other": {"one": {"day": "2026-01-05"}, "n": 5}, "many": {"a": 1}}'
    assert boltjson.loads(text, type=models[-1]) == models[-1].model_validate_json(text)


def test_other_errors_in_the_dict_for_all_other_kinds():
    """No model has this `kind`, so it is asked if the object is fine for the dict. If the code of somebody else fails there, this has nothing to do with the document."""
    def fails(_):
        raise KeyError("this is a mistake in the program")

    one, two = class_of("models", "One", kind=typing.Literal["a"], n=int), class_of("models", "Two", kind=typing.Literal["b"], n=int)
    for value, text in (typing.Annotated[int, AfterValidator(fails)], '{"kind": "5", "n": "5"}'), (typing.Annotated[bool, AfterValidator(fails)], '{"kind": "yes", "n": "yes"}'):
        for kind in (one | two | dict[str, value], dict[str, value] | two | one):
            for whole, form, _ in everywhere(kind)[:3]:
                with pytest.raises(KeyError, match="a mistake in the program"):
                    boltjson.loads(form.format(text), type=whole, repair=True)


def test_the_member_that_tells_the_model_is_missing():
    """Each of the models has another `kind`. Without it, only pydantic knows which one an object is for. That is no reason to take something else for what is around it."""
    one, two = class_of("models", "One", kind=(typing.Literal["a"], None), n=(int, 0)), class_of("models", "Two", kind=typing.Literal["b"])
    another = class_of("dataclasses", "Another", y=(int, None))
    for member, form in [(one | two, "{}"), (one | two | None, "{}"), (list[one | two], "[{}]"), (dict[str, two | one], '{{"k": {}}}'), (class_of("dataclasses", "Inner", z=one | two), '{{"z": {}}}')]:
        holder = class_of("dataclasses", "Holder", x=member)
        adapter = TypeAdapter(member)
        for kinds in ([holder], [holder, another], [dict[str, typing.Any], holder], [another, holder, dict[str, typing.Any]], [holder, dict[str, dict]]):
            kind = typing.Union[tuple(kinds)]
            for inner in ("{}", '{"n": 5}', '{"n": "5"}', '{"c": 1}', '{"kind": "a"}', '{"kind": "b"}', '{"kind": "a", "c": 1}'):
                text = form.format(inner)
                right = holder(adapter.validate_json(text))
                assert difference(boltjson.loads(f'{{"x": {text}}}', type=kind), right) is None, (text, kind)
                if '"c"' not in inner and len(kinds) == 3:
                    assert difference(stays(kind, f'{{"x": {text}}}'), right) is None


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_type_that_is_there_twice_in_a_model(base):
    """Pydantic describes such a type only once, and then it goes by the config of the outermost model. But if a model is inside of something else, then pydantic takes
    the finished one, where all of this is about that model."""
    row, name, numbers = typing.NamedTuple("Row", [("a", int)]), newer.TypeAliasType("Name", str), newer.TypeAliasType("Numbers", list[int])
    count = collections.Counter()
    for member, texts in [(row, ['{"a": 1, "b": 2}', '{"a": "1"}', "[1]"]), (name, ['" x "', "5"]), (numbers, ['["1"]', "[1]"])]:
        for config in ({}, {"extra": "allow"}, {"extra": "forbid"}, {"strict": True}, {"coerce_numbers_to_str": True}, {"str_strip_whitespace": True}):
            if base == "models":
                inner = pydantic.create_model("Inner", __config__=config, x=(member, None), y=(member, None))
            else:
                inner = pydantic.dataclasses.dataclass(config=config)(class_of(base, "Inner", x=(member, None), y=(member, None)))
            either = inner | dict[str, typing.Any]
            outer = pydantic.create_model("Outer", inner=(either, ...))
            for kind, form in [
                (inner, "{}"), (either, "{}"), (outer, '{{"inner": {}}}'), (pydantic.create_model("Other", inner=(either, ...), more=(member, None)), '{{"inner": {}}}'), (pydantic.create_model("Same", inner=(inner, ...)), '{{"inner": {}}}'),
                (pydantic.create_model("Deep", a=(outer | list[outer], ...)), '{{"a": {{"inner": {}}}}}'), (pydantic.create_model("List", inner=(list[inner | int], ...)), '{{"inner": [{}, 5]}}'),
            ]:
                for text in texts:
                    document = form.format(f'{{"x": {text}}}')
                    right = outcome(TypeAdapter(kind).validate_json, document)
                    assert is_the_same(outcome(boltjson.loads, document, type=kind), right), (document, config, kind)
                    count[isinstance(right, ValueError)] += 1
    assert count[False] > 100 and count[True] > 20


def test_settings_that_were_taken_over_in_two_unions():
    """The same as before, but there are two of them. One can also be fine as it is, and nothing helps the other one."""
    one, two, three, four = (class_of("dataclasses", name, **members) for name, members in (
        ("One", {"a": int, "b": (int, 0)}), ("Two", {"a": float | None, "c": (int, 0)}), ("Three", {"a": int, "d": (int, 0)}), ("Four", {"a": list[int], "e": (int, 0)})))

    class Strict(newer.TypedDict):
        __pydantic_config__ = ConfigDict(strict=True)
        n: int

    class Child(Strict):
        x: list[one | two]
        y: list[three | four]

    kind = RootModel[list[Child]]
    for x, y, right_x, right_y in [
        ('{"a": "5"}', '{"a": "5"}', '{"a": 5}', '{"a": 5}'), ('{"a": "5"}, {"a": null}', '{"a": 5}, {"a": "6", "D": "1"}', '{"a": 5}, {"a": null}', '{"a": 5}, {"a": 6, "d": 1}'),
        ('{"a": 5}', '{"a": ["5"]}, {"a": "7"}', '{"a": 5}', '{"a": [5]}, {"a": 7}'), ('{"a": "5"}', '{"a": "[5]", "E": 1}, {"a": "7"}', '{"a": 5}', '{"a": [5], "e": 1}, {"a": 7}'),
    ]:
        form = '{{"x": [{}], "n": 1, "y": [{}]}}'
        expected = kind.model_validate_json(f"[{form.format(right_x, right_y)}, {form.format(right_x, right_y)}]")
        assert difference(boltjson.loads(f"[{form.format(x, y)}, {form.format(x, y)}]", type=kind, repair=True), expected) is None, (x, y)
    for x, y, place in [('{"a": "5"}, {"a": "x"}', "", ("x", 1)), ('{"a": "5"}', '{"a": "6"}, {"a": "x"}', ("y", 1)), ('{"a": "5"}', '{"zz": 1}', ("y", 0))]:
        with pytest.raises(boltjson.ValidationError) as caught:
            boltjson.loads(f'[{{"x": [{x}], "n": 1, "y": [{y}]}}]', type=kind, repair=True)
        assert caught.value.path[:3] == (0, *place)


@pytest.mark.parametrize("order", [0, 1, 2])
def test_a_model_that_only_pydantic_can_read_in_a_union(order):
    """If the object is fine as it is, then it stays what pydantic makes of it, also if something around it is not."""
    class Before(BaseModel):
        max_size: int
        name: str = ""

        @pydantic.model_validator(mode="before")
        @classmethod
        def first(cls, value):
            return {**value, "name": "seen"} if isinstance(value, dict) else value

    other = pydantic.create_model("Other", max_size=(int, ...), age=(int, 0))
    small = typing.Annotated[int, Field(lt=10)]
    objects = ['{"max_size": 5}', '{"max_size": 5, "age": 7}', '{"max_size": 5, "name": "a"}', '{"max_size": 5, "name": "a", "age": 7}', '{"zz": 1}', '{"max_size": "5"}', '{"max_size": 50, "zz": 1}', '{"zz": 50}', "{}"]
    for kinds in [(Before, other), (Before, other, pydantic.create_model("Third", zz=(int, ...))), (Before, dict[str, int]), (other, dict[str, small]), (Before, dict[str, small]), (other, pydantic.create_model("Third", zz=(small, ...)))]:
        union = typing.Union[kinds[order % len(kinds):] + kinds[:order % len(kinds)]]
        kind = pydantic.create_model("Whole", x=(union, ...), n=(int, 0))
        for text in objects:
            right = outcome(kind.model_validate_json, f'{{"x": {text}, "n": 1}}')
            assert is_the_same(outcome(boltjson.loads, f'{{"x": {text}, "n": 1}}', type=kind), right), (union, text)
            for form in ('{{"x": {}, "N": "1"}}', '{{"n": 1, "x": {}, }}', '{{"X": {}, "n": 1}}', '{{"whole": {{"x": {}, "n": 1}}}}'):
                assert is_the_same(outcome(boltjson.loads, form.format(text), type=kind, repair=True), right), (union, form.format(text))


def test_the_order_in_the_type_counts():
    """For Python, `list[One | Two]` and `list[Two | One]` are the same. For pydantic, they are not."""
    one, two = (pydantic.create_model(name, user_id=(int, ...), **more) for name, more in (("One", {}), ("Two", {"zz": (int, 5)})))
    for repair in (False, True) * 2:
        for text in ('[{"user_id": 5}]', '[{"user_id": "5"}]', '[{"userId": 5}]', '[{"user_id": 5, }]')[:4 if repair else 2]:
            for kind, right in [(list[one | two], one), (list[two | one], two), (list[one | two], one), (list[one | two | None], one), (list[None | two | one], two)]:
                assert type(boltjson.loads(text, type=kind, repair=repair)[0]) is right, (text, kind)
                holder = pydantic.create_model("Holder", x=(kind, ...))
                assert type(boltjson.loads(f'{{"x": {text}}}', type=holder, repair=repair).x[0]) is right, (text, kind)


class ModelStars(BaseModel):
    user_id: int
    stars: int = Field(5, ge=1, le=5)


@pytest.mark.parametrize("text, kind, message, path, start", [
    ('{"userId": "five"}', ModelNeeds | ModelStars, "userId: Input should be a valid integer", ("userId",), '"five"'), ('{"stars": 7}', ModelNeeds | ModelStars, "user_id is missing", ("user_id",), "{"),
    ('[{"user_id": 1}, {"userId": "five"}]', list[ModelNeeds | ModelStars], "[1].userId: Input should be a valid integer", (1, "userId"), '"five"'), ('{"a": "five"}', ModelNeeds | dict[str, int], "a: Input should be a valid integer", ("a",), '"five"'),
    ('{"zz": 5}', ModelNeeds | ModelStars, "the document should be an object (ModelNeeds) or an object (ModelStars), but its members are for none of them", (), "{"),
], ids=str)
def test_errors_if_no_model_fits(text, kind, message, path, start):
    """They have to say something about the object, not only that nothing fits."""
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads(text, type=kind, repair=True)
    assert caught.value.msg.startswith(message) and caught.value.path == path and caught.value.doc[caught.value.pos:].startswith(start), caught.value


def test_limits_of_one_of_the_models():
    """The model that knows more of the object cannot take it, so it is for the other one, as without `repair=True`."""
    for kind in (ModelNeeds | ModelStars, ModelStars | ModelNeeds):
        assert boltjson.loads('{"user_id": 5, "stars": 7}', type=kind) == ModelNeeds(user_id=5)
        for text in ('{"user_id": 5, "stars": 7}', '{"userId": 5, "stars": 7}', '{"userId": 5, "stars": "7"}'):
            assert boltjson.loads(text, type=kind, repair=True) == ModelNeeds(user_id=5), (text, kind)
        for text in ('{"user_id": 5, "stars": 4}', '{"userId": 5, "stars": 4}', '{"userId": 5, "stars": "4"}', '{"user_id": 5, "Stars": 4.0}'):
            assert boltjson.loads(text, type=kind, repair=True) == ModelStars(user_id=5, stars=4), (text, kind)


def test_where_something_is_missing():
    """The place of the error is that of the object."""
    for inner in (ModelNeeds, read_by_pydantic(ModelNeeds), ModelNeeds | PlainNeeds, PlainNeeds):
        for text, kind, path, start in [
            ('[{"user_id": 1}, {"zz": 1}]', list[inner], (1, "user_id"), '{"zz"'), ('{"x": {"y": [{"user_id": 1}, {}]}}', pydantic.create_model("Holder", x=(dict[str, list[inner]], ...)), ("x", "y", 1, "user_id"), "{}"),
            ('{"x": 1, "x": {"a": 5}}', pydantic.create_model("Holder", x=(inner, ...)), ("x", "user_id"), '{"a"'), ('{"y": 1}', pydantic.create_model("Holder", x=(inner, ...), y=(int, ...)), ("x",), '{"y"'),
        ]:
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(text, type=kind)
            assert (caught.value.path, caught.value.msg.endswith(" is missing")) == (path, True) and caught.value.doc[caught.value.pos:].startswith(start), caught.value


class Strictly(BaseModel, strict=True):
    first: "PlainId | PlainIdAndName"
    count: int


@dataclasses.dataclass
class PlainId:
    user_id: int


@dataclasses.dataclass
class PlainIdAndName:
    user_id: int
    name: str = "x"


def test_what_is_fine_alone_but_not_there():
    """The settings of a model also count for the dataclasses in it. Nobody can see that in the dataclasses."""
    assert boltjson.loads('{"first": {"user_id": "5"}, "count": 5}', type=Strictly, repair=True) == Strictly(first=PlainId(5), count=5)
    assert boltjson.loads('{"first": {"user_id": "5"}, "count": "5"}', type=list[Strictly], repair=True) == [Strictly(first=PlainId(5), count=5)]
    with pytest.raises(boltjson.ValidationError, match="user_id"):
        boltjson.loads('{"first": {"user_id": "five"}, "count": 5}', type=Strictly, repair=True)


class SeesOthers(BaseModel):
    """The function also gets the other members, so pydantic has to read all of it."""

    @pydantic.field_validator("*")
    @classmethod
    def see(cls, value, info):
        return value


class StrictBase(BaseModel, strict=True):
    pass


# A member that is only in one of the classes: its type, its default, a value that is written in another way, and how it should be written. Nobody can put the last one right.
WRITTEN = [
    (datetime.date, ..., '"December 24, 2026"', '"2026-12-24"'), (int, None, '"5"', "5"), (str, ..., "5", '"5"'), (typing.Literal["good", "bad"], None, '"Good"', '"good"'),
    (dict[str, int], ..., '{"a": "1"}', '{"a": 1}'), (list[str], None, '"a"', '["a"]'), (int, ..., '"five apples"', None),
]


def everywhere(kind):
    """The same kind of value at many places: the type of the document, how a text for the value becomes one, and where the value is then."""
    def holder(kind, base=ModelInit, **about):
        return pydantic.create_model("Holder", __base__=base, x=(kind, Field(**about)))

    return [
        (kind, "{}", lambda it: it), (list[kind], "[{0}, {0}]", lambda it: it[1]), (dict[str, kind], '{{"a": {}}}', lambda it: it["a"]), (RootModel[dict[str, kind]], '{{"a": {}}}', lambda it: it.root["a"]),
        (dataclasses.make_dataclass("Holder", [("x", kind)]), '{{"x": {}}}', lambda it: it.x), (holder(kind, BaseModel), '{{"x": {}}}', lambda it: it.x), (holder(dict[str, kind], BaseModel), '{{"x": {{"a": {}}}}}', lambda it: it.x["a"]),
        (holder(dict[int, kind], BaseModel), '{{"x": {{"7": {0}, "8": {0}}}}}', lambda it: it.x[8]), (holder(list[kind]), '{{"x": [{}]}}', lambda it: it.x[0]), (holder(dict[int, kind]), '{{"x": {{"7": {}}}}}', lambda it: it.x[7]),
        (holder(tuple[int, kind]), '{{"x": [1, {}]}}', lambda it: it.x[1]), (holder(collections.deque[kind]), '{{"x": [{}]}}', lambda it: it.x[0]), (holder(RootModel[list[kind]]), '{{"x": [{}]}}', lambda it: it.x.root[0]),
        (holder(kind | None, alias="the x"), '{{"the x": {}}}', lambda it: it.x), (holder(list[holder(kind)]), '{{"x": [{{"x": {}}}]}}', lambda it: it.x[0].x), (holder(kind, StrictBase), '{{"x": {}}}', lambda it: it.x),
    ]


def test_a_model_without_members_that_refuses_others():
    """It needs nothing, but it does not take just any object. So what is around the empty object has to go."""
    nothing, keeps = pydantic.create_model("Nothing", __config__={"extra": "forbid"}), pydantic.create_model("Keeps", __config__={"extra": "allow"})
    items = pydantic.create_model("Items", the_items=(keeps, ...))
    for both in nothing | items, items | nothing:
        for kind, form, get in everywhere(both):
            assert get(boltjson.loads(form.format('{"a": {}}'), type=kind, repair=True)) == nothing(), kind
            assert get(boltjson.loads(form.format('{"theItems": {"b": 1}}'), type=kind, repair=True)) == items(the_items={"b": 1}), kind


@pytest.mark.parametrize("make", [dataclasses.make_dataclass, None], ids=["dataclasses", "models"])
def test_a_root_model_is_the_same_as_what_is_in_it(make):
    """With `repair=True`, a class only counts if pydantic also makes this class of what was changed for it."""
    def class_with(name, kind, *default):
        members = [("x", kind, *default), ("n", int, 0)]
        return make(name, members) if make else pydantic.create_model(name, **{name: (kind, *(default or [...])) for name, kind, *default in members})

    def result_of(kind, text, get):
        try:
            return repr(get(boltjson.loads(text, type=kind, repair=True)))
        except boltjson.ValidationError:
            return "an error"

    one, two = dataclasses.make_dataclass("One", [("a", int, None)]), dataclasses.make_dataclass("Two", [("b", int, None)])
    kinds = [one, one | None, one | list[int], two, int, str, dict[str, int], dict[str, typing.Any]]
    values = ["null", "[null]", '[{"a": 1}]', '{"items": {"a": "1"}}', '{"A": 1}', '{"b": 5}', "{}", '"5"']
    for (first, second), default in itertools.product(itertools.permutations(kinds, 2), [(), (None,)]):
        both = class_with("A", first, *default) | class_with("B", second, *default)
        root = RootModel[both]
        held, inside = pydantic.create_model("Held", h=(both, ...)), pydantic.create_model("Held", h=(root, ...))
        for value in values:
            text = f'{{"x": {value}, "n": "7"}}'
            right = result_of(held, f'{{"h": {text}}}', lambda it: it.h)
            assert result_of(root, text, lambda it: it.root) == right, (both, text)
            assert result_of(inside, f'{{"h": {text}}}', lambda it: it.h.root) == right, (both, text)
            assert result_of(RootModel[root], text, lambda it: it.root.root) == right, (both, text)


@pytest.mark.parametrize("make", [dataclasses.make_dataclass, None], ids=["dataclasses", "models"])
def test_each_item_of_a_tuple_has_its_own_type(make):
    """Pydantic reads these. But if a name in there is written in another way, this has to be noticed for each of the items."""
    members = [[("c", int, 0), (name, int, None)] for name in ("a_x", "b_x")]
    if make:
        first, second = (make(name, some) for name, some in zip(("First", "Second"), members))
    else:
        first, second = (pydantic.create_model(name, **{name: (kind, value) for name, kind, value in some}) for name, some in zip(("First", "Second"), members))
    for row in tuple[first, second], tuple[first | None, second | None]:
        checked = typing.Annotated[row, pydantic.AfterValidator(lambda value: value)]
        for whole in row, checked:
            for kind, form, get in everywhere(whole):
                value = get(boltjson.loads(form.format('[{"c": 1}, {"c": 1, "bX": 2}]'), type=kind, repair=True))
                assert value == (first(c=1), second(c=1, b_x=2)), kind
                value = get(boltjson.loads(form.format('[{"aX": 3, "c": 1}, {"c": 1, "bX": 2}]'), type=kind, repair=True))
                assert value == (first(c=1, a_x=3), second(c=1, b_x=2)), kind


def test_a_typed_dict_that_keeps_all_names():
    """An unknown name stays what it is, and a name that is nearly one of the known ones becomes that, at every place."""
    keeps = newer.TypedDict("keeps", {"max_size": int, "a": int}, total=False)
    keeps.__pydantic_config__ = ConfigDict(extra="allow")
    for kind, form, get in everywhere(keeps):
        for text, right in [
            ('{"maxSize": 5, "zz": 1}', {"max_size": 5, "zz": 1}), ('{"A": 1, "zz": 1}', {"a": 1, "zz": 1}), ('{"zz": 1}', {"zz": 1}), ('{"A": "1", "Z Z": "1"}', {"a": 1, "Z Z": "1"}),
            ('{"a": 1, "A": 2}', {"a": 1, "A": 2}), ("{}", {}),
        ]:
            assert get(boltjson.loads(form.format(text), type=kind, repair=True)) == right, (kind, text)


@pytest.mark.parametrize("around", ["a member", "itself"])
@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_known_members_or_anything(base, around):
    """The arguments of a tool that is known, and something for all others. If the known one is right without `repair=True`, then it is still
    right if a member that it does not need has a name in another style. What is in that member must not get lost, of course."""
    args = class_of(base, "Args", query=str, max_results=(int, 10), user_id=(int, 0))
    known, get_args = args, lambda value: value
    anything = [dict[str, typing.Any]]
    if around == "a member":
        known, get_args = class_of(base, "Call", name=str, arguments=args), lambda value: value.arguments
        anything += [class_of(base, "AnyCall", name=str, arguments=dict[str, typing.Any]), class_of(base, "RawCall", name=str, arguments=typing.Any)]
    count = 0
    for other in anything:
        for kind in (known | other, other | known):
            for whole, form, get in everywhere(kind):
                for inside, *right in [
                    ('{"query": "x", "max_results": 5}', 5, 0), ('{"query": "x", "maxResults": 5}', 5, 0), ('{"query": "x", "maxResults": "5"}', 5, 0), ('{"query": "x", "max-results": 5, "zz": 1}', 5, 0), ('{"query": "x"}', 10, 0),
                    ('{"query": "x", "maxResults": 5, "UserId": "7"}', 5, 7), ('{"query": "x", "max_results": "5"}', 5, 0), ('{"query": "x", "max_results": 5, "userId": "7"}', 5, 7),
                    ('{"Query": "x"}', 10, 0), ('{"Query": "x", "maxResults": 5}', 5, 0), ('{"args": {"query": "x"}}', 10, 0), ('{"zz": 1}', 10, 0),
                ]:
                    text = form.format(inside if known is args else f'{{"name": "search", "arguments": {inside}}}')
                    usual, value = (get(boltjson.loads(text, type=whole, repair=repair)) for repair in (False, True))
                    if type(usual) is known:
                        assert type(value) is known and difference(get_args(value), args(query="x", max_results=right[0], user_id=right[1])) is None, (whole, text)
                        count += 1
                    else:
                        assert difference(value, usual) is None, (whole, text)
    assert count > 100


class KeepsWithInit(ModelInit, extra="allow"):
    user_id: int = 0


@dataclasses.dataclass
class Empty:
    pass


@pytest.mark.parametrize("keeps", [pydantic.create_model("Allow", __config__={"extra": "allow"}), KeepsAll, KeepsWithInit, dict, typing.Any], ids=str)
def test_what_keeps_everything_or_loses_it(keeps):
    """If nobody knows any of the names, then the best one is what keeps them."""
    for loses in (ModelInside, PlainInside, Empty, pydantic.create_model("EmptyModel")):
        for around, form in ((lambda kind: kind, "{}"), (lambda kind: list[kind], "[{0}, {0}]"), (lambda kind: dict[str, kind], '{{"k": {}}}')):
            one, other = dataclasses.make_dataclass("Keeps", [("x", around(keeps))]), dataclasses.make_dataclass("Loses", [("x", around(loses))])
            for kind in (one | other, other | one):
                for text in ('{"zz": 1}', '{"zz": {"a": 5}, "y": []}'):
                    for repair in (False, True):
                        assert type(boltjson.loads(f'{{"x": {form.format(text)}}}', type=kind, repair=repair)) is one, text


@pytest.mark.parametrize("base", [None, BaseModel, ModelInit, SeesOthers], ids=["dataclasses", "models", "own init", "validator"])
@pytest.mark.parametrize("kind, default, written, right", WRITTEN, ids=str)
def test_nothing_gets_lost_in_a_union(kind, default, written, right, base):
    """If a value is written in another way, the object can still be fine for a class that does not know this member. Then the value would be gone, and nobody would notice it."""
    if base:
        event = pydantic.create_model("Event", __base__=base, title=(str, ...), when=(kind, default))
        note = pydantic.create_model("Note", __base__=base, title=(str, ...), text=(str, ""))
    else:
        event = dataclasses.make_dataclass("Event", [("title", str), ("when", kind) if default is ... else ("when", kind, dataclasses.field(default=default))])
        note = dataclasses.make_dataclass("Note", [("title", str), ("text", str, "")])
    for union in (event | note, note | event):
        for whole, form, get in everywhere(union):
            text, best = (form.format(f'{{"title": "Christmas", "when": {value}}}') for value in (written, right or written))
            # If a model has an `__init__` of its own, pydantic takes the first one that fits. So it also has to say what the right one is.
            expected = get(TypeAdapter(whole).validate_json(best))
            assert base is ModelInit or type(expected) is (event if right else note)
            assert difference(get(boltjson.loads(text, type=whole, repair=True)), expected) is None, (text, whole)


@pytest.mark.parametrize("base", [None, BaseModel, ModelInit, SeesOthers], ids=["dataclasses", "models", "own init", "validator"])
@pytest.mark.parametrize("kind, written, right", [
    (dict[str, int], '{"a": "1", "b": 2}', '{"a": 1, "b": 2}'), (dict[int, int], '{"1": "5"}', '{"1": 5}'), (dict[str, list[int]], '{"a": [1, "2"]}', '{"a": [1, 2]}'), (dict[str, str], '{"a": 5}', '{"a": "5"}'),
    (dict[str, datetime.date], '{"a": "December 24, 2026"}', '{"a": "2026-12-24"}'), (dict[str, int], "{}", "{}"), (dict[str, int], '{"title": "x"}', None), (dict[str, int], '{"title": 1, "b": "x"}', None),
], ids=str)
def test_a_class_that_knows_nothing_or_a_dict(kind, written, right, base):
    """Any object is fine for a class that needs nothing. If there is a dict as well, this has to be what pydantic makes of the values when they are written as they should be. For `Note | dict[str, int]`, that is still the
    empty `Note`, but not in a model with an `__init__` of its own: that gets objects of Python, and then pydantic takes the dict."""
    note = pydantic.create_model("Note", __base__=base, title=(str, "")) if base else dataclasses.make_dataclass("Note", [("title", str, "")])
    dicts = []
    for union in (note | kind, kind | note):
        for whole, form, get in everywhere(union):
            found = get(boltjson.loads(form.format(written), type=whole, repair=True))
            if right is None:
                assert type(found) is note and found.title in ("x", "1"), (written, whole)
            else:
                expected = get(boltjson.loads(form.format(right), type=whole))
                assert difference(found, expected) is None, (written, whole)
                dicts.append(type(expected) is dict)
    if right == '{"a": 1, "b": 2}':
        # For pydantic, `RootModel[A | B]` is the same class as `RootModel[B | A]`, so there it is always the first one of them.
        first, second = sum(dicts[:len(dicts) // 2]), sum(dicts[len(dicts) // 2:])
        assert 5 < first < second == len(dicts) // 2 - 1 or base is None and first < second


def test_an_object_for_a_list_of_models():
    """It can stand for a list with nothing else in it, but only if the model knows something of it, or keeps what it does not know."""
    easy = pydantic.create_model("Easy", user_id=(int, 0))
    for item, others in ((easy, {}), (KeepsAll, {"zz": 1})):
        for whole, form, get in everywhere(list[item]):
            for text, right in [('{"user_id": 5, "zz": 1}', '[{"user_id": 5, "zz": 1}]'), ('{"userId": "5"}', '[{"user_id": 5}]'), ("{}", "[{}]"), ('{"zz": 1}', '[{"zz": 1}]')]:
                if item is KeepsAll or text != '{"zz": 1}':
                    assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), get(TypeAdapter(whole).validate_json(form.format(right)))) is None, (text, whole)
                else:
                    with pytest.raises(boltjson.ValidationError, match="should be a list|valid (list|array)"):
                        boltjson.loads(form.format(text), type=whole, repair=True)


class UserByTwoNames(BaseModel, populate_by_name=True):
    user_id: int = Field(alias="userId")
    n: int = 0


class UserByName(BaseModel):
    user_id: int = 0
    n: int = 0


@dataclasses.dataclass
class KnowsNothing:
    zz: int = 0


@pytest.mark.parametrize("model, text", [
    (UserByTwoNames, '{"user_id": 1, "userId": 2, "n": 3}'), (UserByTwoNames, '{"userId": 2, "user_id": 1}'), (UserByTwoNames, '{"userId": "x", "userId": 2, "n": 3}'), (UserByName, '{"user_id": "x", "n": 1, "user_id": 5}'),
    pytest.param(UserByName, '{"user_id": 5, "n": [], "n": 1}', marks=pytest.mark.skipif(PYDANTIC < (2, 11), reason="here, the first one counts")), (RootModel[list[UserByName]], '[{"user_id": "x", "user_id": 5}]'),
], ids=str)
@pytest.mark.parametrize("around, form", [
    (lambda kind: kind, "{}"), (lambda kind: list[kind], "[{0}, {0}]"), (lambda kind: dict[str, kind], '{{"k": {}}}'), (lambda kind: KnowsNothing | dict[str, kind], '{{"k": {}}}'),
], ids=["it", "a list", "a dict", "a class or a dict"])
def test_only_pydantic_can_say_that_a_model_does_not_fit(model, text, around, form):
    """There are objects that are fine for pydantic, but not for boltjson, for example if the first one of two equal names has the wrong
    value. Then pydantic reads the model, and no other class is tried before."""
    first = dataclasses.make_dataclass("First", [("m", around(model)), ("q", int, 0)])
    right = first(TypeAdapter(dict[str, model] if "k" in form else around(model)).validate_json(form.format(text)), 1)
    text = f'{{"m": {form.format(text)}, "q": 1}}'
    for other in (KnowsNothing, dict[str, typing.Any], typing.Any):
        second = dataclasses.make_dataclass("Second", [("m", around(other) if other is not typing.Any else other)])
        for kind in (typing.Union[first, second], typing.Union[second, first], typing.Union[second, first, None]):
            for repair in (False, True):
                assert boltjson.loads(text, type=kind, repair=repair) == right, kind
                assert boltjson.loads(f"[{text}, {text}]", type=list[kind], repair=repair) == [right, right], kind


def test_two_names_of_one_member_inside():
    """Only one of them counts, so what is inside of the other one does not help to tell which class it is."""
    @dataclasses.dataclass
    class Inner:
        n: int = 0
        k: int = 0

    class TwoNames(BaseModel, populate_by_name=True):
        x: Inner = Field(alias="X1")

    class OneName(BaseModel):
        x: Inner

    first, second = dataclasses.make_dataclass("First", [("m", TwoNames)]), dataclasses.make_dataclass("Second", [("m", OneName), ("q", int, 0)])
    for text, right in [
        ('{"m": {"x": {"n": 1}, "X1": {"n": 1}}, "q": 1}', second), ('{"m": {"X1": {"n": 1}, "x": {"n": 1}}, "q": 1}', second), ('{"m": {"X1": {"n": 1}}}', first), ('{"m": {"x": {"n": 1}}}', first), ('{"m": {"x": {"n": 1}}, "q": 1}', second),
        ('{"m": {"X1": {"n": 1}}, "q": 1}', first), ('{"m": {"x": {"n": 1, "k": 1}, "X1": {"n": 1, "k": 1}}, "q": 1}', second), ('{"m": {"x": {}, "X1": {"n": 1, "k": 1}}, "q": 1}', first),
    ]:
        for kind in (first | second, second | first):
            for repair in (False, True):
                assert type(boltjson.loads(text, type=kind, repair=repair)) is right, (text, repair)
            assert type(boltjson.loads(text.replace('"q": 1', '"q": "1"'), type=kind, repair=True)) is right, text


def test_functions_that_make_something_else_of_an_object():
    """With `repair=True`, what pydantic has made is compared with the text, so that nothing gets lost. But somebody's function can make anything of a value."""
    one, two = pydantic.create_model("One", user_id=(int, ...)), pydantic.create_model("Two", user_id=(int, ...), name=(str, ...))

    def after(kind, function):
        return typing.Annotated[kind, AfterValidator(function)]

    class Hollow(RootModel[list[one | two]]):
        @pydantic.model_validator(mode="after")
        def nothing_is_left(self):
            del self.__dict__["root"]
            return self

    both, item, more = one | two, '{"user_id": 5}', '{"user_id": 6, "name": "x"}'
    five, six = one(user_id=5), two(user_id=6, name="x")
    for kind, text, right in [
        (after(both, lambda value: value.user_id), more, 6), (after(both, lambda value: [value]), more, [six]), (after(list[both], lambda items: items[:1]), f"[{item}, {more}]", [five]), (after(list[both], len), f"[{item}, {more}]", 2),
        (after(list[both], lambda items: items[::-1]), f"[{item}, {more}]", [six, five]), (after(list[both], lambda items: {"a": items}), f"[{item}]", {"a": [five]}), (after(dict[str, both], lambda all: [*all.values()]), f'{{"a": {item}, "b": {more}}}', [five, six]),
        (after(dict[str, both], lambda all: {}), f'{{"a": {item}}}', {}), (after(dict[str, both], lambda all: {name.upper(): value for name, value in all.items()}), f'{{"a": {item}, "b": {more}}}', {"A": five, "B": six}),
        (dict[int, both], f'{{"1": {item}, "2": {more}}}', {1: five, 2: six}), (after(dict[int, both], lambda all: {5: all[1]}), f'{{"1": {item}, "2": {more}}}', {5: five}),
    ]:
        for whole, form, get in everywhere(kind):
            document = form.format(text)
            assert difference(get(boltjson.loads(document, type=whole, repair=True)), right) is None, (document, whole)
    assert not hasattr(boltjson.loads(f"[{item}, {more}]", type=Hollow, repair=True), "root")


@pytest.mark.parametrize("error", [RuntimeError("do not look"), AttributeError("inner"), KeyboardInterrupt()], ids=lambda error: type(error).__name__)
def test_members_that_nobody_can_look_at(error):
    """An error there only means that there is nothing to see, but nobody can be stopped from stopping."""
    is_shy = False

    class Shy(ModelInit):  # So pydantic itself reads all of it.
        inner: ModelInside | ModelNeeds

        def __getattribute__(self, name):
            if name == "inner" and is_shy:
                raise error
            return super().__getattribute__(name)

    text = '{"inner": {"user_id": 5}}'
    for kind, document in ((Shy, text), (list[Shy], f"[{text}, {text}]")):
        is_shy = True
        if isinstance(error, Exception):
            result, is_shy = boltjson.loads(document, type=kind, repair=True), False
            assert difference(result, TypeAdapter(kind).validate_json(document)) is None
        else:
            with pytest.raises(KeyboardInterrupt):
                boltjson.loads(document, type=kind, repair=True)


def counted(value, times=collections.Counter()):
    times["read"] += 1
    return value


class WithDay(BaseModel):
    at: typing.Annotated[datetime.date, AfterValidator(counted)]
    more: "WithDay | WithCount | None" = None


class WithCount(BaseModel):
    at: typing.Annotated[int, AfterValidator(counted)] = 0
    more: "WithDay | WithCount | None" = None


@pytest.mark.parametrize("last, right", [('"2026-12-24"', '"2026-12-24"'), ('"December 24, 2026"', '"2026-12-24"'), ("5", "5"), ('"five"', None)])
def test_models_that_are_inside_of_each_other(last, right):
    """Pydantic tries each class of a union, and each time, it reads all that is inside. So its work doubles with each level. With `repair=True`, it is asked more than once, but how often must not depend on the depth."""
    [times] = counted.__defaults__
    for depth in (2, 5, 8):
        def document(name, value):
            return '{"more": ' * depth + "null" + f', "{name}": {value}}}' + ', "at": "2026-12-24"}' * (depth - 1)
        times.clear()
        expected = TypeAdapter(WithDay | WithCount).validate_json(document("at", right or "5"))
        usual = times["read"]
        assert usual >= 2**(depth - 1)
        for text in (document("at", last), document("At", last), document("at", last) + "]"):
            times.clear()
            if right is None:
                with pytest.raises(boltjson.ValidationError) as caught:
                    boltjson.loads(text, type=WithDay | WithCount, repair=True)
                assert caught.value.path[-1] in ("at", "At"), text
            else:
                assert difference(boltjson.loads(text, type=WithDay | WithCount, repair=True), expected) is None, text
            assert times["read"] < 50 * usual, text


class HasDay(ModelInit):
    title: str
    when: datetime.date | None = None


class HasText(ModelInit):
    title: str
    text: str = ""


class Chain(ModelInit):
    inner: HasDay | HasText
    next: "Chain | None" = None


@pytest.mark.parametrize("depth", [1, 2, 29, 40, 100])
def test_only_so_many_levels_are_compared_with_the_text(depth):
    """What is deeper than that stays what pydantic has made of it. This way, there always is enough space on the stack."""
    text = '{"inner": {"title": "x"}, "next": ' * (depth - 1) + '{"inner": {"title": "x", "when": "December 24, 2026"}}' + "}" * (depth - 1)
    result = boltjson.loads(text, type=Chain, repair=True)
    for _ in range(depth - 1):
        assert difference(result.inner, HasDay(title="x")) is None
        result = result.next
    assert difference(result.inner, HasDay(title="x", when="2026-12-24") if depth < 32 else HasText(title="x")) is None and result.next is None


def test_true_is_1_if_it_tells_the_model():
    """Pydantic thinks that these are the same in a `Literal`. So this is also fine if the value tells which model it is."""
    models = [pydantic.create_model(f"Model{number}", kind=(typing.Literal[number], ...), name=(str, ...)) for number in (0, 1, 100)]
    union = typing.Union[tuple(models)]
    for whole, form, get in everywhere(union):
        for value, model in (("true", models[1]), ("false", models[0]), ("1", models[1]), ("100", models[2])):
            fine, broken = (form.format(f'{{"{name}": {value}, "name": "x"}}') for name in ("kind", "Kind"))
            assert difference(boltjson.loads(fine, type=whole, repair=True), TypeAdapter(whole).validate_json(fine)) is None, fine
            assert type(get(boltjson.loads(broken, type=whole, repair=True))) is model, broken
    # There is no 1 here, and boltjson itself does not think that these are the same.
    with pytest.raises(boltjson.ValidationError):
        boltjson.loads('{"kind": true, "name": "x"}', type=models[0] | models[2], repair=True)
    plain = [dataclasses.make_dataclass(f"Plain{number}", [("kind", typing.Literal[number])]) for number in (1, 100)]
    with pytest.raises(boltjson.ValidationError, match="kind should be one of 1, 100, but this is true"):
        boltjson.loads('{"kind": true}', type=plain[0] | plain[1], repair=True)


@pytest.mark.parametrize("is_model", [True, False], ids=["models", "dataclasses"])
@pytest.mark.parametrize("where", ["nowhere", "next to it", "around it"])
def test_a_strict_model(where, is_model):
    """What is fine stays the same, wherever a strict model is. It also counts for the dataclasses in it, but not for the models in it."""
    class Strict(StrictBase):
        i: int = 0

    class Lax(BaseModel):
        i: int = 0

    def make(called, **members):
        if is_model:
            return pydantic.create_model(called, **{name: (kind, None) for name, kind in members.items()})
        return dataclasses.make_dataclass(called, [(name, kind, dataclasses.field(default=None)) for name, kind in members.items()])

    around, other = {"nowhere": (Lax, Lax), "next to it": (Lax, Strict), "around it": (Strict, Lax)}[where]
    # In 2.10, it counts for all models that are in a union.
    is_strict, count = where == "around it" and (not is_model or PYDANTIC < (2, 11)), 0
    for a, b, c, d in itertools.product([int, str], repeat=4):
        one, two = make("One", x=a, y=b), make("Two", x=c, z=d)
        for union in (one | two, two | one):
            whole = pydantic.create_model("Whole", __base__=around, u=(union, ...), s=(other, ...), n=(int, ...))
            for values in itertools.product(["5", '"5"', "true", None], repeat=3):
                members = {name: value for name, value in zip("xyz", values) if value}
                inside = ", ".join(f'"{name}": {value}' for name, value in members.items())
                try:
                    fine = whole.model_validate_json(f'{{"u": {{{inside}}}, "s": {{"i": 1}}, "n": 5}}')
                except pydantic.ValidationError:
                    continue
                # Only the last name has to be put right.
                found = boltjson.loads(f'{{"u": {{{inside}}}, "s": {{"i": 1}}, "N": 5}}', type=whole, repair=True)
                known = {one: len(members.keys() & {"x", "y"}), two: len(members.keys() & {"x", "z"})}
                is_best = known[type(fine.u)] == max(known.values())
                # If another class knows more, it has to be that one, but nobody can make a number of `true` there.
                if is_best or is_strict and "true" in inside and type(found.u) is type(fine.u):
                    assert difference(found, fine) is None, (inside, union)
                else:
                    assert known[type(found.u)] == max(known.values()), (inside, union)
                count += 1
    assert count > 800


@pytest.mark.parametrize("config, names, text, right", [
    (dict(arbitrary_types_allowed=True), "Unknown Event Note", '"when": "December 24, 2026"', '"when": "2026-12-24"'), (dict(arbitrary_types_allowed=True), "Unknown Count Note", '"count": "5"', '"count": 5'),
    (dict(strict=True), "Count Note", '"count": "5"', '"count": 5'), (dict(strict=True), "LaxCount Note", '"count": "5"', '"count": 5'), (dict(strict=True), "CountDict Note", '"count": "5"', '"count": 5'),
    (dict(str_max_length=3), "Count Note", '"Count": 5', '"count": 5'), (dict(str_max_length=3), "Count Note", '"count": 5, "title": "abcd"', None), (dict(str_strip_whitespace=True), "Count Note", '"Count": 5, "title": " b "', '"count": 5, "title": "b"'),
    (dict(coerce_numbers_to_str=True), "Count Note", '"count": "5", "title": 7', '"count": 5, "title": "7"'), (dict(extra="forbid"), "Count Note", '"Count": 5', '"count": 5'), (dict(extra="forbid"), "Count Note", '"count": 5, "zz": 1', None),
    (dict(extra="forbid"), "Event Note", '"when": "December 24, 2026"', '"when": "2026-12-24"'), (dict(extra="allow"), "Count Note", '"count": "5", "zz": 1', '"count": 5, "zz": 1'), (dict(defer_build=True), "Event Note", '"When": "December 24, 2026"', '"when": "2026-12-24"'),
], ids=str)
def test_the_config_of_a_model_counts_inside(config, names, text, right):
    """Pydantic uses the config of a model for all dataclasses and dicts in it that have none of their own."""
    class Unknown:
        """Pydantic does not know what this is."""

        def __init__(self, a: int):
            self.a = a

    @dataclasses.dataclass
    class Event:
        title: str
        when: datetime.date

    @dataclasses.dataclass
    class Note:
        title: str
        text: str = ""

    @dataclasses.dataclass
    class Count:
        title: str
        count: int = 0

    @dataclasses.dataclass
    class LaxCount(Count):
        __pydantic_config__ = ConfigDict(strict=False)

    class CountDict(newer.TypedDict):
        title: str
        count: int

    here = locals()
    kinds = [here[name] for name in names.split()]
    for order in (kinds, kinds[::-1]):
        union = typing.Union[tuple(order)]
        for form, kind in (("{}", union), ("[{}]", list[union]), ('{{"k": {}}}', dict[str, union])):
            whole = pydantic.create_model("Whole", __config__=ConfigDict(**config), x=(kind, ...))
            title = "" if "title" in text else '"title": "a", '
            document, best = (f'{{"x": {form.format("{" + title + members + "}")}}}' for members in (text, right or text))
            if right:
                assert difference(boltjson.loads(document, type=whole, repair=True), whole.model_validate_json(best)) is None, (document, kind)
            else:
                with pytest.raises(boltjson.ValidationError):
                    boltjson.loads(document, type=whole, repair=True)


class Host(BaseModel):
    id: int
    friend: "Host | None" = None
    friends: "list[Host]" = []
    name: str = ""


class Guest(BaseModel):
    id: int
    friend: Host | None = None
    friends: list[Host] = []
    seat: int = 0


@dataclasses.dataclass
class PlainHost:
    id: int
    friend: "PlainHost | None" = None
    friends: "list[PlainHost]" = dataclasses.field(default_factory=list)
    name: str = ""


@dataclasses.dataclass
class PlainGuest:
    id: int
    friend: PlainHost | None = None
    friends: list[PlainHost] = dataclasses.field(default_factory=list)
    seat: int = 0


@pytest.mark.parametrize("host, guest", [(Host, Guest), (PlainHost, PlainGuest)], ids=["models", "dataclasses"])
def test_a_class_inside_of_itself_in_a_union(host, guest):
    """All objects inside are for the same class. They must never be taken for the one around them."""
    mores = [("", None), (', "name": "x"', host), (', "name": 5', host), (', "seat": 5', guest), (', "seat": "5"', guest)]
    for outer, inner, (more, right), form in itertools.product(
            ("1", '"1"'), ("2", '"2"', '"2 "'), mores, ('"friend": {}', '"friends": [{}]', '"friends": [{0}, {0}]', '"friends": [{0}], "friend": {0}')):
        inside = f'{{"id": {inner}, "name": "in"}}'
        text = f'{{"id": {outer}, {form.format(inside)}{more}}}'
        for kind, whole, get in [
            (host | guest, text, lambda it: [it]), (guest | host, text, lambda it: [it]), (list[host | guest], f"[{text}, {text}]", list), (dict[str, guest | host], f'{{"a": {text}}}', lambda it: [*it.values()]),
        ]:
            for one in get(boltjson.loads(whole, type=kind, repair=True)):
                assert (right is None or type(one) is right) and one.id == 1, (whole, kind, one)
                friends = [*([one.friend] if '"friend"' in form else []), *one.friends]
                assert len(friends) == form.count("{") and all(difference(friend, host(id=2, name="in")) is None for friend in friends), (whole, kind, one)


@pytest.mark.parametrize("about", [Field(max_length=5), AfterValidator(lambda value, info: value)], ids=["limit", "function"])
def test_a_dict_that_pydantic_reads_tells_which_class_it_is(about):
    """If there is such a function, nobody else can make the dict. But the names of what is in it still count."""
    class User(BaseModel):
        id: int
        name: str = "x"

    class Admin(BaseModel):
        id: int
        rights: list[str] = []

    one, two = (dataclasses.make_dataclass(name, [("data", typing.Annotated[dict[str, kind], about])]) for name, kind in (("One", User), ("Two", Admin)))
    for kind in (one | two, two | one):
        for repair in (False, True):
            assert difference(boltjson.loads('{"data": {"a": {"id": 1}, "b": {"id": 2, "rights": ["x"]}}}', type=kind, repair=repair), two({"a": Admin(id=1), "b": Admin(id=2, rights=["x"])})) is None
            assert difference(boltjson.loads('{"data": {"a": {"id": 1, "name": "y"}}}', type=kind, repair=repair), one({"a": User(id=1, name="y")})) is None


def test_no_object_is_used_twice():
    """What always is the same is only made once, but not if it could be changed later."""
    class Words(BaseModel):
        words: typing.Annotated[list[str], BeforeValidator(str.split)]
        number: int

    text = ", ".join(json.dumps({"words": "a b", "number": i}) for i in range(100))
    models = boltjson.loads(f"[{text}]", type=list[Words])
    assert models == [Words(words="a b", number=i) for i in range(100)] and len({id(model.words) for model in models}) == 100


def test_wrapped_again_and_again():
    """What is known from the documents before must not make a model without anything in it."""
    class Easy(pydantic.BaseModel):
        a: int = 1
        b: str = "b"
    for text, kind, value in [
        ('{"result": {"a": 5}}', Easy, Easy(a=5)),
        ('[{"result": {"a": 5}}, {"a": 7}]', list[Easy], [Easy(a=5), Easy(a=7)]),
    ]:
        for _ in range(40):
            assert boltjson.loads(text, type=kind, repair=True) == value


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_class_that_knows_nothing_and_one_that_keeps_everything(base):
    """Without `repair=True`, pydantic takes the first one, because the other one needs a member that is not there. Then all of the object is gone. But `null` is fine for that member."""
    for some in [(0, 2), (0, 1, 2), (0, 2, 3)]:
        for order in itertools.permutations(some):
            nothing, needs = class_of(base, "Nothing", kind=(int, 0)), class_of(base, "Needs", b=int)
            keeps = pydantic.create_model("Keeps", __config__=ConfigDict(extra="allow"), y=(int | None, ...))
            kinds = nothing, needs, keeps, dict[str, typing.Any]
            kind = typing.Union[tuple(kinds[i] for i in order)]
            places = everywhere(kind)[:7]
            for text, first, right in [
                ('{"data": 5}', nothing(), keeps(y=None, data=5)), ('{"data": {"a": 1}}', nothing(), keeps(y=None, data={"a": 1})), ('{"kind": 5, "data": 1}', nothing(kind=5), nothing(kind=5)),
                ('{"Kind": 5, "data": 1}', nothing(), nothing(kind=5)), ('{"y": "5", "data": 1}', keeps(y=5, data=1), keeps(y=5, data=1)), ("{}", nothing(), nothing()),
            ]:
                usual = pydantic.TypeAdapter(kind).validate_json(text)
                if type(usual) is dict:
                    first = right = usual
                for whole, form, get in places:
                    assert difference(get(boltjson.loads(form.format(text), type=whole)), first) is None, (order, text)
                    assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), right) is None, (order, text)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_an_option_that_nobody_knows(base):
    """Its value is an object, but that does not make it the right one for the class. If nobody knows anything of what is in there either, then all of it stays as it is without `repair=True`.
    Otherwise, pydantic would see more members of the class that keeps everything."""
    class Keeps(BaseModel, extra="allow"):
        pass

    for options in (class_of(base, "Options", limit=(int, 10)), class_of(base, "Options")):
        search, other = class_of("models", "Search", query=str, options=(options, None)), class_of("models", "Other", options=Keeps)
        for kind in (search | other, search):
            places = everywhere(kind)
            for inside in ('{"filter": {"from": 1, "to": 2}}', '{"filter": {"from": {"a": 1, "b": 2}}}', '{"filter": {}}', '{"filter": 1}', "{}"):
                for text in (f'{{"query": "x", "options": {inside}}}', f'{{"Query": "x", "options": {inside}}}', f'{{"query": "x", "Options": {inside}}}'):
                    for whole, form, get in places:
                        assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), search(query="x", options=options())) is None, (text, whole)


def test_a_class_that_only_pydantic_knows():
    """An IP address has an `__init__`, but in JSON it is a text or a number and never an object. So it is no reason to take something else either."""
    address = ipaddress.IPv4Address
    right, holder = address("1.2.3.4"), class_of("models", "Holder", ip=(address, address("0.0.0.0")), size=(int, 0))
    for value, found in [('"1.2.3.4"', right), ('["1.2.3.4"]', right), ("16909060", right), ("null", address("0.0.0.0"))]:
        for size in ("5", '"5"'):
            for whole, form, get in everywhere(holder):
                assert get(boltjson.loads(form.format(f'{{"ip": {value}, "size": {size}}}'), type=whole, repair=True)) == holder(ip=found, size=5), (value, whole)
    for value in ('{"x": "1.2.3.4"}', '"1.2.3"', '["1.2.3.4", "1.2.3.5"]'):
        with pytest.raises(boltjson.ValidationError, match="^ip"):
            boltjson.loads(f'{{"ip": {value}}}', type=holder, repair=True)
    for kinds in itertools.permutations([class_of("models", "One", x=address, y=int), class_of("models", "Two", x=dict[str, int], y=int)]):
        kind = typing.Union[kinds]
        assert type(boltjson.loads('{"x": {"a": 1}, "y": "5"}', type=kind, repair=True)).__name__ == "Two"
        assert type(boltjson.loads('{"x": "1.2.3.4", "y": "5"}', type=kind, repair=True)).__name__ == "One"


def test_an_object_around_what_somebody_knows():
    """That is the other side of it: if one of the classes knows a name in there, then this is the right object. The same goes if a class could not be made of the object around it."""
    easy, needs, half = class_of("models", "Easy", limit=(int, 10)), class_of("models", "Needs", size=int), class_of("models", "Half", size=(int | None, ...))
    for item, text, right in [
        (easy, '{"filter": {"limit": 5}}', easy(limit=5)), (easy, '{"filter": {"Limit": "5", "x": 1}}', easy(limit=5)), (easy, '{"a": {"b": {"c": {"limit": 5}}}}', easy(limit=5)), (easy | needs, '{"filter": {"limit": 5}}', easy(limit=5)),
        (easy | needs, '{"filter": {"size": 5}}', needs(size=5)), (easy | needs, '{"filter": {"x": 5}}', easy()), (needs, '{"filter": {"size": 5}}', needs(size=5)), (half, '{"filter": {"size": 5}}', half(size=5)), (half, '{"filter": {"x": 5}}', half(size=None)),
    ]:
        for whole, form, get in everywhere(item):
            assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), right) is None, (text, whole)
    for whole, form, _ in everywhere(needs):
        with pytest.raises(boltjson.ValidationError, match="size is missing"):
            boltjson.loads(form.format('{"filter": {"x": 5}}'), type=whole, repair=True)


def test_an_object_around_it_is_the_only_problem():
    """Without the object around it, everything is fine. So it is taken out also if nobody knows anything of what is in there."""
    class Pair(typing.NamedTuple):
        a: int = 1
        b: int = 2

    nothing = typing.NamedTuple("Nothing", [])
    strict = pydantic.create_model("Strict", __config__=ConfigDict(extra="forbid"), size=(int, 5))
    for item, right in [(Pair, Pair()), (nothing, nothing()), (strict, strict())]:
        holder = class_of("models", "Holder", x=item, n=int)
        places = everywhere(holder)
        for text in ('{"x": {"data": {}}, "n": 1}', '{"x": {"data": {}}, "N": "1"}', '{"x": {}, "N": 1}'):
            for whole, form, get in places:
                assert get(boltjson.loads(form.format(text), type=whole, repair=True)) == holder(x=right, n=1), (text, whole)
        with pytest.raises(boltjson.ValidationError):
            boltjson.loads('{"x": {"data": {"y": 1}}, "n": 1}', type=holder, repair=True)


def test_an_object_in_a_string_in_an_object():
    """Its text is not looked at from the outside, but nothing in it must get lost."""
    for base in ("models", "dataclasses"):
        options = class_of(base, "Options", limit=(int, 10), more=(dict[str, int] | None, None))
        for whole, form, get in everywhere(options):
            for inside in ('{"limit": 5, "more": {"a": 1}}', '{"Limit": "5", "more": {"a": 1}}'):
                text = form.format(f'{{"options": {json.dumps(inside)}}}')
                assert get(boltjson.loads(text, type=whole, repair=True)) == options(limit=5, more={"a": 1}), (text, whole)


def test_a_dict_where_a_list_of_dicts_is_wanted():
    """An object with nothing but a list in it stands for that list, but only if it is a list of the right things. Otherwise, the object is the only thing in the list."""
    for item, text, right in [
        (dict[str, typing.Any], '{"x": [{"a": 1}, {"a": 2}]}', [{"a": 1}, {"a": 2}]), (dict[str, int], '{"x": [{"a": 1}, {"a": "2"}]}', [{"a": 1}, {"a": 2}]), (dict, '{"x": [{"a": 1}]}', [{"a": 1}]), (dict[str, typing.Any], '{"x": []}', []),
        (dict[str, typing.Any], '{"status": ["open", "closed"]}', [{"status": ["open", "closed"]}]), (dict, '{"status": ["open"]}', [{"status": ["open"]}]), (dict[str, list[str]], '{"status": ["open", 5]}', [{"status": ["open", "5"]}]),
        (dict[str, typing.Any], '{"ids": [[1], [2]]}', [{"ids": [[1], [2]]}]), (dict[str, typing.Any], '{"a": 5}', [{"a": 5}]), (dict[str, typing.Any], '{"a": [1], "b": 2}', [{"a": [1], "b": 2}]),
    ]:
        for around, value in ((list[item], right), (collections.deque[item], collections.deque(right))):
            for whole, form, get in everywhere(around):
                assert difference(get(boltjson.loads(form.format(text), type=whole, repair=True)), value) is None, (text, whole)


@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_unions_inside_of_a_union(base):
    """Pydantic reads all of it. So without `repair=True`, nobody else has to choose a class for what is in there."""
    one, two = class_of(base, "One", a=(int, 0)), class_of(base, "Two", b=int)
    first, second = class_of("models", "First", x=(one | two, None)), class_of(base, "Second", x=one | two, y=int)
    for kind in (first | second, second | first):
        for text, right in [
            ('{"x": {"c": 1.5}}', first(x=one())), ('{"x": {"c": 1, "a": 1}, "z": null}', first(x=one(a=1))), ('{"x": {"b": 1}}', first(x=two(b=1))), ('{"x": {}}', first(x=one())), ('{"x": {"b": 1}, "y": 2}', second(x=two(b=1), y=2)),
        ]:
            assert difference(pydantic.TypeAdapter(kind).validate_json(text), right) is None, text
            for whole, form, get in everywhere(kind)[:3]:
                for repair in (False, True):
                    assert difference(get(boltjson.loads(form.format(text), type=whole, repair=repair)), right) is None, (text, whole)


@pytest.mark.parametrize("inner", ["models", "dataclasses"])
@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_one_object_or_a_list_of_them(base, inner):
    """With `repair=True`, an object can stand for a list, and a list for its only item. So if a member would get lost, the class that knows it is right, also if it
    wants the other one of them."""
    known, other = class_of(inner, "Known", w=(str, "")), class_of(inner, "Other", u=(int, 0))
    for item, alone in (known, known), (known | other, known), (known, known | other), (known | other, known | other), (known | other, known | other | None):
        many, one = class_of(base, "Many", items=(list[item], None), a=(int, 0)), class_of(base, "One", items=(alone, None), b=(int, 0))
        x, y = known(w="x"), known(w="y")
        for text, value in [
            ('{"items": {"w": "x"}, "a": 5}', many(items=[x], a=5)), ('{"items": [{"w": "x"}], "b": 5}', one(items=x, b=5)), ('{"items": {"w": "x", "z": 1}, "a": "5"}', many(items=[x], a=5)),
            # Nothing gets lost here, so they stay what they are.
            ('{"items": {"w": "x"}, "b": 5}', one(items=x, b=5)), ('{"items": [{"w": "x"}], "a": 5}', many(items=[x], a=5)), ('{"items": {"w": "x"}}', one(items=x)), ('{"items": [{"w": "x"}]}', many(items=[x])),
            # Two of them can never be one.
            ('{"items": [{"w": "x"}, {"w": "y"}], "b": 5}', many(items=[x, y])),
        ]:
            for kind in many | one, one | many:
                for whole, form, get in everywhere(kind)[:6]:
                    assert difference(get(boltjson.loads(form.format(text, 0), type=whole, repair=True)), value) is None, (text, whole)


@pytest.mark.parametrize("inner", ["models", "dataclasses"])
@pytest.mark.parametrize("base", ["models", "dataclasses"])
def test_a_name_in_a_dict_or_a_wrapper(base, inner):
    """`Plain` could only take `a` for a wrapper, and then this name gets lost. So it is the dict, also if something else in there has to be put right."""
    for needed in True, False:
        item = class_of(inner, "Item", v=str if needed else (str, ""))
        deep = class_of(inner, "Deep", v=item if needed else (item | None, None))
        for more in {}, {"n": (int, 0)}:
            named, plain = class_of(base, "Named", x=dict[str, item], **more), class_of(base, "Plain", x=item, **more)
            named_deep, plain_deep = class_of(base, "NamedDeep", x=dict[str, deep], **more), class_of(base, "PlainDeep", x=deep, **more)
            for text, kinds, value in [
                ('{"x": {"a": {"v": 5}}}', (named, plain), named(x={"a": item(v="5")})), ('{"x": {"a": {"V": "x"}}}', (named, plain), named(x={"a": item(v="x")})),
                ('{"x": {"a": {"v": "x"}}}', (named, plain), named(x={"a": item(v="x")})), ('{"x": {"v": 5}}', (named, plain), plain(x=item(v="5"))),
                ('{"x": {"a": {"v": {"v": 5}}}}', (named_deep, plain_deep), named_deep(x={"a": deep(v=item(v="5"))})), ('{"x": {"v": {"v": 5}}}', (named_deep, plain_deep), plain_deep(x=deep(v=item(v="5")))),
                # Nobody else wants a dict here, so this is a wrapper.
                ('{"x": {"a": {"v": 5}}}', (plain, plain_deep), plain(x=item(v="5"))),
            ]:
                for kind in typing.Union[kinds], typing.Union[kinds[::-1]]:
                    for whole, form, get in everywhere(kind)[:6]:
                        assert difference(get(boltjson.loads(form.format(text, 0), type=whole, repair=True)), value) is None, (text, whole)


def test_a_class_that_only_shows_that_something_gets_lost():
    """`Open` takes the object as it is, but `z` gets lost, and `Third` knows that name. So the most known members count, and then it is `Inner`."""
    keeps = pydantic.create_model("Keeps", __config__={"extra": "allow"})
    inner = class_of("dataclasses", "Inner", a=int)
    first, second = class_of("dataclasses", "Open", x=keeps), class_of("dataclasses", "Second", x=inner)
    for other in dict[str, typing.Any], pydantic.create_model("Other", a=(int, ...)) | dict[str, typing.Any]:
        third = class_of("dataclasses", "Third", x=(other, None), z=(int | None, None))
        for kinds in itertools.permutations([first, second, third]):
            for text, value in (('{"x": {"b": {"A": 1}}, "z": "zz"}', second(inner(1))), ('{"x": {"b": {"A": 1}}}', first(keeps(b={"A": 1})))):
                assert difference(boltjson.loads(text, type=typing.Union[kinds], repair=True), value) is None, (text, kinds)


def test_what_pydantic_leaves_out_inside_of_a_union():
    """`Second` fits without any changes, but its model leaves out `b`, and nobody there knows `y`. `First` knows both of them, although `null` is not right for `y`."""
    one, two = (pydantic.create_model(name, **{member: (int, ...)}) for name, member in (("One", "a"), ("Two", "b")))
    anything, number = class_of("dataclasses", "Anything", b=(typing.Any, None)), class_of("dataclasses", "Number", a=(int, 0))
    first, second = class_of("dataclasses", "First", x=(anything, None), y=(number, None)), class_of("dataclasses", "Second", x=(one | two, None))
    for kind in first | second, second | first:
        for whole, form, get in everywhere(kind)[:3]:
            text = form.format('{"x": {"b": 1.5, "a": 1}, "y": null}')
            assert difference(get(boltjson.loads(text, type=whole)), second(one(a=1))) is None, whole
            assert difference(get(boltjson.loads(text, type=whole, repair=True)), first(anything(1.5), None)) is None, whole


def test_names_that_do_not_count_in_a_union():
    """Pydantic does not know the name of a member if it has another one in the JSON. So it says nothing about the class either."""
    class Open(BaseModel, extra="allow"):
        a: int = 0
        kind_of: str = Field("", alias="kind")

    known = pydantic.create_model("Known", kind=(str, ""), kind_of=(int, 0))
    one, two = (dataclasses.make_dataclass(name, [("data", kind)]) for name, kind in (("One", Open), ("Two", known)))
    assert is_made_here(Open) == MAKES_MODELS
    for kind, first in [(one | two, one(Open(kind="x", zz=5))), (two | one, two(known(kind="x")))]:
        for repair in (False, True):
            for text, right in [
                ('{"kind": "x", "kind_of": 5}', two(known(kind="x", kind_of=5))), ('{"kind_of": 5}', two(known(kind_of=5))), ('{"kind": "x", "a": 5}', one(Open(kind="x", a=5))),
                ('{"kind": "x", "zz": 5}', first),
            ]:
                assert difference(boltjson.loads(f'{{"data": {text}}}', type=kind, repair=repair), right) is None, text
    # In a union of both of them, pydantic decides which one it is. Nothing in here has to be changed, so this is the end of it.
    for text, right in [('{"kind_of": 5, "zz": 1}', Open(zz=1) if COUNTS_OTHERS else known(kind_of=5)), ('{"zz": 1, "yy": 2}', Open(zz=1, yy=2)), ('{"kind_of": 5}', known(kind_of=5))]:
        assert stays(Open | known, text) == right
    # But `Open` does not always keep `kind_of`. So if this is inside of another class, then that one knows less than it seems.
    day = datetime.date(2026, 12, 24)
    one, two = (class_of("dataclasses", name, data=data, at=at) for name, data, at in (("One", Open | Empty, str), ("Two", known, datetime.date)))
    for kind in (one | two, two | one):
        for text, first, right in [
            ('{"kind_of": 5, "zz": 1}', Open(zz=1), two(known(kind_of=5), day)), ('{"zz": 1}', Open(zz=1), one(Open(zz=1), "December 24, 2026")), ('{"a": 1, "kind_of": 5}', Open(a=1), one(Open(a=1), "December 24, 2026")),
        ]:
            if KEEPS_UNUSED:
                first = Open.model_validate_json(text)
                right = one(first, "December 24, 2026")
            text = f'{{"data": {text}, "at": "December 24, 2026"}}'
            assert boltjson.loads(text, type=kind) == one(first, "December 24, 2026")
            for document, whole, value in [(text, kind, right), (f"[{text}, {text}]", list[kind], [right] * 2), (f'[{text}, "5"]', tuple[kind, int], (right, 5))]:
                assert difference(boltjson.loads(document, type=whole, repair=True), value) is None, document


def test_broken_json_in_a_string():
    """That is what comes out if a model writes JSON into JSON."""
    inner, tag = pydantic.create_model("Inner", max_size=(int, ...), name=(str, "")), typing.Literal["a"]
    outer, plain = pydantic.create_model("Outer", x=(inner, ...), n=(int, 0)), dataclasses.make_dataclass("Plain", [("x", inner), ("n", int, 0)])
    many = pydantic.create_model("Many", x=(inner | pydantic.create_model("Other", kind=(tag, ...)) | None, None), n=(int, 0))
    for broken in ("{'max_size': 5, 'name': 'a'}", '{"max_size": 5, "name": "a",}', '{max_size: 5, name: "a"}', '{"maxSize": "5", "name": "a"', '{"max_size": 5 /* large */, "name": "a"}', '{"max_size": 5, "name": "a"}'):
        text = json.dumps(broken)
        for kind in (outer, plain, many):
            for document in (f'{{"x": {text}, "n": 1}}', f'{{"n": "1", "X": {text}}}', f'{{"n": 1, "x": {text}, }}'):
                assert difference(boltjson.loads(document, type=kind, repair=True), kind(x=inner(max_size=5, name="a"), n=1)) is None, document
        assert difference(boltjson.loads(f"[{text}, {text}]", type=list[inner], repair=True), [inner(max_size=5, name="a")] * 2) is None
    for wrong in ("{'max_size': 'large'}", "{'name': 'a'}", "{'max_size': }"):
        for kind in (outer, plain, many):
            with pytest.raises(boltjson.ValidationError) as caught:
                boltjson.loads(json.dumps({"x": wrong, "n": 1}), type=kind, repair=True)
            assert caught.value.path[:1] == ("x",)


def test_unions_of_models_at_each_of_many_levels():
    """If nothing tells them apart, pydantic itself needs twice the time for each level. Here, a name is in another style at each of them."""
    class NamedLevel(BaseModel):
        x: "NamedLevel | SizedLevel | None" = None
        first_name: str = ""

    class SizedLevel(BaseModel):
        x: "NamedLevel | SizedLevel | None" = None
        max_size: int = 0

    for depth in (1, 5, 12, 16):
        value, text = SizedLevel(max_size=5), '{"maxSize": 5}'
        for i in range(depth):
            own = f'"firstName": "{i}"' if i % 3 else f'"maxSize": {i}'
            value, text = NamedLevel(x=value, first_name=f"{i}") if i % 3 else SizedLevel(x=value, max_size=i), f'{{"x": {text}, {own}}}'
        start = time.perf_counter()
        for kind in (NamedLevel | SizedLevel, SizedLevel | NamedLevel):
            assert difference(boltjson.loads(text, type=kind, repair=True), value) is None, depth
        assert time.perf_counter() - start < 20 * PATIENCE


def test_the_members_that_a_model_keeps():
    class Open(BaseModel, extra="allow"):
        a: int = 0

        @property
        def names(self):
            return list(self.model_extra), self.model_fields_set

    documents = ['{"a": 1}', "{}", '{"b": [1, {"c": null}], "a": 5, "d": "x"}', '{"b": 1, "b": 2}', '{"b": 1, "a": "2", "b": 3}', r'{"\u0062": 1.5, "": true}', '{"żółw": "ż"}', '{"A": 5, "a": 1}']
    for text in [*documents, *documents, "[" + ", ".join(documents * 3) + "]"]:
        kind = list[Open] if text[0] == "[" else Open
        right = pydantic.TypeAdapter(kind).validate_json(text)
        for repair in (False, True) if '"A"' not in text else (False,):
            result = boltjson.loads(text, type=kind, repair=repair)
            assert result == right and repr(result) == repr(right), text
            for one, other in zip(result, right) if text[0] == "[" else [(result, right)]:
                assert one.names == other.names and one.model_dump() == other.model_dump() and one.__pydantic_extra__ is not None
    class Other(BaseModel, extra="allow"):
        a: int = Field(5, alias="b")
        c: int = Field(1, validation_alias=AliasChoices("d", "e"))

    assert is_made_here(Open) == is_made_here(Other) == MAKES_MODELS
    for text in ('{"a": 1}', '{"b": 1, "a": 2}', '{"a": 2, "x": 1, "a": 3}', '{"c": 1, "e": 2, "f": 3}', '{"a": {"b": 5}}'):
        right, result = Other.model_validate_json(text), boltjson.loads(text, type=Other)
        assert result == right and repr(result) == repr(right) and result.model_fields_set == right.model_fields_set, text
    first, second = boltjson.loads('[{"a": 1}, {"a": 2}]', type=list[Open])
    first.model_extra["b"] = 1
    assert second.model_extra == {}


@pytest.mark.parametrize("alias", [None, "b", "a", AliasChoices("b", "c"), AliasPath("b", 0), AliasPath("b"), AliasChoices("c", AliasPath("b", "x")), AliasChoices(AliasPath("b", 0), "c")])
@pytest.mark.parametrize("options", [{}, {"validate_by_name": True}, {"validate_by_name": True, "validate_by_alias": False}, {"populate_by_name": True}])
@pytest.mark.parametrize("extra", ["allow", "forbid", "ignore"])
def test_names_that_do_not_count(alias, options, extra):
    """A model does not keep a value with the name of a member that does not count, but if others are forbidden, it is one."""
    kind = pydantic.create_model("Model", __config__=ConfigDict(extra=extra, **options), a=(typing.Any, Field(None, validation_alias=alias)), other=(int, 1))
    parts = ['"a": 1', '"b": 2', '"b": [3]', '"b": {"x": 4}', '"c": 5', '"d": 6', '"other": 7']
    for length in 1, 2, 3:
        for some in itertools.product(parts, repeat=length):
            text = "{" + ", ".join(some) + "}"
            right, result = outcome(kind.model_validate_json, text), outcome(boltjson.loads, text, type=kind)
            if isinstance(right, Exception):
                assert isinstance(result, boltjson.ValidationError), text
            else:
                assert repr(result) == repr(right) and result == right and result.model_fields_set == right.model_fields_set, text
                if length == 2:
                    # After some of them, it is known what comes next.
                    assert difference(boltjson.loads(f"[{', '.join([text] * 12)}]", type=list[kind]), [right] * 12) is None, text


def is_the_same(found, right):
    """The same value, or an error in both cases."""
    return isinstance(found, boltjson.ValidationError) if isinstance(right, Exception) else difference(found, right) is None


@pytest.mark.parametrize("kind, places", [(datetime.date, slice(10)), (datetime.time, slice(11, None)), (datetime.datetime, slice(None))], ids=["date", "time", "datetime"])
def test_texts_that_are_nearly_a_date_or_a_time(kind, places):
    """Most of them are read here, and pydantic is only asked about the others. Nobody should be able to tell."""
    event, count = pydantic.create_model("Event", at=(kind, ...)), collections.Counter()
    for moment in MOMENTS:
        for text in nearly(moment[places]):
            document = json.dumps({"at": text})
            right = outcome(event.model_validate_json, document)
            assert is_the_same(outcome(boltjson.loads, document, type=event), right), text
            count[type(right)] += 1
    assert count[event] > 100 and sum(count.values()) > count[event] + 500


def test_all_digits_of_a_number_count():
    price = pydantic.create_model("Price", value=(typing.Annotated[decimal.Decimal, Field(max_digits=5, decimal_places=2)], ...), count=(typing.Annotated[int, Field(le=2**70)], 0), share=(typing.Annotated[float, Field(gt=0.1)], 0.5))
    for text in ("1.50", "1.505", "1.500", "123456", "12345", "1e3", "1e-2", "1e-3", "0.1", "0.10000000000000000001", "0.1000000000000001", "1180591620717411303424", "1180591620717411303425", "1180591620717411303424.0", "-0.0", "1E+2", "99999999999999999999.99"):
        for name in ("value", "count", "share"):
            for written in (text, f'"{text}"'):
                document = f'{{"value": 1, "{name}": {written}}}'
                right = outcome(price.model_validate_json, document)
                assert is_the_same(outcome(boltjson.loads, document, type=price), right), document
                if type(right) is price and name != "value":
                    assert difference(boltjson.loads(document.replace(name, name.title()), type=price, repair=True), right) is None, document


@pytest.mark.parametrize("error", [KeyError("size"), OSError("size"), MemoryError(), KeyboardInterrupt()], ids=lambda error: type(error).__name__)
@pytest.mark.parametrize("how", ["a validator", "a validator of the model", "a dataclass", "an own init"])
def test_errors_that_are_not_about_a_value_end_everything(how, error):
    """They come out as they are. If something goes wrong in a model that is made here, then pydantic has the last word, so this can be called again, also after
    the document was repaired. But not if there is no memory left, or if somebody wants to stop."""
    calls = []

    def check(value):
        calls.append(value)
        if value > 5:
            raise error
        return value

    if how == "a validator":
        small = pydantic.create_model("Small", size=(typing.Annotated[int, AfterValidator(check)], ...))
    elif how == "a dataclass":
        small = checked_dataclass(type("Small", (), {"__annotations__": {"size": int}, "__post_init__": lambda self: check(self.size) and None}))
    else:
        class small(BaseModel):
            size: int

            if how == "an own init":
                def __init__(self, **values):
                    super().__init__(**values)
                    check(self.size)
            else:
                @pydantic.model_validator(mode="after")
                def is_small(self):
                    return check(self.size) and self

    fine = '{"size": 9}'
    most = 3 if isinstance(error, (KeyError, OSError)) else 1
    for text in (fine, '{"size": "9"}', '{"Size": 9}', '{"size": 9,}', "{size: 9}", '{"result": {"size": 9}}', json.dumps(fine)):
        for repair in (False, True)[text != fine:]:
            for whole, form, get in everywhere(small):
                calls.clear()
                with pytest.raises(type(error)) as caught:
                    boltjson.loads(form.format(text), type=whole, repair=repair)
                assert caught.value is error and set(calls) == {9} and len(calls) <= most, (whole, text, calls)
                # And now without any error.
                assert get(boltjson.loads(form.format(text.replace("9", "5")), type=whole, repair=repair)).size == 5


@pytest.mark.parametrize("inner", [ModelInside, PlainInside, KeepsAll, pydantic.create_model("InsideWithInit", __base__=ModelInit, user_id=(int, 0))], ids=lambda kind: kind.__name__)
def test_objects_that_nobody_knows_are_fine_for_a_model_that_needs_nothing(inner):
    """Without `repair=True`, nobody looks for the right object in there."""
    for text in ('{"zz": 1}', '{"zz": {"user_id": 5}}', '{"userId": 5}', "{}", '{"zz": 1, "zz": 2, "user_id": 7}'):
        for whole, form, _ in everywhere(inner):
            document = form.format(text)
            assert difference(boltjson.loads(document, type=whole), TypeAdapter(whole).validate_json(document)) is None, document


def test_validators_of_models_that_are_not_meant():
    """In a union, pydantic calls the validators of all models. If one of these fails with something that is no ValueError, then
    all of it fails, although it is about a value of another model. Here, a member is enough to say which model this is. But that
    only helps if the model is made here as well."""
    def fails(value):
        raise KeyError("this value is for somebody else")

    class Right(BaseModel):
        kind: typing.Literal["right"]
        value: str

    class Wrong(BaseModel):
        kind: typing.Literal["wrong"]
        value: typing.Annotated[str, AfterValidator(fails)]

    text = '{"kind": "right", "value": "a"}'
    with pytest.raises(KeyError):
        TypeAdapter(Right | Wrong).validate_json(text)
    if MAKES_MODELS:
        assert boltjson.loads(text, type=Right | Wrong) == Right(kind="right", value="a")
    for text in (text.replace("right", "wrong"), *([] if MAKES_MODELS else [text])):
        with pytest.raises(KeyError):
            boltjson.loads(text, type=Right | Wrong)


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


def test_repair_and_the_functions_of_a_model():
    """Those that come first get a value as it is. The others get it when it has been put right."""
    seen = {}

    def early(name):
        return BeforeValidator(lambda value: seen.setdefault(name, value) and [])

    class New(BaseModel):
        after: typing.Annotated[list[int], AfterValidator(sum)]
        printed: typing.Annotated[list[int], PlainSerializer(str)]
        wrapped: typing.Annotated[list[int], pydantic.WrapSerializer(lambda value, handler: str(value))]
        any_kind: pydantic.SerializeAsAny[list[int]]
        late: list[int]
        before: typing.Annotated[list[int], early("before")]
        inside: list[typing.Annotated[list[int], early("inside")]]
        plain: list[int]
        first: list[int]

        @pydantic.field_validator("late")
        def check_late(cls, value):
            return [*value, "checked"]

        @pydantic.field_validator("plain", mode="plain")
        def check_plain(cls, value):
            return seen.setdefault("plain", value) and []

        @pydantic.field_validator("first", mode="wrap")
        def check_first(cls, value, handler):
            return seen.setdefault("first", value) and []

    names = list(New.model_fields)
    text = json.dumps({name.replace("_", " ").title(): ["5"] if name == "inside" else "5" for name in names})
    result = boltjson.loads(text, type=New, repair=True)
    assert (result.after, result.printed, result.wrapped, result.any_kind, result.late) == (5, [5], [5], [5], [5, "checked"])
    assert (result.before, result.inside, result.plain, result.first) == ([], [[]], [], [])
    assert seen == dict.fromkeys(["before", "inside", "plain", "first"], "5")

    class Every(BaseModel):
        value: list[int]
        other: int = 0

        @pydantic.field_validator("*", mode="before")
        def check(cls, value):
            return value.split(",") if isinstance(value, str) else value

    assert boltjson.loads('{"Value": "5,6", "Other": 5}', type=Every, repair=True) == Every(value=[5, 6], other=5)


class Exact(BaseModel):
    word: SecretStr
    size: int = 0


@dataclasses.dataclass
class Address:
    zip_code: str
    city: str | None
    street: str = "?"


class AddressDict(newer.TypedDict):
    zip_code: str
    city: str | None


class AddressTuple(typing.NamedTuple):
    zip_code: str
    city: str | None
    street: str = "?"


class Places(BaseModel):
    one: Address
    two: AddressDict
    three: AddressTuple


@dataclasses.dataclass
class Whole:
    a: int
    b: int = 0


@dataclasses.dataclass
class Half:
    a: int
    c: int


@dataclasses.dataclass(init=False)
class OwnInit:
    a: list[int]

    def __init__(self, a: int):
        raise KeyError("pydantic does not call this")


@dataclasses.dataclass
class OwnSchema:
    a_b: int

    @classmethod
    def __get_pydantic_core_schema__(cls, source, handler):
        return pydantic_core.core_schema.no_info_plain_validator_function(lambda value: cls(value["aB"]))


class Parts2(BaseModel):
    many: collections.deque[int] = collections.deque()
    either: Whole | Half | None = None
    own: OwnInit | None = None
    schema_of_its_own: OwnSchema | None = None
    never_null: int = 5
    maybe: int | None = 5


class Alike(BaseModel):
    a_b: int = 0
    aB: int = 0
    c: int = 0


class NeedsCity(BaseModel):
    size: int
    city: str | None


class NeedsOther(BaseModel):
    count: int


class NeedsAnything(BaseModel):
    anything: typing.Any
    size: int = 0


@dataclasses.dataclass
class PlainWithLimit:
    limited: typing.Annotated[int, Field(gt=1)] | None
    size: int = 0


@checked_dataclass(config=ConfigDict(populate_by_name=True))
class ByName:
    user_id: int = Field(alias="x")


class ByAlias(BaseModel):
    model_config = ConfigDict(validate_by_alias=False, validate_by_name=True)
    user_id: int = Field(0, alias="number")
    size: int = 0


CITY = '"ZipCode": 80331'
REPAIRED = [
    # What looks like a date is only one where a date should be.
    ('{"Word": "May 17, 1994", "Size": "1"}', Exact, Exact(word="May 17, 1994", size=1)),
    # What can be null can also be missing.
    (f'{{"One": {{{CITY}}}, "Two": {{{CITY}}}, "Three": {{{CITY}}}}}', Places, Places(one=Address("80331", None), two={"zip_code": "80331", "city": None}, three=("80331", None))),
    ('{"One": {"zipCode": "1", "city": "a", "Street": "b"}, "Two": {"zip_code": "1", "City": "a"}, "Three": ["1", "a"]}', Places, Places(one=Address("1", "a", "b"), two={"zip_code": "1", "city": "a"}, three=("1", "a"))),
    ('{"Size": "1"}', NeedsCity, NeedsCity(size=1, city=None)), ('{"Size": "1"}', NeedsOther | NeedsCity, NeedsCity(size=1, city=None)), ('{"Count": "1"}', NeedsOther | NeedsCity, NeedsOther(count=1)), ('{"Size": 1}', NeedsAnything, ValueError),
    ('{"Size": "5"}', PlainWithLimit, PlainWithLimit(None, 5)), ('{"Limited": null, "size": 5}', PlainWithLimit, PlainWithLimit(None, 5)), ('{"Limited": "2", "size": 5}', PlainWithLimit, PlainWithLimit(2, 5)), ('{"Limited": 1, "size": 5}', PlainWithLimit, ValueError),
    # Null is a value if a member can have it, and otherwise it is as if nothing was there.
    ('{"Maybe": null, "NeverNull": null}', Parts2, Parts2(maybe=None, never_null=5)), ('{"Maybe": null, "never_null": 6}', Parts2, Parts2(maybe=None, never_null=6)),
    # What is inside of a model
    ('{"Many": [1, "2", 2.0]}', Parts2, Parts2(many=[1, 2, 2])), ('{"Either": {"A": "1"}}', Parts2, Parts2(either=Whole(1))), ('{"Either": {"A": "1", "C": 2}}', Parts2, Parts2(either=Half(1, 2))), ('{"Own": {"A": "5"}}', Parts2, Parts2(own={"a": [5]})),
    ('{"SchemaOfItsOwn": {"aB": 5}}', Parts2, Parts2(schema_of_its_own={"aB": 5})),
    # Names
    ('{"A-B": 5, "C": "6"}', Alike, Alike(c=6)), ('{"a_b": "1", "aB": "2", "C": "6"}', Alike, Alike(a_b=1, aB=2, c=6)), ('{"UserId": "5"}', ByName, ByName(x=5)), ('{"X": "5"}', ByName, ByName(x=5)),
    ('{"UserId": "5"}', ByAlias, ByAlias(user_id=5)), ('{"Number": 5, "Size": 1}', ByAlias, ByAlias(size=1)),
    # Only pydantic knows which kind of dict is meant.
    ('{"item_name": "x", "price": 1}', Item | dict[str, int] | dict[str, str], Item(item_name="x", price=1)), ('{"a": 1}', Item | dict[str, int] | dict[str, str], {"a": 1}), ('{"a": "b"}', Item | dict[str, int] | dict[str, str], {"a": "b"}),
]


@pytest.mark.parametrize("text, kind, value", REPAIRED)
def test_repair_inside_of_models(text, kind, value):
    for _ in range(2):
        if value is ValueError:
            with pytest.raises(boltjson.ValidationError):
                boltjson.loads(text, type=kind, repair=True)
        else:
            result = boltjson.loads(text, type=kind, repair=True)
            assert difference(result, value) is None and repr(result) == repr(value)


def test_what_is_only_for_people_changes_nothing():
    """These are still types of Python, which are taken at their word."""
    for about in ("how many", Field(description="how many"), Field(title="Number", examples=[5])):
        assert boltjson.loads("5", type=typing.Annotated[int, about]) == 5
        with pytest.raises(boltjson.ValidationError, match='the document should be an int, but this is "5"'):
            boltjson.loads('"5"', type=typing.Annotated[int, about])


def test_a_member_in_another_style_is_missing():
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads('{"Price": 1, "itemCount": 5}', type=Usual)
    assert (caught.value.path, caught.value.msg) == (("price",), "price is missing")
    with pytest.raises(boltjson.ValidationError) as caught:
        boltjson.loads('{"a_b": 1, "aB": "x"}', type=Alike)
    assert caught.value.path == ("aB",)


def test_a_model_with_its_own_reader_inside_of_another_one():
    """Pydantic only calls that for a whole document."""
    class Reader(BaseModel):
        a: int

        @classmethod
        def model_validate_json(cls, text, **options):
            return cls(a=len(text))

    class Holder(BaseModel):
        one: Reader
        more: list[Reader] = []
        maybe: Reader | None = None

    text = '{"one": {"a": 1}, "more": [{"a": 2}, {"a": "3"}], "maybe": {"a": 4}}'
    for repair in (False, True):
        assert boltjson.loads(text, type=Holder, repair=repair) == Holder(one={"a": 1}, more=[{"a": 2}, {"a": 3}], maybe={"a": 4})
        assert boltjson.loads('{"a": 1}', type=Reader, repair=repair) == Reader(a=8)


def test_nothing_is_left_of_a_model_that_did_not_work():
    """If boltjson sees in the middle of a model that only pydantic can make it, then it starts again."""
    class Inner(BaseModel):
        a: int

    class Other(BaseModel):
        b: str
        c: list[int] = []
        d: dict[str, float] = {}

    class Odd(BaseModel):
        inner: Inner
        by_number: dict[int, Plain] = {}
        last: int = Field(0, validation_alias=AliasPath("x", 0))

    kind = tuple[Odd, Other, Inner, dict[int, Plain]]
    text = '[{"inner": {"a": 1}, "by_number": {"5": {"x_size": 2}}, "x": [7]}, {"b": "b", "c": [1], "d": {"a": 1}}, {"a": 2}, {"6": {"x_size": 3}}]'
    right = (Odd(inner={"a": 1}, by_number={5: Plain(2)}, x=[7]), Other(b="b", c=[1], d={"a": 1}), Inner(a=2), {6: Plain(3)})
    assert not is_made_here(Odd) and difference(boltjson.loads(text, type=kind), right) is None
    for other in (text, text.replace("x_size", "X Size").replace("inner", "Inner").replace("by_number", "ByNumber")):
        assert difference(boltjson.loads(other, type=kind, repair=True), right) is None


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


class KeepsNumbers(BaseModel, extra="allow"):
    __pydantic_extra__: dict[str, int]


@pytest.mark.parametrize("kind", [Pair, Pet, Row, KeepsNumbers, Early, Aliases, with_info(), with_own_init(), with_own_reader(), int, Plain])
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
            inner = f'{{"value": {number}}}'
            for kind, text in ((Inner, inner), (Outer, f'{{"inner": {inner}, "more": [{inner}]}}'), (Lazy, f'{{"inner": {inner}}}'), (Either, f'{{"inner": {inner}, "more": [{inner}]}}'), (Tree, f'{{"leaf": {inner}, "more": [{{"leaf": {inner}}}]}}')):
                right = outcome(kind.model_validate_json, text)
                # One that was there before, and one that nobody has seen yet.
                for same in kind, typing.NewType("Same", kind):
                    fresh, both = outcome(boltjson.loads, text, type=same), outcome(boltjson.loads, f"[{text}, {inner}]", type=tuple[same, Inner])
                    assert isinstance(fresh, ValueError) if isinstance(right, ValueError) else difference(fresh, right) is None, (kind, text, fresh, right)
                    pair = outcome(lambda: (kind.model_validate_json(text), Inner.model_validate_json(inner)))
                    assert isinstance(both, ValueError) if isinstance(pair, ValueError) else difference(both, pair) is None, (kind, text, both, pair)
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

    class Leaf(BaseModel):
        inner: Inner

    class Either(BaseModel):
        inner: Inner | dict[str, str | None]
        more: tuple[Inner | dict[str, int], ...] = ()

    class Tree(BaseModel):
        leaf: Inner
        more: "list[Tree]" = []
        others: Leaf | None = None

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

    assert is_made_here(All) == is_made_here(Part) == MAKES_MODELS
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
    assert seen == ['{"a": 1}', Watched(a=1)]


def models_with_code(work):
    """All ways in which code of the user can run while a simple model is made."""
    class Late(BaseModel):
        id: typing.Annotated[int, AfterValidator(lambda value: work() or value)]

    class LateList(BaseModel):
        tags: typing.Annotated[list, AfterValidator(lambda value: work() or value)]

    class Before(BaseModel):
        id: typing.Annotated[int, BeforeValidator(lambda value: work() or value)]

    class Around(BaseModel):
        tags: typing.Annotated[list, pydantic.WrapValidator(lambda value, handler: work() or handler(value))]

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

    class OddMissing(enum.Enum):
        A = 1.5

        @classmethod
        def _missing_(cls, value):
            work()
            return cls.A

    class OddEnumerated(BaseModel):
        id: OddMissing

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

    return [Late, LateList, Before, Around, After, Checked, Factory, Hidden, Enumerated, OddEnumerated, Copied, Inside]


def test_the_garbage_collector_and_code_of_the_user():
    """The same as in `test_collector.py`."""
    seen = []
    for kind in models_with_code(lambda: seen.append(gc.isenabled())):
        assert is_made_here(kind) == MAKES_MODELS
        seen.clear()
        boltjson.loads(LARGE, type=list[kind])
        assert seen == [True] * 20_000, kind
        # What comes after it has no code of the user. That changes nothing.
        more = pydantic.create_model(
            "More", __base__=kind, a=(list, Field(default_factory=list)), b=(Mood | None, None), c=(int, 0), d=(typing.Annotated[int, Field(ge=0)], 0),
            e=(decimal.Decimal, 0), f=(typing.Literal["a"], "a"))
        for repair in False, True:
            seen.clear()
            boltjson.loads(LARGE, type=list[more], repair=repair)
            assert seen == [True] * 20_000, (kind, repair)
    for kind in models_with_code(lambda: gc.disable()):
        boltjson.loads(LARGE, type=list[kind])
        assert not gc.isenabled(), kind
        gc.enable()


@only_if_made_here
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


class KeepsMore(BaseModel, extra="allow"):
    a: int = 0


class Dated(BaseModel):
    at: datetime.datetime
    day: datetime.date
    id: uuid.UUID | None = None


class Row3(RootModel[list[int]]):
    pass


MANY_DATES = json.dumps([{"at": f"2026-12-24T10:00:{i % 60:02}{['', 'Z', '+01:00', '.5-03:30'][i % 4]}", "day": f"2026-{i % 12 + 1:02}-01", "id": f"12345678-1234-4234-8234-{i:012}"} for i in range(200)]).encode()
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
    "more members": lambda: boltjson.loads('[{"a": 1}, {"a": 2, "b": [1.5, {"c": "d"}], "e": "f"}, {"b": 1, "b": 2}]' * 1, type=list[KeepsMore]),
    "more members, wrong": lambda: outcome(boltjson.loads, '[{"b": [1.5]}, {"b": [1.5], "a": "x"}]', type=list[KeepsMore]),
    "dates": lambda: boltjson.loads(MANY_DATES, type=list[Dated]),
    "dates, wrong": lambda: outcome(boltjson.loads, MANY_DATES[:-1] + b', {"at": "2026-12-24T10:00:00+01:00", "day": "no", "id": null}]', type=list[Dated]),
    "only another name": lambda: boltjson.loads("[[1, 2], [], [3]]", type=list[Row3]),
    "of its tag": lambda: boltjson.loads(json.dumps([CAT, DOG, CAT] * 50), type=list[Cat | Dog]),
    "of its tag, wrong": lambda: outcome(boltjson.loads, json.dumps([CAT, DOG, {"kind": "cow"}]), type=list[Cat | Dog]),
    "pydantic reads the whole list": lambda: boltjson.loads('[{"a": 1}, {"a": 2}]', type=list[Early]),
    "pydantic reads the whole list, wrong": lambda: outcome(boltjson.loads, '[{"a": 1}, {"a": "x"}]', type=list[Early]),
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


def test_many_threads_with_models_made_here():
    """All of them read the same documents with the same plans at the same time."""
    jobs = [(list[KeepsMore], '[{"a": 1}, {"a": 2, "b": [1.5], "e": "f"}]'), (list[Dated], MANY_DATES), (list[Cat | Dog], json.dumps([CAT, DOG, CAT] * 20)), (list[Row3], "[[1, 2], [], [3]]"),
            (list[Order], ORDERS), (list[Order], ORDERS.replace(b'"id": 50,', b'"id": "x",'))]
    right = [outcome(pydantic.TypeAdapter(kind).validate_json, text) for kind, text in jobs]
    wrong, start = [], threading.Barrier(8)

    def work(number):
        rng = random.Random(number)
        start.wait()
        for _ in range(30 * ROUNDS):
            i = rng.randrange(len(jobs))
            result = outcome(boltjson.loads, jobs[i][1], type=jobs[i][0])
            is_right = isinstance(result, boltjson.ValidationError) if isinstance(right[i], ValueError) else result == right[i]
            if not is_right:
                wrong.append((jobs[i][0], result))
    threads = [threading.Thread(target=work, args=(number,)) for number in range(8)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert not wrong, wrong[0]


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

    # Nobody knows this class, and that is not about the document.
    for kind in (typing.Annotated["Nowhere", Field(ge=1)], list[typing.Annotated["Nowhere", Field(ge=1)]], typing.Annotated[list["Nowhere"], Field(max_length=2)]):
        for repair in (False, True):
            with pytest.raises(TypeError, match="because pydantic does not know all of it: .*Nowhere"):
                boltjson.loads("[]", type=kind, repair=repair)
    # Without a model in it, there can be only one kind of list in a union.
    with pytest.raises(TypeError, match="nobody can tell which kind of list is meant"):
        boltjson.loads("[]", type=list[str] | list[int])
    # But with one, pydantic can tell.
    assert boltjson.loads('["a"]', type=Names | list[int]) == Names(["a"])
    assert boltjson.loads("[1]", type=Names | list[int]) == [1]
    assert boltjson.loads('{"a": 5}', type=Prices | dict[str, int]) == {"a": 5}
    assert boltjson.loads('{"a": 5}', type=Prices | dict[str, int], repair=True) == {"a": 5}
    assert boltjson.loads('{"Shape": "Round", "names": "a"}', type=Holder, repair=True) == Holder(shape=Shape.ROUND, names=Names(["a"]))
