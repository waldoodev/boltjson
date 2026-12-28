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

- `loads` and `dumps` with the arguments, options and results of orjson, so in most programs you only change the import. orjson's own tests run against it: <!-- suite -->1,620 of 1,633<!-- /suite --> pass, and [the rest are listed](docs/benchmarks.md#orjsons-own-tests) with the reason.
- `loads(text, repair=True)` for JSON that is not quite JSON: text around it, code fences, missing brackets and quotes, single quotes, comments, trailing commas, `None` and `True`, answers that were cut off. Valid JSON always comes back unchanged.
- `loads(text, type=User)` for objects of your own classes instead of dicts: dataclasses, `TypedDict`, models of Pydantic and more. With `repair=True`, `"4"` becomes the `4` that your class wants. [More about that](#into-your-own-classes).
- `Stream` for answers that are still being written. Feed it the pieces as they come, and `value` always has everything so far as normal Python objects. It goes on where it stopped instead of starting over.
- Errors that say what is wrong and where: `there is nothing after this comma: line 1 column 9 (char 8)`.
- The same engine as a Rust crate that fills your structs, faster than serde_json and mostly faster than simdjson. [More about that](#the-engine-for-rust).
- `dumps` also writes dataclasses, dates, UUIDs, enums and numpy arrays, without a function of yours for them. [In my tests](docs/benchmarks.md#python-other-types) none of the other libraries was faster with these.
- Python 3.10 to 3.15, and also [the versions without the global lock](docs/benchmarks.md#python-without-the-global-lock).

> **This is early.** I built it on Windows with an Intel processor. On Linux, macOS and ARM processors, it's tested and measured on GitHub's computers. No big program runs on it so far, so try it on a copy of your data before you trust it with real work.

## How fast it is

How much faster depends on the document and on your computer. On the four that I measured, boltjson reads twitter.json <!-- reading -->1.2 to 1.8<!-- /reading --> times as fast as orjson, and writes it <!-- writing -->1.6 to 2.5<!-- /writing --> times as fast.

These are the times for one whole document, in microseconds. Less is better.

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

Indented (`OPT_INDENT_2`) and with sorted names (`OPT_SORT_KEYS`), for twitter.json:

<!-- styles -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| names in order | **91.4** | 801.1 | - | 348.1 | 440.4 | 2,875.5 |
| indented | **83.6** | 260.1 | 210.1 | 214.0 | 585.6 | 7,459.0 |
| both | **106** | 851 | - | 395 | 797 | 8,272 |
<!-- /styles -->

These are middle values of seven runs on one core of an i5-13600KF with Python 3.12 on Windows 11, and each library runs in a process of its own. They say how fast this computer reads and writes these files. Don't read more into them than that: your data and your processor are different, so [run it yourself](docs/benchmarks.md).

This is twitter.json on three computers of GitHub, with Python 3.14. [The other files](docs/benchmarks.md#python-other-computers) are in the docs.

<!-- computers -->
| µs | boltjson | fastsimdjson | ssrjson | orjson | msgspec | json |
|---|--:|--:|--:|--:|--:|--:|
| reading, AMD EPYC 9V74, Linux | **954** | 1,105 | 1,268 | 1,373 | 1,712 | 4,945 |
| reading, ARM Neoverse N2, Linux | **1,012** | 1,063 | 1,230 | 1,210 | 1,479 | 4,236 |
| reading, Apple M2 Pro, macOS | **715** | 760 | 952 | 902 | 1,174 | 3,705 |
| writing, AMD EPYC 9V74, Linux | **143** | 299 | 176 | 274 | 375 | 2,985 |
| writing, ARM Neoverse N2, Linux | **168** | 306 | 179 | 264 | 343 | 2,666 |
| writing, Apple M2 Pro, macOS | **127** | 230 | 139 | 216 | 302 | 2,332 |
<!-- /computers -->

There are cases where others are ahead:

- On ARM and Apple processors, the others read files full of numbers faster. With the embeddings, orjson was up to 1.6 times as fast there. I measured that before the engine got its own code for these processors, and I haven't been able to repeat it on a real one yet.
- On the three computers of GitHub, fastsimdjson and ssrjson read github_events.json faster, by up to 14 %. fastsimdjson is also 2 % ahead with citm_catalog.json on the AMD processor, and 3 % with twitter.json without spaces on the Mac.
- For a single number or a text of a few bytes, almost all of the time goes into the call itself. ssrjson and msgspec need up to 18 nanoseconds less there.
- ssrjson reads one of [the small documents](docs/benchmarks.md#python-small-documents) faster, a list of people with 1.6 KB, by about 8 %.
- ssrjson is faster if you write the same short texts with letters like `é` or `漢` again and again. It keeps a second copy of each such text inside your strings, orjson does that too, and the next time that copy is there already. boltjson leaves your strings as they are, and is faster the first time.
- For objects that Python's own `json` has just read, ssrjson writes github_events.json faster, 12 against 15 µs. If boltjson has read them, it doesn't.
- orjson writes lists and dicts faster that hold little more than another one, like `[[1]]`. That is a few nanoseconds for each of them. With real data in them, it is only ahead from about 50 to 100 levels on, by up to a half.
- On Python without the global lock, fastsimdjson reads github_events.json 8 % faster and citm_catalog.json 4 %.
- If an object can be for one of two small models of Pydantic and no member says which one, Pydantic itself is faster, 1.6 against 2.1 µs.

## Broken JSON

I took 3,623 texts that were damaged on purpose, in ways language models and people damage JSON: a missing quote, quotes inside of a text, a bracket too few, a comma too many, an answer that stops in the middle, words around it. How often does the original data come back?

<!-- repair -->
| | boltjson | json_repair | jsonrepair |
|---|--:|--:|--:|
| The original data comes back | **99.0 %** | 79.1 % | 67.5 % |
| Time for one text | **6.1 µs** | 87.2 µs | 14.5 µs |
<!-- /repair -->

All of the damage was made by a script, and I wrote both, the script and the library. So the documents for this table are not the ones I used while writing the rules, and I only looked at the totals. That worked with one exception: one of the texts sent my code into an endless loop, so I had to look at it, and one rule came out of that.

To be fair to the others: jsonrepair is made for a text that is JSON and nothing else, not for finding it in an answer with words around it, and it keeps the look of the document while boltjson gives you data. json_repair has more options, like following a schema.

My script can't think of everything that is in real code, so I also put 2,000 files that came with programs on my PC into answers, like a model does when it writes code. If the JSON is fine, or if the answer stops somewhere in the file, each of them comes out exactly as it was. If the backslashes are broken as well, that can't always be known, and [these are the numbers](docs/benchmarks.md#real-files).

You can [try it in your browser](https://waldoodev.github.io/boltjson/) with your own text, or in a terminal:

```sh
boltjson --repair answer.txt
```

Without a file it takes what you paste or pipe into it, and without `--repair` it only makes JSON readable, like `python -m json.tool`. The rules are in [docs/repair.md](docs/repair.md). If your model breaks JSON in a way that boltjson gets wrong, I'd like to see it.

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

It works with dataclasses, `TypedDict`, `NamedTuple`, classes of attrs and models of Pydantic, and with lists, dicts and unions of them. For a model of Pydantic, the result is the same as with its own `model_validate_json`, only that it takes less time:

<!-- models -->
| µs | boltjson | Pydantic | orjson, then Pydantic |
|---|--:|--:|--:|
| twitter.json, 13 of about 90 members of each tweet | **244** | 851 | 1,062 |
| citm_catalog.json, all of it | **3,912** | 10,277 | 8,896 |
| github_events.json, 10 members of each event | **49.0** | 89.0 | 91.2 |
| embeddings, all of it | **1,589** | 6,543 | 5,066 |
| 5,000 people with 4 members each, 267 KB | **1,709** | 3,386 | 3,914 |
| an answer, 113 bytes | **1.22** | 1.74 | 1.93 |
| a user, 62 bytes | **0.48** | 0.70 | 0.87 |
<!-- /models -->

The difference is larger if an object can be for one of many models, like the tools of an agent. Pydantic tries all of them, and boltjson looks first which one it is. So a call of one of 12 tools takes <!-- tools -->0.99 instead of 15.74<!-- /tools --> µs. If you tell Pydantic which member to look at, with `discriminator`, it needs <!-- tagged -->0.74<!-- /tagged --> µs.

Embeddings and other long lists of numbers can go right into an array of numpy, with `NDArray[numpy.float32]` as the type. Python never sees the single numbers then, so it's <!-- arrays-orjson -->9 to 17<!-- /arrays-orjson --> times as fast as orjson and `numpy.array`, and <!-- arrays-pysimdjson -->4 to 5<!-- /arrays-pysimdjson --> times as fast as pysimdjson. [How to do that](docs/types.md#arrays-of-numpy), and [all numbers](docs/benchmarks.md#python-arrays-of-numpy).

And with dataclasses:

<!-- classes -->
| µs | boltjson | fastsimdjson | ssrjson | msgspec | msgspec, its own classes | Pydantic |
|---|--:|--:|--:|--:|--:|--:|
| twitter.json, 13 of about 90 members of each tweet | **187** | 244 | 330 | 376 | 335 | 938 |
| citm_catalog.json, all of it | 1,524 | **1,451** | 3,167 | 3,514 | 2,100 | 8,392 |
| github_events.json, 10 members of each event | 26.4 | **24.0** | 34.7 | 38.5 | 30.0 | 87.2 |
| embeddings, all of it | **1,542** | 3,608 | 3,457 | 4,164 | 4,125 | 6,489 |
| 5,000 people with 4 members each, 267 KB | 933 | 920 | 1,026 | 1,474 | **669** | 2,933 |
| an answer, 113 bytes | 0.45 | 0.46 | 0.44 | 0.51 | **0.31** | 1.67 |
| a user, 62 bytes | 0.22 | 0.26 | 0.24 | 0.24 | **0.15** | 0.64 |
<!-- /classes -->

What else it can do, and what's different from Pydantic, is in [docs/types.md](docs/types.md).

## Answers that are still coming in

If you want to show an answer while the model is still writing it, you need to look into JSON that isn't complete yet. The usual way is to read all of the text again for each piece. That's what the Python SDKs of OpenAI and Anthropic do as well when they put together tool calls and structured answers. For short answers nobody notices. For long ones the work grows with the square of the length.

`Stream` goes on where it stopped. This is the time for looking at the value after every piece of about four characters, all pieces together, in milliseconds:

<!-- stream -->
| | boltjson | jiter | partial-json-parser | LangChain | json_repair |
|---|--:|--:|--:|--:|--:|
| 1,169 characters, many small values | **0.04 ms** | 0.30 ms | 7.6 ms | 17.4 ms | 36.4 ms |
| 14,033 characters, many small values | **0.46 ms** | 31.2 ms | 786 ms | 2.2 s | 4.2 s |
| 139,748 characters, many small values | **4.8 ms** | 3.5 s | 142 s | 262 s | 419 s |
| 1,168 characters, one long text | **0.06 ms** | 0.14 ms | 10.3 ms | 13.5 ms | 38.9 ms |
| 10,248 characters, one long text | **0.79 ms** | 5.0 ms | 775 ms | 914 ms | 2.8 s |
| 100,513 characters, one long text | **7.3 ms** | 409 ms | 117 s | 97 s | 273 s |
| 1,170 characters, with a mistake | **1.2 ms** | - | - | - | 36.4 ms |
| 14,034 characters, with a mistake | **153 ms** | - | - | - | 4.1 s |
| 139,749 characters, with a mistake | **15 s** | - | - | - | 411 s |
<!-- /stream -->

The last three rows are the first ones again, but with one comma too many near the start. After a mistake, `Stream(repair=True)` can't just go on. It repairs the whole text again each time you look, so for long answers with mistakes, look now and then and not after every piece.

While a list is growing, everything but its last item is complete. So this gives you each item as soon as it is finished:

```python
stream, done = boltjson.Stream(), 0
for piece in answer:
    stream.feed(piece)
    items = (stream.value or {}).get("items", [])
    for item in items[done:-1]:
        show(item)
    done = max(done, len(items) - 1)
result = stream.close()      # the same as loads(the whole text)
```

## What safe means here

- Reading, repairing and streaming have no `unsafe` code of mine, and the compiler enforces that. The libraries underneath do have some: PyO3 for talking to Python, fearless_simd for the vector instructions, simdutf8 for checking UTF-8, and in Rust also bumpalo for the memory of borrowed texts.
- Writing has one part with `unsafe` code: it reads Python's own dicts, lists, texts and numbers and the arrays of numpy right from memory, like Python itself does. It only reads, it checks at the start that this Python looks as expected, and it never sees text from outside. If you don't want that, set the environment variable `BOLTJSON_SAFE=1`. Then it asks Python for everything. Reading stays as fast as it is, and writing takes about twice as long for most documents. That's [still as fast as orjson, or faster](docs/benchmarks.md#with-the-unsafe-part-switched-off).
- A fuzzer put about 150 million random inputs through the reader, the writer, the repair and the stream of this version on my PC, without a crash or a wrong result, and the checks on GitHub go on with that.
- If there is not enough memory, you get a `MemoryError`. Nesting is limited to 1,024 levels.

I also tried some odd values on the others. These are results of [bench/python/crashes.py](bench/python/crashes.py):

| What gets written | orjson 3.13.0 | boltjson |
|---|---|---|
| An enum whose `value` is itself | the program ends | an error |
| An enum whose `value` raises an error | the program ends | that error |
| A dataclass with slots and a deleted field | the program ends | written without the field |
| A time zone whose `utcoffset` raises | the program ends | that error |
| `datetime(1, 1, 1)` in the pytz zone of Shanghai | the program ends | written |
| `time(1, 2, 3, 48725)` | `"01:02:03.48725"`, which is wrong | `"01:02:03.048725"` |

## Install

```sh
pip install boltjson      # Python
cargo add boltjson        # Rust
```

There are wheels for Windows, Linux and macOS on Intel and ARM processors. With anything else, pip builds it, and for that you need [Rust](https://rustup.rs).

## Coming from another library

From orjson, change the import. All options have the same names and numbers. The differences: whole numbers keep all of their digits instead of turning into floats beyond 64 bits, `Ctrl+C` inside of a `default` function arrives as what it is, and up to 1,024 levels can be written instead of 254. A few things that orjson refuses get written too, like numpy arrays that aren't in the usual order and names of a class made from `str`.

From `json`, `dumps` gives you `bytes` instead of `str`, and there are no spaces after commas and colons. If you need a `str`, add `.decode()`. Names that are no strings are an error unless you ask for them with `OPT_NON_STR_KEYS`. `NaN` is written as `null`, and reading it is an error, because it isn't JSON.

From json_repair, `json_repair.loads(text)` is `boltjson.loads(text, repair=True)`. If there is nothing like JSON in the text, you get a `JSONDecodeError` instead of an empty string.

## The engine, for Rust

The part without Python is a crate of its own. It reads into your structs and writes them, and the derive macros understand the usual `#[serde(...)]` attributes.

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

simdjson and Glaze are ahead in one place: they read very small documents with short texts faster, because a `std::string` in C++ has room for 15 characters inside of itself, and a `String` in Rust has to ask for memory. And if each document is written into new memory, simdjson is just as fast as boltjson. All numbers are in [docs/benchmarks.md](docs/benchmarks.md).

Not there yet: `flatten`, `with`, `from`/`into`, a `Value` type, and writing to a stream. If you use one of these, the compiler says so.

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

## More

- [docs/benchmarks.md](docs/benchmarks.md): all numbers, how they were measured, and how to run it yourself
- [docs/repair.md](docs/repair.md): what gets repaired, and how it decides
- [docs/types.md](docs/types.md): reading into your own classes
- [docs/how-it-works.md](docs/how-it-works.md): why it is fast, and a map of the code
- [CONTRIBUTING.md](CONTRIBUTING.md): how to build and test it

## What's next

- `Stream` with a type
- Other names in JSON for the members of a dataclass
- The missing Rust features from above

Bug reports are welcome. If you find a document that crashes it or comes out wrong, that's the one I want to hear about first.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you like better.
