"""Models of pydantic, and all other types that pydantic has rules for.

The result is always exactly what pydantic makes of the text. The simple models are made here, see `Core`, and the others
get their part of the text. With `repair=True`, if that does not work, this puts right what it can, and then pydantic gets
another chance."""
import copy
import enum
import functools
import sys
import types
import typing

from ..boltjson import dumps, loads  # type: ignore
from .hints import about_member, filled, looked_up, names_there, owner_of, parts_of_uuid, variables_of, Within
from .nodes import (
    call, chained, FLOAT, itself, KEEP, left_to, members_in, Node, other_names, table, then, Unknown, unknown,
)
from .values import plain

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


# What pydantic has for `Annotated` that only looks at a value when all is done, or that is not about reading at all.
LATER = ("AfterValidator", "Discriminator", "PlainSerializer", "SerializeAsAny", "Tag", "UuidVersion", "WrapSerializer")


def comes_first(about):
    """Is there something in `Annotated` that gets a value as it is in the JSON, or that is about a type of its own?"""
    return any(hasattr(one, "__get_pydantic_core_schema__") and (
        type(one).__name__ not in LATER or not type(one).__module__.startswith("pydantic.")) for one in about)


def is_model(kind):
    """Has pydantic made this class?"""
    return hasattr(typing.get_origin(kind) or kind, "__pydantic_validator__")


def config_of(kind):
    """What a class says about all values in it. If this is None, then the config of the model around it counts for them."""
    kind = typing.get_origin(kind) or kind
    if hasattr(kind, "model_validate_json"):
        return kind.model_config
    if hasattr(kind, "__required_keys__"):
        try:
            kind = as_class(kind, {})
        except TypeError:
            return None  # No class can have these bases in this order, so pydantic refuses this type anyway.
    return getattr(kind, "__pydantic_config__", None)


def as_class(kind, made):
    """A TypedDict forgets what it was made from, but for pydantic, the config of those still counts. So this is a normal class
    with the same bases, which inherits it. But pydantic does not find the config of something like `Base[int]`."""
    if kind not in made:
        bases = vars(kind).get("__orig_bases__", ())
        config = {name: value for name, value in vars(kind).items() if name == "__pydantic_config__"}
        made[kind] = type(kind.__name__, tuple(as_class(base, made) for base in bases if hasattr(base, "__required_keys__")), config)
    return made[kind]


class Around(typing.NamedTuple):
    """What the models around a value say about it: the config that counts for it, and if it `is_called`.

    If somebody has written the `__init__` of a model, pydantic calls that with objects of Python instead of JSON. Then it is
    the same for everything inside of them, and that makes a difference if it chooses between several types."""
    config: dict
    is_called: bool


ALONE = Around({}, False)


def around_in(kind, around=ALONE):
    """The same for what is inside of this class, if there is something around it already."""
    config, is_called = config_of(kind), getattr(typing.get_origin(kind) or kind, "__pydantic_custom_init__", False)
    return Around(around.config if config is None else config, around.is_called or bool(is_called))


def adapter_for(kind, around=ALONE):
    """What pydantic takes to read any other type, also if this is inside of a model."""
    pydantic = sys.modules["pydantic"]
    try:
        adapter = pydantic.TypeAdapter(kind, config=around.config or None)
    except pydantic.PydanticUserError:
        if not around.config:
            raise
        # A class could have a config of its own, so this is not allowed for nothing but a class.
        adapter = pydantic.TypeAdapter(typing.Optional[kind], config=around.config)
    if not adapter.pydantic_complete:
        # There is a name in it that nobody knows. If it is not here either, then the error says which one it is.
        adapter.rebuild(raise_errors=True, _types_namespace=names_there())
    return adapter


def read_by(adapter, around=ALONE):
    """The function that reads the JSON."""
    if not around.is_called:
        return adapter.validate_json
    from_json = sys.modules["pydantic_core"].from_json
    return lambda text: adapter.validate_python(from_json(text))


def reader_for(kind, around=ALONE):
    """Reads such a type. How to do that is only worked out when there is something to read."""
    read = None

    def ask(text):
        nonlocal read
        read = read or read_by(adapter_for(kind, around), around)
        return read(text)
    return ask


def read_as(read, kind, around=ALONE, is_clear=True):
    """The function reads a union. If that does not work, or if it becomes something else, then the error is only about this one
    of its classes. If its type does not make it clear what a dict was read as, then this returns `NotImplemented` for one that
    is something else."""
    alone, right = reader_for(kind, around), type_of(kind)

    def ask(text):
        try:
            value = read(text)
        except Exception:
            alone(text)
            raise
        if right is not None and type(value) is not right:
            alone(text)
        elif right is dict and not is_clear and not alike(alone(text), value):
            return NotImplemented
        return value
    return ask


def alike(one, other):
    """Two values were made of the same text. Was it also the same type that has made them? Something in them can be different
    each time, and NaN is never equal to anything. So this only looks at the names and at the classes of all values."""
    left, seen = [(one, other)], set()
    while left:
        one, other = left.pop()
        if type(one) is not type(other):
            return False
        if not isinstance(one, (dict, list, tuple)) or id(one) in seen:
            continue
        seen.add(id(one))
        if isinstance(one, dict):
            names = [[name if type(name) is str else type(name) for name in value] for value in (one, other)]
            if names[0] != names[1]:
                return False
            one, other = one.values(), other.values()
        if len(one) != len(other):
            return False
        left += zip(one, other)
    return True


def own_kind(kind):
    """The type itself, also if it is inside of a model."""
    return kind.kind if type(kind) is Within else kind


def type_of(kind):
    """The class of what pydantic makes for this type, or None if that is not clear."""
    origin = typing.get_origin(kind)
    if origin is typing.Annotated:
        return type_of(kind.__origin__)
    if hasattr(kind, "__supertype__"):
        return type_of(kind.__supertype__)
    if isinstance(kind, typing.TypeVar):
        return type_of(kind.__bound__)
    if type(kind).__name__ == "TypeAliasType":
        return type_of(kind.__value__)
    if type(origin).__name__ == "TypeAliasType":
        return type_of(filled(origin.__value__, dict(zip(origin.__type_params__, typing.get_args(kind)))))
    kind = origin or kind
    if not isinstance(kind, type):
        return None
    is_dict = kind.__module__ == "collections.abc" or issubclass(kind, dict) and hasattr(kind, "__required_keys__")
    return dict if is_dict else kind


def object_of(kind):
    """The same, but if this is a root model, then it is about what is in it."""
    made, seen = type_of(kind), []
    while getattr(made, "__pydantic_root_model__", False) and made not in seen:
        seen.append(made)
        made = type_of(made.__pydantic_fields__["root"].annotation)
    return made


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


def in_json(value):
    """What JSON has instead of some objects of Python."""
    return list(value) if isinstance(value, (set, frozenset)) else str(value)


def read_json_of(read):
    """The same function, but for a value instead of a text."""
    return lambda value: read(dumps(value, in_json))


def complete(kind):
    """There can be types in a model that were not there yet when it was made. Pydantic looks for them where the model is used
    first, so this looks there as well. If it does not find them, its error says what to do."""
    if not getattr(kind, "__pydantic_complete__", True):
        names = {"raise_errors": False, "_types_namespace": names_there()}
        if hasattr(kind, "model_rebuild"):
            kind.model_rebuild(**names)
        else:
            sys.modules["pydantic.dataclasses"].rebuild_dataclass(kind, **names)
    kind.__pydantic_validator__.validate_json


def annotation_of(kind, name, field):
    """The type of this member. There can be a name in it that only another model knows, and then it stays there."""
    try:
        return looked_up(field.annotation, kind, name)
    except NameError:
        return field.annotation


def fields_of(kind):
    """The members of a model of pydantic with their types. Then for each one that has to be there: the names that it can
    have. Then if the model also `keeps_others`, and which names are only other ones for the same member. The last
    thing is what the members are called in the model, if they have another name in the JSON.

    Returns None if only the model itself knows what it does with them."""
    # For models, `Page[int]` is a class of its own, but not for dataclasses.
    kind, args = typing.get_origin(kind) or kind, typing.get_args(kind)
    values = variables_of(kind, args) if args else None
    config, known, early = config_of(kind), kind.__pydantic_decorators__, ("before", "wrap", "plain")
    own_schema = getattr(kind, "__get_pydantic_core_schema__", None)
    if any(one.info.mode in early for one in (*known.model_validators.values(), *known.root_validators.values())) or (
            own_schema and own_schema.__module__ != "pydantic.main"):
        return None
    # Some have functions that get a value as it is.
    own = {name for one in (*known.field_validators.values(), *known.validators.values()) if one.info.mode in early
           for name in one.info.fields}
    members, paths, needed = {}, {}, []
    for name, field in kind.__pydantic_fields__.items():
        is_own = name in own or "*" in own or comes_first(field.metadata)
        hint = annotation_of(kind, name, field)
        hint = filled(hint, values.get(owner_of(kind, name), {})) if values else hint
        members[name], alias = typing.Any if is_own else hint, field.validation_alias
        paths[name] = [getattr(one, "path", [one]) for one in getattr(alias, "choices", [alias]) if one is not None]
        if field.is_required():
            needed.append(name)
    members, groups, *others = in_text(members, needed, paths, config, typing.Any)
    return members, groups, keeps_others(config), *others


def in_text(kinds, needed, paths, config, anything):
    """What the members are called in the JSON, if this is where pydantic looks for them. Returns the same as `fields_of`, but
    not if there can be others."""
    members, groups, same, called = {}, [], {}, {}
    for name, kind in kinds.items():
        names = []
        for path in paths.get(name, ()) if config.get("validate_by_alias", True) else ():
            if len(path) == 1:
                names.append(path[0])
            else:
                members.setdefault(path[0], anything)  # It is somewhere inside of this one.
        if not names or config.get("populate_by_name") or config.get("validate_by_name"):
            names.append(name)
        names = list(dict.fromkeys(names))
        same.update(dict.fromkeys(names[1:], names[0]))
        called.update((one, name) for one in names if one != name)
        for one in names:
            members.setdefault(one, kind)
        if name in needed and all(len(path) == 1 for path in paths.get(name, ())):
            groups.append(names)  # If it could also be inside of another member, nobody here knows if it is missing.
    return members, groups, same, called


def paths_inside(kind, hints, around):
    """The same as `paths_of` for each member of a TypedDict, a NamedTuple or an ordinary dataclass inside of a model. The model
    can make other names for all of them."""
    defaults = [field.default for field in getattr(kind, "__dataclass_fields__", {}).values()]
    about = [one for hint in hints for one in getattr(about_member(hint)[1], "__metadata__", ())]
    if not around.config.get("alias_generator") and all(getattr(one, "validation_alias", None) is None for one in defaults + about):
        return {}
    try:
        schema, known = adapter_for(typing.Optional[kind], around).core_schema, {}
        # A NamedTuple is a function with arguments for pydantic, and something of its own since 2.14.
        while schema["type"] not in ("typed-dict", "dataclass-args", "arguments", "named-tuple"):
            known.update((one["ref"], one) for one in schema.get("definitions", ()))
            schema = known[schema["schema_ref"]] if schema["type"] == "definition-ref" else schema.get("schema") or schema["arguments_schema"]
    except Exception:
        return {}  # Then there is something in it that only the outer model knows.
    fields = schema["arguments_schema"] if schema["type"] == "arguments" else schema["fields"]
    fields = fields.items() if isinstance(fields, dict) else [(field["name"], field) for field in fields]
    return {name: paths_of(field) for name, field in fields}


def keeps_others(config):
    """Does a class with this config keep the members that it does not know? This is None if it refuses an object that has some."""
    return {"allow": True, "forbid": None}.get(config.get("extra"), False)


class Models:
    """The part of `Plan` that is only about pydantic."""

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
                    node.object = left_to(read)
        return node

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

    def raw(self, kind, says):
        """The same, but it gets the text of its part of the document."""
        self.is_quiet = False
        if is_usual(kind):
            read = kind.__pydantic_validator__.validate_json
        else:
            read = kind.model_validate_json if hasattr(kind, "model_validate_json") else adapter_for(kind).validate_json
        fields, whole = None if self.mode == "strict" else fields_of(kind), None if has_own_reader(kind) else kind
        if getattr(kind, "__pydantic_root_model__", False):
            return self.root(read, 0 if fields is None else self.within(around_in(kind)).add(fields[0]["root"]), whole)
        node = Node(says, object=left_to(read))
        node.of_pydantic = whole
        if fields is not None:
            members, *others = fields
            members = self.within(around_in(kind)).members(kind, members)
            is_careful = self.mode == "careful"
            node.object = left_to(read, members, *others[1:]) if is_careful else ("open", members, read, *others)
        if takes_anything(kind):
            node.is_asked, node.list = True, ("raw", read, [])
            for name in Node.SCALARS:
                setattr(node, name, ("json", read, True))
        return node

    def asked(self, kind, around=ALONE):
        """Something else that only pydantic knows how to read. It can be inside of a model."""
        self.is_ordered = True
        try:
            import pydantic  # type: ignore
            adapter = adapter_for(kind, around)
        except ImportError:
            raise unknown(kind, ", because that needs pydantic, and it is not installed") from None
        except (pydantic.PydanticUserError, pydantic.PydanticUndefinedAnnotation) as error:
            raise unknown(kind, f", because pydantic does not know all of it: {error.message}") from error
        # Much of what a config can say changes what becomes of a value, and the schema does not tell what it is.
        node = self.made(lambda: Core(self, adapter.core_schema).outer(kind)) if around == ALONE else None
        if node:
            return node
        self.is_quiet = False
        return self.root(read_by(adapter, around), 0 if self.mode == "strict" else self.within(around).add(kind), kind)

    def root(self, read, number, whole=None):
        """A model that has no members. It is only another name for the value of this node, or for any value."""
        old = self.nodes[number]
        if number and self.mode == "loose":
            node = self.ended(old, read)
        else:
            node = self.anything(("json", read, True))
            items = old.list[1] if number and old.list else []
            node.list = ("raw", read, items if isinstance(items, list) else [items])
            node.object = left_to(read, inside=[number] if number else [])
        node.is_asked, node.of_pydantic = True, whole
        return node

    def hides_names(self):
        """What is inside of an object can tell which one of several classes it is for. Is there something in this plan that only
        pydantic knows the names of?"""
        objects = [node.object for node in self.nodes if node.object]
        return any(how == "several" and len(rest[0]) > 1 for how, *rest in objects) and any(how == "raw" for how, *_ in objects)

    def only_names(self):
        """In the end, somebody else reads most of these nodes. But nobody else would notice a name in another style, or that the
        right object is inside of another one, or that it was taken for a class that knows less of it. So what is known about
        names is put together here, when all nodes are there."""
        hows = [node.object or (None,) for node in self.nodes]
        # These need no member at all, so any object would be fine for them.
        easy = {at for at, (how, *rest) in enumerate(hows) if how == "open" and not rest[2]}
        easy |= {at for at, (how, *rest) in enumerate(hows) if how == "several" and easy.intersection(rest[0])}

        def classes_of(numbers):
            """If an object can be for several classes, returns all of them, what kind of object each of them makes, and what is always
            in there."""
            numbers, classes = list(numbers), []
            for number in numbers:
                how, *rest = hows[number]
                if how == "several":
                    numbers += [at for at in (*rest[0], rest[1]) if at is not None and at not in numbers]
                else:
                    called, needed = (rest[5], rest[2]) if how == "open" else ({}, [])
                    needed = [called.get(names[0], names[0]) for names in needed]
                    classes.append((number, object_of(own_kind(self.kinds[number])), needed))
            return classes if len(classes) > 1 else []

        for number, (node, kind) in enumerate(zip(self.nodes, self.kinds)):
            how, *rest = node.object or (None,)
            if how == "raw" and rest[5]:
                *names, keeps = self.names_of(rest[5])
                node.object = (how, rest[0], *names, classes_of(rest[5]), keeps)
            elif how in ("open", "several") and type(kind) is Within:
                members, other, *names, keeps = self.names_of([number])
                is_easy = number in easy and other is None
                node.object = ("names", is_easy, members, other, *names, classes_of([number]), keeps)

    def names_of(self, numbers):
        """All members that somebody else can know who reads an object for one of these nodes. If any other name is fine as well,
        then this also returns the node for the members with such a name. Then there is which names are for the same member, and
        what the members are called in Python. That only makes sense for a single class. The last thing is if one of them keeps
        members that it does not know."""
        members, others, same, called, numbers, keeps = {}, set(), {}, {}, list(numbers), False
        for number in numbers:
            object = self.nodes[number].object or (None,)
            how, *rest = object
            if how == "several":
                inside = [*rest[0], rest[1]]
            else:
                inside = rest[5] if how == "raw" else []
            numbers += [at for at in inside if at is not None and at not in numbers]
            if how == "dict" or how == "open" and rest[3]:
                others.add(rest[0] if how == "dict" else 0)
            elif how in ("raw", "names") and rest[2] is not None:
                others.add(rest[2])
            keeps = keeps or bool(others) or how in ("raw", "names") and rest[6]
            called.update(rest[4] if how in ("raw", "names") else rest[5] if how == "open" else {})
            for name, at in members_in(object):
                members.setdefault(name, set()).add(at)
            for name, first in other_names(object).items():
                first = same.get(first, first)
                if name != first:
                    same[name] = first
        members = [(name, self.any_of(found)) for name, found in members.items()]
        return members, self.any_of(others) if others else None, same, called, keeps

    def any_of(self, numbers):
        """The node of a member of these nodes. Classes can have members with the same name, but of another type. Then there is no
        node for it: what the classes make of it is looked at for each of them."""
        found = {number for number in numbers if self.nodes[number].list or self.nodes[number].object} - {0}
        return min(found or numbers) if len(found) < 2 else 0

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
            numbers, places = [], [*rest[0], *(at for at in rest[1:] if at is not None)]
            kinds = [own_kind(self.kinds[at]) for at in places]
            # A TypedDict makes a dict as well. If there are both, then pydantic is asked about each of them in the end.
            is_clear = len(places) == len(rest[0]) or list(map(type_of, kinds)).count(dict) == 1
            for at, kind in zip(places, kinds):
                numbers.append(self.put(self.ended(self.nodes[at], read_as(read, kind, is_clear=is_clear)), kind))
            new.object = (how, numbers[:len(rest[0])], *(numbers[len(rest[0]):] or [None]))
        return new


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
            # A member can also have names that do not count here. Not every version of pydantic keeps what comes with these.
            paths = [path for name, field in fields["fields"].items() for path in ([name], *paths_of(field))]
            if any(len(path) > 1 for path in paths):
                raise Unusual
            unused = set() if keeps_unused() else {path[0] for path in paths} - known
            lost = [(name, 0) for name in sorted(unused)]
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
        if model["type"] != "model":
            return None
        try:
            complete(model["cls"])
        except Exception:
            return None  # The outer model knows more about it than anybody can find out here.
        return model["cls"] if is_usual(model["cls"]) and self.is_still(model, after) else None

    def is_still(self, schema, after=None):
        """Is a class still what it was when pydantic has worked out the outer model?"""
        own = core_of(self.plan, schema["cls"])
        itself, own_after = own.unwrapped(own.schema)
        # They can also have the same names for definitions that are not the same.
        pairs = [(definition, own.definitions[name]) for name, definition in self.definitions.items() if name in own.definitions]
        return all(same(*pair) for pair in [(schema, itself), (own_after if after is None else after, own_after), *pairs])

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
            inside = self.plan.within(around_in(self.kind))
            return self.plan.put(self.plan.root(self.reader(schema), inside.add(kind)), None)

    def place(self, schema):
        kind = self.class_of(schema)
        if kind:
            return self.nested(schema, kind)
        return self.plan.put(self.value(schema), None)

    def nested(self, schema, kind):
        if self.unwrapped(schema)[0].get("root_model"):
            self.check(schema)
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
        self.plan.is_quiet = self.plan.is_quiet and is_scalar and not has_missing(what)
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
            if any(type(value) is not str and (type(value) is not int or abs(value) >= 2 ** 63) for value, _ in pairs):
                raise Unknown("the same value can be written in several ways, or pydantic does not find it")
            tables = {"string": {}, "whole": {}}
            for value, result in pairs:
                tables["string" if type(value) is str else "whole"].setdefault(value, result)
            self.plan.is_quiet = self.plan.is_quiet and not has_missing(schema)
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
        self.check(schema)
        definitions = list(self.definitions.values())
        whole = {"type": "definitions", "schema": schema, "definitions": definitions} if definitions else schema
        config, read = self.config, None

        def make():
            # For the classes in it that have their own validator, this takes that one. So does pydantic, and it matters: a
            # type that is there more than once goes by the config of the outermost class of its validator.
            return sys.modules["pydantic_core"].SchemaValidator(whole, config, _use_prebuilt=True).validate_json

        def ask(text):
            nonlocal read
            read = read or make()
            return read(text)
        return ask if is_rare else make()

    def check(self, schema):
        """Some functions also get the other members of the model. Only pydantic can call them, when it makes all of it. The same
        is true if somebody has changed a class since then. For the outer model, that one stays what it was."""
        classes = set()
        self.look_at(schema, False, classes, set())
        self.plan.checked |= classes

    def look_at(self, schema, is_inside, classes, names):
        """Does this for all parts of a schema. In the end, `classes` has the classes that are fine, and `names` the
        definitions."""
        if isinstance(schema, dict):
            what, name = schema.get("type"), (schema.get("schema_ref"), is_inside)
            if not is_inside and (what == "with-info" or schema.get("default_factory_takes_data")):
                raise Unusual
            if what == "definition-ref" and name not in names:
                names.add(name)
                self.look_at(self.definitions[name[0]], is_inside, classes, names)
            if what in ("model", "dataclass"):
                # In a model inside of this one, these functions get the members of that one. But a root model has none.
                is_inside = is_inside or what == "model" and not schema.get("root_model")
                # The class of a generic dataclass is the one that it was made of.
                if vars(schema["cls"]).get("__pydantic_complete__") and (what == "model" or "generic_origin" not in schema):
                    if not self.is_still(schema):
                        raise Unusual
                    # So this is what the class itself says, and it is enough to look at that once. There can be a lot of copies:
                    # one for each way that leads to the class.
                    one = id(schema["cls"]), is_inside
                    if one not in classes and one not in self.plan.checked:
                        classes.add(one)
                        own = core_of(self.plan, schema["cls"])
                        own.look_inside(own.unwrapped(own.schema)[0], is_inside, classes, set())
                    return
            self.look_inside(schema, is_inside, classes, names)
        elif isinstance(schema, (list, tuple)):
            for value in schema:
                self.look_at(value, is_inside, classes, names)

    def look_inside(self, schema, *others):
        for name, value in schema.items():
            if name not in ("metadata", "serialization", "default", "expected", "members"):
                self.look_at(value, *others)


def paths_of(field):
    """Where the value of a member can be, if it has other names in the JSON. Mostly, such a path only has one step."""
    alias = field.get("validation_alias", field.get("alias"))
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


def has_missing(schema):
    """Does an enum have a function of its own for the values that it does not have? Since pydantic 2.14, only the class knows that."""
    if schema["type"] != "enum":
        return False
    return getattr(schema["cls"]._missing_, "__func__", None) is not enum.Enum._missing_.__func__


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
def keeps_unused():
    """If a model keeps members that it does not know, does it also keep one with the name of a field that has an alias?"""
    field = {"type": "model-field", "schema": {"type": "int"}, "validation_alias": "b"}
    schema = {"type": "model-fields", "fields": {"a": field}, "extra_behavior": "allow"}
    _, others, _ = sys.modules["pydantic_core"].SchemaValidator(schema).validate_json('{"b": 1, "a": 2}')
    return others == {"a": 2}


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


def is_missing(error):
    return error["type"].startswith("missing") and not error["type"].startswith("missing_sentinel")


def closest(errors, at):
    """All of these are about the same value, which could be for several types, and the next step says for which one. Returns those
    about the type that comes closest: one that takes this kind of value, and then the one with the fewest members missing. A dict
    knows no members, so it is only the closest one if nothing else takes this kind."""
    types = {}
    for error in errors:
        types.setdefault(str(error["loc"][at]), []).append(error)

    def distance(name):
        is_other_kind = any(len(error["loc"]) == at + 1 and error["type"].endswith("_type") for error in types[name])
        return is_other_kind, name.startswith("dict["), sum(map(is_missing, types[name])), len(types[name])
    return types[min(types, key=distance)]


def explain(text, error):
    """What pydantic does not like: the way to it in this text, and why. The way comes as two lists, the names in it and the
    numbers in it. If a member is missing, no reason is needed."""
    errors, value, way, at = error.errors(include_url=False), loads(text), [], 0
    while at < len(errors[0]["loc"]) - is_missing(errors[0]):
        step = errors[0]["loc"][at]
        if isinstance(value, dict):
            names = [step] if step in value else [name for name in value if plain(name) == plain(str(step))]
        else:
            names = [step] if isinstance(value, list) and step in range(len(value)) else []
        if len(names) == 1:
            way, value = [*way, names[0]], value[names[0]]
            errors = [error for error in errors if error["loc"][at:at + 1] == (step,)]
        else:
            # This step is only there to say which one of several types it is about.
            errors = closest([error for error in errors if len(error["loc"]) > at], at)
        at += 1
    first = errors[0]
    if is_missing(first):
        way.append(first["loc"][-1])
    numbers = [step if isinstance(step, int) else None for step in way]
    return [str(step) for step in way], numbers, "" if is_missing(first) else first["msg"]
