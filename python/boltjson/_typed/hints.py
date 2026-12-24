"""What classes and functions say about the types in them, and how they were made."""
import functools
import sys
import types
import typing

VARARGS, VARKEYWORDS = 4, 8


def hints_of(kind, function=None):
    """The types of all members of a class, or of all parameters of a function in it."""
    try:
        return typing.get_type_hints(function or kind, include_extras=True)
    except NameError:
        # A class inside of a function does not find itself by its name.
        return typing.get_type_hints(function or kind, None, {**vars(kind), kind.__name__: kind}, include_extras=True)


def filled(hint, values):
    """Puts types where something else stands for them: variables, and `Self`."""
    if isinstance(hint, typing.TypeVar) or name_of(hint) == "Self":
        return values.get(getattr(hint, "__name__", "Self") if name_of(hint) == "Self" else hint, hint)
    origin, args = typing.get_origin(hint), typing.get_args(hint)
    if isinstance(hint, type) and hasattr(hint, "__pydantic_generic_metadata__"):
        # A model with variables is a class of its own.
        origin, args = hint, hint.__pydantic_generic_metadata__["parameters"]
    if not args or name_of(origin) == "Literal":
        return hint
    if origin is typing.Annotated:
        return origin[(filled(args[0], values), *args[1:])]
    new = tuple(filled(arg, values) for arg in args)
    if all(a is b for a, b in zip(args, new)):
        return hint
    if origin is types.UnionType:
        origin = typing.Union
    return origin[new if len(new) > 1 else new[0]]


def variables_of(kind, args):
    """Which types the variables of a class stand for, and those of all its bases."""
    values, todo, itself = {}, [(kind, args)], {"Self": kind[args] if args else kind}
    while todo:
        kind, args = todo.pop()
        if kind in values:
            continue
        values[kind] = {**itself, **dict(zip(getattr(kind, "__parameters__", ()), args))}
        for base in vars(kind).get("__orig_bases__", kind.__bases__):
            origin = typing.get_origin(base) or base
            if isinstance(origin, type):
                todo.append((origin, [filled(arg, values[kind]) for arg in typing.get_args(base)]))
    return values


def owner_of(kind, name):
    """The class that has this field of a dataclass in its own code."""
    field = kind.__dataclass_fields__[name]
    return [base for base in kind.__mro__ if vars(base).get("__dataclass_fields__", {}).get(name) is field][-1]


def parameters(function):
    """The names of all parameters but the first one, how many of them can come without their name, and what is taken for
    those that are missing. Returns None if it is not clear what this can be called with."""
    code = getattr(function, "__code__", None)
    if type(function) is not types.FunctionType or code.co_flags & (VARARGS | VARKEYWORDS):
        return None
    count = code.co_argcount - 1
    names = code.co_varnames[1:1 + count + code.co_kwonlyargcount]
    defaults = function.__defaults__ or ()
    return names, count, {**dict(zip(names[count - len(defaults):count], defaults)), **(function.__kwdefaults__ or {})}


def types_of_parameters(kind, args, function):
    """What the `__init__` of a class says about its parameters."""
    owner = [base for base in kind.__mro__ if "__init__" in vars(base)][0]
    values = variables_of(kind, args).get(owner, {})
    return {name: filled(hint, values) for name, hint in hints_of(kind, function).items()}


def in_order(function):
    """The same function, but no parameter needs its name."""
    code = function.__code__
    if not code.co_kwonlyargcount:
        return function
    code = code.replace(co_argcount=code.co_argcount + code.co_kwonlyargcount, co_kwonlyargcount=0)
    return types.FunctionType(code, function.__globals__, function.__name__, None, function.__closure__)


def only_fills(kind, names):
    """Does the `__init__` of a frozen dataclass do nothing but to put its parameters into the object?

    Then this can be done without it, and that is much faster: a frozen object does not even let its own `__init__` in
    through the usual door. This is only true for code that `dataclasses` has written."""
    code = kind.__init__.__code__
    if code.co_names != ("__setattr__",) or "__dataclass_builtins_object__" not in code.co_freevars:
        return False
    if {const for const in code.co_consts if const is not None} != set(names) or not kind.__dictoffset__:
        return False
    return not any(setters(kind, names))


def setters(kind, names):
    """Something like a property, that decides itself what happens to the value of a member."""
    for base in kind.__mro__:
        for name in names:
            kind_of_value = type(vars(base).get(name))
            if hasattr(kind_of_value, "__set__") or hasattr(kind_of_value, "__delete__"):
                yield kind_of_value


def is_quiet(kind, function, names):
    """Does this only run code that `dataclasses` has written? The garbage collector can wait then until all is done."""
    code, fields = function.__code__, getattr(kind, "__dataclass_fields__", {})
    factories = {fields[name].default_factory for name in names if name in fields}
    is_plain = kind.__setattr__ is object.__setattr__ or code.co_names == ("__setattr__",)
    return (is_plain and code.co_filename == "<string>" and "__post_init__" not in code.co_names
            and all(one is sys.modules["dataclasses"].MISSING or getattr(one, "__module__", "") == "builtins" for one in factories)
            and all(one is types.MemberDescriptorType for one in setters(kind, names)))


def ordered(kind):
    """Python thinks that `A | B` is the same as `B | A`. For pydantic, the first one counts if both are just as good. This
    is a key that is not the same for them."""
    args = typing.get_args(kind)
    return (kind, *map(ordered, args)) if args else kind


def name_of(hint):
    return getattr(hint, "_name", None) or getattr(hint, "__name__", None)


@functools.cache
def parts_of_uuid():
    """What it takes to make a UUID without its `__init__`. That is written in Python, and it takes longer than everything else
    about a member. If a UUID is not what it always was, there is nothing, and then somebody calls the class."""
    uuid = sys.modules["uuid"]
    try:
        parts = object.__new__, uuid.UUID.int.__set__, uuid.UUID.is_safe.__set__, uuid.SafeUUID.unknown
        new, set_number, set_safety, unknown = parts
        [one, other] = new(uuid.UUID), uuid.UUID(int=2 ** 127 + 5)
        set_number(one, 2 ** 127 + 5)
        set_safety(one, unknown)
        is_right = uuid.UUID.__slots__ == ("int", "is_safe", "__weakref__") and (one, one.is_safe) == (other, other.is_safe)
        return parts if is_right else None
    except Exception:
        return None
