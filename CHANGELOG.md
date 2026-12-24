# Changes

## 0.1.0, not released yet

The first version.

- `loads` and `dumps` with the arguments, options and results of orjson, for Python 3.10 to 3.15 and for 3.14 and 3.15 without the global lock
- `loads(text, repair=True)` for JSON that is damaged or has other text around it
- `Stream` for reading a document while it is still coming in
- `boltjson` as a command: it makes JSON readable, and with `--repair` it repairs it first
- The engine as a Rust crate, with `#[derive(FromJson, ToJson)]`
