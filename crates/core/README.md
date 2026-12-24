# boltjson

Fast JSON for your structs, and it can repair what language models write. This is the engine of [boltjson for Python](https://github.com/waldoodev/boltjson), as a crate of its own.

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

- The derive macros understand the usual `#[serde(...)]` attributes. [All of them are in the docs](https://docs.rs/boltjson).
- There is no `unsafe` code in this crate, and the compiler makes sure of that. The libraries underneath do have some: fearless_simd for the vector instructions, simdutf8 for checking UTF-8, zmij for writing single floats and bumpalo for borrowed texts.
- Errors say what is wrong and where:

```rust
let error = boltjson::from_str::<Vec<u32>>("[1, 2, ]").unwrap_err();
assert_eq!(error.to_string(), "there should be a value here (at byte 7)");
```

If the text comes from a language model, `repair` makes valid JSON out of it first:

```rust
let answer = "Sure! Here it is: {name: 'Ada', tags: ['math', 'code',], done: Tru";
let text = boltjson::repair(answer).unwrap();
assert_eq!(text, r#"{"name": "Ada", "tags": ["math", "code"], "done": true}"#);
```

## How fast it is

The same structs in every language, in microseconds. Less is better.

Reading:

<!-- engine reading -->
| µs | boltjson | simdjson | Glaze | Serde | sonic-rs | yyjson | RapidJSON | nlohmann |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json into structs | **65.4** | 96.7 | 196.6 | 258.6 | 241.7 | 221.2 | 569.0 | 3,300.7 |
| the same, strings stay in the text | **44.6** | 72.8 | - | 242.7 | 225.3 | - | - | - |
| canada.json | **668** | 1,354 | 1,524 | 2,158 | 2,704 | 2,263 | - | - |
| embeddings (`f32`) | **492** | 1,735 | 2,438 | 2,693 | 3,329 | 2,917 | - | - |
<!-- /engine reading -->

Writing:

<!-- engine writing -->
| µs | boltjson | simdjson | Glaze | Serde | sonic-rs | yyjson | RapidJSON | nlohmann |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| twitter.json, the buffer is used again | **3.11** | 3.35 | 6.52 | 29.53 | 23.52 | - | - | - |
| the same, tweets in random order | **4.24** | 4.79 | 7.34 | 29.93 | 23.60 | - | - | - |
| the same, new memory each time | **3.50** | 3.54 | 8.80 | 32.07 | 25.70 | 37.75 | 91.00 | 421.60 |
| canada.json | **274** | 1,294 | 1,266 | 1,436 | 1,433 | 2,714 | - | - |
| embeddings (`f32`) | **234** | 1,554 | 2,098 | 2,441 | 2,521 | 2,826 | - | - |
<!-- /engine writing -->

These are middle values from one core of an i5-13600KF on Windows 11. [The benchmark page](https://github.com/waldoodev/boltjson/blob/main/docs/benchmarks.md#the-engine-rust-against-c) says how they were measured, and it also has small documents. simdjson and Glaze read some of those faster.

## Not there yet

`flatten`, `with`, `from`/`into`, a `Value` type, and writing to a stream. If you use one of these, the compiler says so.

This is early, and no big program runs on it so far. If you find a document that crashes it or comes out wrong, [I want to hear about it](https://github.com/waldoodev/boltjson/issues).

## License

MIT or Apache 2.0, whichever you like better.
