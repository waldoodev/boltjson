"""Without `repair=True`, a model is exactly what pydantic makes of the same text. Here, each kind of member gets each kind of value."""
import dataclasses
import datetime
import decimal
import enum
import itertools
import typing
import uuid

import pytest

import boltjson
from things import newer

pydantic = pytest.importorskip("pydantic", minversion="2.10")
from pydantic import (  # noqa: E402
    AfterValidator, AliasChoices, BeforeValidator, Field, RootModel, StringConstraints, WrapValidator, create_model)
from pydantic_core import core_schema  # noqa: E402

pytestmark = pytest.mark.filterwarnings("ignore")
An = typing.Annotated


class Color(enum.Enum):
    RED = "red"
    TWO = 2


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 2**63


class Yes(enum.Enum):
    YES = True
    HALF = 0.5


class Exact(enum.Enum):
    ONE = 1.0
    TEXT = "a"


class Precise:
    """A datetime that refuses more than six digits."""

    @classmethod
    def __get_pydantic_core_schema__(cls, source, handler):
        return core_schema.datetime_schema(microseconds_precision="error")


class Named:
    """A union whose choices have names."""

    @classmethod
    def __get_pydantic_core_schema__(cls, source, handler):
        return core_schema.union_schema([(core_schema.int_schema(), "whole"), (core_schema.str_schema(), "text")])


class Inner(pydantic.BaseModel):
    a: int


class Root(RootModel[list[int]]):
    pass


class RootDefault(RootModel[int]):
    root: int = 5


class RootTree(RootModel["list[RootTree] | int"]):
    pass


class Itself(pydantic.BaseModel):
    a: int = 0
    b: "Itself | None" = None


KINDS = {
    "int": int, "float": float, "str": str, "bool": bool, "None": type(None), "Any": typing.Any, "datetime": datetime.datetime,
    "date": datetime.date, "time": datetime.time, "UUID": uuid.UUID, "Decimal": decimal.Decimal, "Color": Color, "Level": Level,
    "Yes": Yes, "Exact": Exact, "int or None": An[typing.Optional[int], Field()], "text or None": An[typing.Optional[str], Field(title="x")],
    "mood or None": An[typing.Optional[typing.Literal["a", 1]], Field()], "Precise": Precise, "Named": Named, "Inner": Inner, "Root": Root, "RootDefault": RootDefault, "RootTree": RootTree, "Itself": Itself,
    "TypedDict": newer.TypedDict("Told", {"a": int}), "list": list, "list[int]": list[int], "dict": dict, "dict[str, int]": dict[str, int],
    "dict[int, int]": dict[int, int], "dict[Any, int]": dict[typing.Any, int], "dict[long, int]": dict[An[str, Field(min_length=3)], int],
    "dict[short, Any]": dict[An[str, Field(max_length=2)], typing.Any], "set[int]": set[int], "frozenset[str]": frozenset[str],
    "tuple": tuple, "tuple[int]": tuple[int], "tuple[int, ...]": tuple[int, ...], "tuple[int, str]": tuple[int, str],
    "texts": typing.Literal["a", "b"], "numbers": typing.Literal[1, 2], "mixed": typing.Literal[1, "a", None], "true": typing.Literal[True, "a"],
    "huge": typing.Literal[2**63, 5], "huger": typing.Literal[2**64, "x"], "limits": typing.Literal[-(2**63), 2**63 - 1],
    "min 2": An[str, Field(min_length=2)], "max 2": An[str, Field(max_length=2)], "pattern": An[str, Field(pattern="^a")],
    "strip": An[str, StringConstraints(strip_whitespace=True)], "ge 3": An[int, Field(ge=3)], "float ge 3": An[float, Field(ge=3)],
    "strict int": An[int, Field(strict=True)], "strict float": An[float, Field(strict=True)], "strict str": An[str, Field(strict=True)],
    "strict datetime": An[datetime.datetime, Field(strict=True)], "finite": An[float, Field(allow_inf_nan=False)],
    "short list": An[list[int], Field(max_length=1)], "aware": pydantic.AwareDatetime, "naive": pydantic.NaiveDatetime,
}
VALUES = [
    "null", "true", "false", "0", "1", "2", "5", "-1", "1.0", "2.5", "1e2", str(2**63 - 1), str(2**63), str(2**64), str(-(2**63)), str(-(2**63) - 1),
    "9223372036854775808.0", '""', '"a"', '"abc"', '" a "', '"red"', '"1"', '"5"', '"1.5"', '"true"', '"2026-01-05"', '"2026-01-05T10:20:30"',
    '"2026-01-05T10:20:30Z"', '"2026-01-05T10:20:30+01:30"', '"2026-01-05T10:20:30-00:00"', '"2026-01-05T10:20:30.123456789"',
    '"10:20:30"', '"10:20:30.1234567+02:00"', '"2026-13-05"', '"12345678-1234-5678-1234-567812345678"', '"12345678123456781234567812345678"',
    "[]", "[1]", "[1, 2]", '[1, "a"]', '["a", "b"]', "[1, 1]", "[[], [1, []]]", "[null]", '["1"]', "{}", '{"a": 1}', '{"abc": 1}',
    '{"abc": 1, "b": 2}', '{"1": 2}', '{"a": null}', '{"a": 1, "b": {"a": 2, "b": null}}', '{"a": "x"}', '{"root": 5}',
]
SETTINGS = [
    {"strict": True}, {"coerce_numbers_to_str": True}, {"str_max_length": 2}, {"use_enum_values": True}, {"validate_default": True},
    {"extra": "allow"}]


def result_of(read, *args, **options):
    try:
        return repr(read(*args, **options))
    except ValueError:
        return "an error"


def is_the_same(model, texts):
    for text in texts:
        right = result_of(model.model_validate_json, text)
        assert result_of(boltjson.loads, text, type=model) == right, (text, right)


def model_of(kind, default=..., **config):
    return create_model("Model", __config__=config, v=(kind, default))


@pytest.mark.parametrize("name", KINDS)
def test_each_kind_of_member(name):
    kind = KINDS[name]
    is_the_same(model_of(kind), [f'{{"v": {value}}}' for value in VALUES])
    is_the_same(model_of(typing.Optional[kind], None), ["{}", *(f'{{"v": {value}}}' for value in VALUES)])
    is_the_same(model_of(list[kind]), [f'{{"v": [{value}, {value}]}}' for value in VALUES])
    if kind is not type(None):
        is_the_same(RootModel[kind], VALUES)
    for config in SETTINGS:
        is_the_same(model_of(kind, **config), [f'{{"v": {value}}}' for value in VALUES])


@pytest.mark.parametrize("strict", [False, True])
@pytest.mark.parametrize("names", [["ge"], ["gt"], ["le"], ["lt"], ["ge", "le"], ["gt", "lt"], ["ge", "lt"], ["gt", "le"], ["ge", "gt"], ["le", "lt"]], ids="-".join)
def test_values_at_the_limits(names, strict):
    wholes = [-(2**63) - 1, -(2**63), -(2**63) + 1, -5, 0, 5, 2**53, 2**63 - 2, 2**63 - 1, 2**63, 2**64]
    around = sorted({limit + step for limit in wholes for step in (-1, 0, 1)})
    for limits in itertools.product(wholes, repeat=len(names)):
        about = dict(zip(names, limits))
        is_the_same(model_of(An[int, Field(strict=strict, **about)]), [f'{{"v": {value}}}' for value in around + [f'"{value}"' for value in around[::4]]])
    floats = [float("-inf"), -5, -0.0, 0.0, 0.1, 5, 2.0**53, 1e308, float("inf")]
    texts = ["-1e308", "-5.000000000000001", "-5", "-5.0", "-1e-320", "-0.0", "0", "0.0", "1e-320", "0.09999999999999999", "0.1", "0.10000000000000002", "5",
             "5.0", "4.999999999999999", "9007199254740991", "9007199254740992", "9007199254740993", "1e308", "1.7976931348623157e308", '"5"', "true"]
    for limits in itertools.product(floats, repeat=len(names)):
        about = dict(zip(names, limits))
        is_the_same(model_of(An[float, Field(strict=strict, **about)]), [f'{{"v": {value}}}' for value in texts])


def test_limits_that_are_no_whole_numbers():
    for limit in 1.5, 2.0, -0.5, True, decimal.Decimal("1.5"), 1e300:
        for name in "ge", "gt", "le", "lt":
            try:
                model = model_of(An[int, Field(**{name: limit})])
            except Exception:
                continue  # Pydantic itself does not take it.
            is_the_same(model, [f'{{"v": {value}}}' for value in (-1, 0, 1, 2, 3, "2.0", '"2"')])


@pytest.mark.parametrize("about", [
    {"min_length": 0}, {"min_length": 1}, {"min_length": 2}, {"max_length": 0}, {"max_length": 1}, {"max_length": 2}, {"min_length": 1, "max_length": 1},
    {"min_length": 1, "max_length": 2}, {"min_length": 2, "max_length": 1}], ids=str)
def test_how_long_a_value_can_be(about):
    """A text is as long as it has characters, not bytes. Two equal names of a dict count once, and equal values of a set too."""
    texts = ['""', '"a"', '"ab"', '"abc"', '"\U0001f600"', '"\U0001f600\u00e9"', r'"\ud83d\ude00"', r'"\n\u00e9"', r'"\u00e9b\t"']
    is_the_same(model_of(An[str, Field(**about)]), [f'{{"v": {value}}}' for value in texts])
    lists = ["[]", "[1]", "[1, 1]", "[1, 2]", "[1, 1, 1]", "[1, 2, 3]"]
    for kind in list[int], list, set[int], frozenset[int], tuple[int, ...], typing.Sequence[int]:
        is_the_same(model_of(An[kind, Field(**about)]), [f'{{"v": {value}}}' for value in lists])
    dicts = ["{}", '{"a": 1}', '{"a": 1, "a": 2}', '{"a": 1, "b": 2}', '{"a": 1, "b": 2, "a": 3}', '{"a": 1, "b": 2, "c": 3}']
    for kind in dict[str, int], dict, typing.Mapping[str, int]:
        is_the_same(model_of(An[kind, Field(**about)]), [f'{{"v": {value}}}' for value in dicts])


IN_UNIONS = [
    "int", "float", "str", "bool", "None", "Any", "datetime", "UUID", "Color", "Level", "Root", "Inner", "list[int]", "dict[str, int]",
    "dict[long, int]", "tuple[int]", "mixed", "huge", "strict float", "strict int", "min 2", "TypedDict",
    "Yes", "Exact", "int or None", "text or None", "mood or None"]


@pytest.mark.parametrize("first", IN_UNIONS)
def test_unions_of_two_kinds(first):
    """How exactly a value fits decides, and then the order."""
    for second in IN_UNIONS:
        is_the_same(model_of(typing.Union[KINDS[first], KINDS[second]]), [f'{{"v": {value}}}' for value in VALUES])


@pytest.mark.parametrize("defaults", [(1, True), (1, 1.0), (None, False), ("", b""), ([1], (1,)), ([], {}), ([1], [True])], ids=str)
def test_a_default_of_another_type(defaults):
    """The outer model still has the old class inside until it is rebuilt too."""
    class Changed(pydantic.BaseModel):
        x: typing.Any = defaults[0]

    outers = [create_model("Outer", one=(Changed, ...)) for _ in range(2)]
    is_the_same(outers[0], ['{"one": {}}'])
    Changed.model_fields["x"].default = defaults[1]
    Changed.model_rebuild(force=True)
    is_the_same(Changed, ["{}"])
    # One that was read before, one that was only made before, and a new one.
    for outer in (*outers, create_model("Outer", one=(Changed, ...))):
        is_the_same(outer, ['{"one": {}}'])


class Checked(pydantic.BaseModel):
    a: int

    @pydantic.model_validator(mode="after")
    def check(self):
        self.a += 100
        return self


def more(value):
    if isinstance(value, Root):
        return Root([*value.root, 7])
    value.a += 1000
    return value


def double(value):
    return {"a": value["a"] * 2} if isinstance(value, dict) else value


def note(value, info):
    return f"{value} {info.field_name} {None if info.data is None else sorted(info.data)} {info.mode}"


T = typing.TypeVar("T")
SEE_OTHERS = {
    "after": (An[int, AfterValidator(note)], ...), "before": (An[str, BeforeValidator(note)], ...),
    "wrap": (An[int, WrapValidator(lambda value, handler, info: note(handler(value), info))], ...),
    "or None": (An[int, AfterValidator(note)] | None, None), "factory": (typing.Any, Field(default_factory=lambda data: sorted(data)))}


@pytest.mark.parametrize("name", SEE_OTHERS)
def test_functions_that_see_the_other_members(name):
    kind, default = SEE_OTHERS[name]

    class Generic(pydantic.BaseModel, typing.Generic[T]):
        a: T
        v: kind = Field() if default is ... else default

    @pydantic.dataclasses.dataclass
    class GenericRow(typing.Generic[T]):
        a: T
        v: kind = Field() if default is ... else default

    inside = [create_model("One", a=(int, 0), v=(kind, default)), Generic[int], GenericRow[int]]
    alone = []
    if default is ...:
        alone = [newer.TypedDict("Told", {"a": int, "v": kind}), dataclasses.make_dataclass("Plain", [("a", int), ("v", kind)])]
    text = '{"a": 1}' if name == "factory" else '{"a": 1, "v": 5}'
    for one in inside + alone:
        for outer, whole in [
                (create_model("Outer", x=(int, 0), y=(one, ...)), f'{{"x": 1, "y": {text}}}'), (create_model("Outer", y=(list[one], ...)), f'{{"y": [{text}]}}'),
                (create_model("Outer", z=(create_model("Middle", x=(int, 0), y=(one, ...)), ...)), f'{{"z": {{"x": 1, "y": {text}}}}}'), (RootModel[one], text)]:
            is_the_same(outer, [whole])
    for one in inside:
        assert repr(boltjson.loads(text, type=one)) == repr(pydantic.TypeAdapter(one).validate_json(text))
    for one in alone:
        # Each member is read on its own then.
        result = boltjson.loads(text, type=one)
        assert (result if isinstance(result, dict) else vars(result)) == {"a": 1, "v": "5 None None json"}


AROUND = {
    "after": [AfterValidator(more)], "twice": [AfterValidator(more), AfterValidator(more)], "before": [BeforeValidator(double)],
    "both": [BeforeValidator(double), AfterValidator(more)], "wrap": [WrapValidator(lambda value, handler: more(handler(value)))],
    "another type": [AfterValidator(lambda value: [value])]}


@pytest.mark.parametrize("name", AROUND)
def test_functions_around_a_model(name):
    """It is not only the model then, also if the same model is there without them."""
    for inner, value in (Inner, '{"a": 1}'), (Checked, '{"a": 1}'), (Root, "[1]"):
        kind = inner
        for one in AROUND[name]:
            kind = An[kind, one]
        for member, text in [
                (kind, value), (typing.Optional[kind], value), (typing.Union[kind, str], value), (list[kind], f"[{value}, {value}]"),
                (dict[str, kind], f'{{"k": {value}}}')]:
            is_the_same(create_model("Model", v=(member, ...)), [f'{{"v": {text}}}'])
            is_the_same(create_model("Model", u=(inner, ...), v=(member, ...), w=(inner, ...)), [f'{{"u": {value}, "v": {text}, "w": {value}}}'])


@pytest.mark.parametrize("config", [{}, {"validate_default": True}, {"extra": "allow"}, {"frozen": True}], ids=str)
def test_defaults(config):
    makes = [lambda: Field(default_factory=lambda: [7]), lambda: Field(default_factory=list), lambda: Field(default="x", validate_default=True),
             lambda: Field(default=("1", 2), validate_default=True), lambda: Field(default_factory=lambda data: [len(data)])]
    for make in [list, lambda: [1], dict, set, lambda: "x", lambda: None, *makes]:
        model = create_model("Model", __config__=config, a=(int, 1), v=(list[int], make()))
        is_the_same(model, ["{}", '{"v": [1]}', '{"a": 5}', '{"v": null}', '{"v": "x"}'])
        if result_of(boltjson.loads, "{}", type=model) != "an error":
            one, two = (boltjson.loads("{}", type=model).v for _ in range(2))
            assert one is not two or not isinstance(one, (list, dict, set)), "each object needs its own"


@pytest.mark.parametrize("config", [
    {}, {"populate_by_name": True}, {"extra": "allow"}, {"extra": "forbid"}, {"extra": "allow", "populate_by_name": True}], ids=str)
def test_names_that_several_members_have(config):
    members = [
        ({"alias": "x"}, {"alias": "x"}), ({"alias": "b"}, {}), ({"validation_alias": AliasChoices("x", "y")}, {}), ({"alias": "b"}, {"alias": "a"}),
        ({"validation_alias": AliasChoices("x", "y")}, {"validation_alias": AliasChoices("y", "z")})]
    texts = ['{"x": 1, "x": 2}', '{"x": "q", "x": 2}', '{"y": "q", "x": 2}', '{"x": 2, "y": "q"}', '{"a": "q", "x": 1}', '{"x": 1, "a": "q"}']
    for size in range(4):
        for names in itertools.permutations("abxyz", size):
            texts.append("{%s}" % ", ".join(f'"{name}": {at}' for at, name in enumerate(names, 1)))
    for first, second in members:
        is_the_same(create_model("Model", __config__=config, a=(int, Field(**first)), b=(int, Field(**second))), texts)
