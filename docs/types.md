# Reading into your classes

`boltjson.loads(text, type=User)` gives you a `User` instead of a dict. There is no base class and no decorator of mine for that. It works with dataclasses, `TypedDict`, `NamedTuple`, [the models of Pydantic](#pydantic) and the classes of attrs, and with lists, dicts and unions of all these.

```python
>>> import boltjson
>>> from dataclasses import dataclass, field
>>> from datetime import date
>>> from typing import Literal

>>> @dataclass
... class User:
...     id: int
...     name: str
...     born: date | None = None
...     friends: "list[User]" = field(default_factory=list)

>>> ann = boltjson.loads('{"id": 1, "name": "Ann", "friends": [{"id": 2, "name": "Bo", "born": "1994-05-17"}]}', type=User)
>>> ann.friends
[User(id=2, name='Bo', born=datetime.date(1994, 5, 17), friends=[])]

>>> boltjson.loads("[[1, 2], [3]]", type=list[tuple[float, ...]])
[(1.0, 2.0), (3.0,)]

>>> boltjson.loads('{"id": 1, "name": "Ann", "friends": [{"id": "2", "name": "Bo"}]}', type=User)
Traceback (most recent call last):
    ...
boltjson.ValidationError: friends[0].id should be an int, but this is "2": line 1 column 45 (char 44)

```

The error also has the way there for your program, `error.path` is `("friends", 0, "id")`. A `ValidationError` is a `JSONDecodeError` too, so you can catch both at once. If the text isn't JSON at all, you get the same error as without a type.

## Which types

| Type | What it is in JSON |
|---|---|
| `int`, `float`, `str`, `bool`, `None` | what you'd think |
| `list[T]`, `set[T]`, `frozenset[T]`, `tuple[T, ...]`, `deque[T]`, `Sequence[T]` and the like | a list |
| `tuple[int, str]` | a list of exactly these two |
| `dict[str, T]`, `Mapping[str, T]`, `OrderedDict[str, T]` | an object. In `dict[int, T]`, the names have to be numbers, and dates, enums and so on work as well |
| dataclasses, `TypedDict`, `NamedTuple`, classes of attrs, other classes with type hints in their `__init__` | an object. For a `NamedTuple`, it can also be a list |
| models of Pydantic, and everything else that Pydantic has its own rules for, like `HttpUrl` | what Pydantic says |
| `datetime`, `date`, `time`, `UUID` | a text, written like `dumps` does it |
| `Decimal` | a number, with all of its digits, or a text with a number in it |
| `Enum`, `Literal` | one of the values |
| `Cat \| Dog`, `int \| None` | one of them |
| `Any` | anything |

Generic classes, `NewType`, `Self` and `type Name = ...` work too. In `Annotated`, everything is ignored that isn't for Pydantic.

`5` is fine for a `float` and becomes `5.0`. Other than that, nothing is converted: `5.0` is no `int`, `1` is no `bool` and `"5"` is no number. Members that your class doesn't have are left out, but they still have to be valid JSON.

## One of several classes

For `Cat | Dog`, it looks at the object before it makes anything. It's best if there is a member that says what it is:

```python
>>> @dataclass
... class Cat:
...     kind: Literal["cat"]
...     lives: int

>>> @dataclass
... class Dog:
...     kind: Literal["dog"]
...     age: int

>>> boltjson.loads('[{"kind": "dog", "age": 3}, {"kind": "cat", "lives": 9}]', type=list[Cat | Dog])
[Dog(kind='dog', age=3), Cat(kind='cat', lives=9)]

```

Without one, it takes a class that the object fits, and if there are several, the one that knows the most of its members. Their order in the type makes no difference.

## Your own code

`__init__` and `__post_init__` run as always, so that is the place for your own rules:

```python
>>> @dataclass
... class Rating:
...     stars: int
...     def __post_init__(self):
...         if not 1 <= self.stars <= 5:
...             raise ValueError(f"{self.stars} stars? There are 1 to 5")

>>> boltjson.loads('{"book": {"stars": 5}, "film": {"stars": 7}}', type=dict[str, Rating])
Traceback (most recent call last):
    ...
boltjson.ValidationError: film: 7 stars? There are 1 to 5: line 1 column 32 (char 31)

```

Your error is the `__cause__` of this one. That goes for a `ValueError`, a `TypeError` and an `ArithmeticError`, because these are about the value. All others arrive as they are.

## Pydantic

If you have models of Pydantic, 2.10 or newer, you can keep them:

```python
>>> from pydantic import BaseModel, Field

>>> class Item(BaseModel):
...     name: str
...     price: float = Field(gt=0)
...     made: date | None = None

>>> boltjson.loads('[{"name": "lamp", "price": "9.50", "made": "2026-12-24"}]', type=list[Item])
[Item(name='lamp', price=9.5, made=datetime.date(2026, 12, 24))]

```

That's exactly what Pydantic's `model_validate_json` makes of the same text, with its conversions, validators, aliases and defaults. The reason to do it here is the time: with [the models in my tests](benchmarks.md#python-your-own-classes) it takes 1.4 to 4.3 times less. For most models, boltjson knows what Pydantic would do with a value that is just as it should be. So it only asks Pydantic about the others, and lets it make the object in the end.

Some models are more than that, and Pydantic reads them itself: those with a `model_validator` in the mode `before` or `wrap`, with a function that wants to see `info`, with an `__init__` of their own, or with an `AliasPath`. You get the same result, but it isn't faster than Pydantic alone, more like 5 % slower.

What's different from Pydantic:

- `NaN`, `Infinity` and `1e400` are errors.
- The error is the `ValidationError` of boltjson with the path, and the one of Pydantic is its `__cause__`. In a list of models, it's only about the first one that is wrong.
- A `TypeError` or a `ZeroDivisionError` in one of your validators becomes a `ValidationError` as well.
- If something doesn't fit, Pydantic reads it again to say what's wrong. So your validators can run twice.
- In a union of models, Pydantic tries all of them, and calls their validators. Here, a member like `kind: Literal["cat"]` is enough to know which one it is.
- Around the models, the rules of this page count: for `list[Item | int]`, `"5"` is an error.

Limits also work without a model, for example `Annotated[int, Field(ge=1, le=5)]` in a dataclass. Such a value is read by Pydantic's rules, so you need to have Pydantic, and there `"4"` is fine for an `int`.

## Answers of language models

If you ask a model for JSON, the JSON often is fine, and still `stars` is `"4"` instead of `4`, one tag is not in a list, and `would_buy_again` is called `wouldBuyAgain`. With a type and `repair=True`, that's no problem:

````python
>>> @dataclass
... class Review:
...     stars: int
...     mood: Literal["good", "bad"]
...     tags: list[str]
...     would_buy_again: bool | None = None

>>> answer = '''Sure! Here is the review:
... ```json
... {"stars": "4", "mood": "Good", "tags": "cheap", "wouldBuyAgain": "yes",}
... '''
>>> boltjson.loads(answer, type=Review, repair=True)
Review(stars=4, mood='good', tags=['cheap'], would_buy_again=True)

````

A value that fits stays as it is. Only if something doesn't fit, or if a name is nearly one of yours, it's allowed to do this:

| The text | The type | What you get |
|---|---|---|
| `"5"` | `int` | `5` |
| `5.0` | `int` | `5` |
| `" 3.14 "` | `float` | `3.14` |
| `12345` | `str` | `'12345'` |
| `"yes"` | `bool` | `True` |
| `0` | `bool` | `False` |
| `"N/A"` | `int \| None` | `None` |
| `"Good"` | `Literal["good", "bad"]` | `'good'` |
| `"2 stars"` | `Literal["2-stars", "3-stars"]` | `'2-stars'` |
| `"December 24, 2026"` | `date` | `date(2026, 12, 24)` |
| `"cheap"` | `list[str]` | `['cheap']` |
| `["cheap"]` | `str` | `'cheap'` |
| `null` | `list[str]` | `[]` |
| `"[1, 2]"` | `list[int]` | `[1, 2]` |
| `{"numbers": [1, 2]}` | `list[int]` | `[1, 2]` |
| `{"Stars": 4, "mood": "bad", "tags": null}` | `Review` | `Review(4, "bad", [])` |
| `{"review": {"stars": 4, "mood": "bad", "tags": []}}` | `Review` | `Review(4, "bad", [])` |
| `Good.` | `Literal["good", "bad"]` | `'good'` |

A member that is `null` although it can't be gets its default, if it has one. A member that can be `None` can also be missing.

It never leaves out a part of a value to make it fit. `5.5` is no `int` and `"about 5"` isn't one either. Then you get the `ValidationError`, and its message is good enough to send it back to the model.

With a model of Pydantic, names and values are put right in the same way, and Pydantic still has the last word:

```python
>>> from pydantic import BaseModel, Field

>>> class Item(BaseModel):
...     name: str
...     price: float = Field(gt=0)
...     made: date | None = None

>>> boltjson.loads("Here it is: {name: 'lamp', Price: '9.50 ', made: 'December 24, 2026'}", type=Item, repair=True)
Item(name='lamp', price=9.5, made=datetime.date(2026, 12, 24))

```

There is one exception: in a model with a `model_validator` in the mode `before` or `wrap`, names and values stay as they are, because your function may be waiting for exactly these.

## What it doesn't do

- It has no limits or patterns of its own, like "from 1 to 5". Write that into `__post_init__`, or take Pydantic for it.
- Members can't have another name in JSON than in your class, unless it's a model of Pydantic with an alias. Only `repair=True` finds `createdAt` for `created_at`.
- `bytes` and `timedelta` aren't there yet, unless they are in a model of Pydantic. The error says which member has a type that can't be read.
- `Stream` knows no types.
