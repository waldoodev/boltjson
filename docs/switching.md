# Coming from another library

## orjson

Change the import. All options have the same names and numbers. The differences:

- Whole numbers keep all of their digits instead of turning into floats beyond 64 bits.
- `Ctrl+C` inside of a `default` function arrives as what it is.
- Up to 1,024 levels can be written instead of 254.
- A few things that orjson refuses get written too, like numpy arrays that aren't in the usual order and names of a class made from `str`.

## json

- `dumps` gives you `bytes` instead of `str`. If you need a `str`, add `.decode()`.
- There are no spaces after commas and colons.
- Names that are no strings are an error unless you ask for them with `OPT_NON_STR_KEYS`.
- `NaN` is written as `null`, and reading it is an error, because it isn't JSON.

## json_repair

`json_repair.loads(text)` is `boltjson.loads(text, repair=True)`. If there is nothing like JSON in the text, you get a `JSONDecodeError` instead of an empty string.
