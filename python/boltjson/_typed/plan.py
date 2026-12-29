"""The plan for a type, if every value has to be what the type says."""
import copy
import enum
import itertools
import sys
import types
import typing

from .arrays import array_of, Numbers
from .hints import (
    about_member, filled, hints_of, in_order, is_quiet, name_of, only_fills, ordered, owner_of, parameters, parts_of_uuid,
    says_others, types_of_parameters, variables_of,
)
from .models import ALONE, complete, config_of, is_model, Models, says_more
from .nodes import (
    attempt, call, chained, digits, FLOAT, KEEP, left_to, members_in, more, Node, other_names, table, then, Unknown, unknown,
)
from .values import (
    as_bool, as_day, as_float, as_int, as_moment, as_null, as_time, by_text, day_of, NUMBER, text_of, without_errors,
)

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


def last_of(way):
    """Of several ways, the last one takes the most."""
    way = way[1][-1] if way[0] == "first" else way
    return way[1] if way[0] == "same" else way


class Plan(Models):
    """The nodes of a type, if every value has to be what the type says."""

    def __init__(self, mode, is_raw):
        self.mode, self.is_raw, self.nodes, self.kinds = mode, is_raw, [self.anything(KEEP)], [typing.Any]
        self.known = {typing.Any: 0, object: 0}
        # Code of the user could do anything, so nothing can be different then.
        self.is_quiet = True
        self.is_ordered = False
        # The same for what is inside of models: there is one for everything that can be around it.
        self.insides, self.is_inside = [], False
        # For models of pydantic: is one of them made here, what are they like now, and how many are around this place?
        self.makes_models, self.models, self.depth = False, {}, 0
        # The classes whose schema is fine, see `Core.check`.
        self.checked = set()

    def within(self, around=ALONE):
        """The same for what is inside of a model of pydantic, see `Around`."""
        from .loose import Inside  # That one is made of this class, so it cannot be there earlier.
        found = [inside for inside in self.insides if inside.around == around]
        if not found:
            found = [Inside(self, around)]
            self.insides += found
        return found[0]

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
            if self.nodes[number] is self.nodes[0]:
                # It is only another name for `Any`, and there are rules for that one.
                self.forget(number)
                return 0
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

    def members(self, owner, kinds):
        numbers = []
        for name, kind in kinds.items():
            try:
                numbers.append((name, self.add(about_member(kind)[1])))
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
        if type(kind) is Numbers:
            return self.numbers(kind)
        origin, args = typing.get_origin(kind), typing.get_args(kind)
        if type(kind).__name__ == "TypeAliasType":
            return self.node(kind.__value__)
        if type(origin).__name__ == "TypeAliasType":
            return self.node(filled(origin.__value__, dict(zip(origin.__type_params__, args))))
        if origin is typing.Annotated:
            if not self.is_inside and says_more(getattr(kind, "__metadata__", ())):
                return self.asked(kind)
            return self.node(args[0])
        if origin is typing.Union or origin is types.UnionType:
            return self.union(args, kind)
        if name_of(origin) == "Literal":
            return self.options([(value.value if isinstance(value, enum.Enum) else value, value) for value in args], kind)
        base = origin or kind
        if not isinstance(base, type) or getattr(kind, "__unpacked__", False):
            raise unknown(kind)
        node = self.collection(base, args, kind)
        return self.together(node) if node else self.type(base, args, kind)

    @staticmethod
    def anything(way):
        """Everything is fine here."""
        return Node("anything", **dict.fromkeys(Node.SCALARS, way), list=("list", 0, None), object=("dict", 0, None, None))

    def numbers(self, kind):
        """What can be inside of an array."""
        inner = {"f": float, "i": int, "u": int, "b": bool}.get(kind.kind)
        node = copy.copy(SIMPLE[inner]) if inner else Node("a number", boolean=KEEP, whole=KEEP, float=KEEP)
        node.list = ("list", self.add(kind), None)
        return node

    def collection(self, base, args, kind):
        name = base.__name__
        if base.__module__ == "numpy" and name == "ndarray":
            make = array_of(args)
            if make is None:
                raise unknown(kind, ", because JSON has no such numbers")
            return Node("a list of numbers", list=("list", self.add(Numbers(make.dtype and make.dtype.kind)), make))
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
            return Node("an object", object=("dict", self.add(value), None if key is str else self.add(key), None))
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
        place, says = (base.__module__, base.__name__), f"an object ({base.__qualname__})"
        if "__pydantic_validator__" in vars(base):
            if not hasattr(base, "__pydantic_fields__"):
                raise unknown(kind, ", because that needs pydantic 2.10 or a newer one")
            complete(base)
            self.note(base)
            return self.model(kind, says)
        # An ordinary dataclass can also have a parent that pydantic has made. Then pydantic knows what that means for it.
        is_known = hasattr(base, "__get_pydantic_core_schema__") or hasattr(base, "__pydantic_validator__") or config_of(base) is not None
        if is_known and not self.is_inside:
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
            if hasattr(base, "__attrs_attrs__"):
                # These do not say it if there is a function that converts the value, so that can be anything.
                hints = {**dict.fromkeys(parameters(function)[0], typing.Any), **hints}
            return Node(says, object=self.object(base, function, hints))
        # Somebody's own kind of number or text.
        self.is_quiet = False
        if issubclass(base, int):
            return Node("an int", whole=call(base), more=more(2, attempt(chained(as_int, base)), "float", "string"))
        if issubclass(base, float):
            return Node("a float", whole=call(base), float=call(base), more=more(3, attempt(chained(as_float, base)), "string"))
        if issubclass(base, str):
            return Node("a str", string=call(base), more=more(5, digits(base), "whole", "float"))
        raise unknown(kind, ", because it was made with pydantic 1" if hasattr(base, "__get_validators__") else "")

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
        if parameters(function) and function.__code__.co_filename != "<string>" and not self.is_inside:
            # Somebody has written this one, so it counts what it takes, and not what the fields are. Pydantic never calls it.
            members.update(types_of_parameters(kind, args, function))
        return self.object(kind, function, members)

    def forget(self, number):
        """Takes away this node and all that came after it."""
        del self.nodes[number:], self.kinds[number:]
        for plan in (self, *self.insides):
            plan.known = {kind: at for kind, at in plan.known.items() if at < number}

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
            if name not in members:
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
        if says_others(kind):
            raise unknown(kind, ", because of its extra_items")
        values, hints = variables_of(kind, args)[kind], hints_of(kind)
        needed = []
        for name, hint in hints.items():
            # If the types are only there as text, then the class itself does not know this.
            said, _ = about_member(hint)
            if "Required" in said or name in kind.__required_keys__ and "NotRequired" not in said:
                needed.append(name)
        return ("typed dict", self.members(kind, {name: filled(hint, values) for name, hint in hints.items()}), needed)

    def enum(self, kind):
        others = getattr(kind._missing_, "__func__", None) is not enum.Enum._missing_.__func__
        self.is_quiet = self.is_quiet and not others
        members = kind.__members__
        return self.options([(member.value, member) for member in members.values()], kind, kind if others else None, members)

    def options(self, pairs, kind, others=None, names=()):
        """Only these values, and what each of them becomes. A function can know `others`, and each of them can have a name."""
        tables, texts, words, called = {}, {}, [], []
        for (value, result), own in itertools.zip_longest(pairs, names):
            if value is None:
                name = "null"
            elif isinstance(value, bool):
                name = "boolean"
            elif isinstance(value, int):
                name, value = "whole", int(value)
            elif isinstance(value, float):
                name, value = "float", float(value)
            elif isinstance(value, str):
                name, value = "string", str.__str__(value)
            else:
                continue
            text = text_of(value)
            # The first one counts. The others are only more names for it.
            tables.setdefault(name, {}).setdefault(value, result)
            texts[text] = None
            words.append((text if name in ("null", "boolean") else value, result, text))
            called += [(own, result, text)] if own is not None else []
        if not tables:
            raise unknown(kind, ", because its values are no JSON")
        if others:
            for name in Node.SCALARS[1:]:
                tables.setdefault(name, {})
        ways = {name: table(values, others) for name, values in tables.items()}
        if "float" in ways and not others:
            # As everywhere, a float can be written as a whole number.
            as_float = then(FLOAT, lambda value, known=tables["float"]: known.get(value, NotImplemented))
            ways["whole"] = ("first", [ways["whole"], as_float]) if "whole" in ways else as_float
        says = ", ".join(list(texts)[:12]) + (", ..." if len(texts) > 12 else "")
        find = by_text(*([(word, result) for word, result, _ in group] for group in (words, called)))
        node = Node(f"one of {says}" if len(texts) > 1 else says, None if others else list(texts),
                    more(0, attempt(find), *Node.SCALARS[1:]), **ways)
        node.words = tuple([(word, text) for word, _, text in group] for group in (words, called))
        return node

    def union(self, kinds, kind):
        """Each kind of value can only be for one of them, or nobody could tell which one is meant. Two classes and two enums are
        fine, because there is more to see. If they are the same in the end, it is the first one."""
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
        for name in Node.SCALARS:
            ways = []
            for node in nodes:
                way = getattr(node, name)
                ways += [way for way in (way[1] if way and way[0] == "first" else [way]) if way and way not in ways]
            ways.sort(key=lambda way: self.rank(name, way))
            self.is_ordered |= len({self.rank(name, way) for way in ways}) < len(ways)
            if KEEP in ways:
                # An enum can have a null as well, but nobody expects that instead of None.
                ways = [KEEP] if name == "null" else ways[:ways.index(KEEP) + 1]
            setattr(new, name, ways[0] if len(ways) == 1 else ("first", ways) if ways else None)
            new.more[name] = [pair for node in nodes for pair in node.more.get(name, ())]
        lists, is_shared = [node.list for node in nodes if node.list], False
        if len(lists) > 1:
            raise unknown(kind, ", because nobody can tell which kind of list is meant")
        new.list = lists[0] if lists else None
        objects = [(one, node.object) for one, node in zip(kinds, nodes) if node.object]
        if len(objects) > 1:
            self.is_ordered = True
            # Pydantic knows best which one of its models is meant, so it reads them.
            objects = [(one, self.raw(object[-2], "").object if object[0] == "model" else object) for one, object in objects]
        if len(objects) == 1:
            new.object = objects[0][1]
        elif objects:
            try:
                is_read = any(self.is_read(object) for _, object in objects)
                new.object = None if is_read else self.several([(self.add(one), object) for one, object in objects], kind)
            except Unknown:
                if self.is_inside or not any(is_model(one) for one, _ in objects):
                    raise
            if not new.object:
                new.object = self.asked(typing.Union[tuple(one for one, node in zip(kinds, nodes) if node.object)]).object
                is_shared = new.object[0] == "raw"
                if is_shared and self.mode == "careful":
                    # If only pydantic knows what one of them is, the names of the others are still known.
                    new.object = left_to(new.object[1], inside=filter(None, [self.within().add(one) for one, _ in objects]))
        only_objects = 1 << Node.KINDS.index("object")
        if all(node is NULL or node.of_pydantic or is_shared and node.bits() == only_objects for node in nodes):
            new.of_pydantic = kind
        return new

    def is_read(self, object):
        """Does pydantic get this object in the end? If it can be for several classes, then one of them is enough."""
        how, *rest = object or (None,)
        is_open = how == "open" and rest[1] is not None
        return how == "raw" or is_open or how == "several" and any(self.is_read(self.nodes[at].object) for at in rest[0])

    @staticmethod
    def rank(name, way):
        """Those that take less come first, like an enum before a str. An int stays an int, also if there is a float."""
        while way[0] in ("then", "same"):
            way = way[1]
        how = "call" if name == "float" and way[0] == "digits" else way[0]
        return ("table", "datetime", "date", "time", "uuid", "number", "call", "json", "between", "keep", "digits", "float").index(how)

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
        """How the members of an object tell which class it is for. If several of them are just as good, the first one is tried
        first, and that is the one that takes less. So there is a chance for each of them."""
        options.sort(key=lambda number: sum(self.width(at) for _, at in members_in(self.nodes[number].object)))
        options = [self.option(number) for number in options]
        # Best is a member that is in all of them, with other values in each.
        tag = None
        for name, _ in options[0][3] if options else ():
            pairs = [(text, option[0]) for option in options for own, texts in option[3] if own == name for text in texts]
            is_in_all = all(name in dict(option[3]) for option in options)
            if is_in_all and len({text for text, _ in pairs}) == len(pairs):
                tag = (name, pairs)
                break
        return "several", options, self.dict_of(other), tag, *[None] * 4

    def width(self, number, depth=4):
        """How much a node takes: a date takes less than a str, and an int less than a float. One known value is less than two of
        them, and a list of a certain length takes less than any other one with items like that."""
        node, width = self.nodes[number], 0
        for way in filter(None, (getattr(node, name) for name in Node.SCALARS)):
            how, *rest = last_of(way)
            width += 1 + min(len(rest[0]), 99) / 100 if how == "table" else {"keep": 3, "digits": 3, "float": 4}.get(how, 2)
        for how, *rest in filter(None, (node.list, node.object)):
            inside = rest[0] if how == "row" else rest[:1] if how in ("list", "tuple", "set", "frozenset", "dict") else []
            inside = [self.width(at, depth - 1) for at in inside if depth]
            width += 2 + sum(inside) / max(len(inside), 1) if how == "row" else 3 + sum(inside)
            if how == "dict":
                # All names are texts, whatever they should become. So a str takes any of them, and nothing else takes as much.
                name = self.nodes[rest[1] or 0].string
                width += 9 if name and last_of(name) == KEEP else min(self.width(rest[1], 0), 8)
        return width

    def dict_of(self, number):
        """The node of a dict, and which kinds of values it takes."""
        return number if number is None else (number, self.nodes[self.nodes[number].object[1]].bits())

    def option(self, number):
        """What the members say about a class: their names, which kinds of values they take, which ones are needed, and which
        values they can have if these are only a few. With `repair=True`, some of this is different, so it is there twice. The
        last thing is which names are for the same member."""
        object = self.nodes[number].object
        members = members_in(object)
        if object[0] == "class":
            needed = [name for name, _ in members if name not in object[5]]
        elif object[0] == "open":
            needed = [names[0] for names in object[3]]
        elif object[0] == "raw":
            needed = []
        else:
            needed = object[-1]
        texts = [(name, self.nodes[at].texts) for name, at in members if self.nodes[at].texts]
        members = [(name, self.nodes[at].bits(), self.nodes[at].bits()) for name, at in members]
        return number, members, needed, texts, needed, other_names(object)
