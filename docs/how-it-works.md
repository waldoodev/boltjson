# How it works

There is one engine in Rust and a thin layer that makes Python objects from it. This page says why they are fast, what gets checked, and where to find things.

## The idea behind most of it

Documents repeat themselves. The hundred tweets in a file all have the same names in the same order, with the same white space between them. And a program that reads one file like that today reads another one tomorrow.

So boltjson remembers what the last documents looked like and expects the next one to look the same. If it does, most of the reading is comparing 32 bytes with 32 other bytes and jumping to the next value. If it doesn't, the normal way takes over from that byte on. What it remembers only changes the speed. The same bytes always give the same result, and there are tests that only look for exceptions to that.

## Reading in Rust

- Text is looked at 64 bytes at a time. This finds quotes, brackets and backslashes, and it checks the UTF-8 on the way.
- Fields that your struct doesn't have are jumped over. Only their brackets, quotes and control characters are checked.
- The digits of a number are turned into its value all together, not one by one. For floats, the last step is the algorithm of [Eisel and Lemire](https://arxiv.org/abs/2101.11408), which always gives the closest float.
- In long lists of numbers, like coordinates or embeddings, four numbers are read at the same time.

The code for vectors uses [fearless_simd](https://crates.io/crates/fearless_simd), so it is safe Rust. There is a version for AVX2, one for older Intel and AMD processors, one for ARM (NEON), and one without vectors. Long lists of numbers have a fast way for AVX2 and one for ARM. All other processors read and write them one by one.

## Reading in Python

Here the text is the smaller part of the work. Most of the time goes into making the objects.

- A new dict is a copy of one that had the same names before. Then only the values that differ are put in. That is much faster than starting with an empty dict and adding name after name.
- The name `"id"` is the same Python object in every dict, so it's made only once.
- Python's garbage collector wakes up after some hundred new lists and dicts and looks through them for garbage. In the middle of `loads` there can't be any, so for larger documents boltjson switches it off and right on again afterwards.

## Reading into your classes

- The first time it sees a type, it makes a plan of it: which members there are, what each of them has to be, and what happens if one is missing. Later, there is only one question for each value, and mostly it's answered by looking at one bit.
- Members that your class doesn't have are only checked. No Python object is made of them.
- What objects look like is remembered here as well. If the next one has the same members in the same order, all of its values are read first, and then the class is called once with all of them in their right places.
- For `Cat | Dog`, it has to know which one it is before it reads the object. So it looks ahead to the member that says it. The next object that starts with the same text is the same class.
- Pydantic has a description of each of its models, the core schema. It says what has to happen with each value. boltjson reads that and does the simple things itself. When a value isn't just as it should be, it asks Pydantic, and it also lets Pydantic make the object in the end. If there is something in the description that it doesn't know, Pydantic gets the whole text.
- With `repair=True`, a document that doesn't fit is read once more, by another plan that also takes a `"5"` for a number. This plan is slower, so it's only used then.

## Writing

- Between two values there is always the same text: a quote, a comma, the next name, a colon. In Rust, the derive macro puts all of that together when you compile your program. In Python, it's remembered from the dicts before. Either way it is copied in one step.
- With `OPT_SORT_KEYS`, the order is remembered too. For dicts with the same names there is nothing left to sort.
- Floats are written with the fewest digits that still give the same float when you read them. In long lists, many of them are worked on at the same time.
- Texts are copied 32 bytes at a time while looking for characters that need a backslash.
- `dumps` reads Python's dicts, lists, numbers and texts right from memory instead of calling a function of Python for each of them. It does the same with UUIDs, time zones and numpy arrays. This is the only part with `unsafe` code, see below.

## What gets checked

`loads` accepts what the JSON standard (RFC 8259) allows and nothing else: no `NaN`, no comma at the end, no control characters in texts, no invalid UTF-8, no half surrogates. Two differences you might run into: whole numbers can have as many digits as Python allows (4,300), and if a name comes twice, the last one counts, as in Python's own `json`.

When the fast code finds out that something is wrong, it only knows about where. So a second, slow reader goes through the text again byte by byte and finds the exact place and the reason. That's why the errors are precise and the fast path stays simple.

In Rust, `from_str` and `from_slice` check everything that ends up in your struct. Fields that nobody asked for are only checked as far as it takes to find their end.

If Python runs out of memory in the middle of a document, you get a `MemoryError`, and the next call works again. PyO3 prints that error as well before boltjson can catch it, so don't wonder about a second line on the screen.

## Lists in lists in lists

The simple way to read or write a list in a list is a function that calls itself. Each of these calls takes some room on the stack, and if that is used up, the whole program ends without an error message. How much of it is left can't be found out everywhere, and threads often get only a little. So one call of `loads` or `dumps` never takes more than about 50 KB, no matter how deep a value is. After 32 levels when reading, and after about 60 to 100 when writing, it doesn't call itself any more and puts what isn't done yet on a pile. This takes a bit longer. After 1,024 levels there is an error, for reading and writing alike, so everything that can be read can also be written.

A `default` function can call `dumps` as well, and that one calls `default` again. All of these calls together get 512 KB, and then there is an error too.

## Where the unsafe code is

| Part | What it does | `unsafe` |
|---|---|---|
| `crates/core` | the engine, the repair, the stream | none, `#![forbid(unsafe_code)]` |
| `crates/derive` | the macros for your structs | none, `#![forbid(unsafe_code)]` |
| `crates/py` | the Python package | none, `#![forbid(unsafe_code)]` |
| `crates/peek` | looks into Python's objects for `dumps` | yes, this is what it's there for |

The rules for `peek`:

- It only reads. The one thing that changes in an object is its reference count.
- While it looks at an object, no Python code can run, so nothing can change under it. If something comes up that could run some, like a `default` function, it stops, and afterwards it starts with looking at everything again.
- Without the global lock, other threads can run at any time. What it does then is [further down](#python-without-the-global-lock).
- How the objects lie in memory is different for each version of Python, and known for 3.11 to 3.15, and for 3.14 and 3.15 without the global lock. The first `dumps` in a process compares it with what Python itself says about a number of objects. If there is any difference, `peek` stays off and everything goes through Python's own functions.
- Where numpy arrays, single numbers of numpy, UUIDs and time zones have their contents isn't written down anywhere in the code. `peek` looks for the place with a few objects whose contents it knows. If it doesn't find exactly one place that fits all of them, it leaves these objects alone, and Python gets asked.
- Numbers of an array are copied first and written after that, because numpy lets other threads change an array at any time.
- It never sees text from outside. `loads`, the repair and `Stream` don't use it.

You can switch it off with the environment variable `BOLTJSON_SAFE=1`, or build the package without it:

```sh
pip install . --config-settings maturin.build-args="--no-default-features"
```

Python 3.10, and 3.13 without the global lock, never use it. `dumps` is slower there.

The libraries that boltjson is built on have `unsafe` code of their own: [PyO3](https://pyo3.rs) for talking to Python, fearless_simd for the vectors, [simdutf8](https://crates.io/crates/simdutf8) for checking UTF-8, [zmij](https://crates.io/crates/zmij) for writing single floats, and in Rust also [bumpalo](https://crates.io/crates/bumpalo) for the memory of borrowed texts.

## Python without the global lock

Since 3.13 there is a second kind of Python, where threads really run at the same time. In it, each dict and each list has a small lock of its own, and Python only changes one of them while it holds that lock. So `peek` takes the same lock before it looks into a dict or a list, and gives it back afterwards.

While it has the lock, it must not do anything that could take long or wait for another thread. It doesn't even drop a reference, because Python can take that as the moment to clean up after another thread, and then the code of any other object can run. So it goes through the whole dict once, writes everything simple right away, and puts everything else aside, with the text that comes after it. When the lock is gone, it writes the rest. That's why each dict comes out as it was at one moment, even if another thread is changing it. It's the same with lists of up to 64 items. Longer ones are read in pieces, so there can be a change between two of them.

A small dict inside of another one is written while the outer lock is still held. It needs its own lock for that, and if somebody else has it right now, nobody waits: that dict is put aside like everything else.

What boltjson remembers about documents belongs to one thread at a time, so threads don't get in each other's way.

## Several interpreters in one process

What boltjson remembers also belongs to one interpreter. Some programs have more than one of them in a process, for example Apache with mod_wsgi if several applications share it. The first interpreter that imports boltjson can use it, all others get an `ImportError`.

## A map of the code

| Folder | What is in there |
|---|---|
| `crates/core/src/read` | reading: `reader.rs` walks through a text, `layout.rs` remembers what objects look like, `rows.rs` reads lists of numbers, `check.rs` finds the exact error. `open` is the reader for Python, where nobody knows the type of a document before |
| `crates/core/src/write` | writing: `strings.rs` and `short.rs` for texts, `digits.rs` and `floats.rs` for numbers, `wholes.rs` and `rows.rs` for lists of them |
| `crates/core/src/repair` | the repair, [the rules are here](repair.md) |
| `crates/core/src/live.rs` | reading a document that is still coming in |
| `crates/derive` | `#[derive(FromJson, ToJson)]` |
| `crates/peek` | what was said above |
| `crates/py` | the functions for Python. `typed` is for reading into classes: it follows a plan that `python/boltjson/_typed` has made, `maker/choosing.rs` finds the class for an object, and `maker/making.rs` makes it |
| `python/boltjson` | the package itself, with the types for your editor. `_typed` works out what your classes look like |
| `tests` | the tests for Python, those for Rust are in `crates/core/tests` |
| `fuzz` | random documents for the reader, the writer, the repair and the stream |
| `bench` | everything behind [the numbers](benchmarks.md), [sorted like this](../bench/README.md) |
| `tools` | what I use while working on it: a profiler, builds for other versions of Python, planted mistakes. [What is what](../tools/README.md) |
