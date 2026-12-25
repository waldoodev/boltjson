"""The functions for `repair=True` that make a value of something else. They never leave anything out: 5.5 does not
become an int, and `C` does not become `C++`."""
import datetime
import re
import unicodedata

NUMBER = re.compile(r"[+-]?(\d+(\.\d*)?|\.\d+)([eE][+-]?\d+)?", re.ASCII)
WHOLE = re.compile(r"[+-]?\d+", re.ASCII)
NOTHING = ("", "null", "none", "nil", "n/a", "undefined")
YES, NO = ("true", "yes", "y", "t", "on", "1"), ("false", "no", "n", "f", "off", "0")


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


# `strptime` is not for this: it waits for the names of the months in the language of the computer.
MONTHS = ("january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december")
DAYS = [re.compile(form, re.ASCII | re.IGNORECASE) for form in (
    r"(?P<year>\d{4})([-/])(?P<month>\d\d?)\2(?P<day>\d\d?)",  # 2026/12/24
    r"(?P<month>[a-z]{3,})\.? (?P<day>\d\d?)(?:st|nd|rd|th)?,? (?P<year>\d{4})",  # December 24, 2026
    r"(?P<day>\d\d?)(?:st|nd|rd|th)? (?P<month>[a-z]{3,})\.?,? (?P<year>\d{4})",  # 24 Dec 2026
)]
HOURS = re.compile(r"(\d\d?)(?::(\d\d))?(?::(\d\d))?(?: ?([ap])\.?m\.?)?", re.ASCII | re.IGNORECASE)


def as_moment(text):
    """The first moment of a day."""
    for form in DAYS:
        found = form.fullmatch(text.strip())
        if found:
            year, month, day = found.group("year", "month", "day")
            if not month.isdigit():
                # `Dec` and `Sept` are fine as well.
                month = next((i for i, name in enumerate(MONTHS, 1) if name.startswith(month.lower())), 0)
            try:
                return datetime.datetime(int(year), int(month), int(day))
            except ValueError:
                break  # There is no such day.
    return NotImplemented


def as_day(text):
    moment = as_moment(text)
    return moment if moment is NotImplemented else moment.date()


def as_time(text):
    found = HOURS.fullmatch(text.strip())
    hour, minute, second, half = found.groups() if found else [None] * 4
    if not minute and not half:
        return NotImplemented
    hour = int(hour)
    if half:
        # 12:30 AM is half an hour after midnight.
        hour = hour % 12 + 12 * (half in "pP") if 1 <= hour <= 12 else 24
    try:
        return datetime.time(hour, int(minute or 0), int(second or 0))
    except ValueError:
        return NotImplemented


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


def plain(name):
    """Names of members without anything that is only about the style: `firstName` and `first_name` are the same."""
    return "".join(c for c in name.lower() if c.isalnum())


# For values it is not that easy, because signs can mean something: `C++` is not `C`, `18+` is not `<18`, and `v1.2` is not `v12`.
SIGNS = re.compile(r"""
    (?<=\d) [\s_]* ([^\w\s]+) [\s_]* (?=\d)  # Between two digits, like in 1.5, 10:30 and 18-30.
  | (?<![^\W_]) (-) \s* (?=[.,]?\d)          # A minus. There is nothing before it that it could connect.
  | (?<![^\W_]) ([.,]) (?=\d)                # .5
  | (?: ^ | (?=!=) ) (!)                     # Not this one.
  | ^ [*\s]+ | [\s_\-.,:;!?'"`´‘’‚“”„«»()\[\]{}/…•·]
""", re.VERBOSE)
BETWEEN = re.compile(r"(?<=\d)[\s_]+(?=\d)")
DASHES = dict.fromkeys(map(ord, "‐‑‒–—−"), "-")
AROUND = re.compile(r"(\*+|_+|`+)(.+)\1", re.DOTALL)  # In Markdown, this is only another style.


def word(text):
    """A value without anything that is only about the style: `In progress.` and `IN_PROGRESS` are the same."""
    text = unicodedata.normalize("NFC", text).strip().translate(DASHES).casefold()
    text = AROUND.sub(r"\2", text) if AROUND.fullmatch(text) else text
    return SIGNS.sub(r"\1\2\3\4", BETWEEN.sub("-", text))


def by_text(*groups):
    """Finds one of a few values if it is written in another way. The first group has the best names for them."""
    known = None

    def key(text):
        return float(text) if NUMBER.fullmatch(text.strip()) else word(text)

    def all():
        found = {}
        for options in reversed(groups):
            new = {}
            for text, result in options:
                if new.setdefault(key(text), result) is not result:
                    new[key(text)] = NotImplemented  # Nobody can tell which one is meant.
            found.update(new)
        found.pop("", None)
        return found

    def find(value):
        nonlocal known
        # Nobody needs this without `repair=True`.
        known = all() if known is None else known
        return known.get(key(str(value)), NotImplemented)
    return find
