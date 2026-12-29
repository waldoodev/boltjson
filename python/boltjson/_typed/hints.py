"""What classes and functions say about the types in them, and how they were made."""
import functools
import sys
import types
import typing

VARARGS, VARKEYWORDS = 4, 8


# These only say something about a member. What it is comes after them.
ABOUT_MEMBER = ("Required", "NotRequired", "ReadOnly", "Final")


def says_others(kind):
    """Does a TypedDict say what the members with all other names are? That is new in Python 3.15. If it is made from another one,
    then it is enough if that one says it."""
    others = getattr(kind, "__extra_items__", None)
    is_there = others is not None and repr(others).rpartition(".")[2] not in ("NoExtraItems", "Never")
    return is_there or any(says_others(typing.get_origin(base) or base) for base in getattr(kind, "__orig_bases__", ()))


def about_member(hint):
    """What a hint says about a member, like `NotRequired`, and then its type."""
    origin, args = typing.get_origin(hint), typing.get_args(hint)
    if name_of(origin) in ABOUT_MEMBER:
        said, kind = about_member(args[0])
        return {name_of(origin), *said}, kind
    if origin is typing.Annotated:
        said, kind = about_member(args[0])
        return said, typing.Annotated[(kind, *args[1:])] if said else hint
    return set(), hint


def names_there():
    """The names in the function that has called boltjson. If somebody writes a class inside of a function, then this is the only
    place where the others can be found by their names."""
    frame = sys._getframe()
    while frame.f_back and frame.f_globals.get("__package__") == __package__:
        frame = frame.f_back
    return dict(frame.f_locals)


def hints_in(what, kind, names=None):
    """What a class or a function in it says about its types. The classes that it names are first looked for in these `names`, or
    where its code is."""
    try:
        return typing.get_type_hints(what, names, include_extras=True)
    except NameError:
        # A class inside of a function does not even find itself by its name.
        around = {**names_there(), **vars(kind), kind.__name__: kind}
        return typing.get_type_hints(what, names, around, include_extras=True)


def hints_of(kind, function=None):
    """The types of all members of a class, or of all parameters of a function in it."""
    return {name: looked_up(hint, kind, name, function) for name, hint in hints_in(function or kind, kind).items()}


def looked_up(hint, kind, name, function=None):
    """The type of this member with all classes in it. Python 3.10 finds the one in `List["Node"]`, but in `list["Node"]` it leaves
    the name as it is. Later versions find both. Before 2.12, pydantic leaves what is in `RootModel["list[Node]"]` as it is."""
    is_left, is_old = isinstance(hint, (str, typing.ForwardRef)), sys.version_info < (3, 11)
    if not is_left and not is_old:
        return hint
    owner = next((base for base in kind.__mro__ if name in vars(base).get("__annotations__", ())), kind)
    names = function.__globals__ if function else getattr(sys.modules.get(owner.__module__), "__dict__", {})

    def meant_by(text):
        return hints_in(types.SimpleNamespace(__annotations__={"it": text}), kind, names)["it"]

    def look(hint, seen):
        origin, args, new = typing.get_origin(hint), typing.get_args(hint), []
        if origin is typing.Literal:
            return hint  # A text in there is no name.
        for arg in args:
            is_name = type(hint) is types.GenericAlias and isinstance(arg, str) and arg not in seen
            new.append(look(meant_by(arg), {*seen, arg}) if is_name else look(arg, seen))
        return with_args(hint, origin, args, new)

    hint = meant_by(hint) if is_left else hint
    return look(hint, set()) if is_old else hint


def with_args(hint, origin, args, new):
    """The same type, but with other ones inside of it."""
    if all(a is b for a, b in zip(args, new)):
        return hint
    if origin is types.UnionType:
        origin = typing.Union
    return origin[tuple(new) if len(new) > 1 else new[0]]


def filled(hint, values):
    """Puts types where something else stands for them: variables, and `Self`."""
    if isinstance(hint, typing.TypeVar) or name_of(hint) == "Self":
        return values.get(getattr(hint, "__name__", "Self") if name_of(hint) == "Self" else hint, hint)
    origin, args = typing.get_origin(hint), typing.get_args(hint)
    if isinstance(hint, type) and hasattr(hint, "__pydantic_generic_metadata__"):
        # A model with variables is a class of its own.
        origin, args = hint, hint.__pydantic_generic_metadata__["parameters"]
    return with_args(hint, origin, args, [filled(arg, values) for arg in args])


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
    # A member that is no parameter is there as well, if something has to be made for it.
    return {const for const in code.co_consts if const is not None} == set(names) and not any(setters(kind, names))


def setters(kind, names):
    """Something like a property, that decides itself what happens to the value of a member. The slots of a class are also like
    that."""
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


def has_order(kind):
    """Could somebody write the same type in another order? Not if there is only a union inside of a class, that one never changes."""
    args = typing.get_args(kind)
    is_union = typing.get_origin(kind) in (typing.Union, types.UnionType)
    return is_union and len(args) - (type(None) in args) > 1 or any(map(has_order, args))


class Within:
    """Stands for a type inside of a model of pydantic. What the models around it say also counts there, see `Around`."""

    def __init__(self, kind, around):
        self.kind, self.key, self.around = kind, ordered(kind), around

    def __eq__(self, other):
        return type(other) is Within and self.key == other.key and self.around == other.around

    def __hash__(self):
        return hash((Within, self.key))


def name_of(hint):
    """The name of something in `typing`, like `Literal`. Somebody's own class could be called the same."""
    is_there = getattr(hint, "__module__", None) in ("typing", "typing_extensions")
    return getattr(hint, "_name", None) or getattr(hint, "__name__", None) if is_there else None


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
