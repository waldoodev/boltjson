# Changes

## 0.1.0, not released yet

The first version.

- `loads` and `dumps` with the arguments, options and results of orjson, for Python 3.10 to 3.15 and for 3.14 and 3.15 without the global lock
- `loads(text, repair=True)` for JSON that is damaged or has other text around it
- `loads_info(text)` does the same, and says if the text had to be repaired and if it ended too early
- `loads(text, type=...)` for reading into dataclasses, `TypedDict`, `NamedTuple`, classes of attrs and models of Pydantic. Together with `repair=True`, it also puts values right that are not written as they should be
- `loads(text, type=NDArray[numpy.float32])` for reading numbers right into an array of numpy, also as a member of a class
- `Stream` for reading a document while it is still coming in
- `boltjson` as a command: it makes JSON readable, and with `--repair` it repairs it first
- The engine as a Rust crate, with `#[derive(FromJson, ToJson)]`
