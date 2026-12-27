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
from things import ROUNDS, SEED, difference, newer

NAMES = ["a", "id", "name", "größe", "x" * 31, "y" * 32, "z" * 70, "user_id", "created_at", "b2", "_c", "tags", "text", "n漢字", "lat",
         "is_new", *(f"member_{i}" for i in range(300))]
TEXTS = ["", "a", "Ann", "x" * 31, "x" * 32, "y" * 200, "aé", "漢字", "😀 b", "line\nbreak", 'q"uote', "back\\slash", "\0", "5", "null", "{"]


class Style:
    """How a document is written. Real ones are written by the same program from start to end."""

    def __init__(self, rng, loose=0):
        self.rng, self.kind = rng, rng.randrange(4)
        self.depth, self.ascii = 0, rng.random() < 0.5
        # How often something is written in another way than its type says, so that only `repair=True` can read it.
        self.loose, self.names, self.is_in_text = loose, {}, False

    def is_loose(self):
        return self.loose and self.rng.random() < self.loose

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

    def in_text(self, write):
        """JSON in a string. There is none in another one, or there would be too many backslashes."""
        if self.is_in_text or not self.is_loose():
            return write()
        self.is_in_text = True
        text, value = write()
        self.is_in_text = False
        # A number that is too large for a float is no JSON for `loads` without a type.
        return json.dumps(text, ensure_ascii=self.ascii) if text[0] in "[{" and "1e400" not in text else text, value

    def name(self, name):
        """The name of a member in the style of this document. It rarely changes."""
        if name not in self.names or self.rng.random() < 0.02:
            self.names[name] = self.rng.choice(in_all_styles(name)) if self.is_loose() else name
        return self.names[name]


def in_all_styles(name):
    first, *others = name.split("_") if name.strip("_") else [name]
    return [name, name.capitalize(), name.replace("_", "-"), name.replace("_", " ").title(), first + "".join(map(str.capitalize, others))]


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

    def is_clear_alone(self, text, value):
        """Is it clear what is meant if this value is where a list with nothing else in it should be?"""
        return False


OTHERS = ["null", "true", "false", "5", "-7", "1.5", "1e3", "123456789012345678901234567890", '"abc"', '"5"', '""', "[]", "{}", "[1, 2]"]


class Simple(Kind):
    def __init__(self, hint, says, write, takes, loosely=lambda text, value: ()):
        self.hint, self.says, self.pick, self.fits, self.loosely = hint, says, write, takes, loosely

    def write(self, style):
        text, value = self.pick(style)
        if style.is_loose():
            text = style.rng.choice([f"[{text}]", *self.loosely(text, value) * 2])
        return text, value

    def takes(self, text):
        return text in self.fits

    def is_clear_alone(self, text, value):
        # Null is a list without anything, and these texts can stand for null.
        return text != "null" and value not in ("", "null") and value is not None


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


def in_quotes(text, value):
    return f'"{text}"', f'" {text} "'


def loose_whole(text, value):
    return (*in_quotes(text, value), *((f"{value}.0", f'"{value}.0"', f"{value}E0") if abs(value) <= 2**53 else ()))


def loose_day(text, value):
    year = f"{value.year:04}"
    return f'"February 28, {year}"', f'" 28 Feb {year}"', f'"{year}/2/28"', f'"{year}-02-28T00:00:00Z"'


def loose_clock(text, value):
    return f'"{(value.hour + 11) % 12 + 1}:05:06 {"AM" if value.hour < 12 else "PM"}"', f'"{value.hour}:05:06"'


def among(**texts):
    """The same as `one_of`, by the name of the value."""
    return lambda text, value: tuple(texts[getattr(value, "name", str(value)).lower()])


WHOLE = {"5", "-7", "123456789012345678901234567890"}
NUMBERS = WHOLE | {"1.5", "1e3"}
STRINGS = {'"abc"', '"5"', '""'}
SIMPLE = [
    Simple(int, "an int", whole, WHOLE, loose_whole),
    Simple(float, "a float", fraction, NUMBERS, in_quotes),
    Simple(str, "a str", string, STRINGS, lambda text, value: ("5",) if value == "5" else ()),
    Simple(bool, "a bool", one_of(("true", True), ("false", False)), {"true", "false"},
           among(true=['"yes"', "1", '" TRUE"', "1.0"], false=['"No"', "0", '"false"', "-0.0"])),
    Simple(None, "null", one_of(("null", None)), {"null"}, among(none=['"N/A"', '"null"', '""'])),
    Simple(decimal.Decimal, "a number", exact, NUMBERS | {'"5"'}, lambda text, value: ('" ' + text.strip('"') + ' "',)),
    Simple(datetime.datetime, "a date with a time", moment, ()),
    Simple(datetime.date, "a date", day, (), loose_day),
    Simple(datetime.time, "a time", clock, (), loose_clock),
    Simple(uuid.UUID, "a UUID", identity, (), lambda text, value: (f'"{{{value}}}"', f'"urn:uuid:{value}"')),
    Simple(Color, 'one of "red", "sky blue", 5, null',
           one_of(('"red"', Color.RED), ('"sky blue"', Color.BLUE), ("5", Color.FIVE), ("null", Color.NOTHING)), {"5", "null"},
           among(red=['"RED"', '"Red."'], blue=['"Sky-Blue"', '"blue"'], five=['"5"', "5.0", '"five"'], nothing=['"Nothing"'])),
    Simple(Level, "one of 1, 2", one_of(("1", Level.LOW), ("2", Level.HIGH)), (), among(low=['"1"', "1.0", '"Low"'], high=['"2"', '"HIGH"'])),
    Simple(typing.Literal["x", 7, True, None], 'one of "x", 7, true, null',
           one_of(('"x"', "x"), ("7", 7), ("true", True), ("null", None)), {"true", "null"},
           lambda text, value: {"x": ('"X"', '"x!"'), 7: ('"7"', "7.0"), None: ('"NULL"',)}.get(None if value is None else value if value != 1 else 0, ('"TRUE"',))),
]


class Anything(Kind):
    says, hint = "anything", typing.Any

    def write(self, style):
        # No class has a member with this name. If an unknown member had something for the class in it, then with
        # `repair=True`, that would be what counts.
        text = style.rng.choice([*OTHERS, '{"nobody": [1, {"b": null}], "nobody": 2}', '[[1.5, 2.5], "é"]'])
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
        return style.in_text(lambda: self.write_items(style))

    def write_items(self, style):
        count, values = style.rng.choice([0, 1, 2, 3, 5, 5, 40]), []
        if style.depth > 2:
            count = min(count, 3)
        if count < 2 and style.is_loose():
            if not count:
                return "null", self.make([])
            text, value = self.item.write(style)
            if self.item.is_clear_alone(text, value):
                return text, self.make([value])

        def part():
            text, value = self.item.write(style)
            values.append(value)
            return text
        text = style.inside("[]", [part] * count)
        item = self.item.other if isinstance(self.item, Maybe) else self.item
        if style.is_loose() and not isinstance(item, (Map, Anything)):
            text = f'{{"nobody": {text}}}'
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
        return style.in_text(lambda: self.write_items(style))

    def write_items(self, style):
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
        return style.in_text(lambda: self.write_members(style))

    def write_members(self, style):
        names, values = self.names(style), {}
        if not names and style.is_loose():
            return "null", {}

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
        if style.rng.random() < 0.3 or text == "null":
            # Where any text is fine, these are only texts.
            is_clear = isinstance(self.other, Class) or self.other.hint in (int, float, bool, datetime.date, uuid.UUID)
            return style.rng.choice(['"N/A"', '"none"', '""']) if is_clear and style.is_loose() else "null", None
        # Color.NOTHING is null as well, but None comes first.
        return text, None if text == "[null]" and value is Color.NOTHING else value

    def is_clear_alone(self, text, value):
        return value is not None and self.other.is_clear_alone(text, value)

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

    #: Does this one say which class it is?
    is_own = False


class Class(Kind):
    """Dataclasses, NamedTuple and TypedDict."""
    count = 0

    def __init__(self, members, how):
        Class.count += 1
        # Those that can be missing come after all others.
        self.members, self.how, name = sorted(members, key=lambda member: not member.is_needed), how, f"Class{Class.count}"
        self.last, self.order = {}, list(self.members)
        if how == "typed dict":
            hints = {m.name: m.kind.hint if m.is_needed else newer.NotRequired[m.kind.hint] for m in self.members}
            self.hint = newer.TypedDict(name, hints)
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
        return style.in_text(lambda: self.write_members(style))

    def is_there(self, member, values):
        """What can be null can also be missing, and what cannot be null gets its default then. Returns False if this one is
        not there, and None if there is null in its place."""
        takes_null = member.kind.takes("null")
        if member.is_own or isinstance(member.kind, Anything) or takes_null != member.is_needed:
            return True
        if takes_null:
            values[member.name] = Color.NOTHING if member.kind.hint is Color else None
            return False
        return None

    def is_clear_alone(self, text, value):
        # If nothing in this object is known, there could be something else in it.
        return self.how != "named tuple" and self.known > 0

    def write_members(self, style):
        values, last = {}, self.last.setdefault(bool(style.loose), {})
        if self.how == "named tuple" and style.rng.random() < 0.2:
            needed = sum(member.is_needed for member in self.members)
            parts = [member.kind.write(style) for member in self.members[:style.rng.randrange(needed, len(self.members) + 1)]]
            return style.inside("[]", [lambda text=text: text for text, _ in parts]), self.hint(*(value for _, value in parts))

        def part(member, is_there):
            if isinstance(member, str):
                return self.member(style, member, Anything().write(style)[0])
            name = member.name if member is sure else style.name(member.name)
            if is_there is None:
                return self.member(style, name, "null")
            if style.rng.random() < 0.02:
                # The last one with the same name counts, but each of them has to fit.
                before = self.member(style, name, member.kind.write(style)[0]) + ","
            else:
                before = ""
            if member.name not in last or style.rng.random() < 0.5:
                last[member.name] = member.kind.write(style)
            text, value = last[member.name]
            if text == "null" and not member.is_needed and not member.kind.takes(text):
                values.pop(member.name, None)  # It stands for the default, and not for an empty list.
            else:
                values[member.name] = value
            return before + self.member(style, name, text)

        members = [(one, self.is_there(one, values) if isinstance(one, Member) and style.is_loose() else True) for one in self.members_for(style)]
        members = [(one, is_there) for one, is_there in members if is_there is not False]
        self.known, sure = sum(isinstance(one, Member) for one, _ in members), None
        if self.known and style.rng.random() < 0.05:
            # The same name again, but in another style. As long as the right one is there as well, nobody knows this one.
            sure = style.rng.choice([one for one, _ in members if isinstance(one, Member)])
            others = [name for name in in_all_styles(sure.name) if name != sure.name]
            if others:
                members.insert(style.rng.randrange(len(members) + 1), (style.rng.choice(others), True))
        text = style.inside("{}", [lambda pair=pair: part(*pair) for pair in members])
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
    TAGS = [["x 0", "x 1", "x 2", "x 3"], ["a", "ab", "abc", "b"], [1, 10, 100, 101], [-1, -10, 1, 0]]

    def __init__(self, rng, depth):
        self.options, self.has_tag, tags = [], rng.random() < 0.5, rng.choice(self.TAGS)
        for i in range(rng.randrange(2, 5)):
            options = random_class(rng, rng.choice(["plain", "slots", "frozen", "typed dict"]), rng.choice([0, 1, 2, 4]), depth)
            tag, text = tags[i], json.dumps(tags[i])
            loosely = (text.upper(), text.replace(" ", "-")) if isinstance(tag, str) else (f'"{text}"', f"{text}.0")
            own = Member("kind", Simple(typing.Literal[tag], text, one_of((text, tag)), (), lambda text, value, loosely=loosely: loosely))
            if not self.has_tag:
                own = Member(f"only_{i}", rng.choice(SIMPLE))
            own.is_own = True
            self.options.append(Class([own, *options.members], options.how))
        # The same goes for any other member that all of them have, if it can only have a few values. If it is null, this is
        # not the way to ask for the default.
        for name in set.intersection(*({member.name for member in option.members} for option in self.options)):
            same = [member for option in self.options for member in option.members if member.name == name]
            if all(typing.get_origin(member.kind.hint) is typing.Literal or member.kind.hint in (Color, Level) for member in same):
                for member in same:
                    member.is_own = True
        self.hint = typing.Union[tuple(option.hint for option in self.options)]
        self.says = " or ".join(option.says for option in self.options)

    def write(self, style):
        return style.rng.choice(self.options).write(style)

    def is_clear_alone(self, text, value):
        return True  # There always is a member that says which one it is.

    def write_wrong(self, style):
        if style.rng.random() < 0.2:
            return super().write_wrong(style)
        chosen = style.rng.choice(self.options)
        text, way, message = chosen.write_wrong(style) or ("", (), "")
        # If the member is missing that says which one it is, the error can be about any of them. That can also be any
        # other member that all of them have, for example with another enum in each.
        shared = set.intersection(*({member.name for member in option.members} for option in self.options))
        is_clear = text and way and message != "is missing" and not (len(way) == 1 and way[0] in shared)
        return (text, way, message) if is_clear else None

    def takes(self, text):
        return text == "{}"


class Only(Kind):
    """A list with values that are right for this type, and for none of the others that could be here."""
    says = "a list"
    ALL = [(bool, "true", True), (int, "5", 5), (float, "5.0", 5.0), (str, '"5"', "5"), (datetime.date, '"2026-12-24"', datetime.date(2026, 12, 24)), (None, "null", None), (list[int], "[1]", [1]),
           (list[str], '["1"]', ["1"]), (Level, "1", Level.LOW), (dict[str, int], '{"a": 1}', {"a": 1})]

    def __init__(self, hint, text, value):
        self.hint, self.text, self.value = list[hint], text, value

    def write(self, style):
        count = style.rng.choice([1, 1, 2, 5])
        return style.inside("[]", [lambda: self.text] * count), [self.value] * count

    def takes(self, text):
        return text[0] == "["


class Alike(Kind):
    """One of several classes with the same members. Only what is inside of one of them tells which one it is."""

    def __init__(self, rng, depth):
        members = random_class(rng, "plain", rng.choice([0, 1, 2, 4]), depth).members
        members = [member for member in members if member.default is not None or member.is_needed]
        some, self.options = rng.sample(Only.ALL, 3), []
        if {int, Level} <= {hint for hint, *_ in some}:
            some = some[:1]  # This number would be right for both.
        for hint, text, value in some:
            own = Member("inside", Only(hint, text, value))
            own.is_own = True
            self.options.append(Class([own, *members], rng.choice(["plain", "slots", "frozen", "typed dict"])))
        self.hint = typing.Union[tuple(option.hint for option in self.options)]
        self.says = " or ".join(option.says for option in self.options)

    def write(self, style):
        # If something in here had to be repaired, it could be any of them. But this must stay what it is, whatever is around it.
        loose, names, style.loose, style.names = style.loose, style.names, 0, {}
        text, value = style.rng.choice(self.options).write(style)
        style.loose, style.names = loose, names
        return text, value

    def is_clear_alone(self, text, value):
        return True

    def takes(self, text):
        return text == "{}"


STYLES = ["plain", "plain", "slots", "frozen", "both", "by name", "typed dict", "named tuple"]


def random_kind(rng, depth=0, has_hash=False):
    """Any type. The items of a set need a hash."""
    if rng.random() < (0.35 if depth else 0.05) or depth >= 4:
        return rng.choice(SIMPLE) if has_hash or rng.random() < 0.9 else Anything()
    how = rng.choice(["many", "class", "class", "map", "row", "maybe", "choice", "alike"] if not has_hash else ["row", "maybe"])
    if how == "many":
        kind = rng.choice(["list", "list", "typing", "sequence", "tuple", "set", "frozenset", "deque"])
        return Many(random_kind(rng, depth + 1, kind.endswith("set")), kind)
    if how == "map":
        return Map(random_kind(rng, depth + 1), rng.random() < 0.3)
    if how == "row":
        return Row([random_kind(rng, depth + 1, has_hash) for _ in range(rng.randrange(4))])
    if how in ("choice", "alike"):
        return (Choice if how == "choice" else Alike)(rng, depth + 1)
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


def shown(way):
    """How a path is written in a message."""
    text = ""
    for step in way:
        if isinstance(step, int):
            text += f"[{step}]"
        elif step.isidentifier():
            text += f".{step}" if text else step
        else:
            text += f"[{json.dumps(step)}]"
    return text or "the document"


def check(kind, rng):
    text, value = kind.write(Style(rng))
    result = boltjson.loads(text if rng.random() < 0.3 else text.encode(), type=kind.hint)
    assert difference(result, value) is None, text
    # If something else in the document has to be repaired, all of this stays as it is.
    result = boltjson.loads(f'[{text}, "5"]', type=tuple[kind.hint, int], repair=True)
    assert difference(result, (value, 5)) is None, text


def check_loose(kind, rng):
    style = Style(rng, rng.choice([0.02, 0.1, 0.4]))
    text, value = kind.write(style)
    if isinstance(kind, (Class, Choice)) and text[0] == "{" and style.is_loose():
        text = f'{{"nobody": {text}}}'
    if text[0] in "[{" and style.is_loose():
        text = f"Here you are:\n```json\n{text}\n```"
    result = boltjson.loads(text if rng.random() < 0.3 else text.encode(), type=kind.hint, repair=True)
    assert difference(result, value) is None, text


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
            check_loose(kind, rng)
            check_wrong(kind, rng)
        # Many objects in a row: most of their shapes are known after a while.
        if isinstance(kind, (Class, Choice)):
            many = Many(kind, "list")
            for _ in range(6):
                check(many, rng)
                check_loose(many, rng)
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
        check_loose(many, rng)
        check_wrong(many, rng)
