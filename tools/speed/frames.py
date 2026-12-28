"""How much of the stack each function takes, the largest first.

Usage: python -I tools/speed/frames.py [FILE] [--top N] [--like TEXT]
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
args, top, like = sys.argv[1:], 30, ""
while "--top" in args or "--like" in args:
    i = next(i for i, arg in enumerate(args) if arg in ("--top", "--like"))
    top, like = (int(args[i + 1]), like) if args[i] == "--top" else (top, args[i + 1])
    del args[i:i + 2]
file = args[0] if args else str(ROOT / "bench/out/py/boltjson/boltjson.pyd")
objdump = next((ROOT / "bench/tools/llvm").glob("*/bin/llvm-objdump.exe"))
text = subprocess.run([str(objdump), "-d", "--no-show-raw-insn", "--demangle", file], capture_output=True, text=True,
                      encoding="utf-8", errors="replace").stdout
frames, name = {}, None
for line in text.splitlines():
    if match := re.match(r"^[0-9a-f]+ <(.*)>:$", line):
        name = match[1]
    elif name and (match := re.search(r"subq\s+\$(0x[0-9a-f]+|\d+), %rsp", line)):
        frames.setdefault(name, int(match[1], 0))
    elif name and (match := re.search(r"movl\s+\$(0x[0-9a-f]+|\d+), %eax", line)):
        # Large ones get their size into this register first.
        last = int(match[1], 0)
    elif name and "chkstk" in line and "callq" in line:
        frames.setdefault(name, last)
for name, size in sorted(((n, s) for n, s in frames.items() if like in n), key=lambda pair: -pair[1])[:top]:
    print(f"{size:>8}  {name[:170]}")
