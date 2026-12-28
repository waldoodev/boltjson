import json
from collections.abc import Callable
from typing import Any, Final, Generic, NamedTuple, TypeVar, final, overload

__all__ = [
    "OPT_APPEND_NEWLINE",
    "OPT_INDENT_2",
    "OPT_NAIVE_UTC",
    "OPT_NON_STR_KEYS",
    "OPT_OMIT_MICROSECONDS",
    "OPT_PASSTHROUGH_DATACLASS",
    "OPT_PASSTHROUGH_DATETIME",
    "OPT_PASSTHROUGH_SUBCLASS",
    "OPT_SERIALIZE_DATACLASS",
    "OPT_SERIALIZE_NUMPY",
    "OPT_SERIALIZE_UUID",
    "OPT_SORT_KEYS",
    "OPT_STRICT_INTEGER",
    "OPT_UTC_Z",
    "Fragment",
    "JSONDecodeError",
    "JSONEncodeError",
    "Loaded",
    "Stream",
    "ValidationError",
    "__version__",
    "dumps",
    "loads",
    "loads_info",
    "repair",
]

__version__: Final[str]

_T = TypeVar("_T")

@overload
def loads(data: bytes | bytearray | memoryview | str, /, *, repair: bool = False) -> Any:
    """Reads a JSON document.

    With `repair=True`, a document that is not valid is repaired first. This finds the JSON in answers of language
    models, closes what is still open, and corrects quotes, commas and much more. Valid documents do not get slower by
    this.

    With a `type`, the result is an object of that type: a dataclass, a `TypedDict`, a `NamedTuple`, a model of
    Pydantic, `list[int]`, `int | None` and so on. Then `repair=True` also takes values that are written in another way than the type says,
    like `"5"` for a number.

    Raises `JSONDecodeError` if the document is not valid, or with `repair=True`, if there is no JSON in it. If it does
    not fit the type, this is a `ValidationError`.
    """

@overload
def loads(data: bytes | bytearray | memoryview | str, /, *, type: type[_T], repair: bool = False) -> _T: ...
@overload
def loads(data: bytes | bytearray | memoryview | str, /, *, type: Any, repair: bool = False) -> Any: ...

class Loaded(NamedTuple, Generic[_T]):
    """What `loads_info` returns."""

    value: _T
    repaired: bool
    """The text was not valid JSON. This is also the case if there was other text around it."""
    incomplete: bool
    """The text ended before the document did, so the end of it can be missing. That is what an answer looks like if the
    model had no tokens left."""

@overload
def loads_info(data: bytes | bytearray | memoryview | str, /) -> Loaded[Any]:
    """Does the same as `loads` with `repair=True`, and also says if the text had to be repaired, and if it ended too early.

    This is only about the text. If there is a `type`, then it does not say which values were converted for it.
    """

@overload
def loads_info(data: bytes | bytearray | memoryview | str, /, *, type: type[_T]) -> Loaded[_T]: ...
@overload
def loads_info(data: bytes | bytearray | memoryview | str, /, *, type: Any) -> Loaded[Any]: ...

def dumps(obj: Any, /, default: Callable[[Any], Any] | None = None, option: int | None = None) -> bytes:
    """Writes a value as JSON, encoded as UTF-8.

    `default` is called for each value of a type that has no JSON. It returns another value to write instead.
    `option` is one or more of the `OPT_` numbers, put together with `|`.

    Raises `JSONEncodeError` if there is something in the value that cannot be written.
    """

def repair(data: bytes | bytearray | memoryview | str, /) -> str:
    """Makes valid JSON of a text that is almost JSON.

    This is what `loads` does with `repair=True` before it reads the document. Text that is valid already stays as it is.

    Raises `JSONDecodeError` if there is no JSON in the text.
    """

@final
class Stream:
    """Reads a document while it is still coming in, like the answer of a language model.

    As long as the text is valid, each byte is read only once, no matter how small the pieces are.

    With `repair=True`, the text can also be everything else that `loads` can repair. After some mistakes, like extra
    commas, it just goes on. After others, the whole text is repaired again whenever somebody looks at `value`.
    """

    def __new__(cls, *, repair: bool = False) -> Stream: ...
    def feed(self, data: bytes | bytearray | memoryview | str, /) -> None:
        """Takes the next piece of the text. It can end anywhere, also in the middle of a character.

        Without `repair=True`, this raises `JSONDecodeError` as soon as the text cannot become a valid document any more.
        """

    @property
    def value(self) -> Any:
        """What the document says until now, or None if there is nothing yet.

        All that is still open is closed here, and a string that is not complete is there as far as it goes. As long as
        the document is valid, this is the same object every time, and it grows.
        """

    def close(self) -> Any:
        """Says that nothing more will come, and returns the document. This is what `loads` returns for the whole text,
        or the same error."""

@final
class Fragment:
    """JSON that is there already. `dumps` copies it to the output as it is, without looking at it."""

    def __new__(cls, contents: bytes | str, /) -> Fragment: ...
    @property
    def contents(self) -> bytes | str: ...

class JSONDecodeError(json.JSONDecodeError):
    """The document is not valid. It has the same attributes as the error of the module `json`."""

class ValidationError(JSONDecodeError):
    """The document is valid, but it does not fit the type."""

    path: tuple[str | int, ...]
    """The way to the value that does not fit, like `("users", 3, "name")`."""

JSONEncodeError = TypeError

OPT_APPEND_NEWLINE: Final[int]
"""The output ends with a new line."""
OPT_INDENT_2: Final[int]
"""One line for each value, and two spaces more for each level."""
OPT_NAIVE_UTC: Final[int]
"""Times without a zone are UTC."""
OPT_NON_STR_KEYS: Final[int]
"""The names in a dict can also be numbers, dates, UUIDs and so on."""
OPT_OMIT_MICROSECONDS: Final[int]
"""Times end with the seconds."""
OPT_PASSTHROUGH_DATACLASS: Final[int]
"""Dataclasses go to `default`."""
OPT_PASSTHROUGH_DATETIME: Final[int]
"""Dates and times go to `default`."""
OPT_PASSTHROUGH_SUBCLASS: Final[int]
"""Classes made from str, int, list and dict go to `default`."""
OPT_SERIALIZE_DATACLASS: Final[int]
"""This is always on. It is only there for code that was written for old versions of orjson."""
OPT_SERIALIZE_NUMPY: Final[int]
"""Writes the arrays and numbers of numpy."""
OPT_SERIALIZE_UUID: Final[int]
"""This is always on. It is only there for code that was written for old versions of orjson."""
OPT_SORT_KEYS: Final[int]
"""The members of a dict come in the order of their names."""
OPT_STRICT_INTEGER: Final[int]
"""Whole numbers with more than 53 bits are an error, because JavaScript would not read them exactly."""
OPT_UTC_Z: Final[int]
"""Times in UTC end with `Z` instead of `+00:00`."""

def _is_direct() -> bool:
    """Does writing read the objects of Python right from memory? It is off if the environment has BOLTJSON_SAFE=1 before
    the first call, or if this is a Python that is not known."""
