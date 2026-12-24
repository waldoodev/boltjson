"""Reading into types that nobody has thought of: they are made at random, and so are the documents for them.

Each text comes together with the value that it stands for, so there is no need to work out what is right. The same goes
for documents with a mistake in them: it is known where that is, and what the error has to say."""
import collections
import dataclasses
import datetime
import decimal
import enum
import json
import random
import typing
import uuid

import pytest

import boltjson
from things import ROUNDS, SEED

NAMES = ["a", "id", "name", "größe", "x" * 31, "y" * 32, "z" * 70, "user_id", "created_at", "b2", "_c", "tags", "text", "n漢字", "lat",
         "is_new", *(f"member_{i}" for i in range(300))]
TEXTS = ["", "a", "Ann", "x" * 31, "x" * 32, "y" * 200, "aé", "漢字", "😀 b", "line\nbreak", 'q"uote', "back\\slash", "\0", "5", "null", "{"]


class Style:
    """How a document is written. Real ones are written by the same program from start to end."""

    def __init__(self, rng):
        self.rng, self.kind = rng, rng.randrange(4)
        self.depth, self.ascii = 0, rng.random() < 0.5

    def gap(self, after=""):
        if self.kind == 3:
            return self.rng.choice(["", " ", "\n", "\t \r\n", " " * 40])
        return after if self.kind == 1 else ""

    def line(self):
        return "\n" + "  " * self.depth if self.kind == 2 else self.gap()

    def text(self, text):
        written = json.dumps(text, ensure_ascii=self.ascii)
        if self.rng.random() < 0.01 and text:
            written = '"' + "".join(f"\\u{ord(c):04x}" if ord(c) < 0x10000 else c for c in text) + '"'
        return written

    def inside(self, brackets, parts):
        """Puts the parts of a list or an object together. They are functions, because their depth matters."""
        self.depth += 1
        texts = [self.line() + part() + self.gap() for part in parts]
        self.depth -= 1
        return brackets[0] + ",".join(texts) + (self.line() if texts else self.gap()) + brackets[1]


class Wrong:
    """Stands for a mistake that is not possible, because everything is fine there."""


class Kind:
    """A type together with documents for it."""
    says = hint = None

    def write(self, style):
        """Returns a text, and the value that it stands for."""
        raise NotImplementedError

    def write_wrong(self, style):
        """Returns a text with a mistake in it, the way there, and what the error says. There can be nothing wrong with
        some types."""
        texts = [text for text in OTHERS if not self.takes(text)]
        if not texts:
            return None
        text = style.rng.choice(texts)
        shown = {"{": "an object", "[": "a list"}.get(text[0], text)
        return text, (), f"should be {self.says}, but this is {shown}"

    def takes(self, text):
        """Would this simple text be fine here?"""
        raise NotImplementedError


OTHERS = ["null", "true", "false", "5", "-7", "1.5", "1e3", "123456789012345678901234567890", '"abc"', '"5"', '""', "[]", "{}", "[1, 2]"]


class Simple(Kind):
    def __init__(self, hint, says, write, takes):
        self.hint, self.says, self.pick, self.fits = hint, says, write, takes

    def write(self, style):
        return self.pick(style)

    def takes(self, text):
        return text in self.fits


class Color(enum.Enum):
    RED = "red"
    BLUE = "sky blue"
    FIVE = 5
    NOTHING = None
    ALSO_RED = "red"


class Level(enum.IntEnum):
    LOW = 1
    HIGH = 2


def whole(style):
    number = style.rng.choice([0, 1, -1, 7, 2**31, -2**63, 2**63 - 1, 2**63, 10**25, style.rng.randrange(-1000, 1000)])
    return str(number), number


def fraction(style):
    if style.rng.random() < 0.3:
        text, number = whole(style)
        return text, float(number)
    text = style.rng.choice(["0.5", "-0.0", "1e3", "1E-7", "3.141592653589793", "123456.789", "1.7976931348623157e308", "5e-324",
                             repr(style.rng.uniform(-1000, 1000))])
    return text, float(text)


def string(style):
    text = style.rng.choice(TEXTS)
    return style.text(text), text


def exact(style):
    text = style.rng.choice(["1.10", "0", "-5", "1e400", "0.1000000000000000000000001", "12345678901234567890.5"])
    return (text if style.rng.random() < 0.5 else f'"{text}"'), decimal.Decimal(text)


def moment(style):
    zone = style.rng.choice([None, datetime.timezone.utc, datetime.timezone(datetime.timedelta(hours=5, minutes=30))])
    value = datetime.datetime(2026, 12, style.rng.randrange(1, 32), 10, 0, 59, style.rng.choice([0, 120000]), tzinfo=zone)
    text = value.isoformat()
    return f'"{text.replace("+00:00", "Z") if style.rng.random() < 0.5 else text}"', value


def day(style):
    value = datetime.date(style.rng.randrange(1, 9999), 2, 28)
    return f'"{value.isoformat()}"', value


def clock(style):
    value = datetime.time(style.rng.randrange(24), 5, 6)
    return f'"{value.isoformat()}"', value


def identity(style):
    value = uuid.UUID(int=style.rng.getrandbits(128))
    return f'"{value if style.rng.random() < 0.5 else value.hex}"', value


def one_of(*pairs):
    return lambda style: style.rng.choice(pairs)


WHOLE = {"5", "-7", "123456789012345678901234567890"}
NUMBERS = WHOLE | {"1.5", "1e3"}
STRINGS = {'"abc"', '"5"', '""'}
SIMPLE = [
    Simple(int, "an int", whole, WHOLE),
    Simple(float, "a float", fraction, NUMBERS),
    Simple(str, "a str", string, STRINGS),
    Simple(bool, "a bool", one_of(("true", True), ("false", False)), {"true", "false"}),
    Simple(None, "null", one_of(("null", None)), {"null"}),
    Simple(decimal.Decimal, "a number", exact, NUMBERS | {'"5"'}),
    Simple(datetime.datetime, "a date with a time", moment, ()),
    Simple(datetime.date, "a date", day, ()),
    Simple(datetime.time, "a time", clock, ()),
    Simple(uuid.UUID, "a UUID", identity, ()),
    Simple(Color, 'one of "red", "sky blue", 5, null',
           one_of(('"red"', Color.RED), ('"sky blue"', Color.BLUE), ("5", Color.FIVE), ("null", Color.NOTHING)), {"5", "null"}),
    Simple(Level, "one of 1, 2", one_of(("1", Level.LOW), ("2", Level.HIGH)), ()),
    Simple(typing.Literal["x", 7, True, None], 'one of "x", 7, true, null',
           one_of(('"x"', "x"), ("7", 7), ("true", True), ("null", None)), {"true", "null"}),
]


class Anything(Kind):
    says, hint = "anything", typing.Any

    def write(self, style):
        text = style.rng.choice([*OTHERS, '{"a": [1, {"b": null}], "a": 2}', '[[1.5, 2.5], "é"]'])
        return text, json.loads(text)

    def takes(self, text):
        return True


class Many(Kind):
    """A list, or something else that is written like one."""
    says = "a list"

    def __init__(self, item, how):
        self.item, self.how = item, how
        self.hint = {"list": list[item.hint], "typing": typing.List[item.hint], "sequence": typing.Sequence[item.hint],
                     "tuple": tuple[item.hint, ...], "set": set[item.hint], "frozenset": frozenset[item.hint],
                     "deque": collections.deque[item.hint]}[how]
        self.make = {"tuple": tuple, "set": set, "frozenset": frozenset, "deque": collections.deque}.get(how, list)

    def write(self, style):
        count, values = style.rng.choice([0, 1, 2, 3, 5, 5, 40]), []
        if style.depth > 2:
            count = min(count, 3)

        def part():
            text, value = self.item.write(style)
            values.append(value)
            return text
        text = style.inside("[]", [part] * count)
        return text, self.make(values)

    def write_wrong(self, style):
        if style.rng.random() < 0.2:
            return super().write_wrong(style)
        before = style.rng.choice([0, 0, 1, 7])
        mistake = []

        def part():
            mistake.append(self.item.write_wrong(style) or Wrong)
            return "0" if mistake[0] is Wrong else mistake[0][0]
        text = style.inside("[]", [lambda: self.item.write(style)[0]] * before + [part])
        return None if mistake[0] is Wrong else (text, (before, *mistake[0][1]), mistake[0][2])

    def takes(self, text):
        # If there is something in it, the mistake is one of the items.
        return text[0] == "["


class Row(Kind):
    """A tuple where each item has a type of its own."""

    def __init__(self, items):
        self.items, self.says = items, f"a list of {len(items)}"
        self.hint = tuple[tuple(item.hint for item in items)] if items else tuple[()]

    def write(self, style):
        values = []

        def part(item):
            text, value = item.write(style)
            values.append(value)
            return text
        return style.inside("[]", [lambda item=item: part(item) for item in self.items]), tuple(values)

    def write_wrong(self, style):
        if style.rng.random() < 0.2:
            texts = [item.write(style)[0] for item in self.items]
            if not texts or style.rng.random() < 0.5:
                return f"[{', '.join([*texts, '{}', '1'])}]", (), f"should be {self.says}, but it has more items"
            texts = texts[:style.rng.randrange(len(texts))]
            count = {0: "no items", 1: "only one item"}.get(len(texts), f"only {len(texts)} items")
            return f"[{', '.join(texts)}]", (), f"should be {self.says}, but it has {count}"
        if style.rng.random() < 0.3 or not self.items:
            return super().write_wrong(style)
        place, mistake = style.rng.randrange(len(self.items)), []

        def part(i, item):
            if i != place:
                return item.write(style)[0]
            mistake.append(item.write_wrong(style) or Wrong)
            return "0" if mistake[0] is Wrong else mistake[0][0]
        text = style.inside("[]", [lambda i=i, item=item: part(i, item) for i, item in enumerate(self.items)])
        return None if mistake[0] is Wrong else (text, (place, *mistake[0][1]), mistake[0][2])

    def takes(self, text):
        # Those with another length have an error of their own.
        return text in ("[]", "[1, 2]")


class Map(Kind):
    says = "an object"

    def __init__(self, value, numbers):
        self.value, self.numbers = value, numbers
        self.hint = dict[int if numbers else str, value.hint]

    def names(self, style):
        count = style.rng.choice([0, 1, 2, 3, 20])
        return style.rng.sample(range(-50, 1000), count) if self.numbers else style.rng.sample([*NAMES, "", "a b", 'q"', "7"], count)

    def write(self, style):
        names, values = self.names(style), {}

        def part(name):
            text, values[name] = self.value.write(style)
            return style.text(str(name)) + style.gap() + ":" + style.gap(" ") + text
        return style.inside("{}", [lambda name=name: part(name) for name in names]), values

    def write_wrong(self, style):
        names, mistake = self.names(style), []
        if self.numbers and style.rng.random() < 0.2:
            texts = [f"{style.text(str(name))}: {self.value.write(style)[0]}" for name in [*names, "x 5"]]
            return f"{{{', '.join(texts)}}}", (), 'the name "x 5" in {} should be an int'
        if not names or style.rng.random() < 0.2:
            return super().write_wrong(style)

        def part(name):
            text = self.value.write(style)[0]
            if name == names[-1]:
                mistake.append(self.value.write_wrong(style) or Wrong)
                text = "0" if mistake[0] is Wrong else mistake[0][0]
            return style.text(str(name)) + ":" + text
        text = style.inside("{}", [lambda name=name: part(name) for name in names])
        return None if mistake[0] is Wrong else (text, (str(names[-1]), *mistake[0][1]), mistake[0][2])

    def takes(self, text):
        return text == "{}"


class Maybe(Kind):
    """This type or null."""

    def __init__(self, other):
        self.other, self.hint = other, typing.Optional[other.hint]
        self.says = " or ".join(dict.fromkeys([other.says, "null"]))

    def write(self, style):
        text, value = self.other.write(style)
        return ("null", None) if style.rng.random() < 0.3 or text == "null" else (text, value)

    def write_wrong(self, style):
        mistake = self.other.write_wrong(style)
        if mistake and not mistake[1] and mistake[2].startswith("should be " + self.other.says):
            return None if mistake[0] == "null" else (mistake[0], (), self.says.join(mistake[2].split(self.other.says, 1)))
        return mistake

    def takes(self, text):
        return text == "null" or self.other.takes(text)


class Member:
    def __init__(self, name, kind):
        self.name, self.kind = name, kind
        self.default = self.factory = dataclasses.MISSING

    @property
    def is_needed(self):
        return self.default is self.factory is dataclasses.MISSING


class Class(Kind):
    """Dataclasses, NamedTuple and TypedDict."""
    count = 0

    def __init__(self, members, how):
        Class.count += 1
        # Those that can be missing come after all others.
        self.members, self.how, name = sorted(members, key=lambda member: not member.is_needed), how, f"Class{Class.count}"
        self.last, self.order = {}, list(self.members)
        if how == "typed dict":
            hints = {m.name: m.kind.hint if m.is_needed else typing.NotRequired[m.kind.hint] for m in self.members}
            self.hint = typing.TypedDict(name, hints)
        elif how == "named tuple":
            self.hint = typing.NamedTuple(name, [(m.name, m.kind.hint) for m in self.members])
            self.hint.__new__.__defaults__ = tuple(m.default for m in self.members if not m.is_needed)
            self.hint._field_defaults = {m.name: m.default for m in self.members if not m.is_needed}
        else:
            fields = [(m.name, m.kind.hint, dataclasses.field(default=m.default, default_factory=m.factory)) for m in self.members]
            options = {"slots": {"slots": True}, "frozen": {"frozen": True}, "both": {"slots": True, "frozen": True},
                       "by name": {"kw_only": True}}.get(how, {})
            self.hint = dataclasses.make_dataclass(name, fields, **options)
        self.says = f"{'a list' if how == 'named tuple' else 'an object'} ({name})"

    def make(self, values):
        return {name: value for name, value in values.items()} if self.how == "typed dict" else self.hint(**values)

    def members_for(self, style):
        """Most objects in a document have the same members in the same order."""
        rng = style.rng
        if rng.random() < 0.15:
            self.order = [m for m in self.members if m.is_needed or rng.random() < 0.6]
            rng.shuffle(self.order)
            if rng.random() < 0.4:
                self.order.insert(rng.randrange(len(self.order) + 1), rng.choice(["unknown", "other", "\\ue"]))
        return self.order

    def member(self, style, name, text):
        return style.text(name) + style.gap() + ":" + style.gap(" ") + text

    def write(self, style):
        values = {}
        if self.how == "named tuple" and style.rng.random() < 0.2:
            needed = sum(member.is_needed for member in self.members)
            parts = [member.kind.write(style) for member in self.members[:style.rng.randrange(needed, len(self.members) + 1)]]
            return style.inside("[]", [lambda text=text: text for text, _ in parts]), self.hint(*(value for _, value in parts))

        def part(member):
            if isinstance(member, str):
                return self.member(style, member, Anything().write(style)[0])
            if style.rng.random() < 0.02:
                # The last one with the same name counts, but each of them has to fit.
                before = self.member(style, member.name, member.kind.write(style)[0]) + ","
            else:
                before = ""
            if member.name not in self.last or style.rng.random() < 0.5:
                self.last[member.name] = member.kind.write(style)
            text, values[member.name] = self.last[member.name]
            return before + self.member(style, member.name, text)
        text = style.inside("{}", [lambda member=member: part(member) for member in self.members_for(style)])
        return text, self.make(values)

    def write_wrong(self, style):
        members = [member for member in self.members_for(style) if isinstance(member, Member)]
        if not members or style.rng.random() < 0.1:
            return super().write_wrong(style)
        chosen, mistake = style.rng.choice(members), []
        if chosen.is_needed and style.rng.random() < 0.4:
            members = [member for member in members if member is not chosen]
            text = style.inside("{}", [lambda m=m: self.member(style, m.name, m.kind.write(style)[0]) for m in members])
            return text, (chosen.name,), "is missing"

        def part(member):
            if member is not chosen:
                return self.member(style, member.name, member.kind.write(style)[0])
            mistake.append(member.kind.write_wrong(style) or Wrong)
            return self.member(style, member.name, "0" if mistake[0] is Wrong else mistake[0][0])
        text = style.inside("{}", [lambda member=member: part(member) for member in members])
        return None if mistake[0] is Wrong else (text, (chosen.name, *mistake[0][1]), mistake[0][2])

    def takes(self, text):
        # Those without the right members have errors of their own.
        return text == "{}" or self.how == "named tuple" and text[0] == "["


class Choice(Kind):
    """One of several classes. Each of them has a member that no other one has, or one that says which class it is."""

    def __init__(self, rng, depth):
        self.options, self.has_tag = [], rng.random() < 0.5
        for i in range(rng.randrange(2, 5)):
            options = random_class(rng, rng.choice(["plain", "slots", "frozen", "typed dict"]), rng.choice([0, 1, 2, 4]), depth)
            own = Member("kind", Simple(typing.Literal[f"x {i}"], f'"x {i}"', one_of((f'"x {i}"', f"x {i}")), ()))
            if not self.has_tag:
                own = Member(f"only_{i}", rng.choice(SIMPLE))
            self.options.append(Class([own, *options.members], options.how))
        self.hint = typing.Union[tuple(option.hint for option in self.options)]
        self.says = " or ".join(option.says for option in self.options)

    def write(self, style):
        return style.rng.choice(self.options).write(style)

    def write_wrong(self, style):
        if style.rng.random() < 0.2:
            return super().write_wrong(style)
        chosen = style.rng.choice(self.options)
        text, way, message = chosen.write_wrong(style) or ("", (), "")
        # If the member is missing that says which one it is, the error can be about any of them.
        is_clear = text and way and way[0] != "kind" and message != "is missing"
        return (text, way, message) if is_clear else None

    def takes(self, text):
        return text == "{}"


STYLES = ["plain", "plain", "slots", "frozen", "both", "by name", "typed dict", "named tuple"]


def random_kind(rng, depth=0, has_hash=False):
    """Any type. The items of a set need a hash."""
    if rng.random() < (0.35 if depth else 0.05) or depth >= 4:
        return rng.choice(SIMPLE) if has_hash or rng.random() < 0.9 else Anything()
    how = rng.choice(["many", "class", "class", "map", "row", "maybe", "choice"] if not has_hash else ["row", "maybe"])
    if how == "many":
        kind = rng.choice(["list", "list", "typing", "sequence", "tuple", "set", "frozenset", "deque"])
        return Many(random_kind(rng, depth + 1, kind.endswith("set")), kind)
    if how == "map":
        return Map(random_kind(rng, depth + 1), rng.random() < 0.3)
    if how == "row":
        return Row([random_kind(rng, depth + 1, has_hash) for _ in range(rng.randrange(4))])
    if how == "choice":
        return Choice(rng, depth + 1)
    if how == "maybe":
        kind = random_kind(rng, depth + 1, has_hash)
        return kind if isinstance(kind, (Anything, Maybe)) or kind.hint is None else Maybe(kind)
    return random_class(rng, rng.choice(STYLES), rng.choice([0, 1, 2, 3, 5, 8]), depth)


def random_class(rng, how, count, depth=0):
    members = []
    for name in rng.sample(NAMES, count):
        if how == "named tuple" and name.startswith("_"):
            continue
        member = Member(name, random_kind(rng, depth + 1) if count < 20 else rng.choice(SIMPLE))
        if rng.random() < 0.3:
            if how in ("named tuple", "typed dict") or rng.random() < 0.6:
                member.default = rng.choice([None, 5, "default", ()])
            else:
                member.factory = rng.choice([list, dict])
        members.append(member)
    return Class(members, how)


def difference(a, b, way=""):
    """The first place where these are not the same, also in their types."""
    if type(a) is not type(b):
        return way, a, b
    if dataclasses.is_dataclass(a):
        pairs = [(field.name, getattr(a, field.name), getattr(b, field.name)) for field in dataclasses.fields(a)]
    elif isinstance(a, dict) and a.keys() == b.keys():
        pairs = [(name, value, b[name]) for name, value in a.items()]
    elif isinstance(a, (list, tuple, collections.deque)) and len(a) == len(b):
        pairs = [(i, *pair) for i, pair in enumerate(zip(a, b))]
    elif isinstance(a, (set, frozenset)):
        pairs = enumerate(sorted(map(repr, a))), enumerate(sorted(map(repr, b)))
        return None if a == b and list(pairs[0]) == list(pairs[1]) else (way, a, b)
    else:
        return None if a == b and repr(a) == repr(b) else (way, a, b)
    return next(filter(None, (difference(x, y, f"{way}/{name}") for name, x, y in pairs)), None)


def shown(way):
    """How a path is written in a message."""
    text = ""
    for step in way:
        if isinstance(step, int):
            text += f"[{step}]"
        elif step.isidentifier():
            text += f".{step}" if text else step
        else:
            text += None or f"[{step}]"
    return text or "the document"


def check(kind, rng):
    text, value = kind.write(Style(rng))
    result = boltjson.loads(text if rng.random() < 0.3 else text.encode(), type=kind.hint)
    assert difference(result, value) is None, text
    # If something else in the document has to be repaired, all of this stays as it is.
    result = boltjson.loads(f'[{text}, "5"]', type=tuple[kind.hint, int], repair=True)
    assert difference(result, (value, 5)) is None, text


def check_wrong(kind, rng):
    mistake = kind.write_wrong(Style(rng))
    if mistake is None:
        return False
    text, way, message = mistake
    with pytest.raises(boltjson.ValidationError) as error:
        boltjson.loads(text, type=kind.hint)
    assert error.value.path == way, (text, error.value, error.value.path, way)
    assert error.value.msg.endswith(message.split("{}")[-1]), (text, error.value.msg, message)
    if all(isinstance(step, int) or step.isidentifier() for step in way):
        whole = message.format(shown(way)) if message.startswith("the name") else f"{shown(way)} {message}"
        assert error.value.msg == whole, text
    assert error.value.doc == text
    return True


PARTS = 24


@pytest.mark.parametrize("part", range(PARTS))
def test_random_types(part):
    rng = random.Random(SEED * PARTS + part)
    for _ in range(12 * ROUNDS):
        kind = random_kind(rng)
        if kind.hint is None:
            continue  # This is what `type` is if there is none.
        for _ in range(12):
            check(kind, rng)
            check_wrong(kind, rng)
        # Many objects in a row: most of their shapes are known after a while.
        if isinstance(kind, (Class, Choice)):
            many = Many(kind, "list")
            for _ in range(6):
                check(many, rng)
                check_wrong(many, rng)


@pytest.mark.parametrize("how", dict.fromkeys(STYLES))
@pytest.mark.parametrize("count", [0, 1, 10, 11, 12, 13, 40, 255, 256, 257])
def test_number_of_members(how, count):
    rng = random.Random(SEED * count + len(how))
    kind = random_class(rng, how, count)
    many = Many(kind, "list")
    for _ in range(3):
        check(kind, rng)
        check(many, rng)
        check_wrong(many, rng)
