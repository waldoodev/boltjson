"""Says what JSON has to look like to become some type. `plan.rs` asks this once for each of them.

A type becomes a list of nodes. Each node says what to do with each kind of value. The values in lists and objects have
nodes of their own, so a type can also be inside of itself. The first node takes everything as it is.
"""
import enum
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


class Node:
    """What to do with each kind of value."""
    SCALARS = ("null", "boolean", "whole", "float", "string")
    __slots__ = ("says", *SCALARS, "list", "object")

    def __init__(self, says, **kinds):
        self.says = says
        for kind in self.__slots__[1:]:
            setattr(self, kind, kinds.get(kind))

    def all(self):
        return tuple(getattr(self, name) for name in self.__slots__)


SIMPLE = {
    None: Node("null", null=KEEP),
    type(None): Node("null", null=KEEP),
    bool: Node("a bool", boolean=KEEP),
    int: Node("an int", whole=KEEP),
    float: Node("a float", whole=FLOAT, float=KEEP),
    str: Node("a str", string=KEEP),
}
# What it says, and what plan.rs does with the text.
TIMES = {
    ("datetime", "datetime"): ("a date with a time", "datetime"),
    ("datetime", "date"): ("a date", "date"),
    ("datetime", "time"): ("a time", "time"),
    ("uuid", "UUID"): ("a UUID", "uuid"),
}
LISTS = ("list", "Sequence", "MutableSequence", "Collection", "Iterable", "Reversible")
SETS = ("set", "Set", "MutableSet")
DICTS = ("dict", "Mapping", "MutableMapping")
# These only say something about a member. What it is comes after them.
ABOUT_MEMBER = ("Required", "NotRequired", "ReadOnly", "Final")
VARARGS, VARKEYWORDS = 4, 8


def describe(kind):
    """Returns the nodes of a type, and which one of them is about the type itself."""
    plan = Plan()
    number = plan.add(kind)
    return [node.all() for node in plan.nodes], number


def unknown(kind, why=""):
    return TypeError(f"boltjson cannot read a {kind.__qualname__ if isinstance(kind, type) else kind}{why}")


def hints_of(kind):
    """The types of all members of a class."""
    try:
        return typing.get_type_hints(kind, include_extras=True)
    except NameError:
        # A class inside of a function does not find itself by its name.
        return typing.get_type_hints(kind, localns={**vars(kind), kind.__name__: kind}, include_extras=True)


def filled(hint, values):
    """Puts types where the variables are that stand for them."""
    if isinstance(hint, typing.TypeVar):
        return values.get(hint, hint)
    inside = getattr(hint, "__parameters__", None)
    if not inside or typing.get_origin(hint) is None:
        return hint
    return hint[tuple(values.get(variable, variable) for variable in inside)]


def variables_of(kind, args):
    """Which types the variables of a class stand for, and those of all its bases."""
    values, todo = {}, [(kind, args)]
    while todo:
        kind, args = todo.pop()
        if kind in values:
            continue
        values[kind] = dict(zip(getattr(kind, "__parameters__", ()), args))
        for base in vars(kind).get("__orig_bases__", kind.__bases__):
            origin = typing.get_origin(base) or base
            if isinstance(origin, type):
                todo.append((origin, [filled(arg, values[kind]) for arg in typing.get_args(base)]))
    return values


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
    # Something like a property would get in the way.
    inside = [vars(base)[name] for base in kind.__mro__ for name in names if name in vars(base)]
    return not any(hasattr(type(value), "__set__") or hasattr(type(value), "__delete__") for value in inside)


def name_of(hint):
    return getattr(hint, "_name", None) or getattr(hint, "__name__", None)


class Plan:
    def __init__(self):
        self.nodes = [self.anything(KEEP)]
        self.known = {typing.Any: 0, object: 0}

    def add(self, kind):
        """Returns the number of the node for a type."""
        number = len(self.nodes)
        try:
            number = self.known.setdefault(kind, number)
        except TypeError:
            pass  # Something in it has no hash.
        if number == len(self.nodes):
            self.nodes.append(None)
            self.nodes[number] = self.node(kind)
        return number

    def members(self, kinds):
        return [(name, self.add(kind)) for name, kind in kinds.items()]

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
            return self.node(args[0])
        if origin is typing.Union or origin is types.UnionType:
            return self.union(args, kind)
        if name_of(origin) == "Literal":
            return self.options([(value.value if isinstance(value, enum.Enum) else value, value) for value in args], kind)
        base = origin or kind
        if not isinstance(base, type):
            raise unknown(kind)
        return self.collection(base, args, kind) or self.type(base, args, kind)

    @staticmethod
    def anything(way, then=None):
        """Everything is fine here. There can be a function that is called with it in the end."""
        return Node("anything", **dict.fromkeys(Node.SCALARS, way), list=("list", 0, then), object=("dict", 0, None, then))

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

    def type(self, base, args, kind):
        place = (base.__module__, base.__name__)
        if issubclass(base, enum.Enum):
            return self.enum(base)
        if place in TIMES:
            says, how = TIMES[place]
            return Node(says, string=(how, base))
        if place == ("decimal", "Decimal"):
            return Node("a number", whole=digits(base), float=digits(base), string=("number", base))
        says = f"an object ({base.__qualname__})"
        if issubclass(base, dict) and hasattr(base, "__required_keys__"):
            return Node(says, object=self.typed_dict(base, args))
        if issubclass(base, tuple) and hasattr(base, "_fields"):
            return self.named_tuple(base, args)
        if hasattr(base, "__dataclass_fields__"):
            return Node(says, object=self.dataclass(base, args))
        if hasattr(base, "model_validate"):
            node = self.anything(call(kind.model_validate), kind.model_validate)
            return node if getattr(base, "__pydantic_root_model__", False) else Node(says, object=node.object)
        # Somebody's own kind of number or text.
        if issubclass(base, int):
            return Node("an int", whole=call(base))
        if issubclass(base, float):
            return Node("a float", whole=call(base), float=call(base))
        if issubclass(base, str):
            return Node("a str", string=call(base))
        raise unknown(kind)

    def dataclass(self, kind, args):
        values, hints, members = variables_of(kind, args), hints_of(kind), {}
        for name, field in kind.__dataclass_fields__.items():
            hint = hints.get(name, typing.Any)
            if type(hint).__name__ == "InitVar":
                hint = hint.type
            if not field.init or hint is typing.ClassVar or typing.get_origin(hint) is typing.ClassVar:
                continue
            # The class that has this field in its own code.
            owner = [base for base in kind.__mro__ if vars(base).get("__dataclass_fields__", {}).get(name) is field][-1]
            members[name] = filled(hint, values.get(owner, {}))
        return self.object(kind, kind.__init__, members)

    def object(self, kind, function, members):
        """How to make an object of these members. It is the same as if somebody calls the class."""
        known = parameters(function)
        if known is None or kind.__new__ is not object.__new__ or type(kind).__call__ is not type.__call__:
            return ("named", kind, self.members(members))
        names, count, defaults = known
        for name in names:
            if name not in members and name not in defaults:
                raise unknown(kind, f", because its __init__ needs `{name}`, and that is no field of it")
        # There can be something that only `__init__` knows how to make.
        made = [name for name, value in defaults.items() if type(value).__name__ == "_HAS_DEFAULT_FACTORY_CLASS"]
        members = self.members({name: hint for name, hint in members.items() if name in names})
        return ("class", kind, members, names, count, defaults, made, in_order(function), only_fills(kind, names))

    def named_tuple(self, kind, args):
        values, hints = variables_of(kind, args)[kind], hints_of(kind)
        names, defaults = kind._fields, kind._field_defaults
        members = self.members({name: filled(hints.get(name, typing.Any), values) for name in names})
        return Node(f"a list ({kind.__qualname__})",
                    list=("row", [number for _, number in members], len(names) - len(defaults), kind),
                    object=("class", kind, members, names, len(names), defaults, [], None, False))

    def typed_dict(self, kind, args):
        values, hints = variables_of(kind, args)[kind], hints_of(kind)
        needed = []
        for name, hint in hints.items():
            # If the types are only there as text, then the class itself does not know this.
            about = name_of(typing.get_origin(hint))
            if about == "Required" or name in kind.__required_keys__ and about != "NotRequired":
                needed.append(name)
        return ("typed dict", self.members({name: filled(hint, values) for name, hint in hints.items()}), needed)

    def enum(self, kind):
        more = getattr(kind._missing_, "__func__", None) is not enum.Enum._missing_.__func__
        return self.options([(member.value, member) for member in kind.__members__.values()], kind, kind if more else None)

    def options(self, pairs, kind, more=None):
        """Only these values, and what each of them becomes. A function can know `more` of them."""
        tables, texts = {}, {}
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
        if not tables:
            raise unknown(kind, ", because its values are no JSON")
        if more:
            for name in Node.SCALARS[1:]:
                tables.setdefault(name, {})
        says = ", ".join(list(texts)[:12]) + (", ..." if len(texts) > 12 else "")
        return Node(f"one of {says}" if len(texts) > 1 else says, **{name: table(values, more) for name, values in tables.items()})

    def union(self, kinds, kind):
        """Each kind of value can only be for one of them, or nobody could tell which one is meant."""
        nodes = [self.node(one) for one in kinds]
        says = [node.says for node in nodes if node.says != "null"]
        new = Node(" or ".join(dict.fromkeys(says + ["null"] * (len(says) < len(nodes)))))
        for name in Node.SCALARS:
            ways = []
            for way in (getattr(node, name) for node in nodes):
                if way and way not in ways:
                    ways.append(way)
            # An int stays an int, also if it could become a float.
            ways.sort(key=lambda way: way[0] in ("float", "digits"))
            if KEEP in ways:
                del ways[ways.index(KEEP) + 1:]
            setattr(new, name, ways[0] if len(ways) == 1 else ("first", ways) if ways else None)
        lists = [node.list for node in nodes if node.list]
        if len(lists) > 1:
            raise unknown(kind, ", because nobody can tell which kind of list is meant")
        new.list = lists[0] if lists else None
        objects = [(one, node.object) for one, node in zip(kinds, nodes) if node.object]
        if len(objects) == 1:
            new.object = objects[0][1]
        elif any(hasattr(one, "model_validate") for one, _ in objects):
            # Pydantic knows best which one of its models is meant.
            adapter = sys.modules["pydantic"].TypeAdapter(typing.Union[tuple(one for one, _ in objects)])
            new.object = ("dict", 0, None, adapter.validate_python)
        elif objects:
            new.object = ("several", [self.add(one) for one, _ in objects])
        return new
