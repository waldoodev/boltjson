"""Says what JSON has to look like to become some type. `plan.rs` asks this once for each of them.

A type becomes a list of nodes. Each node says what to do with each kind of value. The values in lists and objects have
nodes of their own, so a type can also be inside of itself. The first node takes everything as it is.

With `repair=True`, there is a second plan for the same type. It also takes values that are written in another way than
the type says, like language models do it: `"5"` for a number, or `firstName` for `first_name`.

Models of pydantic are always exactly what pydantic makes of the text. The simple ones are made here, see `Core`, and the
others get their part of the text. With `repair=True`, if that does not work, this puts right what it can, and then pydantic
gets another chance.

`plan.rs` also adds three functions to this module: `loads`, `dumps`, and `read_loosely` for text inside of a string.
"""
import copy
import datetime
import enum
import functools
import re
import sys
import types
import typing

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


# The functions for `repair=True`. They never leave anything out: 5.5 does not become an int.
NUMBER = re.compile(r"[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?", re.ASCII)
WHOLE = re.compile(r"[+-]?\d+", re.ASCII)
NOTHING = ("", "null", "none", "nil", "n/a", "undefined")
YES, NO = ("true", "yes", "y", "t", "on", "1"), ("false", "no", "n", "f", "off", "0")
DAYS = ("%Y-%m-%d", "%Y/%m/%d", "%B %d, %Y", "%b %d, %Y", "%d %B %Y", "%d %b %Y")
HOURS = ("%H:%M", "%H:%M:%S", "%I:%M %p", "%I:%M:%S %p", "%I %p")


def as_null(text):
    return None if text.strip().lower() in NOTHING else NotImplemented


def as_bool(value):
    word = value.strip().lower() if isinstance(value, str) else {1: "1", 0: "0"}.get(value)
    return True if word in YES else False if word in NO else NotImplemented


def as_float(text):
    number = float(text) if NUMBER.fullmatch(text.strip()) else None
    return NotImplemented if number is None or abs(number) == float("inf") else number


def as_int(value):
    if isinstance(value, str):
        if WHOLE.fullmatch(value.strip()):
            return int(value)
        value = as_float(value)
    # In larger ones, not all digits are there any more.
    is_exact = value is not NotImplemented and value.is_integer() and abs(value) <= 2 ** 53
    return int(value) if is_exact else NotImplemented


def as_moment(text, forms=DAYS):
    for form in forms:
        try:
            return datetime.datetime.strptime(text.strip(), form)
        except ValueError:
            pass
    return NotImplemented


def as_day(text):
    moment = as_moment(text)
    return moment if moment is NotImplemented else moment.date()


def as_time(text):
    moment = as_moment(text, HOURS)
    return moment if moment is NotImplemented else moment.time()


def day_of(moment):
    """The day alone, if nothing else is said."""
    return NotImplemented if moment.time() != datetime.time() else moment.date()


def without_errors(function):
    def safe(value):
        try:
            return function(value)
        except ValueError:
            return NotImplemented
    return safe


def chained(first, second):
    """Calls the second one with what comes out of the first one, if that has found something."""
    def both(value):
        value = first(value)
        return value if value is NotImplemented else second(value)
    return both


def plain(text):
    """Without anything that is only about the style: `In progress` and `IN_PROGRESS` are the same."""
    return "".join(c for c in text.lower() if c.isalnum())


def by_text(options):
    """Finds one of a few values if it is written in another way. The first ones are the best names for them."""
    words, numbers = {}, {}
    for name, result in options:
        is_number = NUMBER.fullmatch(name.strip())
        known, key = (numbers, float(name)) if is_number else (words, plain(name))
        if key != "" and known.setdefault(key, result) is not result:
            known[key] = NotImplemented  # Nobody can tell which one is meant.

    def find(value):
        name = str(value) if not isinstance(value, bool) else "true" if value else "false"
        if NUMBER.fullmatch(name.strip()):
            return numbers.get(float(name), NotImplemented)
        return words.get(plain(name), NotImplemented)
    return find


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


NULL = Node("null", null=KEEP, more=more(1, attempt(as_null), "string"))
SIMPLE = {
    None: NULL,
    type(None): NULL,
    int: Node("an int", whole=KEEP, more=more(2, attempt(as_int), "float", "string")),
    float: Node("a float", whole=FLOAT, float=KEEP, more=more(3, attempt(as_float), "string")),
    bool: Node("a bool", boolean=KEEP, more=more(4, attempt(as_bool), "whole", "float", "string")),
    str: Node("a str", string=KEEP, more={
        **more(5, digits(str), "whole", "float"),
        **more(5, table({True: "true", False: "false"}), "boolean"),
    }),
}
# What it says, what plan.rs does with the text, and what else there is.
TIMES = {
    ("datetime", "datetime"): ("a date with a time", "datetime", attempt(as_moment)),
    ("datetime", "date"): ("a date", "date", ("first", [attempt(as_day), then(("datetime",), day_of)])),
    ("datetime", "time"): ("a time", "time", attempt(as_time)),
}
LISTS = ("list", "Sequence", "MutableSequence", "Collection", "Iterable", "Reversible")
SETS = ("set", "Set", "MutableSet")
DICTS = ("dict", "Mapping", "MutableMapping")
# These only say something about a member. What it is comes after them.
ABOUT_MEMBER = ("Required", "NotRequired", "ReadOnly", "Final")
VARARGS, VARKEYWORDS = 4, 8


def describe(kind, mode="strict", is_raw=False):
    """Returns the nodes of a type, and which one of them is about the type itself. The `mode` is one of those in
    `plan.rs`. If this `is_raw`, no model of pydantic is made here. Then there is if no code of the user runs while a
    document is read, and if there are models that are made here. The last things are what the models are like now, and if
    the order of the types in unions matters."""
    if isinstance(kind, str):
        raise TypeError(f"the type has to be a class, not only its name: {kind!r}")
    plan = Plan(mode, is_raw)
    try:
        number = plan.within().add(kind.kind) if type(kind) is Within else plan.add(kind)
    except Unknown as error:
        raise TypeError(str(error)) from None
    for node in plan.nodes:
        if node.object and node.object[0] == "same":
            node.object = plan.nodes[node.object[1]].object
    plan.make_together()
    # How to choose between classes can only be said when all of their members are known.
    for node, kind in zip(plan.nodes, plan.kinds):
        how = node.object and node.object[0]
        if mode == "careful" and type(kind) is Within and how in ("open", "several"):
            # Nobody makes anything of these. This is only about the names.
            node.object = ("raw", None, *plan.names_of([node.object]))
        elif how == "several":
            node.object = plan.choice(*node.object[1:])
        elif how == "tagged":
            node.object = ("several", [], None, node.object[1:], None)
    models = list(plan.models.values())
    if mode == "loose":
        return [node.all() for node in Loose(plan).nodes], number, False, False, models, plan.is_ordered
    return [node.all() for node in plan.nodes], number, plan.is_quiet, plan.makes_models, models, plan.is_ordered


class Unknown(TypeError):
    """A type that cannot be read. This is not only about the class of the user, but also about all others in it."""


def unknown(kind, why=""):
    return Unknown(f"boltjson cannot read the type {kind.__qualname__ if isinstance(kind, type) else kind}{why}")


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


class Plan:
    """The nodes of a type, if every value has to be what the type says."""

    def __init__(self, mode, is_raw):
        self.mode, self.is_raw, self.nodes, self.kinds = mode, is_raw, [self.anything(KEEP)], [typing.Any]
        self.known = {typing.Any: 0, object: 0}
        # Code of the user could do anything, so nothing can be different then.
        self.is_quiet = True
        self.is_ordered = False
        self.inside = None
        # For models of pydantic: is one of them made here, what are they like now, and how many are around this place?
        self.makes_models, self.models, self.depth = False, {}, 0

    def within(self):
        """The same for what is inside of a model of pydantic."""
        self.inside = self.inside or Inside(self)
        return self.inside

    def add(self, kind):
        """Returns the number of the node for a type."""
        number = len(self.nodes)
        try:
            number = self.known.setdefault(ordered(kind), number)
        except TypeError:
            pass  # Something in it has no hash.
        if number == len(self.nodes):
            self.nodes.append(None)
            self.kinds.append(kind)
            self.nodes[number] = self.node(kind)
        elif isinstance(kind, type):
            self.note(kind)
        return number

    def nested(self, kind):
        """The same for a model inside of another one."""
        self.depth += 1
        try:
            return self.add(kind)
        finally:
            self.depth -= 1

    def note(self, kind):
        """Remembers what a model is like, because pydantic can work it out anew if somebody changes it. Those inside of others
        do not matter. For pydantic, they stay what they were."""
        if not self.depth and "__pydantic_validator__" in vars(kind):
            self.models[kind] = vars(kind), kind.__pydantic_validator__

    def make_together(self):
        """All models of a long list can be made in one go, if that calls no functions of the user. Those would be called in
        another order then."""
        parts = {}
        for node in [node for node in self.nodes if node.list and node.list[0] == "list"]:
            _, number, end = node.list
            item = self.nodes[number]
            is_plain = item.object and item.object[0] == "model" and item.object[-1]
            if is_plain and not item.list and not any(getattr(item, name) for name in Node.SCALARS):
                if number not in parts:
                    # Here, a model stays the tuple that it is made of.
                    parts[number] = self.put(Node(item.says, object=("model", None, *item.object[2:])), None)
                node.list = ("models", parts[number], item.object[1], maker_of(item.object[-2], is_list=True), end)

    def members(self, owner, kinds):
        numbers = []
        for name, kind in kinds.items():
            try:
                numbers.append((name, self.add(kind)))
            except Unknown as error:
                # For those inside of others, the innermost one is what helps.
                raise error if ": " in str(error) else Unknown(f"{owner.__qualname__}.{name}: {error}") from None
        return numbers

    def node(self, kind):
        if kind is typing.Any or kind is object:
            return self.nodes[0]
        if kind is None or type(kind) is type and kind in SIMPLE:
            return SIMPLE[kind]
        if isinstance(kind, typing.TypeVar):
            if kind.__bound__ is not None:
                return self.node(kind.__bound__)
            return self.node(typing.Union[kind.__constraints__] if kind.__constraints__ else typing.Any)
        if hasattr(kind, "__supertype__"):
            return self.node(kind.__supertype__)
        origin, args = typing.get_origin(kind), typing.get_args(kind)
        if type(kind).__name__ == "TypeAliasType":
            return self.node(kind.__value__)
        if type(origin).__name__ == "TypeAliasType":
            return self.node(filled(origin.__value__, dict(zip(origin.__type_params__, args))))
        if origin is typing.Annotated or args and name_of(origin) in ABOUT_MEMBER:
            if self.inside is not self and says_more(getattr(kind, "__metadata__", ())):
                return self.asked(kind)
            return self.node(args[0])
        if origin is typing.Union or origin is types.UnionType:
            return self.union(args, kind)
        if name_of(origin) == "Literal":
            return self.options([(value.value if isinstance(value, enum.Enum) else value, value) for value in args], kind)
        base = origin or kind
        if not isinstance(base, type):
            raise unknown(kind)
        node = self.collection(base, args, kind)
        return self.together(node) if node else self.type(base, args, kind)

    @staticmethod
    def anything(way):
        """Everything is fine here."""
        return Node("anything", **dict.fromkeys(Node.SCALARS, way), list=("list", 0, None), object=("dict", 0, None, None))

    def collection(self, base, args, kind):
        name = base.__name__
        if base.__module__ == "collections" and name in ("deque", "OrderedDict"):
            node = self.collection(list if name == "deque" else dict, args, kind)
            if node.list:
                node.list = (*node.list[:-1], base)
            else:
                node.object = (*node.object[:-1], base)
            return node
        if base.__module__ not in ("builtins", "collections.abc"):
            return None
        if name in LISTS:
            return Node("a list", list=("list", self.add(args[0] if args else typing.Any), None))
        if name in SETS or name == "frozenset":
            return Node("a list", list=("frozenset" if name == "frozenset" else "set", self.add(args[0] if args else typing.Any)))
        if name in DICTS:
            key, value = args or (str, typing.Any)
            is_text = key is str or key is typing.Any or key is object
            return Node("an object", object=("dict", self.add(value), None if is_text else self.add(key), None))
        if name == "tuple":
            if kind is tuple or kind is typing.Tuple:
                args = (typing.Any, ...)
            elif args == ((),):
                args = ()  # This is how Python 3.10 sees tuple[()].
            if len(args) == 2 and args[1] is ...:
                return Node("a list", list=("tuple", self.add(args[0])))
            return Node(f"a list of {len(args)}", list=("row", [self.add(arg) for arg in args], len(args), None))
        return None

    def together(self, node):
        """If pydantic reads all values in a list or an object, then it can just as well read them in one go. With
        `repair=True`, each of them gets its own chance."""
        if self.mode == "strict":
            how, number, *more = node.list or node.object
            value = None if how == "row" else self.nodes[number]
            inside = value and value.of_pydantic
            if inside and how in ("list", "tuple", "dict") and not any(more):
                node.of_pydantic = tuple[inside, ...] if how == "tuple" else list[inside] if node.list else dict[str, inside]
                read = reader_for(node.of_pydantic)
                if node.list:
                    node.list = ("raw", read, [])
                else:
                    node.object = ("raw", read, [], None)
        return node

    def type(self, base, args, kind):
        place, says = (base.__module__, base.__name__), f"an object ({base.__qualname__})"
        if hasattr(base, "__pydantic_validator__"):
            complete(base)
            self.note(base)
            return self.model(kind, says)
        if self.inside is not self and (hasattr(base, "__get_pydantic_core_schema__") or hasattr(base, "__pydantic_config__")):
            return self.asked(kind)
        if issubclass(base, enum.Enum):
            return self.enum(base)
        if place in TIMES:
            says, how, other = TIMES[place]
            return Node(says, string=(how,), more=more(2, other, "string"))
        if place == ("uuid", "UUID"):
            return Node("a UUID", string=("uuid", base, parts_of_uuid()), more=more(2, attempt(without_errors(base)), "string"))
        if place == ("decimal", "Decimal"):
            in_quotes = attempt(lambda text: base(text.strip()) if NUMBER.fullmatch(text.strip()) else NotImplemented)
            return Node("a number", whole=digits(base), float=digits(base), string=("number", base), more=more(2, in_quotes, "string"))
        if issubclass(base, dict) and hasattr(base, "__required_keys__"):
            return Node(says, object=self.typed_dict(base, args))
        if issubclass(base, tuple) and hasattr(base, "_fields"):
            return self.named_tuple(base, args)
        if hasattr(base, "__dataclass_fields__"):
            return Node(says, object=self.dataclass(base, args))
        function = base.__init__
        if parameters(function) and base.__new__ is object.__new__:
            # Any other class, if it says which types its parameters have.
            hints = types_of_parameters(base, args, function)
            for name in parameters(function)[0]:
                if hasattr(base, "__attrs_attrs__"):
                    # These do not say it if there is a function that converts the value, so that can be anything.
                    hints.setdefault(name, typing.Any)
                elif name not in hints:
                    raise unknown(kind, f", because its __init__ does not say what `{name}` is")
            return Node(says, object=self.object(base, function, hints))
        # Somebody's own kind of number or text.
        self.is_quiet = False
        if issubclass(base, int):
            return Node("an int", whole=call(base), more=more(2, attempt(chained(as_int, base)), "float", "string"))
        if issubclass(base, float):
            return Node("a float", whole=call(base), float=call(base), more=more(3, attempt(chained(as_float, base)), "string"))
        if issubclass(base, str):
            return Node("a str", string=call(base), more=more(5, digits(base), "whole", "float"))
        raise unknown(kind)

    def dataclass(self, kind, args):
        values, hints, members = variables_of(kind, args), hints_of(kind), {}
        for name, field in kind.__dataclass_fields__.items():
            hint = hints.get(name, typing.Any)
            if type(hint).__name__ == "InitVar":
                hint = hint.type
            if not field.init or hint is typing.ClassVar or typing.get_origin(hint) is typing.ClassVar:
                continue
            members[name] = filled(hint, values.get(owner_of(kind, name), {}))
        function = kind.__init__
        if parameters(function) and function.__code__.co_filename != "<string>" and self.inside is not self:
            # Somebody has written this one, so it counts what it takes, and not what the fields are. Pydantic never calls it.
            members.update(types_of_parameters(kind, args, function))
        return self.object(kind, function, members)

    def model(self, kind, says):
        """Something that pydantic has made."""
        node = self.made(lambda: core_of(self, kind).node(says)) if isinstance(kind, type) else None
        return node or self.raw(kind, says)

    def made(self, make):
        """The node of something that pydantic knows, but only if it can be made here."""
        if self.is_raw or self.mode == "loose" or not can_make():
            return None
        number, before = len(self.nodes), (self.makes_models, self.is_quiet)
        try:
            node = make()
        except Exception:
            # Whatever it is that is not known here, pydantic knows it.
            self.forget(number)
            self.makes_models, self.is_quiet = before
            return None
        self.makes_models = True
        return node

    def forget(self, number):
        """Takes away this node and all that came after it."""
        del self.nodes[number:], self.kinds[number:]
        for plan in (self, self.inside or self):
            plan.known = {kind: at for kind, at in plan.known.items() if at < number}

    def raw(self, kind, says):
        """The same, but it gets the text of its part of the document."""
        self.is_quiet = False
        if is_usual(kind):
            read = kind.__pydantic_validator__.validate_json
        else:
            read = kind.model_validate_json if hasattr(kind, "model_validate_json") else adapter_for(kind)
        fields, whole = None if self.mode == "strict" else fields_of(kind), None if has_own_reader(kind) else kind
        if getattr(kind, "__pydantic_root_model__", False):
            return self.root(read, 0 if fields is None else self.within().add(fields[0]["root"]), whole)
        node = Node(says, object=("raw", read, [], None))
        node.of_pydantic = whole
        if fields is not None:
            members, *others = fields
            members = self.within().members(kind, members)
            node.object = ("raw", read, members, None) if self.mode == "careful" else ("open", members, read, *others)
        if takes_anything(kind):
            node.is_asked, node.list = True, ("raw", read, [])
            for name in Node.SCALARS:
                setattr(node, name, ("json", read, True))
        return node

    def asked(self, kind):
        """Something else that only pydantic knows how to read."""
        self.is_ordered = True
        try:
            import pydantic
            adapter = pydantic.TypeAdapter(kind)
        except ImportError:
            raise unknown(kind, ", because that needs pydantic, and it is not installed") from None
        except pydantic.PydanticUserError as error:
            raise unknown(kind, f", because pydantic does not know all of it: {error.message}") from error
        node = self.made(lambda: Core(self, adapter.core_schema).outer(kind))
        if node:
            return node
        self.is_quiet = False
        return self.root(adapter.validate_json, 0 if self.mode == "strict" else self.within().add(kind), kind)

    def root(self, read, number, whole=None):
        """A model that has no members. It is only another name for the value of this node, or for any value."""
        old = self.nodes[number]
        if number and self.mode == "loose":
            node = self.ended(old, read)
        else:
            node = self.anything(("json", read, True))
            items = old.list[1] if number and old.list else []
            node.list = ("raw", read, items if isinstance(items, list) else [items])
            node.object = ("raw", read, *self.names_of([old.object] if number and old.object else []))
        node.is_asked, node.of_pydantic = True, whole
        return node

    def names_of(self, objects):
        """All members that somebody else can know who reads an object for one of these. If any other name is fine as well, then
        this also returns the node for the members with such a name."""
        members, other = {}, None
        for object in objects:
            how, *rest = object
            names, more = members_in(object), None
            if how == "several":
                options = rest[0] if rest[1] is None else [*rest[0], rest[1]]
                names, more = self.names_of([self.nodes[at].object for at in options])
            elif how in ("dict", "raw"):
                more = rest[0] if how == "dict" else rest[2]
            other = more if other is None else other
            for name, at in names:
                members[name] = at if members.get(name, at) == at else 0
        return list(members.items()), other

    def ended(self, old, read):
        """The same as a node inside of a model, but in the end, the JSON of all of it goes to `read`."""
        whole = read_json_of(read)
        after = lambda way: way and then(way, whole)
        new = Node(old.says, old.texts, {name: [(rank, after(way)) for rank, way in ways] for name, ways in old.more.items()},
                   **{name: after(getattr(old, name)) for name in Node.SCALARS})
        for name in Node.SCALARS:
            new.more.setdefault(name, []).append((9, call(whole)))
        if old.list:
            how, items, *others = old.list
            new.list = (how, items, others[0], lambda *values: whole(values)) if how == "row" else (how, items, whole)
        how, *rest = old.object or (None,)
        if how == "dict":
            new.object = (how, *rest[:2], whole)
        elif how == "open":
            new.object = (how, rest[0], read, *rest[2:])
        elif how == "several":
            new.object = (how, [self.put(self.ended(self.nodes[at], read), read) for at in rest[0]], rest[1])
        return new

    def put(self, node, kind):
        self.nodes.append(node)
        self.kinds.append(kind)
        return len(self.nodes) - 1

    def object(self, kind, function, members):
        """How to make an object of these members. It is the same as if somebody calls the class."""
        known = parameters(function)
        if known is None or kind.__new__ is not object.__new__ or type(kind).__call__ is not type.__call__:
            if not hasattr(kind, "__dataclass_fields__"):
                raise unknown(kind)
            self.is_quiet = False
            fields, missing = kind.__dataclass_fields__, sys.modules["dataclasses"].MISSING
            needed = [name for name in members if fields[name].default is fields[name].default_factory is missing]
            return ("named", kind, self.members(kind, members), needed)
        names, count, defaults = known
        for name in names:
            if name not in members and name not in defaults:
                raise unknown(kind, f", because its __init__ does not say what `{name}` is")
        self.is_quiet = self.is_quiet and is_quiet(kind, function, names)
        # There can be something that only `__init__` knows how to make.
        made = [name for name, value in defaults.items() if type(value).__name__ == "_HAS_DEFAULT_FACTORY_CLASS"]
        members = self.members(kind, {name: hint for name, hint in members.items() if name in names})
        return ("class", kind, members, names, count, defaults, made, in_order(function), only_fills(kind, names), [])

    def named_tuple(self, kind, args):
        values, hints = variables_of(kind, args)[kind], hints_of(kind)
        names, defaults = kind._fields, kind._field_defaults
        is_plain = str(kind.__new__.__module__).startswith("namedtuple_") and kind.__init__ is object.__init__
        self.is_quiet = self.is_quiet and is_plain
        members = self.members(kind, {name: filled(hints.get(name, typing.Any), values) for name in names})
        return Node(f"a list ({kind.__qualname__})",
                    list=("row", [number for _, number in members], len(names) - len(defaults), kind),
                    object=("class", kind, members, names, len(names), defaults, [], None, False, []))

    def typed_dict(self, kind, args):
        values, hints = variables_of(kind, args)[kind], hints_of(kind)
        needed = []
        for name, hint in hints.items():
            # If the types are only there as text, then the class itself does not know this.
            about = name_of(typing.get_origin(hint))
            if about == "Required" or name in kind.__required_keys__ and about != "NotRequired":
                needed.append(name)
        return ("typed dict", self.members(kind, {name: filled(hint, values) for name, hint in hints.items()}), needed)

    def enum(self, kind):
        others = getattr(kind._missing_, "__func__", None) is not enum.Enum._missing_.__func__
        self.is_quiet = self.is_quiet and not others
        members = kind.__members__
        return self.options([(member.value, member) for member in members.values()], kind, kind if others else None, members)

    def options(self, pairs, kind, others=None, names=None):
        """Only these values, and what each of them becomes. A function can know `others`, and they can have `names`."""
        tables, texts, words = {}, {}, []
        for value, result in pairs:
            if value is None:
                name, text = "null", "null"
            elif isinstance(value, bool):
                name, text = "boolean", "true" if value else "false"
            elif isinstance(value, int):
                name, value = "whole", int(value)
                text = str(value)
            elif isinstance(value, float):
                name, value = "float", float(value)
                text = str(value)
            elif isinstance(value, str):
                name, value = "string", str.__str__(value)
                text = f'"{value}"'
            else:
                continue
            # The first one counts. The others are only more names for it.
            tables.setdefault(name, {}).setdefault(value, result)
            texts[text] = None
            words.append((value if name == "string" else text, result))
        if not tables:
            raise unknown(kind, ", because its values are no JSON")
        if others:
            for name in Node.SCALARS[1:]:
                tables.setdefault(name, {})
        says = ", ".join(list(texts)[:12]) + (", ..." if len(texts) > 12 else "")
        # The value itself comes before its name.
        values = {plain(word) for word, _ in words}
        words += [(name, result) for name, result in (names or {}).items() if plain(name) not in values]
        return Node(f"one of {says}" if len(texts) > 1 else says, None if others else list(texts),
                    more(0, attempt(by_text(words)), *Node.SCALARS[1:]),
                    **{name: table(values, others) for name, values in tables.items()})

    def union(self, kinds, kind):
        """Each kind of value can only be for one of them, or nobody could tell which one is meant.

        The order does not matter: Python thinks that `int | str` is the same as `str | int`, and mixes them up."""
        nodes = [self.node(one) for one in kinds]
        if any(node.is_asked for node in nodes) and sum(node is not NULL for node in nodes) > 1:
            return self.asked(kind)  # So only pydantic can tell which one is meant.
        says = [node.says for node in nodes if node.says != "null"]
        says = " or ".join(dict.fromkeys(says + ["null"] * (len(says) < len(nodes))))
        asked = [node for node in nodes if node.is_asked]
        if asked and self.mode != "loose":
            [new] = map(copy.copy, asked)
            new.says, new.null, new.of_pydantic = says, KEEP, new.of_pydantic and kind
            return new
        new = Node(says)
        new.is_asked = any(node.is_asked for node in nodes)
        pairs = sorted(zip(kinds, nodes), key=lambda pair: str(pair[0]))
        for name in Node.SCALARS:
            ways = []
            for _, node in pairs:
                way = getattr(node, name)
                ways += [way for way in (way[1] if way and way[0] == "first" else [way]) if way and way not in ways]
            ways.sort(key=lambda way: self.rank(name, way))
            if KEEP in ways:
                # An enum can have a null as well, but nobody expects that instead of None.
                ways = [KEEP] if name == "null" else ways[:ways.index(KEEP) + 1]
            setattr(new, name, ways[0] if len(ways) == 1 else ("first", ways) if ways else None)
            new.more[name] = [pair for _, node in pairs for pair in node.more.get(name, ())]
        lists, is_shared = [node.list for node in nodes if node.list], False
        if len(lists) > 1:
            raise unknown(kind, ", because nobody can tell which kind of list is meant")
        new.list = lists[0] if lists else None
        objects = [(one, node.object) for one, node in pairs if node.object]
        if len(objects) > 1:
            # Pydantic knows best which one of its models is meant, so it reads them.
            objects = [(one, self.raw(object[-2], "").object if object[0] == "model" else object) for one, object in objects]
        if len(objects) == 1:
            new.object = objects[0][1]
        elif objects:
            try:
                is_raw = any(object[0] == "raw" for _, object in objects)
                new.object = None if is_raw else self.several([(self.add(one), object) for one, object in objects], kind)
            except Unknown:
                if self.inside is self or not any(is_model(one) for one, _ in objects):
                    raise
            if not new.object:
                new.object = self.asked(typing.Union[tuple(one for one, node in zip(kinds, nodes) if node.object)]).object
                is_shared = new.object[0] == "raw"
                if is_shared:
                    new.object = (*new.object[:2], *self.names_of([object for _, object in objects]))
        only_objects = 1 << Node.KINDS.index("object")
        if all(node is NULL or node.of_pydantic or is_shared and node.bits() == only_objects for node in nodes):
            new.of_pydantic = kind
        return new

    @staticmethod
    def rank(name, way):
        """Those that take less come first, like an enum before a str. An int stays an int, also if there is a float."""
        way = way[1] if way[0] == "then" else way
        how = "call" if name == "float" and way[0] == "digits" else way[0]
        return ("table", "datetime", "date", "time", "uuid", "number", "call", "json", "keep", "digits", "float").index(how)

    @staticmethod
    def several(objects, kind):
        """The object can be for one of these classes, or for a dict if it is for none of them."""
        options, others = [], []
        for number, object in objects:
            if object[0] == "several":
                options += object[1]
                others += [object[2]] if object[2] is not None else []
            else:
                (others if object[0] == "dict" else options).append(number)
        if len(others) > 1:
            raise unknown(kind, ", because nobody can tell which kind of dict is meant")
        return "several", list(dict.fromkeys(options)), others[0] if others else None

    def choice(self, options, other):
        """How the members of an object tell which class it is for."""
        options = [self.option(number) for number in options]
        # Best is a member that is in all of them, with other values in each.
        tag = None
        for name, _ in options[0][3] if options else ():
            pairs = [(text, option[0]) for option in options for own, texts in option[3] if own == name for text in texts]
            is_in_all = all(name in dict(option[3]) for option in options)
            if is_in_all and len({text for text, _ in pairs}) == len(pairs):
                tag = (name, pairs)
                break
        return "several", options, self.dict_of(other), tag, None

    def dict_of(self, number):
        """The node of a dict, and which kinds of values it takes."""
        return number if number is None else (number, self.nodes[self.nodes[number].object[1]].bits())

    def option(self, number):
        """What the members say about a class: their names, which kinds of values they take, which ones are needed, and which
        values they can have if these are only a few. With `repair=True`, some of this is different, so it is there twice."""
        object = self.nodes[number].object
        members = members_in(object)
        if object[0] == "class":
            needed = [name for name, _ in members if name not in object[5]]
        elif object[0] == "open":
            needed = [names[0] for names, _ in object[3] if len(names) == 1]
        elif object[0] == "raw":
            needed = []
        else:
            needed = object[-1]
        texts = [(name, self.nodes[at].texts) for name, at in members if self.nodes[at].texts]
        members = [(name, self.nodes[at].bits(), self.nodes[at].bits()) for name, at in members]
        return number, members, needed, texts, needed


def members_in(object):
    """The members of an object that is described like this, with the number of the node for each of them."""
    how, *rest = object
    return rest[0] if how in ("open", "typed dict") else rest[1] if how in ("class", "named", "raw", "model") else []


def is_model(kind):
    """Has pydantic made this class?"""
    return hasattr(typing.get_origin(kind) or kind, "__pydantic_validator__")


def adapter_for(kind):
    """What pydantic takes to read any other type."""
    return sys.modules["pydantic"].TypeAdapter(kind).validate_json


def reader_for(kind):
    """The same, but it is only worked out when there is something to read."""
    read = None

    def ask(text):
        nonlocal read
        read = read or adapter_for(kind)
        return read(text)
    return ask


def has_own_reader(kind):
    """Has somebody changed what `model_validate_json` does?"""
    read = getattr(kind, "model_validate_json", None)
    return read and getattr(read, "__func__", None) is not sys.modules["pydantic"].BaseModel.model_validate_json.__func__


def takes_anything(kind):
    """Can a model be made of something else than an object? There can be a function that gets the value first."""
    schema, known = (typing.get_origin(kind) or kind).__pydantic_core_schema__, {}
    while schema["type"] in ("definitions", "definition-ref", "function-after", "model", "dataclass"):
        known.update((one["ref"], one) for one in schema.get("definitions", ()))
        schema = known[schema["schema_ref"]] if schema["type"] == "definition-ref" else schema["schema"]
    return has_own_reader(kind) or schema["type"] not in ("model-fields", "dataclass-args")


# What `Field` can say in `Annotated` that is only for people.
ONLY_TEXT = {"title", "description", "examples", "deprecated", "repr", "json_schema_extra", "field_title_generator"}


def says_more(about):
    """Is there something in `Annotated` that says what the value has to be like? All of that is for pydantic."""
    for one in about:
        if type(one).__name__ == "FieldInfo":
            if one.metadata or not ONLY_TEXT.issuperset(getattr(one, "_attributes_set", "?")):
                return True
        elif type(one).__module__.split(".")[0] in ("annotated_types", "pydantic") or hasattr(one, "__get_pydantic_core_schema__"):
            return True
    return False


def read_json_of(read):
    """The same function, but for a value instead of a text."""
    return lambda value: read(dumps(value, in_json))


def complete(kind):
    """There can be types in a model that were not there yet when it was made. Pydantic looks for them where the model is used
    first, so this looks there as well. If it does not find them, its error says what to do."""
    if not getattr(kind, "__pydantic_complete__", True):
        frame = sys._getframe()
        while frame.f_back and frame.f_globals is globals():
            frame = frame.f_back
        names = {"raise_errors": False, "_types_namespace": dict(frame.f_locals)}
        if hasattr(kind, "model_rebuild"):
            kind.model_rebuild(**names)
        else:
            sys.modules["pydantic.dataclasses"].rebuild_dataclass(kind, **names)
    kind.__pydantic_validator__.validate_json


# What pydantic has for `Annotated` that only looks at a value when all is done, or that is not about reading at all.
LATER = ("AfterValidator", "Discriminator", "PlainSerializer", "SerializeAsAny", "Tag", "UuidVersion", "WrapSerializer")


def comes_first(about):
    """Is there something in `Annotated` that gets a value as it is in the JSON, or that is about a type of its own?"""
    return any(hasattr(one, "__get_pydantic_core_schema__") and (
        type(one).__name__ not in LATER or not type(one).__module__.startswith("pydantic.")) for one in about)


def fields_of(kind):
    """The members of a model of pydantic with their types. Then for each one that has to be there: the names that it can
    have, and if it can be missing when it can be null. The last thing is if the model also keeps all other members.

    Returns None if only the model itself knows what it does with them."""
    # For models, `Page[int]` is a class of its own, but not for dataclasses.
    kind, args = typing.get_origin(kind) or kind, typing.get_args(kind)
    values = variables_of(kind, args) if args else None
    config = getattr(kind, "model_config", None) or getattr(kind, "__pydantic_config__", None) or {}
    known, early = kind.__pydantic_decorators__, ("before", "wrap", "plain")
    own_schema = getattr(kind, "__get_pydantic_core_schema__", None)
    if any(one.info.mode in early for one in (*known.model_validators.values(), *known.root_validators.values())) or (
            own_schema and own_schema.__module__ != "pydantic.main"):
        return None
    # Some have functions that get a value as it is.
    own = {name for one in (*known.field_validators.values(), *known.validators.values()) if one.info.mode in early
           for name in one.info.fields}
    members, groups = {}, []
    for name, field in kind.__pydantic_fields__.items():
        alias, names = field.validation_alias, []
        for one in getattr(alias, "choices", [alias]) if config.get("validate_by_alias", True) else []:
            if isinstance(one, str):
                names.append(one)
            elif one is not None:
                members.setdefault(one.path[0], typing.Any)  # It is somewhere inside of this one.
        if not names or config.get("populate_by_name") or config.get("validate_by_name"):
            names.append(name)
        # Those that are only different in their style are the same.
        names = [one for i, one in enumerate(names) if plain(one) not in map(plain, names[:i])]
        is_own = name in own or "*" in own or comes_first(field.metadata)
        hint = filled(field.annotation, values.get(owner_of(kind, name), {})) if values else field.annotation
        for one in names:
            members.setdefault(one, typing.Any if is_own else hint)
        if field.is_required() and not hasattr(alias, "path"):
            groups.append((names, not is_own))
    return members, groups, config.get("extra") == "allow"


# All that the core schema of a model can say if its values are read here. Only pydantic knows what anything else means.
SCHEMAS = {
    "any": "",
    "none": "",
    "bool": "strict",
    "int": "strict ge gt le lt",
    "float": "strict ge gt le lt allow_inf_nan",
    "str": "strict min_length max_length",
    "literal": "expected",
    "enum": "cls members sub_type missing strict",
    "nullable": "schema",
    "union": "choices",
    "tagged-union": "choices discriminator strict from_attributes",
    "list": "items_schema min_length max_length strict fail_fast",
    "set": "items_schema strict fail_fast",
    "frozenset": "items_schema strict fail_fast",
    "tuple": "items_schema variadic_item_index strict fail_fast",
    "dict": "keys_schema values_schema min_length max_length strict fail_fast",
    "json-or-python": "json_schema python_schema",
    "function-after": "schema function json_schema_input_schema",
    "default": "schema default default_factory strict",
    "datetime": "strict microseconds_precision",
    "date": "strict",
    "uuid": "strict version",
    "model": "schema cls generic_origin post_init strict frozen revalidate_instances config root_model",
    "model-fields": "fields model_name computed_fields extra_behavior from_attributes strict",
    "model-field": "schema validation_alias serialization_alias serialization_exclude serialization_exclude_if frozen",
}
# These settings of a model make no difference for the values that are read here.
SETTINGS = """title strict extra_fields_behavior from_attributes loc_by_alias validate_by_alias validate_by_name
    populate_by_name serialize_by_alias revalidate_instances allow_inf_nan ser_json_timedelta ser_json_temporal
    ser_json_bytes ser_json_inf_nan val_json_bytes val_temporal_unit hide_input_in_errors validation_error_cause
    coerce_numbers_to_str cache_strings regex_engine url_preserve_empty_path polymorphic_serialization""".split()
# There are never lists or objects in these, and what comes out of them does not change any more.
SCALAR_SCHEMAS = "bool int float str bytes literal enum datetime date time timedelta decimal uuid".split()


# The place of a member that nobody uses.
NO_PLACE = 2 ** 16 - 1


class Unusual(Exception):
    """This model has to be made by pydantic alone."""


class Core:
    """The node of a model of pydantic that is made here, which is a lot faster than to give its text to pydantic.

    Pydantic has a description of each of its models, the core schema. It tells what pydantic would do with the text. The
    values that are just what the model says are read here like for any other class. Pydantic is asked about all others, like
    `"5"` for a number, or a date. It also makes the object of all the members. And it has the last word: if something in the
    text does not fit, it gets all of it, as if nothing of this was here. The same is true for models with something in their
    description that is not known here."""

    def __init__(self, plan, schema, kind=None):
        self.plan, self.schema, self.kind, self.config, self.busy, self.definitions = plan, schema, kind, {}, set(), {}
        if schema["type"] == "definitions":
            self.definitions = {one["ref"]: one for one in schema["definitions"]}
            self.schema = schema["schema"]

    def outer(self, kind):
        """The node of a type that is no model."""
        node = copy.copy(self.plan.nodes[self.member(self.schema, kind)])
        node.is_asked = True
        ways = [getattr(node, name) for name in Node.KINDS if getattr(node, name)]
        if all(way[0] in ("json", "raw") for way in ways):
            node.of_pydantic = kind
        return node

    def node(self, says):
        """Any error here means that only pydantic can make it."""
        schema, after = self.unwrapped(self.schema)
        about = self.about(schema)
        self.config = about.get("config", {})
        if not is_usual(self.kind) or any(value and name not in SETTINGS for name, value in self.config.items()):
            raise Unusual
        after, post_init = [self.function(one) for one in after], about.get("post_init")
        is_plain = not after and not post_init
        if about.get("root_model"):
            # It is only another name for the value in it.
            inside = self.resolved(about["schema"])
            if inside["type"] == "default":
                inside = self.about(inside)["schema"]
            node = self.then(self.value(inside), maker_of(self.kind, post_init, after, is_root=True), is_plain)
            node.is_asked = True
            return node
        fields = self.about(about["schema"])
        others = fields.get("extra_behavior") or self.config.get("extra_fields_behavior") or "ignore"
        if about["schema"]["type"] != "model-fields":
            raise Unusual
        # With `repair=True`, it has to be known which names there are in the parts that pydantic reads.
        kinds = fields_of(self.kind)[0] if self.plan.mode == "careful" else {}
        members, places, defaults, made = [], [], {}, []
        for slot, (name, field) in enumerate(fields["fields"].items()):
            about_field = self.about(field)
            value = self.resolved(about_field["schema"])
            if value["type"] == "default":
                self.about(value)
                self.default(name, value, defaults, made)
                value = value["schema"]
            names = self.names(name, about_field)
            number = self.member(value, kinds.get(names[0], typing.Any))
            members += [(one, number) for one in names]
            places += [(slot, len(names) > 1)] * len(names)
        known = {name for name, _ in members}
        if len(known) < len(members):
            raise Unusual  # Two members get the same value then.
        if others == "allow":
            # A member can also have names that do not count here. Pydantic does not keep what comes with one of these.
            paths = [path for name, field in fields["fields"].items() for path in ([name], *paths_of(field))]
            if any(len(path) > 1 for path in paths):
                raise Unusual
            lost = [(name, 0) for name in sorted({path[0] for path in paths} - known)]
            members, places = members + lost, places + [(NO_PLACE, False)] * len(lost)
        self.plan.is_quiet = self.plan.is_quiet and is_plain
        make, names = maker_of(self.kind, post_init, after), list(fields["fields"])
        return Node(says, object=("model", make, members, places, names, defaults, made, others, self.kind, is_plain))

    @staticmethod
    def about(schema):
        """What a schema says, but only if all of that is known here."""
        about = {name: value for name, value in schema.items()
                 if name not in ("type", "ref", "metadata", "serialization") and value is not None and value is not False}
        if schema["type"] not in SCHEMAS or not set(SCHEMAS[schema["type"]].split()).issuperset(about):
            raise Unknown(f"only pydantic knows what this is: {schema['type']}")
        return about

    def resolved(self, schema):
        while schema["type"] == "definition-ref":
            schema = self.definitions[schema["schema_ref"]]
        return schema

    def unwrapped(self, schema):
        """The schema of a model, and the functions that get the finished object, in the order in which they are called."""
        schema, after = self.resolved(schema), []
        while schema["type"] == "function-after":
            after.insert(0, schema["function"])
            schema = self.resolved(schema["schema"])
        return schema, after

    def class_of(self, schema):
        """Returns the class of a model if this is all that is said about it here. There could be more, or the class could be
        another one than it was when pydantic has worked out the outer model."""
        model, after = self.unwrapped(schema)
        if model["type"] != "model" or not is_usual(model["cls"]):
            return None
        own = core_of(self.plan, model["cls"])
        itself, own_after = own.unwrapped(own.schema)
        # They can also have the same names for definitions that are not the same.
        pairs = [(definition, own.definitions[name]) for name, definition in self.definitions.items() if name in own.definitions]
        return model["cls"] if all(same(*pair) for pair in [(model, itself), (after, own_after), *pairs]) else None

    def function(self, function):
        if function["type"] != "no-info":
            raise Unusual  # It also gets the other members.
        return function["function"]

    def default(self, name, schema, defaults, made):
        """What pydantic takes if a member is missing. Most of them can be the same in all objects. It makes a copy of the
        others."""
        make = schema.get("default_factory")
        if "default" in schema:
            default = defaults[name] = schema["default"]
            try:
                hash(default)
                return
            except Exception:
                is_empty = type(default) in (list, dict, set) and not default
                make = type(default) if is_empty else functools.partial(copy.deepcopy, default)
        made.append(name)
        defaults[name] = make
        self.plan.is_quiet = self.plan.is_quiet and getattr(make, "__module__", "") == "builtins"

    def names(self, name, field):
        """The names that a member can have in the JSON. The first one of them that is there counts."""
        paths = [] if self.config.get("validate_by_alias") is False else paths_of(field)
        if any(len(path) > 1 for path in paths):
            raise Unusual  # It is somewhere inside of a member.
        names = [path[0] for path in paths]
        if not names or self.config.get("validate_by_name") or self.config.get("populate_by_name"):
            names.append(name)
        return list(dict.fromkeys(names))

    def member(self, schema, kind):
        """The number of the node for a member. If pydantic has to read more than one value of it, it reads all of it."""
        try:
            return self.place(schema)
        except Unknown:
            self.plan.is_quiet = False
            return self.plan.put(self.plan.root(self.reader(schema), self.plan.within().add(kind)), None)

    def place(self, schema):
        kind = self.class_of(schema)
        if kind:
            return self.nested(schema, kind)
        return self.plan.put(self.value(schema), None)

    def nested(self, schema, kind):
        if self.unwrapped(schema)[0].get("root_model"):
            self.check(schema, set())
        return self.plan.nested(kind)

    def value(self, schema):
        try:
            return self.known(schema)
        except Unknown:
            pass
        what = self.resolved(schema)
        is_scalar = what["type"] in SCALAR_SCHEMAS
        if not is_scalar and self.plan.mode == "careful":
            raise Unknown("there can be names in it")
        self.plan.is_quiet = self.plan.is_quiet and is_scalar and not what.get("missing")
        read = self.reader(schema)
        if is_scalar:
            return Node("a value", **dict.fromkeys(Node.SCALARS, ("json", read, False)))
        return self.plan.root(read, 0)

    def known(self, schema):
        """The node for a schema whose usual values are read here."""
        kind = self.class_of(schema)
        if kind:
            number = self.nested(schema, kind)
            if not self.unwrapped(schema)[0].get("root_model"):
                return Node("an object", object=("same", number))
            if not self.plan.nodes[number]:
                raise Unknown("this is inside of itself")
            return copy.copy(self.plan.nodes[number])
        if schema["type"] == "definition-ref":
            name = schema["schema_ref"]
            if name in self.busy:
                raise Unknown("this is inside of itself")
            self.busy.add(name)
            try:
                return self.known(self.definitions[name])
            finally:
                self.busy.discard(name)
        what, about = schema["type"], self.about(schema)
        if what == "any":
            ranks = dict.fromkeys(Node.SCALARS, 1)
            return Node("anything", ranks=ranks, **{name: getattr(self.plan.nodes[0], name) for name in Node.KINDS})
        if what == "none":
            return Node("null", ranks={"null": 2}, null=KEEP)
        if what == "bool":
            return self.scalar(schema, {"boolean": 2}, boolean=KEEP)
        if what == "int":
            return self.scalar(schema, {"whole": 2}, whole=between(about))
        if what == "float":
            way = within(about)
            ways = {} if about.get("strict") or self.config.get("strict") else {"whole": FLOAT if way == KEEP else way}
            return self.scalar(schema, {"float": 2, "whole": 1}, float=way, **ways)
        if what == "str":
            has_limits = "min_length" in about or "max_length" in about
            return self.scalar(schema, {"string": 2}, string=("length", *limits(about)) if has_limits else KEEP)
        if what == "datetime" and about.get("microseconds_precision", "truncate") == "truncate":
            zone = sys.modules["pydantic_core"].TzInfo
            return self.scalar(schema, None, string=("moment", {0: zone(0)}, zone))
        if what == "date":
            return self.scalar(schema, None, string=("date",))
        if what == "uuid" and "version" not in about:
            return self.scalar(schema, None, string=("uuid", sys.modules["uuid"].UUID, parts_of_uuid()))
        if what in ("literal", "enum"):
            pairs = [(one, one) for one in about["expected"]] if what == "literal" else [(one.value, one) for one in about["members"]]
            if any(type(value) not in (str, int) for value, _ in pairs):
                raise Unknown("the same value can be written in several ways")
            tables = {"string": {}, "whole": {}}
            for value, result in pairs:
                tables["string" if type(value) is str else "whole"].setdefault(value, result)
            self.plan.is_quiet = self.plan.is_quiet and not about.get("missing")
            # For a literal, 1.0 and true are the same as 1. An enum is never better than another type.
            ranks = {"string": 2, **(dict.fromkeys(("whole", "float", "boolean"), 2) if tables["whole"] else {})}
            ways = {name: table(values) for name, values in tables.items() if values}
            return self.scalar(schema, ranks if what == "literal" else {}, **ways)
        if what == "nullable":
            node = self.value(about["schema"])
            ranks = node.ranks and {**node.ranks, "null": 2}
            return Node(node.says, ranks=ranks, **{**{name: getattr(node, name) for name in Node.KINDS}, "null": KEEP})
        if what == "json-or-python":
            return self.known(about["json_schema"])
        if what == "union":
            return self.union(schema, [self.known(one[0] if isinstance(one, tuple) else one) for one in about["choices"]])
        if what == "tagged-union":
            return Node("an object", object=self.tagged(about["discriminator"], about["choices"]))
        if what == "function-after":
            function = self.function(about["function"])
            return self.then(self.value(about["schema"]), function)
        if what == "list":
            return Node("a list", list=("list", self.item(about), sized(about)))
        if what in ("set", "frozenset"):
            return Node("a list", list=(what, self.item(about)))
        if what == "tuple":
            items, more = about["items_schema"], about.get("variadic_item_index")
            if more is None:
                return Node("a list", list=("row", [self.place(item) for item in items], len(items), None))
            if len(items) == 1:
                return Node("a list", list=("tuple", self.place(items[0])))
        if what == "dict":
            names = about.get("keys_schema", {"type": "any"})
            if names["type"] in ("any", "str") and not self.about(names):
                value = self.place(about["values_schema"]) if "values_schema" in about else 0
                return Node("an object", object=("dict", value, None, sized(about)))
        raise Unknown(f"this is too much for boltjson: {what}")

    def item(self, about):
        return self.place(about["items_schema"]) if "items_schema" in about else 0

    def scalar(self, schema, ranks, **ways):
        """Pydantic is asked about each kind of value that has no way here, and about those that are not what is usual."""
        ask = ("json", self.reader(schema, True), False)
        ways = {name: way if way in (KEEP, FLOAT) else ("first", [way, ask]) for name, way in ways.items()}
        return Node("a value", ranks=ranks, **{**dict.fromkeys(Node.SCALARS, ask), **ways})

    def union(self, schema, nodes):
        """Pydantic takes the type that a value fits best, and the first one of these if there are several. It is only asked if
        this is not clear: 2 means that a type takes a value as it is, or that nobody knows that, and 1 that it is still better
        than those that make something else of it."""
        ranks, ways = {}, {}
        for name in Node.SCALARS:
            all_ranks = [getattr(node, name) and (2 if node.ranks is None else node.ranks.get(name)) or 0 for node in nodes]
            best = ranks[name] = max(all_ranks)
            way = getattr(nodes[all_ranks.index(best)], name)
            way = way[1][0] if way and way[0] == "first" else way
            if best and all_ranks.count(best) == 1 and way[0] not in ("json", "then", "moment", "date", "uuid"):
                ways[name] = way
        new = self.scalar(schema, ranks, **ways)
        for name in ("list", "object"):
            kinds = [getattr(node, name) for node in nodes if getattr(node, name)]
            if len(kinds) > 1:
                choices = [one[0] if isinstance(one, tuple) else one for one in schema["choices"]]
                kinds = [self.told_apart([one for one, node in zip(choices, nodes) if getattr(node, name)])]
            setattr(new, name, kinds[0] if kinds else None)
        return new

    def told_apart(self, choices):
        """Nobody has told pydantic that a member says which model this is, but it is clear if each of them needs another text
        there. Then none of the others can be right."""
        all_tags = [self.tags_of(choice) for choice in choices]
        for name in all_tags[0]:
            texts = [text for tags in all_tags for text in tags.get(name, ())]
            if all(name in tags for tags in all_tags) and len(set(texts)) == len(texts):
                return self.tagged(name, {text: choice for choice, tags in zip(choices, all_tags) for text in tags[name]})
        raise Unknown("only pydantic knows which one is better")

    def tags_of(self, choice):
        """The members of a model that can only have a few texts, by the only name that they have in the JSON."""
        kind, tags = self.class_of(choice), {}
        if not kind:
            return tags
        own, model = core_of(self.plan, kind), self.unwrapped(choice)[0]
        own.config = model.get("config", {})
        for name, field in model["schema"].get("fields", {}).items():
            names, value = own.names(name, field), self.resolved(field["schema"])
            value = self.resolved(value["schema"]) if value["type"] == "default" else value
            texts = value.get("expected", ())
            if len(names) == 1 and texts and all(type(text) is str for text in texts):
                tags[names[0]] = texts
        return tags

    def tagged(self, name, choices):
        """The value of one member says which model this is."""
        pairs = []
        for tag, choice in choices.items():
            if type(name) is not str or type(tag) is not str or tag not in self.tags_of(choice).get(name, ()):
                raise Unknown("only pydantic knows which one it is")
            pairs.append((f'"{tag}"', self.plan.nested(self.class_of(choice))))
        return "tagged", name, pairs

    def then(self, node, function, is_plain=False):
        """The same, but a function gets the value in the end."""
        self.plan.is_quiet = self.plan.is_quiet and is_plain
        # There are no ranks, because in a union, pydantic can also call this if it takes another type in the end.
        new = Node(node.says, **{name: then(getattr(node, name), function) for name in Node.SCALARS if getattr(node, name)})
        for name, how in (("list", "list"), ("object", "dict")):
            old = getattr(node, name)
            if old and old[0] != how:
                raise Unknown("nobody else can call a function here")
            if old:
                setattr(new, name, (*old[:-1], chained(old[-1] or itself, function)))
        return new

    def reader(self, schema, is_rare=False):
        """What pydantic makes of the text of a value. If this `is_rare`, it is only worked out when there is one."""
        self.check(schema, set())
        definitions = list(self.definitions.values())
        whole = {"type": "definitions", "schema": schema, "definitions": definitions} if definitions else schema
        config, read = self.config, None

        def make():
            # It must not take the models as they are now, but as they were.
            return sys.modules["pydantic_core"].SchemaValidator(whole, config, _use_prebuilt=False).validate_json

        def ask(text):
            nonlocal read
            read = read or make()
            return read(text)
        return ask if is_rare else make()

    def check(self, schema, seen):
        """Some functions also get the other members of the model. Only pydantic can call them, when it makes all of it."""
        if isinstance(schema, dict):
            if schema.get("type") == "with-info" or schema.get("default_factory_takes_data"):
                raise Unusual
            if schema.get("type") == "definition-ref" and schema["schema_ref"] not in seen:
                seen.add(schema["schema_ref"])
                self.check(self.definitions[schema["schema_ref"]], seen)
            # In a model inside of this one, they get the members of that one. But a root model has none.
            if schema.get("type") != "model" or schema.get("root_model"):
                for name, value in schema.items():
                    if name not in ("metadata", "serialization", "default", "expected", "members"):
                        self.check(value, seen)
        elif isinstance(schema, (list, tuple)):
            for value in schema:
                self.check(value, seen)


def paths_of(field):
    """Where the value of a member can be, if it has other names in the JSON. Mostly, such a path only has one step."""
    alias = field.get("validation_alias")
    if alias is None or isinstance(alias, str):
        return [] if alias is None else [[alias]]
    return alias if isinstance(alias[0], list) else [alias]


def same(one, other):
    """Do two schemas say the same?"""
    if one is other:
        return True
    if type(one) is not type(other):
        return False
    if isinstance(one, dict):
        if isinstance(one.get("type"), str):
            one, other = [{name: value for name, value in schema.items() if name not in ("ref", "metadata", "serialization")}
                          for schema in (one, other)]
        return one.keys() == other.keys() and all(same(value, other[name]) for name, value in one.items())
    if isinstance(one, (list, tuple)):
        return len(one) == len(other) and all(map(same, one, other))
    return type(one) in (str, int, bool, types.MethodType) and one == other


def is_usual(kind):
    """Does reading a model do what pydantic does for all of them? Somebody can have changed that, and there are plugins."""
    return (hasattr(kind, "model_validate_json") and not has_own_reader(kind)
            and type(kind.__pydantic_validator__) is sys.modules["pydantic_core"].SchemaValidator)


def core_of(plan, kind):
    return Core(plan, kind.__pydantic_core_schema__, kind)


def maker_of(kind, post_init=None, after=(), is_list=False, is_root=False):
    """The last step of pydantic. It makes a model of a tuple: its `__dict__`, a dict with all other members or None, and the
    names of the members that were there. A root model is just made of its value. If this `is_list`, it makes a list of
    models of a list of tuples, and that takes less time for each of them."""
    schema = {"type": "model", "cls": kind, "schema": {"type": "any"}, "root_model": is_root}
    if post_init:
        schema["post_init"] = post_init
    for function in after:
        schema = {"type": "function-after", "function": {"type": "no-info", "function": function}, "schema": schema}
    schema = {"type": "list", "items_schema": schema} if is_list else schema
    return sys.modules["pydantic_core"].SchemaValidator(schema, _use_prebuilt=False).validate_python


@functools.cache
def can_make():
    """Can pydantic do its last step alone? Nobody has promised that, so this is tried once."""
    class Model:
        __slots__ = "__dict__", "__pydantic_fields_set__", "__pydantic_extra__", "__pydantic_private__"
        __pydantic_complete__ = True

        def done(self, context):
            self.__dict__["context"] = context

    try:
        Model.__pydantic_validator__ = sys.modules["pydantic_core"].SchemaValidator({"type": "int"})
        [one] = maker_of(Model, "done", [itself], True)([({"a": 5}, {"b": 6}, {"a"})])
        other = maker_of(Model, is_root=True)(5)
        is_right = (
            type(one) is type(other) is Model
            and (one.__dict__, one.__pydantic_fields_set__) == ({"a": 5, "context": None}, {"a"})
            and (one.__pydantic_extra__, one.__pydantic_private__) == ({"b": 6}, None)
            and (other.__dict__, other.__pydantic_fields_set__) == ({"root": 5}, {"root"}))
        return is_right and sys.modules["pydantic"].VERSION.startswith("2.")
    except Exception:
        return False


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


def limits(about):
    return about.get("min_length", 0), about.get("max_length", sys.maxsize)


def between(about):
    """The way for whole numbers with these limits."""
    most, given = 2 ** 63 - 1, [about[name] for name in ("ge", "gt", "le", "lt") if name in about]
    if any(type(limit) is not int or abs(limit) >= most for limit in given):
        raise Unknown("this number is too large")
    low = max(about.get("ge", -most), about.get("gt", -most) + 1)
    return ("between", low, min(about.get("le", most), about.get("lt", most) - 1)) if given else KEEP


def within(about):
    """The same for floats."""
    if "ge" in about and "gt" in about or "le" in about and "lt" in about:
        raise Unknown("there are two limits on the same side")
    low, high = float(about.get("ge", about.get("gt", "-inf"))), float(about.get("le", about.get("lt", "inf")))
    has_limits = not about.keys().isdisjoint(("ge", "gt", "le", "lt"))
    return ("within", low, high, "gt" in about, "lt" in about) if has_limits else KEEP


def sized(about):
    """Checks how many values there are, if that matters."""
    low, high = limits(about)
    if "min_length" not in about and "max_length" not in about:
        return None

    def check(values):
        if not low <= len(values) <= high:
            raise ValueError("there are too many of them, or not enough")
        return values
    return check


class Within:
    """Stands for a type inside of a model of pydantic."""

    def __init__(self, kind):
        self.kind = kind

    def __eq__(self, other):
        return type(other) is Within and self.kind == other.kind

    def __hash__(self):
        return hash((Within, self.kind))


class Inside(Plan):
    """The nodes inside of a model of pydantic. That gets JSON and checks everything itself, so nothing is made of the
    values here. They are only put right, and what nobody knows here stays as it is."""

    def __init__(self, plan):
        super().__init__(plan.mode, True)
        self.nodes, self.kinds, self.is_quiet, self.inside, self.depth = plan.nodes, plan.kinds, False, self, 1

    def add(self, kind):
        number = len(self.nodes)
        try:
            found = super().add(kind)
        except Exception:
            self.forget(number)  # Only pydantic knows what this is.
            return 0
        if found == number:
            self.kinds[number] = Within(kind)
        return found

    def node(self, kind):
        if comes_first(getattr(kind, "__metadata__", ())):
            raise unknown(kind)
        return super().node(kind)

    def collection(self, base, args, kind):
        node = super().collection(base, args, kind)
        if node and node.list and node.list[0] != "row":
            node.list = ("list", node.list[1], None)
        elif node and node.object:
            node.object = ("dict", node.object[1], None, None)
        return node

    def type(self, base, args, kind):
        if hasattr(base, "__get_pydantic_core_schema__") and not hasattr(base, "__pydantic_validator__"):
            if base.__module__ != "pydantic.types" or not base.__name__.endswith(("Date", "Datetime")):
                raise unknown(kind)
            base = datetime.date if base.__name__.endswith("Date") else datetime.datetime  # Like `PastDate`.
        node, place = super().type(base, args, kind), (base.__module__, base.__name__)
        if place in TIMES or place in (("uuid", "UUID"), ("decimal", "Decimal")):
            # As a text, they are fine already. For dates, there are other ways to write them.
            return Node(node.says, more=node.more if place in TIMES else None)
        return node

    def model(self, kind, says):
        known = fields_of(kind)
        if known is None:
            raise unknown(kind)
        members, *others = known
        if getattr(kind, "__pydantic_root_model__", False):
            return self.node(members["root"])
        return Node(says, object=("open", self.members(kind, members), None, *others))

    def object(self, kind, function, members):
        fields = getattr(kind, "__dataclass_fields__", {})
        needed = [name for name in members if name in fields and not has_default(fields[name])]
        return ("open", self.members(kind, members), None, [([name], True) for name in needed], False)

    def named_tuple(self, kind, args):
        node = super().named_tuple(kind, args)
        _, _, members, names, _, defaults, *_ = node.object
        node.list = (*node.list[:-1], None)
        node.object = ("open", members, None, [([name], True) for name in names if name not in defaults], False)
        return node

    def typed_dict(self, kind, args):
        _, members, needed = super().typed_dict(kind, args)
        return ("open", members, None, [([name], True) for name in needed], False)


def takes_all(object):
    """Is there a place for members with any name in it?"""
    return object[0] == "raw" or object[0] == "open" and object[4]


def explain(text, error):
    """What pydantic does not like: the way to it in this text, and why. The way comes as two lists, the names in it and the
    numbers in it. If a member is missing, no reason is needed."""
    first, value, way = error.errors(include_url=False)[0], loads(text), []
    is_missing = first["type"].startswith("missing") and not first["type"].startswith("missing_sentinel")
    for step in first["loc"][:-1] if is_missing else first["loc"]:
        if isinstance(value, dict):
            names = [step] if step in value else [name for name in value if plain(name) == plain(str(step))]
        else:
            names = [step] if isinstance(value, list) and step in range(len(value)) else []
        # Some of them are only there to say which one of several types this is about.
        if len(names) == 1:
            way, value = [*way, names[0]], value[names[0]]
    if is_missing:
        way.append(first["loc"][-1])
    numbers = [step if isinstance(step, int) else None for step in way]
    return [str(step) for step in way], numbers, "" if is_missing else first["msg"]


class Missing:
    """Stands for a member that is not there."""


def members_to(make, names):
    """Puts the members into a dict, but only those that are there."""
    return lambda *values: make({name: value for name, value in zip(names, values) if value is not Missing})


def has_default(field):
    missing = sys.modules["dataclasses"].MISSING
    return field.default is not missing or field.default_factory is not missing


def open_to(members, left_out, nulls, end):
    """Puts the members under the names that they have in the class. Those that nobody knows stay as they are."""
    known, names = {}, {name for name, _ in members}
    for name in names:
        # If two of them are the same then, nobody can tell which one is meant.
        known[plain(name)] = None if plain(name) in known else name

    def make(values):
        new = {}
        for name, value in values.items():
            right = name if name in names else known.get(plain(name)) or name
            # The exact name wins.
            right = name if right in values else right
            if value is not None or right not in left_out:
                new[right] = value
        for others in nulls:
            if not any(name in new for name in others):
                new[others[0]] = None
        return new if end is None else end(new)
    return make


def in_json(value):
    """What JSON has instead of some objects of Python."""
    return list(value) if isinstance(value, (set, frozenset)) else str(value)


def when_null(way):
    """What null becomes, if this is always the same."""
    if way == KEEP:
        return None
    return way[1].get(None, Missing) if way and way[0] == "table" else Missing


def itself(value):
    return value


def only_value(values):
    [value] = values.values()
    return value


class Loose:
    """The plan for `repair=True`. All that is new comes after what the type says by itself, so a value that fits already
    does not become another one."""

    def __init__(self, plan):
        self.plan, self.old = plan, plan.nodes
        self.nodes = list(self.old)
        for number in range(1, len(self.old)):
            if self.old[number] is not self.old[0]:
                self.nodes[number] = self.node(number)
        for node in self.nodes:
            if node.object and node.object[0] == "several":
                how, options, *others = node.object
                node.object = (how, [self.possible(*option) for option in options], *others)

    def possible(self, number, members, *others):
        """Now it is also known which kinds of values the members of a class can be made of."""
        object = self.nodes[number].object
        if object[0] != "raw":
            nodes, left_out = dict(members_in(object)), object[-1]
            members = [(name, bits, self.nodes[nodes[name]].bits() | (name in left_out)) for name, bits, _ in members]
        return number, members, *others

    def add(self, says, object):
        self.nodes.append(Node(says, object=object))
        return len(self.nodes) - 1

    def node(self, number):
        old = self.old[number]
        kinds = {name: getattr(old, name) for name in Node.KINDS}
        new = Node(old.says, old.texts, {name: list(ways) for name, ways in old.more.items()}, **kinds)

        def also(rank, way, *names):
            for name in names:
                new.more.setdefault(name, []).append((rank, way))

        pack = self.packer(old.list)
        if old.list or old.object:
            also(6, attempt(self.inside(number)), "string")
        if pack:
            # One value stands for a list with nothing else in it, and null for a list without anything.
            item = self.old[old.list[1]]
            for name in Node.SCALARS[1:]:
                if item.way(name):
                    also(7, then(item.way(name), lambda value: pack([value])), name)
            also(8, attempt(lambda _: pack([])), "null")
            if not old.object:
                new.object = self.opened(number, old.list[1], lambda value: pack([value]))
        elif not old.list:
            new.list = ("only", number)
        if old.object and old.object[0] == "dict":
            end = old.object[3] or dict
            also(8, attempt(lambda _: end({})), "null")
        elif old.object and old.object[0] != "raw":
            new.object = self.opened(number, number)
        if type(self.plan.kinds[number]) is Within:
            # Pydantic could still know what to do with it.
            also(9, KEEP, *Node.SCALARS)
        for name in Node.SCALARS:
            setattr(new, name, new.way(name))
        return new

    @staticmethod
    def packer(how):
        """What makes a list of this kind."""
        if not how or how[0] in ("row", "raw"):
            return None
        return {"list": how[-1] or itself, "set": set, "frozenset": frozenset, "tuple": tuple}[how[0]]

    def inside(self, number):
        """Reads a string that has JSON in it."""
        kind, takes_objects = self.plan.kinds[number], bool(self.old[number].object)
        is_within = type(kind) is Within

        def read(text):
            text = text.strip()
            if text[:1] not in ("{", "["):
                return NotImplemented
            try:
                try:
                    loads(text)
                except ValueError:
                    # This could just as well be a text that happens to start with a bracket.
                    if text[0] == "[" or not takes_objects:
                        return NotImplemented
                return read_loosely(text, kind) if is_within else loads(text, type=kind, repair=True)
            except RecursionError:
                return NotImplemented
        return read

    def opened(self, number, source, pack=None):
        """An object for the classes of the node `source`, whose names can be in another style.

        If a list is wanted here, `pack` makes one with nothing else in it. The object can also be there only for one value
        in it, like `{"users": [...]}`. If that is what is wanted here, then this takes it out."""
        object = self.old[source].object
        options, other, tag, values = [], None, None, None
        if object and object[0] == "several":
            _, options, other, tag, _ = object
        elif object and object[0] == "dict":
            other = self.plan.dict_of(source)
        elif object:
            options = [self.plan.option(source)]
        if other is not None:
            _, values, name, end = self.old[other[0]].object
            if pack:
                other = self.add("an object", ("dict", values, name, chained(end or itself, pack))), other[1]
        new = {number: self.maker(number, pack) for number, *_ in options}
        options = [(new[at][0], members, needed, texts, new[at][1]) for at, members, needed, texts, _ in options]
        tag = tag and (tag[0], [(text, new[at][0]) for text, at in tag[1]])
        # If it could just as well be a dict with this one value, then it is one. And there are models that take any name.
        is_clear = values is None or pack and (values == 0 or not self.old[values].list)
        is_clear = is_clear and not any(takes_all(self.old[at].object) for at in new)
        around = self.add(self.old[number].says, ("dict", number, None, only_value)) if is_clear else None
        return "several", options, other, tag, (around, "[" if pack else "{")

    def maker(self, number, pack):
        """A node only for the objects of one class. Also returns the members that it cannot be made without."""
        how, *rest = self.old[number].object
        if how == "raw":
            return self.add(self.old[number].says, ("raw", chained(rest[0], pack), [], None)) if pack else number, []
        if how == "open":
            members, read, groups, _ = rest
            ways = {name: self.old[at].null for name, at in members if at}
            nulls = [names for names, is_plain in groups if is_plain and all(ways.get(name) == KEEP for name in names)]
            needed = {name for names, _ in groups for name in names}
            left_out = [name for name, _ in members if name not in needed and name in ways and not ways[name]]
            end = read_json_of(read) if read else None
            end = chained(end or itself, pack) if pack else end
            says = self.old[number].says
            new = self.add(says, ("open", members, open_to(members, left_out, nulls, end), left_out))
            return new, [names[0] for names, _ in groups if len(names) == 1 and names not in nulls]
        if how == "class":
            make, members, names, count, defaults, made, init, fills, _ = rest
        else:
            make, members, needed = rest if how == "named" else (None, *rest)
            names = [name for name, _ in members]
            count, defaults, made = len(names), {name: Missing for name in names if name not in needed}, []
            make, init, fills = members_to((lambda values, kind=make: kind(**values)) if make else itself, names), None, False
        # What can be null can also be missing. And if there is something else for what is missing, null is the same.
        nulls = {name: when_null(self.old[at].null) for name, at in members if at}
        defaults = {**{name: value for name, value in nulls.items() if value is not Missing}, **defaults}
        left_out = [name for name, at in members if name in defaults and not self.old[at].null]
        if pack:
            make, init, fills = (lambda *values, kind=make, **named: pack(kind(*values, **named))), None, False
        new = ("class", make, members, names, count, defaults, made, init, fills, left_out)
        return self.add(self.old[number].says, new), [name for name, _ in members if name not in defaults]
