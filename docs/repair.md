# What gets repaired

`boltjson.loads(text, repair=True)` first reads the text like any other JSON. If that works, you get exactly that and nothing on this page matters. Only if the text is not valid, the repair looks at it.

It goes through the text and always knows which brackets are open. When something doesn't fit, it looks at what comes next and takes the explanation that keeps the most of your data. If there is more than one way to read the brackets, it tries them and takes the one with the fewest mistakes. In Rust, `boltjson::repair(text)` gives you the repaired text.

All examples in the tables are run by the tests.

## Words around the JSON

| The text | What you get |
|---|---|
| `Sure! Here it is: {"a": 1} Anything else?` | `{"a": 1}` |
| `<think>Maybe {"b": 2}?</think> {"a": 1}` | `{"a": 1}` |
| `As [1] says, the answer is {"a": 1}.` | `{"a": 1}` |
| `callback({"a": 1});` | `{"a": 1}` |
| `{"a": 1} {"a": 2}` | `[{"a": 1}, {"a": 2}]` |

If there is a code block, the JSON is taken from there. Its end can be missing. It can also be only a word or a number, if that has the block for itself. More than one document becomes a list of all of them, so JSON Lines work too.

## Answers that stop in the middle

| The text | What you get |
|---|---|
| `{"a": [1, 2, {"b": "some te` | `{"a": [1, 2, {"b": "some te"}]}` |
| `{"a": 1, "b":` | `{"a": 1}` |
| `{"a": 1, "some na` | `{"a": 1}` |
| `{"a": 1, "b": tr` | `{"a": 1, "b": true}` |

What has started is kept as far as it goes. A name without a value is left out, because nobody can know what was going to come. A line break at the very end, as files have it, doesn't become a part of the last value.

## Quotes

| The text | What you get |
|---|---|
| `{'a': 'it's fine'}` | `{"a": "it's fine"}` |
| `{"a": "she said "hi" to me"}` | `{"a": "she said \"hi\" to me"}` |
| `{a: 1, b: two words}` | `{"a": 1, "b": "two words"}` |
| `{"a": "no end, "b": 1}` | `{"a": "no end", "b": 1}` |
| `{a": "no start"}` | `{"a": "no start"}` |
| `{“a”: “b”}` | `{"a": "b"}` |
| `{"code": "{"x": 1}"}` | `{"code": "{\"x\": 1}"}` |

Line breaks and other control characters inside of a text are fine as well.

## Backslashes

In JSON, each backslash of a text needs a second one. Models often forget it in code, in LaTeX and in the paths of Windows.

| The text | What you get |
|---|---|
| `{"path": "C:\Users\me\new.txt"}` | `{"path": "C:\\Users\\me\\new.txt"}` |
| `{"code": "re.split('\s+', x)\nprint(x)"}` | `{"code": "re.split('\\s+', x)\nprint(x)"}` |
| `{"math": "\nu = \alpha\nand so on"}` | `{"math": "\\nu = \\alpha\nand so on"}` |
| `{"math": "\frac{1}{2}",}` | `{"math": "\\frac{1}{2}"}` |
| `{\"a\": \"b\"}` | `{"a": "b"}` |
| `{&quot;a&quot;: 1}` | `{"a": 1}` |

JSON has no `\s`, so that can only be a backslash and an `s`. But it does have `\n`, `\t`, `\r`, `\b` and `\f`. In the first row, `\n` is the start of a name, in the second one the end of a line, and in the third one both. To tell them apart, the repair looks at what is around them, and at the other backslashes in the same text. That can go wrong, and [here is how often it does](benchmarks.md#real-files).

Valid JSON is taken at its word: `{"path": "C:\temp"}` has a tab in it, as JSON says. There is one exception, because nobody writes that on purpose: if there are other words around the JSON, paths like this one and commands like `\frac` count as broken.

## Commas, colons and brackets

| The text | What you get |
|---|---|
| `[1, 2, 3,]` | `[1, 2, 3]` |
| `[1 2 3]` | `[1, 2, 3]` |
| `{"a": 1 "b": 2}` | `{"a": 1, "b": 2}` |
| `{"a" = 1; "b" = 2}` | `{"a": 1, "b": 2}` |
| `{"a": , "b": 2}` | `{"a": null, "b": 2}` |
| `{"a": [1, 2, "b": 3}` | `{"a": [1, 2], "b": 3}` |
| `[{"a": 1}, {"a": 2]` | `[{"a": 1}, {"a": 2}]` |
| `{"a": 1}}` | `{"a": 1}` |
| `{"a"：1，"b"：2}` | `{"a": 1, "b": 2}` |

If a bracket is missing and there is more than one place where it could go, the indentation of the lines decides.

## Words and numbers

| The text | What you get |
|---|---|
| `{"a": None, "b": True, "c": NaN, "d": undefined}` | `{"a": null, "b": true, "c": null, "d": null}` |
| `[.5, 5., +5, 1_000, 0x1F]` | `[0.5, 5.0, 5, 1000, 31]` |
| `{"zip": 00123, "date": 2026-12-23, "version": 1.2.3}` | `{"zip": "00123", "date": "2026-12-23", "version": "1.2.3"}` |
| `{"a": 1, /* why not */ "b": 2}` | `{"a": 1, "b": 2}` |
| `[1, 2, ...]` | `[1, 2]` |

What looks like a number but isn't one becomes a text, so no digit gets lost. Comments can also start with `//` or `#`.

## Python and others

| The text | What you get |
|---|---|
| `{'a': (1, 2), 'b': {3, 4}}` | `{"a": [1, 2], "b": [3, 4]}` |
| `{"_id": ObjectId("65f0"), "n": NumberLong(5)}` | `{"_id": "65f0", "n": 5}` |
| `{"a": "one" + "two"}` | `{"a": "onetwo"}` |

## What it doesn't do

- It doesn't make up values. A value that is missing in the middle is `null`.
- It knows nothing about what you asked the model for, unless you tell it with a [type](types.md#answers-of-language-models). Then it also puts numbers in quotes and the like right, and says if something is missing.
- A text without any JSON is a `JSONDecodeError`, not an empty result.
- Some texts can be read in two ways, above all if a quote is missing. It takes the more likely one, and that can be wrong. [How often that happens](benchmarks.md#broken-json) depends on the kind of damage.

## Finding out that something was broken

Try it without the repair first. That costs next to nothing, because the repair does the same.

```python
try:
    data = boltjson.loads(answer)
except boltjson.JSONDecodeError as error:
    print("the model has to try harder:", error)
    data = boltjson.loads(answer, repair=True)
```

## Limits

The time depends on the length of the text and on nothing else. There are tests with texts that are made to be slow, for example thousands of open brackets or quotes. More than 1,024 levels are an error, as they are without the repair.

`Stream(repair=True)` follows the same rules. As long as the text is valid, it goes on where it stopped. After the first mistake, each look at `value` repairs everything that has come until then, so many looks at a long broken answer take longer.
