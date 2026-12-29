"""Random models of pydantic, with random documents for them. What comes out has to be exactly what pydantic makes of the same
text. Simple models are made by boltjson itself, and nobody must be able to see which ones that are."""
import collections
import collections.abc
import dataclasses
import datetime
import decimal
import enum
import ipaddress
import json
import pathlib
import random
import re
import typing
import uuid

import pytest

import boltjson
from boltjson._typed import describe
from boltjson._typed.models import can_make
from things import ROUNDS, SEED, newer

pydantic = pytest.importorskip("pydantic", minversion="2.10")
from pydantic import (  # noqa: E402
    AfterValidator, AliasChoices, AliasPath, AwareDatetime, BaseModel, BeforeValidator, Discriminator, Field, HttpUrl, Json, JsonValue, PastDate,
    PlainValidator, PrivateAttr, RootModel, SecretStr, StringConstraints, TypeAdapter, WrapValidator, model_validator)
from pydantic.alias_generators import to_camel  # noqa: E402
from pydantic.dataclasses import dataclass as checked_dataclass  # noqa: E402

T = typing.TypeVar("T")
Annotated, Literal, Optional, Union = typing.Annotated, typing.Literal, typing.Optional, typing.Union

WHOLES = ["0", "1", "5", "-3", "7", "42", "99", "-0", str(2**63 - 1), str(-2**63), str(2**63), str(10**29 + 7)]
FLOATS = ["0.5", "1.0", "-0.0", "2.5", "9.99", "1e2", "1E-3", "-7.25", "5e-324", "1e300", "0.1", "12345678.9", "5.0"]
TEXTS = ['""', '"a"', '"b"', '"abc"', '"abcdef"', '"5"', '" 5 "', '"2.5"', '"true"', '"x y"', '" a "', '"żółw"', r'"\u017c"', '"😀😀"', r'"\ud83d\ude00"',
         r'"a\nb"', '"red"', '"RED"', '"other"', r'"\u0061"']
TIMES = ['"2026-12-24T10:00:00Z"', '"2026-12-24T10:00:00"', '"2026-12-24T10:00:00.123456+02:00"', '"2026-12-24"', '"1994-05-17"', '"10:00"', '"10:00:00.5"',
         '"PT5S"', '"P1DT2H"', '"1 day, 00:00:05"', "1735000000", "1.5"]
ODD = ['"12345678-1234-4234-8234-123456789012"', '"http://a.b/c"', '"127.0.0.1"', '"[1, 2]"', '"1.50"', '"abc/def"', '"null"', '"e30="']
REST = ["true", "false", "null", "[]", "{}", "[1]", '["a"]', "[[]]", '{"a": 1}', '{"a": {"b": [1, null]}}', "[null]", '[1, 2.5, "x"]', "[1, 1]"]
ALL = [*WHOLES, *FLOATS, *TEXTS, *TIMES, *ODD, *REST, *REST]


class Color(str, enum.Enum):
    RED = "red"
    BLUE = "blue"
    CRIMSON = "red"


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 5


class Odd(enum.Enum):
    A = 1
    B = "1"
    C = 1.5
    D = None


class Kind(enum.Enum):
    A = "a"
    B = "b"

    @classmethod
    def _missing_(cls, value):
        return cls.B if value == "other" else None


class Flags(enum.IntFlag):
    A = 1
    B = 4


CALLS = []


def double(value):
    CALLS.append(repr(value))
    return value * 2


def refuse(value):
    CALLS.append(repr(value))
    if value in (5, "a", 0.5, [1], {"a": 1}):
        raise ValueError("not this one")
    return value


def fail(value):
    if value in (5, "a", 0.5):
        raise KeyError("this is no problem of the value")
    return [value]


def nothing(value):
    return NotImplemented


def look(value, info):
    return value, info.field_name, sorted(info.data or ()), info.mode


def early(value):
    return value.strip() if isinstance(value, str) else value


def around(value, handler):
    return [handler(value)]


UserId = typing.NewType("UserId", int)
# A type for one value, and texts that are fine for it.
SIMPLE = [
    (int, WHOLES), (float, FLOATS + WHOLES), (str, TEXTS), (bool, ["true", "false"]), (int, WHOLES), (float, FLOATS + WHOLES), (str, TEXTS), (bool, ["true", "false"]),
    (None, ["null"]), (typing.Any, ALL), (object, ALL), (UserId, WHOLES), (JsonValue, ALL),
    (Annotated[int, Field(ge=0, lt=100)], WHOLES), (Annotated[int, Field(gt=-3, le=7)], WHOLES), (Annotated[int, Field(multiple_of=5)], WHOLES), (Annotated[int, Field(ge=2**63)], WHOLES),
    (Annotated[float, Field(ge=0, lt=10)], FLOATS), (Annotated[float, Field(gt=0.5)], FLOATS), (Annotated[float, Field(allow_inf_nan=False)], FLOATS), (Annotated[float, Field(le=2.5, gt=-7.25)], FLOATS),
    (Annotated[str, Field(min_length=1, max_length=3)], TEXTS), (Annotated[str, Field(max_length=2)], TEXTS), (Annotated[str, Field(pattern="^a")], TEXTS),
    (Annotated[str, StringConstraints(strip_whitespace=True, to_upper=True)], TEXTS), (pydantic.StrictInt, WHOLES), (pydantic.StrictFloat, FLOATS), (pydantic.StrictStr, TEXTS), (pydantic.StrictBool, ["true"]),
    (Literal["a", "b", 5], ['"a"', '"b"', "5", r'"\u0061"']), (Literal["a"], ['"a"']), (Literal[1, 5, 7], ["1", "5", "7"]), (Literal[True, None, "a"], ["true", "null", '"a"']), (Literal[Color.RED, "other"], ['"red"', '"other"']),
    (Color, ['"red"', '"blue"']), (Level, ["1", "5"]), (Odd, ["1", '"1"', "1.5", "null"]), (Kind, ['"a"', '"b"', '"other"']), (Flags, ["1", "4", "5"]),
    (datetime.datetime, TIMES), (datetime.date, TIMES), (datetime.time, TIMES), (datetime.timedelta, TIMES), (AwareDatetime, TIMES), (PastDate, TIMES),
    (decimal.Decimal, FLOATS + WHOLES), (Annotated[decimal.Decimal, Field(max_digits=4, decimal_places=2)], FLOATS), (uuid.UUID, ODD), (bytes, TEXTS), (HttpUrl, ODD), (ipaddress.IPv4Address, ODD), (pathlib.PurePosixPath, ODD),
    (SecretStr, TEXTS), (Json[list[int]], ODD), (pydantic.ByteSize, WHOLES),
    (Annotated[int, AfterValidator(double)], WHOLES), (Annotated[str, AfterValidator(refuse)], TEXTS), (Annotated[float, AfterValidator(fail)], FLOATS), (Annotated[int, AfterValidator(nothing)], WHOLES),
    (Annotated[int, AfterValidator(look)], WHOLES), (Annotated[str, AfterValidator(double), AfterValidator(refuse)], TEXTS), (Annotated[datetime.date, AfterValidator(refuse)], TIMES),
    (Annotated[Optional[int], AfterValidator(refuse)], [*WHOLES, "null"]), (Annotated[Color, AfterValidator(double)], ['"red"', '"blue"']),
    (Annotated[int, BeforeValidator(early)], [*WHOLES, '" 5 "']), (Annotated[int, PlainValidator(double)], WHOLES), (Annotated[int, WrapValidator(around)], WHOLES),
]


CALM = [(kind, fine) for kind, fine in SIMPLE if not re.search("function (double|fail)", str(kind))]


@checked_dataclass
class Row:
    row_id: int
    tags: list[str] = Field(default_factory=list)


@dataclasses.dataclass
class Plain:
    size: int
    name: str = "x"


class Point(typing.NamedTuple):
    x: int
    y: str = "x"


class Person(newer.TypedDict):
    first_name: str
    age: newer.NotRequired[int]


class Page(BaseModel, typing.Generic[T]):
    content: T
    next_page: int | None = None


class Names(RootModel[list[str]]):
    pass


class Numbers(RootModel[dict[str, int]]):
    pass


CLASSES = [
    (Row, ['{"row_id": 5}', '{"row_id": 5, "tags": ["a"]}', '{"row_id": "5", "x": 1}']), (Plain, ['{"size": 5}', '{"size": 1, "name": "a"}']), (Point, ["[1]", '[1, "a"]', '{"x": 1}']),
    (Person, ['{"first_name": "a"}', '{"first_name": "a", "age": 5}']), (Names, ["[]", '["a", "b"]']), (Numbers, ["{}", '{"a": 1}']),
]


def texts(*choices):
    return lambda rng, deep: rng.choice(choices)


def any_type(rng, depth):
    """Returns a type, and a function that makes a text for it."""
    how = rng.random()
    if depth <= 0 or how < 0.45:
        kind, fine = rng.choice(CALM if rng.is_calm else SIMPLE)
        return kind, texts(*fine)
    if how < 0.7:
        return collection(rng, depth)
    if how < 0.8:
        kinds = [any_type(rng, depth - 1) for _ in range(rng.choice([1, 2, 2, 3]))]
        members = [kind for kind, _ in kinds]
        kind = Union[(*members, None)] if rng.random() < 0.6 else Union[tuple(members)]
        if rng.random() < 0.1:
            kind = Annotated[kind, Field(union_mode="left_to_right")]
        return kind, lambda rng, deep: "null" if rng.random() < 0.2 else rng.choice(kinds)[1](rng, deep)
    if how < 0.85:
        kind, fine = rng.choice(CLASSES)
        return kind, texts(*fine)
    if how < 0.88:
        kind, make = any_type(rng, depth - 1)
        return Page[kind], lambda rng, deep: f'{{"content": {make(rng, deep)}, "next_page": {rng.choice(["null", "5"])}}}'
    if how < 0.92:
        return tagged(rng, depth)
    return root_model(rng, depth) if how < 0.94 else model(rng, depth)


def collection(rng, depth):
    (kind, make), (other, make_other) = any_type(rng, depth - 1), any_type(rng, depth - 1)

    def items(rng, deep):
        return [make(rng, deep) for _ in range(rng.choice([0, 1, 1, 2, 3, 4, 9]))]

    def in_list(rng, deep):
        return "[" + rng.choice([", ", ",", " ,\n"]).join(items(rng, deep)) + "]"

    def in_dict(rng, deep):
        names = rng.choice([['"a"', '"b"', r'"\u0061"', '"ż"', '"a b"', '""'], ['"1"', '"5"', '"-3"', '"red"', '"2026-12-24"']])
        return "{" + ", ".join(f"{rng.choice(names)}: {value}" for value in items(rng, deep)) + "}"

    limits = {name: rng.randrange(4) for name in ("min_length", "max_length") if rng.random() < 0.6}
    return rng.choice([
        lambda: (list[kind], in_list), lambda: (list[kind], in_list), lambda: (list, in_list), lambda: (set[kind], in_list), lambda: (frozenset[kind], in_list),
        lambda: (tuple[kind, ...], in_list), lambda: (tuple[kind, other], lambda rng, deep: f"[{make(rng, deep)}, {make_other(rng, deep)}]"), lambda: (tuple[()], texts("[]")),
        # In some unions, pydantic calls a function for the items of a deque once more, with its own result (2.13).
        lambda: (collections.abc.Sequence[kind], in_list), lambda: ((list if "double" in str(kind) else collections.deque)[kind], in_list), lambda: (dict[str, kind], in_dict), lambda: (dict[str, kind], in_dict), lambda: (dict, in_dict),
        lambda: (dict[int, kind], in_dict), lambda: (dict[Color, kind], in_dict), lambda: (collections.abc.Mapping[str, kind], in_dict), lambda: (collections.OrderedDict[str, kind], in_dict),
        lambda: (Annotated[list[kind], Field(**limits)], in_list), lambda: (Annotated[dict[str, kind], Field(**limits)], in_dict), lambda: (Annotated[set[kind], Field(**limits)], in_list),
        lambda: (Annotated[list[kind], AfterValidator(double)], in_list), lambda: (Annotated[dict[str, kind], AfterValidator(refuse)], in_dict), lambda: (Annotated[list[kind], AfterValidator(look)], in_list),
        lambda: (Annotated[list[kind], pydantic.Strict()], in_list), lambda: (Annotated[tuple[kind, ...], AfterValidator(refuse)], in_list),
    ])()


class Private(BaseModel):
    _seen: int = PrivateAttr(default=3)
    _all: list = PrivateAttr(default_factory=list)


class Afterwards(BaseModel):
    _names: str = ""

    def model_post_init(self, context):
        self._names = ",".join(sorted(self.model_fields_set))


class Checked(BaseModel):
    @model_validator(mode="after")
    def check(self):
        if len(self.model_fields_set) == 2:
            raise ValueError("not two of them")
        return self


class CheckedTwice(BaseModel):
    _marks: list = PrivateAttr(default_factory=list)

    # Pydantic calls these once more for a model that has itself inside, if that is inside of another type (2.13).
    @model_validator(mode="after")
    def first(self):
        self._marks = [1]
        return self

    @model_validator(mode="after")
    def second(self):
        self._marks = [*self._marks, 2]
        return self


class CheckedWithInfo(BaseModel):
    _mode: str = ""

    @model_validator(mode="after")
    def check(self, info):
        self._mode = info.mode
        return self


class CheckedBefore(BaseModel):
    @model_validator(mode="before")
    @classmethod
    def check(cls, values):
        return {name: value for name, value in values.items() if name != "b"} if isinstance(values, dict) else values


class CheckedAround(BaseModel):
    @model_validator(mode="wrap")
    @classmethod
    def check(cls, values, handler):
        return handler(values)


class Overridden(BaseModel):
    @classmethod
    def model_validate_json(cls, data, **options):
        return super().model_validate_json(data, **options).model_copy()


BASES = [Private, Afterwards, Checked, CheckedTwice, CheckedWithInfo, CheckedBefore, CheckedAround, Overridden]
NAMES = ["a", "b", "first_name", "item_count", "kind", "type", "x"]
SETTINGS = [
    {"extra": "forbid"}, {"extra": "forbid"}, {"extra": "allow"}, {"extra": "ignore"}, {"populate_by_name": True}, {"validate_by_name": True}, {"validate_by_name": True, "validate_by_alias": False}, {"strict": True},
    {"frozen": True}, {"alias_generator": to_camel}, {"alias_generator": to_camel, "populate_by_name": True}, {"str_strip_whitespace": True}, {"str_to_upper": True}, {"str_max_length": 3}, {"coerce_numbers_to_str": True},
    {"use_enum_values": True}, {"validate_default": True}, {"revalidate_instances": "always"}, {"allow_inf_nan": False}, {"from_attributes": True}, {"loc_by_alias": False}, {"title": "A model"}, {"use_attribute_docstrings": True},
]
DEFAULTS = [None, 5, "a", 1.5, [], {}, [1, []], {"a": []}, (1, 2), Color.RED, set(), Plain(5)]


class Random(random.Random):
    """If this `is_tidy`, all names in the documents are those that the models expect. Values can still be wrong."""
    is_tidy = False
    # In a union, pydantic calls the functions of all models, also with values that are for another one. Boltjson does not do
    # that if a member says which model it is. So there must not be functions that fail with something else than a ValueError.
    is_calm = False


def settings(rng):
    config = {}
    while rng.random() < 0.35:
        config.update(rng.choice(SETTINGS))
    if rng.is_tidy:
        config = {name: value for name, value in config.items() if name not in ("alias_generator", "validate_by_alias")}
    return config


def field(rng, name):
    """How a member is described, and the names that it can have in a document. Some of them do not count."""
    options, names, how = {}, [name], rng.random()
    if how < 0.1:
        options["alias"], names = f"{name}_1", [f"{name}_1", f"{name}_1", name]
    elif how < 0.16:
        options["validation_alias"], names = AliasChoices(f"{name}_1", f"{name}2"), [f"{name}_1", f"{name}2", name]
    elif how < 0.18:
        options["validation_alias"], names = AliasPath(f"{name}_1", 0), [f"{name}_1", name]
    elif how < 0.2:
        options["validation_alias"], names = AliasChoices(f"{name}_1", AliasPath(f"{name}2", "a")), [f"{name}_1", f"{name}2"]
    how = rng.random()
    if how < 0.35:
        options["default"] = rng.choice(DEFAULTS)
    elif how < 0.5:
        options["default_factory"] = rng.choice([list, dict, set, lambda: 5, lambda: [1], lambda data: sorted(data)])
    for name, value in (("strict", True), ("validate_default", True), ("exclude", True), ("frozen", True), ("repr", False), ("deprecated", True)):
        if rng.random() < 0.02:
            options[name] = value
    return Field(**options), names


def text_of(rng, members, deep):
    """An object with most of these members. Sometimes there is more."""
    parts = []
    for names, make in members:
        if rng.random() < 0.9:
            name = names[0] if rng.is_tidy else rng.choice(names[:2] * 4 + names)
            parts.append((name, make(rng, deep) if rng.random() < 0.95 else rng.choice(ALL)))
    if rng.random() < 0.3:
        rng.shuffle(parts)
    if parts and rng.is_tidy and rng.random() < 0.1:
        # A name in another style. The right one is there as well, so nobody knows this one.
        name = rng.choice(parts)[0]
        others = {name.upper(), name.title(), name.replace("_", "-"), to_camel(name)} - {name}
        if others:
            parts.insert(rng.randint(0, len(parts)), (rng.choice(sorted(others)), rng.choice(ALL)))
    while rng.random() < 0.1 and not rng.is_tidy:
        name = rng.choice(["nobody", "", "é", *(name for names, _ in members for name in names)])
        parts.insert(rng.randint(0, len(parts)), (name, rng.choice(ALL)))
    escaped = lambda name: f'"\\u{ord(name[0]):04x}{name[1:]}"' if name and rng.random() < 0.03 else f'"{name}"'
    return "{" + ", ".join(f"{escaped(name)}: {value}" for name, value in parts) + "}"


def model(rng, depth, first=None):
    """A new model, and a function that makes objects for it."""
    members, hints, more = [], {}, {}
    if first:
        hints["kind"], own = first
        members.append((["kind"], own))
    for name in rng.sample([name for name in NAMES if name not in hints], rng.choice([0, 1, 2, 2, 3, 4, 5])):
        if rng.random() < 0.06:
            # The model itself is inside of it.
            kind, make = rng.choice([
                (Optional["Model"], lambda rng, deep: itself(rng, deep - 1) if deep > 0 else "null"),
                (list["Model"], lambda rng, deep: "[" + ", ".join(itself(rng, deep - 1) for _ in range(rng.choice([0, 1, 2, 9] if deep > 0 else [0]))) + "]"),
                (dict[str, "Model"], lambda rng, deep: f'{{"a": {itself(rng, deep - 1)}}}' if deep > 0 else "{}")])
        else:
            kind, make = any_type(rng, depth - 1)
        hints[name] = kind
        if rng.random() < 0.5:
            more[name], names = field(rng, name)
        else:
            names = [name]
        if rng.random() < 0.02:
            names = [*names, to_camel(name)]
        members.append((names, make))
    base = rng.choice(BASES) if rng.random() < 0.2 else BaseModel
    # A member without a default can come after one that has one, because all of them need their names.
    new = type(BaseModel)("Model", (base,), {"__module__": __name__, "__annotations__": hints, "model_config": settings(rng), **more})
    itself = lambda rng, deep: text_of(rng, members, deep)
    return new, itself


def tagged(rng, depth):
    """A member says which one of several models it is."""
    makes, kinds, is_told, was_calm = [], [], rng.random() < 0.6, rng.is_calm
    rng.is_calm = was_calm or not is_told
    for tag in rng.sample(rng.choice([["a", "b", "c", "żółw"], ["a", "ab", "a "], [1, 10, 100], [-1, -10, 1], [1, "1", "a"]]), rng.choice([2, 3])):
        kind, make = model(rng, depth - 1, (Literal[tag], texts(json.dumps(tag, ensure_ascii=False))))
        kinds.append(kind)
        makes.append(make)
    kind, rng.is_calm = Union[tuple(kinds)], was_calm
    if is_told:
        kind = Annotated[kind, rng.choice([Field(discriminator="kind"), Discriminator("kind")])]
    return kind, lambda rng, deep: rng.choice(makes)(rng, deep)


def root_model(rng, depth):
    """A model that is only another name for some type."""
    kind, make = any_type(rng, depth - 1)
    more, options = {}, {name: value for name, value in settings(rng).items() if name != "extra"}
    if rng.random() < 0.2:
        more["check"] = model_validator(mode=rng.choice(["after", "after", "before"]))(lambda value: value)
    if rng.random() < 0.2:
        more["root"], more["__annotations__"] = Field(rng.choice(DEFAULTS)), {"root": kind}
    return type(BaseModel)("Root", (RootModel[kind],), {"__module__": __name__, "model_config": options, **more}), make


class Same:
    """Says nothing at all, but only pydantic knows that."""

    def __get_pydantic_core_schema__(self, source, handler):
        return handler(source)


def all_of(value):
    """Everything that somebody can see of a value."""
    if isinstance(value, BaseModel):
        inside = value.__dict__, value.__pydantic_extra__, value.__pydantic_private__, value.__pydantic_fields_set__
        return type(value), [all_of(one) for one in inside]
    if isinstance(value, dict):
        return type(value), [(all_of(name), all_of(one)) for name, one in value.items()]
    if isinstance(value, (list, tuple, collections.deque)):
        return type(value), [all_of(one) for one in value]
    if isinstance(value, (set, frozenset)):
        return type(value), sorted(repr(all_of(one)) for one in value)
    if dataclasses.is_dataclass(value):
        return type(value), all_of(vars(value))
    return type(value), repr(value), value.get_secret_value() if isinstance(value, SecretStr) else None


def unlike(a, b, way=""):
    """Where two values are not the same, with the type that a model says is there."""
    if type(a) is type(b) and all_of(a) != all_of(b):
        pairs = []
        if isinstance(a, BaseModel):
            pairs = [(f"{way}.{name} ({type(a).__annotations__.get(name)})", a.__dict__[name], b.__dict__.get(name)) for name in a.__dict__]
            pairs += [(f"{way}.{name}", getattr(a, name), getattr(b, name)) for name in ("__pydantic_fields_set__", "__pydantic_extra__", "__pydantic_private__")]
        elif isinstance(a, dict) and list(a) == list(b):
            pairs = [(f"{way}[{name!r}]", a[name], b[name]) for name in a]
        elif isinstance(a, (list, tuple, collections.deque)) and len(a) == len(b):
            pairs = [(f"{way}[{i}]", *pair) for i, pair in enumerate(zip(a, b))]
        for step, one, other in pairs:
            if all_of(one) != all_of(other):
                return unlike(one, other, step)
    return f"{way}: this is {a!r}, but it should be {b!r}"


def outcome(function, *args, **named):
    try:
        return function(*args, **named)
    except Exception as error:
        return error


def is_slip(error):
    """If a `Decimal` is wanted and there is a list of three numbers, Pydantic stumbles over an error of Python. In a union, this is the end,
    even if the object is for another one of the models."""
    return type(error) is ValueError and str(error) == "coefficient must be a tuple of digits"


def errors_of(error):
    return [(one["type"], one["loc"], one["msg"], all_of(one["input"])) for one in error.errors(include_url=False, include_context=False)]


def fail_at_all(value):
    raise KeyError(value)


UNIONS = [
    bool, int, float, str, None, typing.Any, Annotated[int, Field(ge=1)], Annotated[float, Field(ge=1)], Annotated[str, Field(max_length=4)], pydantic.StrictInt, pydantic.StrictFloat,
    Literal[5, 1], Literal["5", "1", "true", "red"], Literal[True, "red", 5], Level, Color, Odd, Kind, decimal.Decimal, datetime.date, list[int], list[Plain], dict[str, int], Plain, Names,
    Optional[Literal[5]], Annotated[int, AfterValidator(double)], Annotated[float, AfterValidator(fail_at_all)], Annotated[Union[int, Literal["red"]], Field(description="both")],
]


@pytest.mark.parametrize("part", range(4))
def test_unions(part):
    """Which one of several types pydantic takes is different for each kind of value."""
    documents = ["true", "0", "1", "5", "-7", "1.0", "5.0", "2.5", '"5"', '"1"', '"red"', '"true"', '"other"', '"2026-12-24"', "null", str(2**64), "[]", "[1]", '["a"]', "{}", '{"a": 1}', '{"size": 5}', '[{"size": 5}]']
    for a in UNIONS[part::4]:
        for b in UNIONS:
            for settings in ({}, {"strict": True}, {"coerce_numbers_to_str": True}):
                kind = type(BaseModel)("Model", (BaseModel,), {"__module__": __name__, "__annotations__": {"x": Union[a, b]}, "model_config": settings})
                for value in documents:
                    text = f'{{"x": {value}}}'
                    right, result = outcome(kind.model_validate_json, text), outcome(boltjson.loads, text, type=kind)
                    if isinstance(right, Exception):
                        assert isinstance(result, Exception), (a, b, settings, text, result, right)
                    else:
                        assert all_of(result) == all_of(right), (a, b, settings, text, unlike(result, right))


def is_made_here(kind):
    return describe(kind, "strict")[3]


def random_models(rng, count):
    """Models that pydantic does not complain about."""
    while count:
        rng.is_tidy = rng.random() < 0.5
        try:
            what = rng.random()
            kind, make = (model if what < 0.7 else root_model if what < 0.8 else any_type)(rng, rng.choice([1, 2, 2, 3]))
            if what > 0.8:
                # Something that is no model, but still for pydantic.
                kind = Annotated[kind, Same()]
            how = rng.random()
            if how < 0.1:
                kind, make = list[kind], in_a_list(make)
            elif how < 0.2:
                kind, make = list[kind], many_alike(make)
            elif how < 0.25:
                kind, make = rng.choice([(dict[str, kind], in_a_dict(make)), (Optional[kind], make), (tuple[kind, ...], in_a_list(make))])
            yield kind, make, TypeAdapter(kind).validate_json
        except (pydantic.errors.PydanticUserError, TypeError, RuntimeError):
            continue
        count -= 1


def in_a_dict(make):
    return lambda rng, deep: "{" + ", ".join(f'"{name}": {make(rng, deep)}' for name in rng.sample("abcdef", rng.choice([0, 1, 5]))) + "}"


def in_a_list(make):
    return lambda rng, deep: "[" + ", ".join(make(rng, deep) for _ in range(rng.choice([0, 1, 9]))) + "]"


def many_alike(make):
    """They all have the same members, but some of the numbers and strings are different."""
    def new(match, rng):
        return str(rng.randrange(10)) if match[0].isdigit() else f'"{rng.choice(["a", "b", "żółw", "5"])}"'

    def texts(rng, deep):
        text, count = make(rng, deep), rng.choice([2, 5, 12, 40])
        pattern = re.compile(r"(?<![\w.+-])\d(?![\w.+-])" if rng.random() < 0.5 else r'(?<=: )"(a|b)"')
        return "[" + ", ".join(pattern.sub(lambda match: new(match, rng), text) if i else text for i in range(count)) + "]"
    return texts


@pytest.mark.filterwarnings("ignore")
@pytest.mark.parametrize("part", range(8))
def test_random_models(part):
    rng, made_here, fine, wrong = Random(SEED * 100 + part), 0, 0, 0
    for kind, make, validate in random_models(rng, 45 * ROUNDS):
        made_here += is_made_here(kind)
        for _ in range(16):
            text = make(rng, 3)
            # Twice, because a `Flag` remembers all numbers that it has seen: `-0.0` is only fine after `0`.
            right = [outcome(validate, text) for _ in range(2)][1]
            result = outcome(boltjson.loads, text if rng.random() < 0.5 else text.encode(), type=kind)
            about = kind, text, unlike(result, right)
            if not isinstance(right, Exception):
                fine += 1
                is_same = not isinstance(result, Exception) and all_of(result) == all_of(right)
                assert is_same, about
                if rng.is_tidy:
                    # There is nothing to repair then.
                    repaired = outcome(boltjson.loads, text, type=kind, repair=True)
                    is_same = not isinstance(repaired, Exception) and all_of(repaired) == all_of(right)
                    assert is_same, (kind, text, unlike(repaired, right))
                continue
            wrong += 1
            assert isinstance(result, Exception) or is_slip(right), about
            if typing.get_origin(kind) in (list, dict, tuple, Union) or is_slip(right):
                continue  # Pydantic reads all of them, but this ends with the first model that is wrong.
            # A function of the user can raise anything. If that can be about the value, the path to it is there as well.
            is_about_value = isinstance(right, (ValueError, TypeError, ArithmeticError))
            assert (type(result) is boltjson.ValidationError) == is_about_value, about
            error = result.__cause__ if is_about_value else result
            if isinstance(right, pydantic.ValidationError):
                assert error is None and text[0] != "{" or errors_of(error) == errors_of(right), about
            else:
                assert type(error) is type(right) and str(error) == str(right), about
    assert made_here >= 15 * ROUNDS * can_make() and fine > 100 * ROUNDS and wrong > 100 * ROUNDS, (made_here, fine, wrong)
