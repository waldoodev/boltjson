"""The same type can be written in many ways: as a `NewType`, with something said about it, as an alias, or as a type variable. The
results have to be the same everywhere, also if a member is missing or if something has to be put right."""
import collections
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

try:
    import pydantic
except ImportError:
    pydantic = None

T = typing.TypeVar("T")
Color = enum.Enum("Color", {"RED": "red", "TWO": 2, "HALF": 2.5})
User = dataclasses.make_dataclass("User", [("user_name", str), ("age", int, 0)])
Cat = dataclasses.make_dataclass("Cat", [("kind", typing.Literal["cat"]), ("lives", int, 9)])
Dog = dataclasses.make_dataclass("Dog", [("kind", typing.Literal["dog"]), ("user_name", str, "")])
Told = newer.TypedDict("Told", {"user_name": str})
Pair = typing.NamedTuple("Pair", [("user_name", str), ("age", int)])
KINDS = {
    "Any": typing.Any, "object": object, "int": int, "float": float, "str": str, "bool": bool, "date": datetime.date, "UUID": uuid.UUID, "Decimal": decimal.Decimal,
    "Color": Color, "Literal": typing.Literal["a b", 1], "User": User, "Cat | Dog": Cat | Dog, "Told": Told, "Pair": Pair, "User | dict": User | dict[str, int],
    "int | None": int | None, "User | None": User | None, "int | str": int | str, "list[int]": list[int], "list[Any]": list[typing.Any], "list[User]": list[User],
    "dict[str, int]": dict[str, int], "dict[str, User]": dict[str, User], "dict[int, str]": dict[int, str], "dict": dict, "tuple[int, str]": tuple[int, str],
    "set[int]": set[int], "deque[int]": collections.deque[int]}
if pydantic:
    Model = pydantic.create_model("Model", user_name=(str, ...), age=(int, 0))
    Free = pydantic.create_model("Free", __config__={"extra": "allow"}, age=(int, 0))
    KINDS |= {"Model": Model, "Free": Free, "Model | Free": Model | Free, "Model | None": Model | None}
VALUES = [
    None, "null", "5", "2.0", "2.5", '"5"', '"A B"', '"RED"', "true", '"2026-1-5"', '"12345678-1234-5678-1234-567812345678"', "[]", '["5"]', '[5, "a"]', "[null, 5]", "{}", '{"userName": "a"}',
    '{"user_name": "a", "age": "5"}', '{"user_name": 5}', '[{"user_name": "a"}]', '{"users": [{"User_Name": "a"}]}', '{"k": {"user_name": "a"}}', '{"kind": "Cat"}',
    '{"kind": "dog", "UserName": "x"}', '{"a": 5}', '{"5": "a"}', '"{\\"user_name\\": \\"a\\"}"', '{"kind": "bird"}']


@dataclasses.dataclass
class Box(typing.Generic[T]):
    it: T
    b: int = 0


def other_names(kind):
    yield typing.NewType("Other", kind)
    yield typing.Annotated[kind, "only for people"]
    if hasattr(newer, "TypeAliasType"):
        yield newer.TypeAliasType("Alias", kind)
        yield newer.TypeAliasType("Of", T, type_params=(T,))[kind]
        yield typing.Annotated[newer.TypeAliasType("Alias", typing.NewType("Other", kind)), "only for people"]
    if kind is typing.Any:
        yield T
    else:
        yield typing.TypeVar("B", bound=kind)


def places(kind):
    """Types with this one inside, and what a document for them looks like."""
    row = dataclasses.make_dataclass("Row", [("it", kind), ("b", int, 0)])
    yield kind, "%s"
    yield row, '{"it": %s}'
    yield dataclasses.make_dataclass("Row", [("it", typing.Optional[kind]), ("b", int, 0)]), '{"it": %s, "b": "5"}'
    yield newer.TypedDict("Row", {"it": kind}), '{"it": %s}'
    yield typing.NamedTuple("Row", [("it", kind)]), "[%s]"
    yield list[kind], '[%s, "x"]'
    yield dict[str, kind], '{"k": %s}'
    yield tuple[kind, int], '[%s, "5"]'
    yield Box[kind], '{"it": %s, "b": "5"}'
    if pydantic:
        yield pydantic.create_model("Row", it=(kind, ...), b=(int, 0)), '{"it": %s}'
        yield pydantic.create_model("Row", it=(typing.Optional[kind], None), b=(int, 0)), '{"it": %s, "b": "5"}'
        yield pydantic.create_model("Row", o=(row, ...)), '{"o": {"it": %s, "b": "5"}}'


def result_of(kind, text, repair):
    try:
        return repr(boltjson.loads(text, type=kind, repair=repair))
    except boltjson.JSONDecodeError as error:
        return f"an error at {getattr(error, 'path', None)}"


@pytest.mark.parametrize("name", KINDS)
def test_other_names_for_the_same_type(name):
    kind = KINDS[name]
    texts, right = [], []
    for one, form in places(kind):
        # Without a value, the member is missing.
        texts.append([form % value if value else "{}" for value in VALUES])
        right.append([result_of(one, text, repair) for text, repair in itertools.product(texts[-1], (False, True))])
    assert any(not result.startswith("an error") for result in right[0])
    for other in other_names(kind):
        for (one, _), documents, wanted in zip(places(other), texts, right):
            for (text, repair), result in zip(itertools.product(documents, (False, True)), wanted):
                assert result_of(one, text, repair) == result, (other, one, text, repair)
