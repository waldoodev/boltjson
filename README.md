<h1 align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/logo-dark.svg">
  <img src="docs/logo-light.svg" alt="boltjson" width="420">
</picture>
</h1>

<p align="center">
  <b>JSON for Python that is faster than orjson and can read what AI models write.</b><br>
  Same functions as orjson. Repairs broken JSON, reads answers while they are still coming in, and fills your dataclasses and Pydantic models. Written in Rust.
</p>

<p align="center">
  <a href="https://github.com/waldoodev/boltjson/actions/workflows/ci.yml"><img src="https://github.com/waldoodev/boltjson/actions/workflows/ci.yml/badge.svg" alt="tests"></a>
  <img src="https://img.shields.io/badge/Python-3.10%20to%203.15%2C%20also%20without%20the%20GIL-2f81f7" alt="Python 3.10 to 3.15, also without the GIL">
  <img src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-3fb950" alt="MIT or Apache-2.0 license">
</p>

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/python-dark.svg">
  <img src="docs/python-light.svg" alt="A race: six Python libraries read and write the same file. boltjson is done first both times." width="640">
</picture>
</p>

I wanted one JSON library that does three things: be the fastest one, never be the reason that a program dies, and read what language models really send back. So far that took orjson, something like json_repair, and something else again for streaming. This is all of it in one.

```sh
pip install boltjson
```

````python
>>> import boltjson

>>> boltjson.loads(b'{"name": "Ann", "tags": ["a", "b"], "score": 0.5}')
{'name': 'Ann', 'tags': ['a', 'b'], 'score': 0.5}
>>> boltjson.dumps({"name": "Ann", "tags": ["a", "b"], "score": 0.5})
b'{"name":"Ann","tags":["a","b"],"score":0.5}'

>>> answer = '''Sure, here is the JSON you asked for:
... ```json
... {"name": "Ann", "tags": ["a", "b",], "note": "she said "hi" to me", 'score': .5
... '''
>>> boltjson.loads(answer, repair=True)
{'name': 'Ann', 'tags': ['a', 'b'], 'note': 'she said "hi" to me', 'score': 0.5}

>>> stream = boltjson.Stream(repair=True)
>>> for piece in ['```json\n{"city": "Par', 'is", "temp', 'erature": 2', '1.5, "wind": tr']:
...     stream.feed(piece)
...     print(stream.value)
{'city': 'Par'}
{'city': 'Paris'}
{'city': 'Paris', 'temperature': 2}
{'city': 'Paris', 'temperature': 21.5, 'wind': True}

````

## What you get

- **The functions of orjson.** `loads` and `dumps` have the same arguments, options and results, so in most programs you only change the import. orjson's own tests run against it: <!-- suite -->1,620 of 1,633<!-- /suite --> pass, and [the rest are listed](docs/benchmarks.md#orjsons-own-tests) with the reason.
- **Repair.** `loads(text, repair=True)` reads JSON with text around it, missing brackets and quotes, comments, trailing commas or a missing end. `loads_info` also tells you if the end was missing. [All the rules](docs/repair.md).
- **Your own classes.** `loads(text, type=User)` gives you dataclasses, `TypedDict`, attrs or models of Pydantic instead of dicts. [More about that](docs/types.md).
- **Streaming.** `Stream` reads an answer while it is still being written, and goes on where it stopped instead of starting over.
- **Errors that help:** `there is nothing after this comma: line 1 column 9 (char 8)`.
- **Python 3.10 to 3.15,** also [without the global lock](docs/benchmarks.md#python-without-the-global-lock), and [a crate for Rust](#the-engine-for-rust).

> **This is early.** I built it on Windows with an Intel processor. On Linux, macOS and ARM processors, it's tested and measured on GitHub's computers. No big program runs on it so far, so try it on a copy of your data before you trust it with real work.

## How fast it is

I measured it on <!-- measured -->twelve<!-- /measured --> computers, with processors from Intel, AMD, ARM and Apple. boltjson reads twitter.json <!-- reading -->1.2 to 1.8<!-- /reading --> times as fast as orjson, and writes it <!-- writing -->1.4 to 2.5<!-- /writing --> times as fast there. These are the times for one whole document on an i5-13600KF with Python 3.12, in microseconds. Less is better.

Reading:

<!-- loads -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **509** | 607 | 709 | 926 | 1,153 | 2,716 |
| citm_catalog.json, 1.7 MB | **1,073** | 1,282 | 1,930 | 2,457 | 2,537 | 6,004 |
| github_events.json, 65 KB | **38.3** | 42.4 | 41.0 | 50.7 | 59.8 | 156.7 |
| twitter.json without spaces, 467 KB | **506** | 598 | 662 | 855 | 996 | 2,258 |
| canada.json, 2.3 MB | **2,596** | 3,510 | 4,588 | 5,067 | 6,052 | 24,843 |
| embeddings, 2.0 MB | **1,517** | 3,204 | 3,289 | 3,757 | 4,213 | 13,582 |
<!-- /loads -->

Writing:

<!-- dumps -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 632 KB | **72.0** | 172.0 | 100.2 | 180.8 | 225.4 | 2,239.6 |
| citm_catalog.json, 1.7 MB | **197** | 275 | 250 | 337 | 374 | 3,259 |
| github_events.json, 65 KB | **7.13** | 13.50 | 10.66 | 16.06 | 24.32 | 183.10 |
| twitter.json without spaces, 467 KB | **71.5** | 171.5 | 106.0 | 180.8 | 231.6 | 2,288.2 |
| canada.json, 2.3 MB | **1,177** | 3,118 | 1,917 | 1,849 | 3,634 | 33,527 |
| embeddings, 2.0 MB | **1,047** | 2,929 | 1,982 | 3,775 | 6,445 | 30,795 |
<!-- /dumps -->

It isn't the fastest one everywhere. On some of the other computers, ssrjson or fastsimdjson is faster with github_events.json or citm_catalog.json, by up to <!-- ahead by -->11 %<!-- /ahead by -->. For a single number or a text of a few bytes, ssrjson and msgspec need some nanoseconds less. [Here is the whole list](docs/benchmarks.md#where-others-are-ahead), together with all other numbers, how they were measured, and how to [run it yourself](docs/benchmarks.md#do-it-again).

## Broken JSON

I damaged 3,623 texts on purpose, in ways language models and people damage JSON. How often does the original data come back?

<!-- repair -->
| | boltjson | json_repair | jsonrepair |
|---|--:|--:|--:|
| The original data comes back | **99.0 %** | 79.1 % | 67.5 % |
| Time for one text | **6.1 µs** | 87.2 µs | 14.5 µs |
<!-- /repair -->

The script that breaks them is mine as well, so I only used documents for this that I hadn't seen while writing the rules. [More about how I did it](docs/benchmarks.md#broken-json), also with real files.

Valid JSON always comes back unchanged. You can [try it in your browser](https://waldoodev.github.io/boltjson/) with your own text, or in a terminal:

```sh
boltjson --repair answer.txt
```

If your model breaks JSON in a way that boltjson gets wrong, I'd like to see it.

## Into your own classes

If you know what the answer should look like, say so. Then you get an object of your class, or an error that says what doesn't fit:

````python
>>> import boltjson
>>> from dataclasses import dataclass
>>> from typing import Literal

>>> @dataclass
... class Review:
...     stars: int
...     mood: Literal["good", "bad"]
...     tags: list[str]
...     would_buy_again: bool | None = None

>>> boltjson.loads('{"stars": 4, "mood": "good", "tags": []}', type=Review)
Review(stars=4, mood='good', tags=[], would_buy_again=None)

>>> boltjson.loads('[{"stars": 4, "mood": "good", "tags": ["cheap", 5]}]', type=list[Review])
Traceback (most recent call last):
    ...
boltjson.ValidationError: [0].tags[1] should be a str, but this is 5: line 1 column 49 (char 48)

>>> answer = '''Sure! Here is the review:
... ```json
... {"stars": "4", "mood": "Good", "tags": "cheap", "wouldBuyAgain": "yes",}
... '''
>>> boltjson.loads(answer, type=Review, repair=True)
Review(stars=4, mood='good', tags=['cheap'], would_buy_again=True)

````

For a model of Pydantic, the result is the same as with its own `model_validate_json`, only that it takes <!-- models-pydantic -->1.4 to 4.1<!-- /models-pydantic --> times less if you have Pydantic 2.13 or newer. A call of one of 12 tools takes <!-- tools -->1.08 instead of 16.94<!-- /tools --> µs, because boltjson looks first which one it is. If you tell Pydantic which member to look at, with `discriminator`, it needs <!-- tagged -->0.89<!-- /tagged --> µs.

Embeddings can go right into an array of numpy, with `NDArray[numpy.float32]` as the type. That's <!-- arrays-orjson -->9 to 17<!-- /arrays-orjson --> times as fast as orjson and `numpy.array`.

## Answers that are still coming in

The usual way to show an answer while the model is still writing it is to read all of the text again for each piece. For long answers, that work grows with the square of the length. `Stream` goes on where it stopped. For an answer with 140,000 characters, looking at every piece takes <!-- stream-long -->4.9 ms instead of 3.5 s with jiter and 419 s with json_repair<!-- /stream-long -->.

While a list is growing, everything but its last item is complete. Show each item once the next one starts, then show what is left when the stream closes.

```python
stream, done = boltjson.Stream(), 0
for piece in answer:
    stream.feed(piece)
    items = (stream.value or {}).get("items", [])
    for item in items[done:-1]:
        show(item)
    done = max(done, len(items) - 1)
result = stream.close()      # the same as loads(the whole text)
for item in result.get("items", [])[done:]:
    show(item)
```

`Stream(repair=True)` can keep reading past extra commas. It can also repair the start of an answer once and then follow a growing list. When a mistake needs more context, each look at `value` can still read the entire answer so far. For long answers with ambiguous text, check `value` less often.

## What safe means here

- Reading, repairing and streaming have no `unsafe` code of mine, and the compiler enforces that. The libraries underneath do have some: PyO3, fearless_simd, simdutf8, and in Rust also bumpalo.
- Writing has one part with `unsafe` code: it reads Python's own objects and the arrays of numpy right from memory. It only reads, and it never sees text from outside. With the environment variable `BOLTJSON_SAFE=1`, it asks Python for everything instead. Writing takes about twice as long for most documents then, which is [still as fast as orjson, or faster](docs/benchmarks.md#with-the-unsafe-part-switched-off).
- A fuzzer put about 150 million random inputs through this version on my PC, without a crash or a wrong result, and the checks on GitHub go on with that.
- If there is not enough memory, you get a `MemoryError`. Nesting is limited to 1,024 levels.

[Where the unsafe code is, and what it relies on](docs/how-it-works.md#where-the-unsafe-code-is). I also tried [values that end the whole process](docs/benchmarks.md#values-that-end-the-process) in orjson.

## The engine, for Rust

The part without Python is a crate of its own, `cargo add boltjson`. It reads into your structs and writes them, and the derive macros understand the usual `#[serde(...)]` attributes.

```rust
use boltjson::{FromJson, ToJson};

#[derive(FromJson, ToJson)]
struct User {
    id: u64,
    name: String,
    #[serde(default)]
    tags: Vec<String>,
}

fn main() -> boltjson::Result<()> {
    let user: User = boltjson::from_str(r#"{"id": 1, "name": "Ann"}"#)?;
    assert_eq!(boltjson::to_string(&user), r#"{"id":1,"name":"Ann","tags":[]}"#);
    Ok(())
}
```

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/engine-dark.svg">
  <img src="docs/engine-light.svg" alt="Bars with gigabytes per second for reading and writing twitter.json into structs. boltjson has the longest ones." width="640">
</picture>
</p>

simdjson is just as fast if each document is written into new memory, and simdjson and Glaze read very small documents with short texts faster. [All numbers](docs/benchmarks.md#the-engine-rust-against-c). Not there yet: `flatten`, `with`, `from`/`into`, a `Value` type, and writing to a stream. If you use one of these, the compiler says so.

## Why not just use...

| | Good for | What it leaves out |
|---|---|---|
| `json` | It is always there | Speed |
| orjson | Known by everybody, runs in big programs for years | No repair, no streaming, no version for Python without the lock, and see the table above |
| msgspec | Reading into its own classes, which are faster to make than dataclasses, and MessagePack | No repair, no streaming, no union of two dataclasses |
| Pydantic | Checking data by your own rules | No repair, and reading JSON takes longer, see above. boltjson can read into its models |
| ssrjson | Very fast writing, reading into dataclasses | No repair, no streaming, no dates, no UUIDs, no `default`, no sorting; Python 3.11 and up |
| fastsimdjson | Very fast reading, also into dataclasses, many documents at once, or only a part of one | No repair, no streaming; dates, UUIDs and dataclasses need a `default` function when you write them |
| jiter, partial-json-parser | JSON that isn't complete yet | They read it from the start each time |
| json_repair, jsonrepair | Broken JSON | They are slower, and they read an unfinished answer from the start each time |

If you want to switch, [this is what's different](docs/switching.md).

## More

- [docs/benchmarks.md](docs/benchmarks.md): all numbers
- [docs/repair.md](docs/repair.md): what gets repaired, and how it decides
- [docs/types.md](docs/types.md): reading into your own classes
- [docs/switching.md](docs/switching.md): coming from orjson, `json` or json_repair
- [docs/how-it-works.md](docs/how-it-works.md): why it is fast, and a map of the code
- [CONTRIBUTING.md](CONTRIBUTING.md): how to build and test it
- [CHANGELOG.md](CHANGELOG.md): what has changed

There are wheels for Windows, Linux and macOS on Intel and ARM processors. With anything else, pip builds it, and for that you need [Rust](https://rustup.rs).

Next, I want to give `Stream` a type, allow other names in JSON for the members of a dataclass, and add what is missing in Rust. Bug reports are welcome. If you find a document that crashes it or comes out wrong, that's the one I want to hear about first.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you like better.
