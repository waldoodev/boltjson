"""Breaks good JSON in the ways that language models and people break it.

Each function gets a document and a source of random numbers, and returns the broken text, or
None if this kind of damage is not possible with this document. The document itself is what a
repair should give back.
"""

import json
import re


class Token:
    """A part of a document as text, and what it is."""

    def __init__(self, kind, text, value=None):
        self.kind = kind  # "name", "text", "plain", "{", "}", "[", "]", ",", ":", "space"
        self.text = text
        self.value = value


def tokens(document, indent):
    """The document as a list of tokens, written like json.dumps does it."""
    found = []

    def add(kind, text, value=None):
        found.append(Token(kind, text, value))

    def line(depth):
        if indent:
            add("space", "\n" + " " * (indent * depth))

    def write(value, depth):
        if isinstance(value, dict):
            add("{", "{")
            for index, (name, inner) in enumerate(value.items()):
                if index:
                    add(",", ",")
                    if not indent:
                        add("space", " ")
                line(depth + 1)
                add("name", json.dumps(name, ensure_ascii=False), name)
                add(":", ":")
                add("space", " ")
                write(inner, depth + 1)
            if value:
                line(depth)
            add("}", "}")
        elif isinstance(value, list):
            add("[", "[")
            # Models put short lists of plain things in one line.
            is_short = all(not isinstance(inner, (dict, list)) for inner in value)
            is_short = is_short and len(json.dumps(value)) < 60
            for index, inner in enumerate(value):
                if index:
                    add(",", ",")
                    if not indent or is_short:
                        add("space", " ")
                if not is_short:
                    line(depth + 1)
                write(inner, depth + 1)
            if value and not is_short:
                line(depth)
            add("]", "]")
        elif isinstance(value, str):
            add("text", json.dumps(value, ensure_ascii=False), value)
        else:
            add("plain", json.dumps(value), value)

    write(document, 0)
    return found


def written(document, random):
    return tokens(document, random.choice([0, 2, 2, 4]))


def joined(parts):
    return "".join(part.text for part in parts)


def pick(parts, random, is_good):
    """A random one of the tokens that are good, as its number."""
    good = [index for index, part in enumerate(parts) if is_good(index, part)]
    return random.choice(good) if good else None


def without(kinds):
    """Damage by leaving out one token."""

    def damage(document, random):
        parts = written(document, random)
        index = pick(parts, random, lambda _, part: part.kind in kinds)
        if index is None:
            return None
        del parts[index]
        return joined(parts)

    return damage


def inner_quotes(document, random):
    """The quotes in one string have no backslashes."""
    parts = written(document, random)
    index = pick(parts, random, lambda _, part: part.kind == "text" and '\\"' in part.text)
    if index is None:
        return None
    parts[index].text = parts[index].text.replace('\\"', '"')
    return joined(parts)


def all_inner_quotes(document, random):
    """The same for all strings."""
    parts = written(document, random)
    if not any('\\"' in part.text for part in parts):
        return None
    for part in parts:
        part.text = part.text.replace('\\"', '"')
    return joined(parts)


def extra_commas(document, random):
    parts = written(document, random)
    text = ""
    for index, part in enumerate(parts):
        before = next((p for p in reversed(parts[:index]) if p.kind != "space"), None)
        if part.kind in "}]" and before and before.kind not in ("{", "["):
            space = len(text) - len(text.rstrip())
            text = text.rstrip() + "," + text[len(text) - space :]
        text += part.text
    return text


def python_style(document, random):
    """What `print(data)` shows in Python."""
    if random.random() < 0.5:
        return repr(document)
    import pprint

    return pprint.pformat(document, sort_dicts=False, width=random.choice([80, 100, 120]))


def javascript_style(document, random):
    """Names without quotes, and strings with single ones."""
    parts = written(document, random)
    for part in parts:
        if part.kind == "name" and re.fullmatch(r"[A-Za-z_$][\w$]*", part.value):
            part.text = part.value
        elif part.kind == "text":
            inner = part.text[1:-1].replace('\\"', '"').replace("'", "\\'")
            part.text = f"'{inner}'"
    return joined(parts)


def comments(document, random):
    parts = written(document, random)
    if not any("\n" in part.text for part in parts):
        parts = tokens(document, 2)
    words = ["required", "the user's choice", 'see "limits"', "in euros, with tax", "TODO: check"]
    mark = random.choice(["//", "#", "/*"])
    for part in parts:
        if part.kind == "space" and "\n" in part.text and random.random() < 0.3:
            end = " */" if mark == "/*" else ""
            part.text = f"  {mark} {random.choice(words)}{end}" + part.text
    return joined(parts)


def extra_bracket(document, random):
    parts = written(document, random)
    index = pick(parts, random, lambda _, part: part.kind in "}]")
    parts[index].text *= 2
    return joined(parts)


def wrong_bracket(document, random):
    parts = written(document, random)
    index = pick(parts, random, lambda _, part: part.kind in "}]")
    parts[index].text = "}" if parts[index].kind == "]" else "]"
    return joined(parts)


def missing_quote(place):
    def damage(document, random):
        parts = written(document, random)
        index = pick(parts, random, lambda _, part: part.kind == "text" and len(part.value) > 1)
        if index is None:
            return None
        text = parts[index].text
        parts[index].text = text[1:] if place == "start" else text[:-1]
        return joined(parts)

    return damage


def value_without_quotes(document, random):
    parts = written(document, random)

    def is_good(_, part):
        # Nobody could tell what was meant if it looks like something else.
        return part.kind == "text" and re.fullmatch(r"[^\W\d][^\"'\\,:{}\[\]#/]*[^\W_]", part.value)

    index = pick(parts, random, is_good)
    if index is None or parts[index].value.lower() in ("true", "false", "null", "none"):
        return None
    parts[index].text = parts[index].value
    return joined(parts)


def raw_line_ends(document, random):
    parts = written(document, random)
    if not any(part.kind == "text" and "\\n" in part.text for part in parts):
        return None
    for part in parts:
        if part.kind == "text":
            # The second backslash of `C:\\\\notes` does not belong to the n.
            part.text = re.sub(r"\\(.)", lambda m: "\n" if m[1] == "n" else m[0], part.text)
    return joined(parts)


def single_backslashes(document, random):
    """Paths, LaTeX and regular expressions with the backslashes that they have outside of JSON."""
    parts = written(document, random)
    if not any(part.kind == "text" and "\\\\" in part.text for part in parts):
        return None
    for part in parts:
        if part.kind == "text":
            part.text = part.text.replace("\\\\", "\\")
    return joined(parts)


def in_a_text(document, random):
    text = joined(written(document, random))
    before = random.choice(
        [
            "Sure! Here is the JSON you asked for:\n\n",
            "Here you go:\n",
            "Based on the text [1], I found this (see {notes}):\n\n",
            "The result is: ",
            "",
        ]
    )
    after = random.choice(
        [
            "\n\nLet me know if you need anything else!",
            "\n\nNote: \"null\" means that it was not in the text.",
            "\nI hope this helps :]",
            "",
        ]
    )
    style = random.choice(["block", "block", "unnamed block", "plain", "open block"])
    if style == "plain":
        return before + text + after
    if style == "open block":
        return before + "```json\n" + text
    name = "json" if style == "block" else ""
    return f"{before}```{name}\n{text}\n```{after}"


def json_in_string(document, random):
    """JSON in a string of a tool call, but without backslashes."""
    inner = json.dumps(document, ensure_ascii=False)
    outer = {"id": "call_7", "name": "save", "arguments": inner, "retry": False}
    text = json.dumps(outer, ensure_ascii=False, indent=random.choice([None, 2]))
    escaped = json.dumps(inner, ensure_ascii=False)
    if "\\" in inner:
        # Then there are two layers, and nobody writes both of them wrong in the same way.
        return None
    return text.replace(escaped, f'"{inner}"'), outer


def escaped(document, random):
    """The whole document with the backslashes that it would have in a string."""
    text = joined(written(document, random))
    return json.dumps(text, ensure_ascii=False)[1:-1]


def curly_quotes(document, random):
    parts = written(document, random)
    for part in parts:
        if part.kind in ("name", "text"):
            inner = part.text[1:-1]
            if "“" in inner or "”" in inner or '\\"' in inner:
                return None
            part.text = f"“{inner}”"
    return joined(parts)


def dots(document, random):
    """`...` after the last item of a list or an object, for the ones that were left out."""
    parts = written(document, random)

    def is_good(index, part):
        before = next((p for p in reversed(parts[:index]) if p.kind != "space"), None)
        return part.kind in "}]" and before and before.kind not in ("{", "[")

    index = pick(parts, random, is_good)
    if index is None:
        return None
    end = index - 1 if parts[index - 1].kind == "space" else index
    parts.insert(end, Token("dots", ", ..."))
    return joined(parts)


def cut(document, random):
    """The text ends too early. Returns the text up to there, and all results that are right:
    what was not complete can be there in part, be missing, or be empty."""
    parts = written(document, random)
    text = joined(parts)
    end = random.randrange(max(2, len(text) // 10), len(text))
    return text[:end], Cut(parts, end)


class Cut:
    """What can come out of a text that ends too early."""

    def __init__(self, parts, end):
        self.parts = []
        self.last = None
        at = 0
        for part in parts:
            if at + len(part.text) > end:
                self.last = Token(part.kind, part.text[: end - at], part.value)
                break
            self.parts.append(part)
            at += len(part.text)

    def results(self):
        """Every result that is fine, each only once."""
        options = [[]]
        last = self.last
        if last is not None and last.text:
            if last.kind == "text":
                options = [[Token("text", json.dumps(text, ensure_ascii=False))] for text in self.texts()]
                options.append([])
            elif last.kind == "plain":
                options = [[Token("plain", json.dumps(last.value))], []]
                try:
                    options.append([Token("plain", json.dumps(json.loads(last.text)))])
                except ValueError:
                    pass
                # `12.` can be 12, 12.0 or even a string.
                digits = last.text.rstrip(".-+eE")
                options += [[Token("plain", text)] for text in (digits, digits + ".0") if digits]
                options.append([Token("plain", json.dumps(last.text))])
            elif last.kind == "name":
                name = json.dumps(self.texts()[0], ensure_ascii=False)
                options = [[], [Token("name", name)]]
        results = []
        for option in options:
            for result in closed(self.parts + option):
                if result not in results:
                    results.append(result)
        return results

    def texts(self):
        """The part of the last string that is there. It can end in the middle of an escape."""
        inner = self.last.text[1:]
        for less in range(len(inner) + 1):
            try:
                text = json.loads('"' + inner[: len(inner) - less] + '"')
                break
            except ValueError:
                continue
        # Some tools take away the space at the end, or keep a backslash.
        return [text, text.rstrip(), inner, text + "\\"]


def closed(parts):
    """Closes what is open, in all ways that are fine for a member without a value."""
    parts = [part for part in parts if part.kind != "space"]
    while parts and parts[-1].kind == ",":
        parts = parts[:-1]
    texts = []
    if parts and parts[-1].kind in ("name", ":"):
        is_name = parts[-1].kind == "name"
        rest = parts[:-1] if is_name else parts[:-2]
        while rest and rest[-1].kind == ",":
            rest = rest[:-1]
        texts.append(joined(rest))
        for value in ["null", '""']:
            texts.append(joined(parts) + (":" if is_name else "") + value)
    else:
        texts.append(joined(parts))
    for text in texts:
        open_ones = []
        for part in parts:
            if part.kind in ("{", "["):
                open_ones.append("}" if part.kind == "{" else "]")
            elif part.kind in ("}", "]"):
                open_ones.pop()
        try:
            yield json.loads(text + "".join(reversed(open_ones)))
        except ValueError:
            pass


KINDS = {
    "text ends too early": cut,
    "text around it": in_a_text,
    "extra commas": extra_commas,
    "missing comma": without([","]),
    "missing colon": without([":"]),
    "quotes in one string": inner_quotes,
    "quotes in all strings": all_inner_quotes,
    "JSON in a string": json_in_string,
    "missing quote at the end": missing_quote("end"),
    "missing quote at the start": missing_quote("start"),
    "string without quotes": value_without_quotes,
    "missing closing bracket": without(["}", "]"]),
    "extra closing bracket": extra_bracket,
    "wrong closing bracket": wrong_bracket,
    "Python": python_style,
    "JavaScript": javascript_style,
    "comments": comments,
    "line ends in strings": raw_line_ends,
    "single backslashes": single_backslashes,
    "backslashes everywhere": escaped,
    "curly quotes": curly_quotes,
    "dots for the rest": dots,
}


def is_valid(text):
    """Some damage leaves a text that is JSON as well, and then there is nothing to repair."""
    try:
        json.loads(text)
    except ValueError:
        return False
    return True


def cases(documents, seed, rounds):
    """All broken texts: (kind, text, what is right). What is right is a list of results."""
    import random as library

    for kind, damage in KINDS.items():
        seen = set()
        for number, document in enumerate(documents):
            for index in range(rounds):
                random = library.Random(f"{seed} {kind} {number} {index}")
                broken = damage(document, random)
                if broken is None:
                    continue
                text, right = broken if isinstance(broken, tuple) else (broken, document)
                if text in seen or is_valid(text):
                    continue
                seen.add(text)
                yield kind, text, right.results() if isinstance(right, Cut) else [right]
