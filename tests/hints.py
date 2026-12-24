"""Nobody runs this. Type checkers have to agree with what it says: `mypy --strict tests/hints.py`"""
from __future__ import annotations

import dataclasses
import typing
from typing import Any, assert_type

import boltjson


@dataclasses.dataclass
class User:
    name: str


class Movie(typing.TypedDict):
    title: str


assert_type(boltjson.loads("5"), Any)
assert_type(boltjson.loads(b"5", repair=True), Any)
assert_type(boltjson.loads("5", type=int), int)
assert_type(boltjson.loads(bytearray(b"{}"), type=User), User)
assert_type(boltjson.loads(b"{}", type=Movie, repair=True), Movie)
assert_type(boltjson.loads(memoryview(b"[]"), type=list[User], repair=True), list[User])
assert_type(boltjson.loads("{}", type=dict[str, tuple[int, ...]]), dict[str, tuple[int, ...]])
# This is no class, so nobody knows what comes out. But it is fine to use it.
assert_type(boltjson.loads('"a"', type=typing.Literal["a", "b"]), Any)

user: User | None = boltjson.loads("null", type=User | None)
try:
    boltjson.loads("{}", type=User)
except boltjson.ValidationError as error:
    assert_type(error.path, tuple[str | int, ...])
    assert_type(error.pos, int)

assert_type(boltjson.dumps(user), bytes)
assert_type(boltjson.repair("{a: 1"), str)
assert_type(boltjson.Stream().value, Any)
