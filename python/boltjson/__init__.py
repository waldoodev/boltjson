"""Fast and safe JSON. It can also repair what language models write, and read it while it is still coming in."""
from collections import namedtuple

from .boltjson import (
    OPT_APPEND_NEWLINE,
    OPT_INDENT_2,
    OPT_NAIVE_UTC,
    OPT_NON_STR_KEYS,
    OPT_OMIT_MICROSECONDS,
    OPT_PASSTHROUGH_DATACLASS,
    OPT_PASSTHROUGH_DATETIME,
    OPT_PASSTHROUGH_SUBCLASS,
    OPT_SERIALIZE_DATACLASS,
    OPT_SERIALIZE_NUMPY,
    OPT_SERIALIZE_UUID,
    OPT_SORT_KEYS,
    OPT_STRICT_INTEGER,
    OPT_UTC_Z,
    Fragment,
    JSONDecodeError,
    JSONEncodeError,
    Stream,
    ValidationError,
    __version__,
    _is_direct,
    _look,
    dumps,
    loads,
    repair,
)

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


class Loaded(namedtuple("Loaded", ("value", "repaired", "incomplete"))):
    """What `loads_info` returns: the value, if the text had to be repaired, and if it ended too early."""
    __slots__ = ()


def loads_info(data, /, *, type=None):
    """Does the same as `loads` with `repair=True`, and also says what the text was like."""
    repaired, incomplete = _look(data)
    return Loaded(loads(data, type=type, repair=True), repaired, incomplete)


def _with_types():
    """The part for `loads(..., type=...)` that is written in Python. It is only imported when somebody needs it."""
    from . import _typed
    return _typed
