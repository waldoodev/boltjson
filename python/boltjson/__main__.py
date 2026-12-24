"""Reads JSON and writes it so that people can read it: boltjson [--repair] [--compact] [--sort-keys] [FILE]"""
import argparse
import errno
import json
import os
import sys

import boltjson


def read(file):
    if file == "-":
        data = sys.stdin.buffer.read()
    else:
        with open(file, "rb") as opened:
            data = opened.read()
    # Windows likes to write UTF-16, or three bytes in front of UTF-8.
    encoding = json.detect_encoding(data)
    return data if encoding == "utf-8" else data.decode(encoding)


def write(text):
    try:
        sys.stdout.buffer.write(text)
        sys.stdout.buffer.flush()
    except OSError as error:
        if error.errno not in (errno.EPIPE, errno.EINVAL):
            raise
        # Whoever reads this has seen enough, like `head`. Python would try it once more at the end.
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        sys.exit(1)


def main():
    parser = argparse.ArgumentParser(
        prog="boltjson", description="Reads JSON and writes it again, with a line for each value.")
    parser.add_argument("file", nargs="?", default="-", help="without a file, the text comes from the standard input")
    parser.add_argument("-r", "--repair", action="store_true",
                        help="for broken JSON, and for answers of language models with other text around it")
    parser.add_argument("-c", "--compact", action="store_true", help="everything in one line and without spaces")
    parser.add_argument("-s", "--sort-keys", action="store_true", help="the names in each object in their order")
    parser.add_argument("--version", action="version", version=f"boltjson {boltjson.__version__}")
    args = parser.parse_args()
    option = boltjson.OPT_APPEND_NEWLINE
    if not args.compact:
        option |= boltjson.OPT_INDENT_2
    if args.sort_keys:
        option |= boltjson.OPT_SORT_KEYS
    try:
        write(boltjson.dumps(boltjson.loads(read(args.file), repair=args.repair), option=option))
    except boltjson.JSONDecodeError as error:
        sys.exit(f"boltjson: {error}" + ("" if args.repair else " (--repair can help)"))
    except (OSError, ValueError, MemoryError) as error:
        sys.exit(f"boltjson: {error or 'there is not enough memory'}")


if __name__ == "__main__":
    main()
