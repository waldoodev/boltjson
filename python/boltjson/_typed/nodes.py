"""A node says what to do with each kind of value. These are the parts that a node can have."""

# What to do with a value. If there is nothing of all this, it does not fit.
KEEP = ("keep",)
FLOAT = ("float",)


def digits(function):
    """Calls this with the digits of a number, exactly as they are in the text."""
    return ("digits", function)


def table(values, function=None):
    """Looks it up. If it is not in there, there can be a function that knows more."""
    return ("table", values, function)


def call(function):
    return ("call", function)


def attempt(function):
    """Calls this as well, but it returns `NotImplemented` if the value does not fit."""
    return ("try", function)


def then(way, function):
    """Calls this with what has come out of another way. Here, `NotImplemented` means the same."""
    return ("then", way, function)


def chained(first, second):
    """Calls the second one with what comes out of the first one, if that has found something."""
    def both(value):
        value = first(value)
        return value if value is NotImplemented else second(value)
    return both


def itself(value):
    return value


class Node:
    """What to do with each kind of value."""
    SCALARS = ("null", "boolean", "whole", "float", "string")
    KINDS = (*SCALARS, "list", "object")
    __slots__ = ("says", *KINDS, "texts", "more", "ranks", "is_asked", "of_pydantic")

    def __init__(self, says, texts=None, more=None, ranks=None, **kinds):
        self.says = says
        # If there are only a few values, this is how they are written.
        self.texts = texts
        # What else can be done with each kind of value, but only with `repair=True`. The lowest number comes first.
        self.more = more or {}
        # Only for models of pydantic: how good this type is for each kind of value, see `Core.union`.
        self.ranks = ranks
        # Does pydantic read this, whatever kind of value it is?
        self.is_asked = False
        # The type itself, if pydantic reads all lists and objects that this can be, see `Plan.together`.
        self.of_pydantic = None
        for kind in self.KINDS:
            setattr(self, kind, kinds.get(kind))

    def all(self):
        return (self.says, *(getattr(self, kind) for kind in self.KINDS))

    def bits(self):
        """The kinds of values that this can be, one bit for each."""
        return sum(1 << i for i, kind in enumerate(self.KINDS) if getattr(self, kind))

    def way(self, kind):
        """All ways for a kind of value, one after the other."""
        first = getattr(self, kind)
        if first in (KEEP, FLOAT):
            return first
        ways = [way for _, way in sorted(self.more.get(kind, ()), key=lambda pair: pair[0])]
        ways = [first, *ways] if first else ways
        return ("first", ways) if len(ways) > 1 else ways[0] if ways else None


def more(rank, way, *kinds):
    return dict.fromkeys(kinds, [(rank, way)])


class Unknown(TypeError):
    """A type that cannot be read. This is not only about the class of the user, but also about all others in it."""


def unknown(kind, why=""):
    return Unknown(f"boltjson cannot read the type {kind.__qualname__ if isinstance(kind, type) else kind}{why}")


def members_in(object):
    """The members of an object that is described like this, with the number of the node for each of them."""
    how, *rest = object
    return rest[0] if how in ("open", "typed dict") else rest[1] if how in ("class", "named", "raw", "model") else []


def takes_all(object):
    """Is there a place for members with any name in it?"""
    return object[0] == "raw" or object[0] == "open" and object[4]
