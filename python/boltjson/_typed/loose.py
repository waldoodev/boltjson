"""The second plan for the same type, for `repair=True`. It also takes values that are written in another way than the
type says, like language models do it: `"5"` for a number, or `firstName` for `first_name`."""
import copy
import datetime
import sys

from ..boltjson import _read_alone as read_alone, _read_loosely as read_loosely, dumps, Fragment, loads  # type: ignore
from .hints import hints_of, Within
from .models import (
    alike, ALONE, around_in, comes_first, fields_of, in_json, in_text, keeps_others, own_kind, paths_inside, read_as, read_json_of,
    reader_for, type_of,
)
from .nodes import attempt, chained, FLOAT, itself, KEEP, left_to, members_in, Node, PERHAPS, same, takes_all, then, unknown
from .plan import Plan, TIMES
from .values import by_text, plain, text_of


class Inside(Plan):
    """The nodes inside of a model of pydantic. That gets JSON and checks everything itself, so nothing is made of the
    values here. They are only put right, and what nobody knows here stays as it is."""

    def __init__(self, plan, around):
        super().__init__(plan.mode, True)
        self.nodes, self.kinds, self.depth = plan.nodes, plan.kinds, 1
        self.insides, self.is_inside, self.around = plan.insides, True, around
        # This goes for everything that has no config of its own.
        self.keeps_others = keeps_others(around.config)

    def add(self, kind):
        number = len(self.nodes)
        try:
            found = super().add(kind)
        except Exception:
            self.forget(number)  # Only pydantic knows what this is.
            return 0
        if found == number:
            self.kinds[number] = Within(kind, self.around)
        return found

    def node(self, kind):
        metadata = getattr(kind, "__metadata__", ())
        if comes_first(metadata):
            raise unknown(kind)
        node = super().node(kind)
        is_union = any(rank < 0 for rank, _ in node.more.get("string", ()))
        return self.as_it_is(node, kind) if metadata and is_union else node

    def union(self, kinds, kind):
        node = super().union(kinds, kind)
        if sum(one not in (None, type(None)) for one in kinds) < 2:
            return node
        node = self.as_it_is(node, kind)
        ways = node.whole[1] if node.whole and node.whole[0] == "first" else [node.whole]
        if ways[-1] == FLOAT:
            # Here, 5 and 5.0 are not the same for pydantic. But before 2.12, it does not make a float of a very large whole number.
            node.whole = ("first", [*ways[:-1], ("between", -2 ** 63, 2 ** 63 - 1), FLOAT])
        return node

    def as_it_is(self, node, kind):
        """A value that is none of these types exactly can still be fine for pydantic. Then that is what counts, because it has
        rules of its own for which type is meant."""
        read = if_possible(reader_for(kind, self.around))
        node, way = copy.copy(node), (-1, same(attempt(lambda value: read(dumps(value, in_json)))))
        node.more = {name: [way, *(pair for pair in node.more.get(name, ()) if pair[0] >= 0)] for name in Node.SCALARS}
        return node

    def collection(self, base, args, kind):
        node = super().collection(base, args, kind)
        if node and node.list and node.list[0] != "row":
            node.list = ("list", node.list[1], None)
        elif node and node.object:
            node.object = ("dict", node.object[1], None, None)
        return node

    def options(self, *about):
        node = super().options(*about)
        for name in Node.SCALARS:
            # An enum can have a function that makes something of any value. But for pydantic, an int could be better.
            setattr(node, name, same(getattr(node, name)))
        return node

    def type(self, base, args, kind):
        around = around_in(base, self.around)
        if around != self.around:
            return self.within(around).type(base, args, kind)
        if hasattr(base, "__get_pydantic_core_schema__") and not hasattr(base, "__pydantic_validator__"):
            if base.__module__ != "pydantic.types" or not base.__name__.endswith(("Date", "Datetime")):
                raise unknown(kind)
            base = datetime.date if base.__name__.endswith("Date") else datetime.datetime  # Like `PastDate`.
        node, place = super().type(base, args, kind), (base.__module__, base.__name__)
        if not node.bits():
            # Like `IPv4Address`: only pydantic knows which values it takes, but it is always a single one.
            return Node(f"a value ({base.__qualname__})", **dict.fromkeys(Node.SCALARS[1:], KEEP))
        if place in TIMES:
            # As a text, they are fine already, but there are other ways to write them.
            return Node(node.says, string=same(node.string), more=node.more)
        if place in (("uuid", "UUID"), ("decimal", "Decimal")):
            return Node(node.says, string=same(node.string), whole=node.whole and KEEP, float=node.float and KEEP)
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
        fields = getattr(kind, "__dataclass_fields__", None)
        if fields is None:
            return None  # For pydantic, an ordinary class is not made of an object.
        needed = [name for name in members if not has_default(fields[name])]
        return self.opened(kind, members.values(), self.members(kind, members), needed, self.keeps_others)

    def named_tuple(self, kind, args):
        node = super().named_tuple(kind, args)
        _, _, members, names, _, defaults, *_ = node.object
        node.list = (*node.list[:-1], None)
        needed = [name for name in names if name not in defaults]
        node.object = self.opened(kind, hints_of(kind).values(), members, needed, None)
        return node

    def typed_dict(self, kind, args):
        _, members, needed = super().typed_dict(kind, args)
        return self.opened(kind, hints_of(kind).values(), members, needed, self.keeps_others)

    def opened(self, kind, hints, members, needed, keeps):
        members, groups, *others = in_text(dict(members), needed, paths_inside(kind, hints, self.around), self.around.config, 0)
        return ("open", list(members.items()), None, groups, keeps, *others)


class Missing:
    """Stands for a member that is not there."""


def members_to(make, names):
    """Puts the members into a dict, but only those that are there."""
    return lambda *values: make({name: value for name, value in zip(names, values) if value is not Missing})


def has_default(field):
    missing = sys.modules["dataclasses"].MISSING
    if hasattr(field.default, "is_required"):
        return not field.default.is_required()  # This is what `pydantic.Field` returns.
    return field.default is not missing or field.default_factory is not missing


def open_to(members, same, left_out, nulls, end):
    """Puts the members under the names that they have in the class. Those that nobody knows stay as they are."""
    first, known = {name: same.get(name, name) for name, _ in members}, {}
    for name in first:
        # If two of them are the same then, nobody can tell which one is meant. But they can be for the same member.
        other = known.setdefault(plain(name), name)
        if other and first[other] != first[name]:
            known[plain(name)] = None

    def make(values):
        new, there = {}, {first.get(name) for name in values}
        for name, value in values.items():
            right = name if name in first else known.get(plain(name)) or name
            # A name in another style only counts if the right one is not there.
            right = name if first.get(right) in there else right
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


def if_possible(read):
    """The same function, but any error means that it does not work. This is only to find out something."""
    def ask(text):
        try:
            return read(text)
        except Exception:
            return NotImplemented
    return ask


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
            nodes, left_out = dict(members_in(object)), object[-2 if object[0] == "open" else -1]
            members = [(name, bits, self.nodes[nodes[name]].bits() | (name in left_out)) for name, bits, _ in members]
        return number, members, *others

    def add(self, says, object):
        self.nodes.append(Node(says, object=object))
        return len(self.nodes) - 1

    def node(self, number):
        old = self.old[number]
        kinds = {name: getattr(old, name) for name in Node.KINDS}
        new = Node(old.says, old.texts, {name: list(ways) for name, ways in old.more.items()}, **kinds)
        new.fits = old.bits()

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
        if type(self.plan.kinds[number]) is Within and any(getattr(old, name) for name in Node.SCALARS[1:]):
            # Pydantic could still know what to do with it. But it never makes a list or an object of a single value.
            also(9, PERHAPS, *Node.SCALARS)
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
        options, other, tag, values, made = [], None, None, None, {}
        if object and object[0] == "several":
            _, options, other, tag, *_ = object
        elif object and object[0] == "dict":
            other = self.plan.dict_of(source)
        elif object:
            options = [self.plan.option(source)]
        if other is not None:
            # This gets a node of its own, so it is clear that an object there could also be for a class.
            at, kinds = other
            _, values, name, end = self.old[at].object
            other = self.add("an object", ("dict", values, name, chained(end or itself, pack) if pack else end)), kinds
            made[other[0]] = at
        new = {number: self.maker(number, pack) for number, *_ in options}
        made.update((number, at) for at, (number, _) in new.items())
        judge, asked = self.judge(source, made, pack)
        which = tag and self.told_by(tag, asked is not None)
        options = [(new[at][0], *about, new[at][1], same) for at, *about, _, same in options]
        tag = tag and (tag[0], [(text, new[at][0]) for text, at in tag[1]])
        # If a list is wanted and it could just as well be a dict with this one list, then it is one. For objects, this is only
        # clear when there is one. And there are models that take any name, but that does not help them if there is a member
        # that they need.
        is_clear = values is None or not pack or values == 0 or not self.old[values].list
        is_clear = is_clear and not any(takes_all(self.old[at].object) and not needed for at, (_, needed) in new.items())
        around = self.add(self.old[number].says, ("dict", number, None, only_value)) if is_clear else None
        return "several", options, other, tag, (around, "[" if pack else "{"), judge, asked, which

    def judge(self, source, made, pack):
        """What is fine as it is stays that. So before anything is changed in an object that could be for several classes, a
        function finds out what it is without any changes.

        The old numbers of the nodes of all classes are in `made`, by the new ones. Returns the function, and two others if
        pydantic decides which class an object is for, see `asked`. If there is nothing to decide, there is none of them."""
        place = self.plan.kinds[source]
        is_within = type(place) is Within
        if not is_within and len(made) < 2:
            return None, None

        def is_fine(text):
            try:
                value = read_alone(text, place)
            except (RecursionError, TypeError):
                return NotImplemented  # An error of this kind is about the type, and not about the object.
            if value is NotImplemented:
                return value
            if is_within:
                value = Fragment(text)  # Pydantic gets JSON in the end, so this has to be exactly the same.
            return pack(value) if pack else value
        is_asked = is_within or any(self.plan.is_read(self.old[at].object) for at in made.values())
        return is_fine, self.asked(place, made, pack) if is_asked else None

    def asked(self, place, made, pack):
        """If there is a model in a union, pydantic decides in the end which class an object is for. So a class is only the
        right one if pydantic also takes the object for it. Otherwise, a name that was put right for a class could become a
        name in a dict.

        Returns two functions, one for the text of an object, and one for an object where something was changed."""
        kind, is_within = own_kind(place), type(place) is Within
        around = place.around if is_within else ALONE
        whole, self.plan.is_ordered = reader_for(kind, around), True
        kinds = {number: own_kind(self.plan.kinds[at]) for number, at in made.items()}
        types = {number: type_of(one) for number, one in kinds.items()}
        readers = {number: read_as(whole, one, around) for number, one in kinds.items()}
        alone = {number: if_possible(reader_for(one, around)) for number, one in kinds.items()}

        def is_for(value, number, text):
            """Is this what pydantic makes of the text for this class?"""
            while type(value) not in types.values() and getattr(type(value), "__pydantic_root_model__", False):
                value = value.root  # It is only another name for what is in it.
            found, right = type(value), types.get(number)
            if value is NotImplemented:
                return False
            if right is None or found not in types.values():
                return True  # Somebody's function has made something else of it, so there is no way to know.
            if found is not right or text is None or list(types.values()).count(right) == 1:
                return found is right
            return alike(alone[number](text), value)  # There can be several kinds of dicts.

        def is_it(text, number):
            """Would pydantic take this text for this class?"""
            return is_for(whole(text), number, text)

        def takes(value, number):
            """Would pydantic also take this object for this class? Something in it was changed. If it does not fit at all, this is
            an error."""
            if number not in kinds:
                return True
            text = None
            if pack:
                [value] = value
            if is_within:
                text = dumps(value, in_json)
                value = readers[number](text)
            return is_for(value, number, text)
        return is_it, takes

    def told_by(self, tag, is_judged):
        """Finds out which value is meant that tells the class, if it is written in another way. This is the same as for any other
        member that can only have a few values, but here, these are the values of all classes. If pydantic decides in the end,
        then `true` is also fine for 1, and the other way round."""
        name, pairs = tag
        nodes = [self.old[dict(members_in(self.old[at].object))[name]] for at in dict.fromkeys(at for _, at in pairs)]
        same = {}  # An enum can have two names for one value. Then that has to be the same text for both.
        find = by_text(*([(value, same.setdefault(text, text)) for node in nodes for value, text in node.words[i]] for i in (0, 1)))

        def which(text):
            try:
                value = loads(text)
            except ValueError:
                return None  # A number can be too large.
            while type(value) is list and len(value) == 1:
                [value] = value
            if type(value) in (list, dict):
                return None
            text = text_of(value)
            if text in same or value is None:
                return same.get(text)
            found = find(value)
            if found is NotImplemented and is_judged and value in (0, 1):
                return find(int(value) if type(value) is bool else bool(value))
            return found
        return which

    def maker(self, number, pack):
        """A node only for the objects of one class. Also returns the members that it cannot be made without."""
        how, *rest = self.old[number].object
        if how == "raw":
            return self.add(self.old[number].says, left_to(chained(rest[0], pack))), []
        if how == "open":
            members, read, groups, keeps, same, _ = rest
            ways = {name: self.old[at].null for name, at in members if at}
            nulls = [names for names in groups if all(ways.get(name) == KEEP for name in names)]
            needed = {name for names in groups for name in names}
            left_out = [name for name, _ in members if name not in needed and name in ways and not ways[name]]
            end = read_json_of(read) if read else None
            end = chained(end or itself, pack) if pack else end
            says = self.old[number].says
            new = self.add(says, ("open", members, open_to(members, same, left_out, nulls, end), same, left_out, keeps))
            return new, [names[0] for names in groups if names not in nulls]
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
