"""The second plan for the same type, for `repair=True`. It also takes values that are written in another way than the
type says, like language models do it: `"5"` for a number, or `firstName` for `first_name`."""
import datetime
import sys

from ..boltjson import _read_loosely as read_loosely, loads  # type: ignore
from .models import comes_first, fields_of, read_json_of
from .nodes import attempt, chained, itself, KEEP, members_in, Node, takes_all, then, unknown
from .plan import Plan, TIMES
from .values import plain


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


def when_null(way):
    """What null becomes, if this is always the same."""
    if way == KEEP:
        return None
    return way[1].get(None, Missing) if way and way[0] == "table" else Missing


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
        # If it could just as well be a dict with this one value, then it is one. And there are models that take any name, but
        # that does not help them if there is a member that they need.
        is_clear = values is None or pack and (values == 0 or not self.old[values].list)
        is_clear = is_clear and not any(takes_all(self.old[at].object) and not needed for at, (_, needed) in new.items())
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
