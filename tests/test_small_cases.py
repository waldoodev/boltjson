"""Small documents where it matters that every little thing about classes in unions is right, see docs/types.md.

A program has put mistakes into the code, one after the other, and compared what becomes of many random documents. Where that
was not the same, but no test had noticed the mistake, it left out everything that did not matter. This is what was left. It
does not know what is right, so somebody has looked at each of these results."""
import ast
import dataclasses
import json
import typing

import pytest

import boltjson
from things import newer

try:
    import pydantic
    from pydantic.alias_generators import to_camel
except ImportError:
    pydantic = to_camel = None

# What can be there before the name of a class. Without any of them, it is a dataclass.
CONFIGS = {
    "model": {}, "open": {"extra": "allow"}, "closed": {"extra": "forbid"}, "strict": {"strict": True}, "camel": {"alias_generator": to_camel, "populate_by_name": True}}


def a_class(how, name, members):
    """A new class. For each member, there is its type, and if it is needed."""
    if how == "":
        return dataclasses.make_dataclass(name, [(one, kind) if is_needed else (one, kind, dataclasses.field(default=None)) for one, (kind, is_needed) in members.items()])
    if how == "dict":
        return newer.TypedDict(name, {one: kind if is_needed else newer.NotRequired[kind] for one, (kind, is_needed) in members.items()})
    if how == "tuple":
        made = typing.NamedTuple(name, [(one, kind) for one, (kind, _) in members.items()])
        made._field_defaults = {one: None for one, (_, is_needed) in members.items() if not is_needed}
        made.__new__.__defaults__ = (None,) * len(made._field_defaults)
        return made
    config = pydantic.ConfigDict(**CONFIGS[how])
    return pydantic.create_model(name, __config__=config, **{one: (kind, ... if is_needed else None) for one, (kind, is_needed) in members.items()})


def names_of(classes):
    """Makes classes of a text like `A(x: int); model B(a: A | None, b: str = None)`."""
    names = {"Any": typing.Any, "Literal": typing.Literal}
    for one in filter(None, classes.split("; ")):
        how, _, name = one.partition("(")[0].rpartition(" ")
        [function] = ast.parse(f"def {one.removeprefix(how).strip()}: pass").body
        members, needed = function.args.args, len(function.args.args) - len(function.args.defaults)
        kinds = {member.arg: (eval(ast.unparse(member.annotation), names), i < needed) for i, member in enumerate(members)}
        names[name] = a_class(how, name, kinds)
    return names


def result_of(kind, text, repair):
    """What becomes of the text, or the way to the error."""
    try:
        return repr(boltjson.loads(text, type=kind, repair=repair))
    except boltjson.ValidationError as error:
        return list(error.path)


# The classes, the type, the document, what becomes of it, and what becomes of it with `repair=True`, if that is not the same. A
# list is the way to the member that is wrong.
CASES = [
    ('C(); D(); E(a: int = None); A(l: tuple[C, D | E] = None); B(c: int = None)', 'A | B', '{"L": [{}, {"a": {}}], "c": 1}', 'B(c=1)'),
    ('C(); D(b: int = None); A(y: D = None); B(y: dict[str, C], b: str = None)', 'list[A | B]', '[{"y": {"b": 1}}, {"b": 1, "y": {}}]', '[A(y=D(b=1)), A(y=D(b=None))]', "[A(y=D(b=1)), B(y={}, b='1')]"),
    ('D(); C(m: D = None); A(l: list[C | dict[str, int]] = None, x: dict[str, int] = None); B(l: Any = None)', 'A | B', '{"l": [{"m": [{}]}], "x": {}}', "B(l=[{'m': [{}]}])", 'A(l=[C(m=D())], x={})'),
    ('E(b: int = None); A(x: E = None, c: int = None); D(b: int = None); C(x: D = None); B(x: C = None)', 'A | B', '{"x": {"x": {"b": 19.0}}, "c": 1}', 'A(x=E(b=None), c=1)', 'A(x=E(b=19), c=1)'),
    ('C(c: int = None); A(m: C); B(c: int = None)', 'list[A | B]', '[{"M": [{"x": {"c": 1}}]}, {"m": [{}], "C": null}]', '[B(c=None), B(c=None)]', '[A(m=C(c=1)), B(c=None)]'),
    ('D(a: int = None, b: int = None); C(m: list[D] = None); A(l: list[C] = None, x: dict[str, int] = None); B(l: Any = None)', 'A | B', '{"l": [{"m": [{"A": "9"}], "m": [{"b": " 87"}]}], "x": {}}', "B(l=[{'m': [{'b': ' 87'}]}])", 'A(l=[C(m=[D(a=None, b=87)])], x={})'),
    ('A(d: Any = None); B(c: int = None)', 'A | dict[str, B]', '{"D": {"a": {}}}', "{'D': B(c=None)}", "A(d={'a': {}})"),
    ('F(); G(a: int = None); E(m: tuple[F, G] = None); A(x: E = None, l: int = None); C(l: Any = None, c: int = None); D(); B(x: C | dict[str, D] = None)', 'A | B', '{"x": {"m": [{}, {"a": 1}], "c": 1, "l": [{"z": 1}]}}', "B(x=C(l=[{'z': 1}], c=1))"),
    ('E(m: Any = None, b: int = None); B(y: E = None, d: Any = None); D(a: int = None, b: int = None); C(y: D = None); A(y: Any)', 'B | C | A', '{"y": {"m": [], "a": 1, "b": null}, "d": {}}', "A(y={'m': [], 'a': 1, 'b': None})"),
    ('D(c: int = None); C(b: int = None); A(y: int = None, d: dict[str, D] = None); dict B(y: C = None, d: Any = None, m: Any = None)', 'A | B', '{"y": {}, "m": [], "d": {"ZZ": {"c": 1}}}', "{'y': C(b=None), 'm': [], 'd': {'ZZ': {'c': 1}}}"),
    ('A(b: int = None, x: Any = None); C(c: int = None); B(b: int = None, x: C = None)', 'A | B', '{"x": {"X": {"c": 1}}, "b": null}', [], "A(b=None, x={'X': {'c': 1}})"),
    ('E(a: int = None); A(y: E = None); D(a: int = None); C(y: D = None, a: int = None); B(y: C = None)', 'A | B', '{"y": {"y": {"k": {"a": 1}}}}', 'B(y=C(y=D(a=None), a=None))', 'B(y=C(y=D(a=1), a=None))'),
    ('F(x: Any = None); A(X: F = None); C(); E(); D(X: E = None); B(d: C = None, X: D = None)', 'A | B', '{"d": {}, "X": {"x": {"X": {}}}}', "A(X=F(x={'X': {}}))", 'B(d=C(), X=D(X=E()))'),
    ('D(c: Any = None); C(a: int = None, b: int = None); A(m: tuple[D | dict[str, int], C]); B(m: list[C] = None)', 'A | B', '{"m": [{"b": "5", "c": 1, "a": 1}, {"b": 1}]}', 'A(m=(D(c=1), C(a=None, b=1)))', 'B(m=[C(a=1, b=5), C(a=None, b=1)])'),
    ('E(); F(c: Any = None); D(a: int = None, b: int = None); B(m: tuple[E | F | dict[str, int], D]); C(m: list[D] = None, b: int = None); A(b: int, m: tuple[E | F | dict[str, int], D] = None)', 'B | C | A', '{"b": 1, "m": [{"b": "5", "c": 1, "a": 1}, {"b": 1}]}', 'A(b=1, m=(F(c=1), D(a=None, b=1)))', 'C(m=[D(a=1, b=5), D(a=None, b=1)], b=1)'),
    ('C(b: int); F(); E(); D(x: int); A(x: C, d: dict[str, C | D] = None); B(d: dict[str, C | D], l: tuple[dict[str, D], E], x: F = None)', 'A | B', '{"l": [], "d": {"a": {}}, "x": {"b": 1}}', ['d', 'a'], ['l']),
    ('D(a: str = None); A(b: int, l: Any = None, x: D = None); C(c: str = None, b: int = None); B(x: C, b: int = None, l: int = None)', 'A | B', '{"b": 1, "x": {"a": 1, "c": 1}}', ['x', 'a'], "A(b=1, l=None, x=D(a='1'))"),
    ('D(v: float); E(c: int = None); A(v: float); B(d: D | E)', 'A | B', '{"v": 1, "d": {"v": {}}}', 'A(v=1.0)'),
    ('D(v: float); E(c: int = None); A(v: float); B(d: D | E)', 'A | B', '{"V": 1, "d": {"V": {}}}', 'B(d=E(c=None))', 'A(v=1.0)'),
    ('model D(v: float); model E(c: int | None, w: int = None); model A(v: float, o: D = None); model B(d: D | E | None, w: int = None)', 'A | B', '{"V": 1, "d": {"V": {}}}', ['v'], 'A(v=1.0, o=None)'),
]


@pytest.mark.parametrize("case", CASES, ids=lambda case: " ".join(case[:3]))
def test_small_cases(case):
    classes, kind, text, strict, *other = case
    if pydantic is None and any(f"{how} " in classes for how in CONFIGS):
        pytest.skip("this needs pydantic")
    kind = eval(kind, names_of(classes))
    json.loads(text)
    assert result_of(kind, text, False) == strict
    assert result_of(kind, text, True) == (other[0] if other else strict)
