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
| `NDArray[numpy.float32]` and other arrays of numpy | a list of numbers, or lists of such lists. [More about that](#arrays-of-numpy) |
| `Enum`, `Literal` | one of the values |
| `Cat \| Dog`, `int \| None` | one of them |
| `Any` | anything |

Generic classes, `NewType`, `Self` and `type Name = ...` work too. A name in quotes, like the one in `"list[User]"`, can also be a class in the function that calls `loads`. In `Annotated`, everything is ignored that isn't for Pydantic.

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

An object that says `cat` is a `Cat` then, or an error. In `Cat | Dog | dict[str, Any]`, the dict is for all the kinds that you don't know yet.

Without such a member, it takes the class that knows the most of the object's members, out of those that the object fits. What's inside of the members counts too:

```python
>>> from typing import Generic, TypeVar
>>> T = TypeVar("T")

>>> @dataclass
... class Admin:
...     id: int
...     name: str
...     rights: list[str]

>>> @dataclass
... class Page(Generic[T]):
...     items: list[T]

>>> boltjson.loads('{"items": [{"id": 1, "name": "Ann", "rights": ["all"]}]}', type=Page[User] | Page[Admin])
Page(items=[Admin(id=1, name='Ann', rights=['all'])])

```

If that isn't enough to know it:

- Some values only turn out to be wrong when they are read: a day that doesn't exist, or something that your `__post_init__` refuses. Then the next class gets its turn, and that can also mean another class for the objects around it. So `__post_init__` can run for an object that you never get to see.
- If two classes know equally much, it takes the one with fewer other members, and then the one whose types take less: a `date` before a `str`. If even that is the same, it's the first one.
- `Any` and `dict` take everything, so they never win just because there's a lot in them. In `User | dict[str, int]`, the dict is for the objects that `User` knows nothing of, or that don't fit it.
- Other than that, the order in the type makes no difference, unless one of the classes is a model of Pydantic. Then Pydantic's rules count.
- If there are more than a hundred objects inside of each other, and each of them only turns out to be something else at its end, then trying everything takes too long. You get an error that says so.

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

If you have written the `__init__` of a class yourself, its parameters are what counts, not the fields of the class. Each of them needs a type.

A class is looked at once, when you use it for the first time. If you put another `__init__` into it later, boltjson doesn't notice.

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

That's exactly what Pydantic's `model_validate_json` makes of the same text, with its conversions, validators, aliases and defaults. The reason to do it here is the time: with [the models in my tests](benchmarks.md#python-your-own-classes) it takes <!-- models-pydantic -->1.4 to 4.1<!-- /models-pydantic --> times less, from Pydantic 2.13 on. If an object can be for one of many models, like the tools of an agent, the difference is a lot larger, because Pydantic tries all of them. For most models, boltjson knows what Pydantic would do with a value that is just as it should be. So it only asks Pydantic about the others, and lets it make the object in the end.

Some models are more than that, and Pydantic reads them itself: those with a `model_validator` in the mode `before` or `wrap`, with a function that wants to see `info`, with an `__init__` of their own, or with an `AliasPath`. If your Pydantic is older than 2.13, it reads all models itself. You get the same result, but it isn't faster than Pydantic alone, but a little slower.

What's different from Pydantic:

- `NaN`, `Infinity` and `1e400` are errors.
- The error is the `ValidationError` of boltjson with the path, and the one of Pydantic is its `__cause__`. In a list of models, it's only about the first one that is wrong, and in a union, it's about the model that comes closest.
- A `TypeError` or a `ZeroDivisionError` in one of your validators becomes a `ValidationError` as well.
- If something doesn't fit, Pydantic reads it again to say what's wrong. So your validators can run twice.
- In a union of models, Pydantic tries all of them, and calls their validators. Here, a member like `kind: Literal["cat"]` is enough to know which one it is, unless Pydantic reads the models itself.
- In a dataclass or a `TypedDict` that isn't inside of a model, Pydantic only reads the members that are written for it, one by one. So a validator that takes `info` can't see the other members there: `info.data` is `None`.
- Around the models, the rules of this page count: for `list[Item | int]`, `"5"` is an error.

Limits also work without a model, for example `Annotated[int, Field(ge=1, le=5)]` in a dataclass. Such a value is read by Pydantic's rules, so you need to have Pydantic, and there `"4"` is fine for an `int`.

## Arrays of numpy

```python
from dataclasses import dataclass

import boltjson
import numpy
from numpy.typing import NDArray

@dataclass
class Embedding:
    index: int
    embedding: NDArray[numpy.float32]

first = boltjson.loads('{"index": 0, "embedding": [0.25, -1.5]}', type=Embedding)
# Embedding(index=0, embedding=array([ 0.25, -1.5 ], dtype=float32))
```

The numbers go right into the array, and Python never sees them one by one. That's why it takes much less time than making a list first and an array of that.

- It works for floats up to 64 bits, whole numbers with and without a sign, and `bool`. With `numpy.ndarray` alone, numpy decides which one it is.
- Lists of lists become an array with more dimensions. All lists of a level need the same length, otherwise it's an error.
- A whole number that doesn't fit is an error, like 300 for `uint8`, and so is 1.5 for any of them. Floats are rounded to what the array can hold, but a number that's too large for it is an error too.
- `numpy.ndarray[tuple[int, int], numpy.dtype[numpy.float32]]` only takes arrays with two dimensions.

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
| `{"stars": 4, "mood": "bad", "tags": []}` | `list[Review]` | `[Review(4, "bad", [])]` |
| `{"Stars": 4, "mood": "bad", "tags": null}` | `Review` | `Review(4, "bad", [])` |
| `{"review": {"stars": 4, "mood": "bad", "tags": []}}` | `Review` | `Review(4, "bad", [])` |
| `Good.` | `Literal["good", "bad"]` | `'good'` |

A member that is `null` although it can't be gets its default, if it has one. A member that can be `None` can also be missing.

An object around yours, like `{"review": {...}}`, is taken off. In `Review | dict[str, int]`, `review` could also be a name in the `dict`. So there it's only taken off if the `dict` can't hold what is in it and `Review` knows something in there.

If an object has a `user_id` and a `userId`, the one that's written like yours counts.

In a union, an object that already fits one of the classes stays that, as long as nothing in it gets lost. Otherwise, the class that knows the most members wins here too, even if a value has to be changed for it. If several know equally much, it's the one that needs the fewest changes. A `dict` in the union can win there as well, because it keeps everything as it is.

It never leaves out a part of a value to make it fit. `5.5` is no `int`, `"about 5"` isn't one either, `"C"` doesn't become `"C++"`, and `"3.1"` isn't `"3.10"`. Then you get the `ValidationError`, and its message is good enough to send it back to the model.

With a model of Pydantic, names and values are put right in the same way, and Pydantic still has the last word. In a union, it's asked about each of the models, so your validators can run several times. And for models that can be inside of each other many times, like a filter with `and` and `or`, Pydantic needs twice as long for every level. If you say which member tells them apart, with `Field(discriminator="op")`, it doesn't.

```python
>>> from pydantic import BaseModel, Field

>>> class Item(BaseModel):
...     name: str
...     price: float = Field(gt=0)
...     made: date | None = None

>>> boltjson.loads("Here it is: {name: 'lamp', Price: '9.50 ', made: 'December 24, 2026'}", type=Item, repair=True)
Item(name='lamp', price=9.5, made=datetime.date(2026, 12, 24))

```

There are three exceptions:

- In a model with a `model_validator` in the mode `before` or `wrap`, names and values stay as they are, because your function may be waiting for exactly these. What's in such a model also doesn't help to choose between `Page[One]` and `Page[Two]`, with or without `repair=True`.
- `list[One] | list[Two]` in a model is left to Pydantic, and so are two kinds of dicts. `list[One | Two]` isn't, so that's better.
- With `extra="allow"`, a model keeps the members that it doesn't know as they are, even if its `__pydantic_extra__` says more about them.

## What it doesn't do

- It has no limits or patterns of its own, like "from 1 to 5". Write that into `__post_init__`, or take Pydantic for it.
- If a name is there twice in an object, the last value counts. Except for models of Pydantic, the others have to fit as well.
- Members can't have another name in JSON than in your class, unless it's a model of Pydantic with an alias. Only `repair=True` finds `createdAt` for `created_at`.
- `bytes` and `timedelta` aren't there yet, and neither is a `TypedDict` with `extra_items`, unless they are in a model of Pydantic. The error says which member has a type that can't be read.
- `Stream` knows no types.
