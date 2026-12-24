"""Writes documents with many small things to bench/data, for profiles and races.

Usage: python -I bench/make_small.py
"""
import json
import random
from pathlib import Path

DATA = Path(__file__).resolve().parent / "data"
rng = random.Random(7)


def whole():
    return rng.randrange(10 ** rng.randrange(1, 7))


def name(length=None):
    return "".join(rng.choices("abcdefghijklmnopqrstuvwxyz", k=length or rng.randrange(3, 12)))


documents = {
    "small_null": None,
    "small_number": 12345,
    "small_text": "hello world",
    "small_message": {"role": "user", "content": "Hello, how are you?"},
    "small_user": {"id": 17, "name": "Ann", "email": "ann@example.com", "active": True},
    "small_chat": {"model": "some-model", "messages": [
        {"role": "system", "content": "You are a helpful assistant."},
        {"role": "user", "content": "What is the capital of France?"},
        {"role": "assistant", "content": "The capital of France is Paris.\nAnything else?"},
        {"role": "user", "content": "Tell me \"more\" about it, please."}],
        "temperature": 0.7, "max_tokens": 1024, "stream": False},
    "small_answer": {"id": "chatcmpl-123", "created": 1699896916, "model": "gpt", "choices": [{"index": 0, "text": "Hi"}], "usage": {"total": 21}},
    # The strings keep the lists apart, or else some libraries see a table in them.
    "int_lists": [x for _ in range(5000) for x in ([whole(), whole()], "")],
    "people": [{"name": name(), "age": rng.randrange(100), "city": name(), "id": i} for i in range(5000)],
    "points": [{"x": rng.uniform(-100, 100), "y": rng.uniform(-100, 100), "label": name()} for _ in range(5000)],
    "strings_3": [name(3) for _ in range(5000)],
    "strings_mixed": [name(rng.randrange(1, 31)) for _ in range(5000)],
    "strings_escaped": [name(9) + "\n" + name(10) for _ in range(5000)],
    "strings_foreign": [name(9) + "é" + name(10) for _ in range(5000)],
    "ints": [rng.randrange(100000, 1000000) for _ in range(5000)],
    "nulls": [None for _ in range(5000)],
    "other_names": [{name(7): rng.randrange(1000) for _ in range(5)} for _ in range(2000)],
    "empty_lists": [[] for _ in range(5000)],
}
for title, document in documents.items():
    (DATA / f"{title}.json").write_text(json.dumps(document, separators=(",", ":"), ensure_ascii=False), encoding="utf-8", newline="\n")
