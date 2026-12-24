# Reading into your classes

`boltjson.loads(text, type=User)` gives you a `User` instead of a dict. There is no base class and no decorator of mine for that. It works with dataclasses, `TypedDict`, `NamedTuple` and with everything else that you write in type hints anyway.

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
| dataclasses, `TypedDict`, `NamedTuple`, classes with type hints in their `__init__` | an object. For a `NamedTuple`, it can also be a list |
| `datetime`, `date`, `time`, `UUID` | a text, written like `dumps` does it |
| `Decimal` | a number, with all of its digits, or a text with a number in it |
| `Enum`, `Literal` | one of the values |
| `Cat \| Dog`, `int \| None` | one of them |
| `Any` | anything |

Generic classes, `Annotated`, `NewType`, `Self` and `type Name = ...` work too.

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

Without one, it takes the class that has all it needs and that knows the most members of the object. Their order in the type makes no difference.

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

First, it reads the text as if you hadn't said `repair=True`. If that works, you get exactly that. Only if something doesn't fit, it's allowed to do this:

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

## What it doesn't do

- There is nothing like "from 1 to 5" or a pattern for texts in the types. Write that into `__post_init__`. If you need a lot of it, [Pydantic](https://docs.pydantic.dev) is made for that.
- Members can't have another name in JSON than in your class. Only `repair=True` finds `createdAt` for `created_at`.
- `bytes`, `timedelta` and the classes of attrs aren't there yet. The error says which member has a type that can't be read.
- `Stream` knows no types.
