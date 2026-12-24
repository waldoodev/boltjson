"""Shows which source lines the time goes to.

Usage: python -I tools/prof.py [parse|parse_borrowed|write|...] [--file NAME] [--ms N] [--top N]
                               [--hot N | --asm FUNCTION | --asm HEX-HEX] [--who NAME_KEPT_BY_DUEL]
                               [--of CONTENDER]
Needs a build with line tables (debug = "line-tables-only").
"""
import re
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "race" / "x86_64-pc-windows-gnullvm" / "release" / "race-rust.exe"
BIN = ROOT / "bench" / "tools" / "gcc16" / "mingw64" / "bin"

args, job, name, ms, top, asm = sys.argv[1:], "parse_borrowed", "twitter", 4000, 30, None
hot, of = 0, "boltjson"
while args:
    a = args.pop(0)
    if a == "--file":
        name = args.pop(0)
    elif a == "--ms":
        ms = int(args.pop(0))
    elif a == "--top":
        top = int(args.pop(0))
    elif a == "--of":
        of = args.pop(0)
    elif a == "--hot":
        hot = int(args.pop(0))
    elif a == "--asm":
        asm = args.pop(0)
    elif a == "--who":
        EXE = ROOT / "bench" / "out" / "kept" / f"{args.pop(0)}.exe"
    else:
        job = a

data = ROOT / "bench" / "data" / f"{name}.json"
out = subprocess.run([str(EXE), "prof_" + job, of, str(data), str(ms)],
                     capture_output=True, text=True, timeout=120, check=True).stdout
rows = [line.split("\t") for line in out.splitlines()]
hits = {int(a, 16): int(n) for a, n in rows if a[0] != "@"}
libraries = sorted((int(at, 16), a[1:]) for a, at in rows if a[0] == "@")
total = sum(hits.values())
inside = {a: n for a, n in hits.items() if a < 0x150000000}
print(f"{total} samples, {100 * sum(inside.values()) / total:.1f}% inside the program")

if asm:
    if re.fullmatch(r"[0-9a-f]+-[0-9a-f]+", asm):
        asm = [int(x, 16) for x in asm.split("-")]
    else:
        names = subprocess.run([str(BIN / "nm.exe"), "-C", "-n", str(EXE)], capture_output=True, text=True).stdout
        rows = [line.split(" ", 2) for line in names.splitlines() if re.match(r"[0-9a-f]+ [tT] ", line)]
        at = [i for i, row in enumerate(rows) if re.search(rf"\b{asm}(::<.*>)?$", row[2])]
        asm = [int(rows[at[0]][0], 16), int(rows[at[0] + 1][0], 16)]
    text = subprocess.run([str(BIN / "objdump.exe"), "-d", "--no-show-raw-insn", "-M", "intel",
                           f"--start-address={asm[0]}", f"--stop-address={asm[1]}", str(EXE)],
                          capture_output=True, text=True).stdout
    for line in text.splitlines():
        m = re.match(r"\s*([0-9a-f]+):\s*(.*)", line)
        if m:
            n = hits.get(int(m[1], 16), 0)
            print(f"{100 * n / total:6.2f}" if n else "      ", m[1][-5:], m[2][:100])
    sys.exit()

# Functions of system libraries, named after the last exported one before them.
exports = {}
for at, library in libraries:
    text = subprocess.run([str(BIN / "objdump.exe"), "-p", rf"C:\Windows\System32\{library}"],
                          capture_output=True, text=True, errors="replace").stdout
    table = text[text.find("[Ordinal/Name Pointer] Table"):]
    rva = {int(o): int(r, 16) for o, r in re.findall(r"\[\s*(\d+)\] \+base\[\s*\d+\]\s+([0-9a-f]+) Export RVA", text)}
    names = [(rva[int(o)], n) for o, n in re.findall(r"\[\s*(\d+)\] \+base\[\s*\d+\]\s+[0-9a-f]+ (\w+)", table)
             if int(o) in rva]
    exports[library] = sorted(names)
system = Counter()
for a, n in hits.items():
    if a >= 0x150000000:
        home = [(at, library) for at, library in libraries if at <= a]
        if not home:
            system["?"] += n
            continue
        at, library = home[-1]
        before = [name for r, name in exports[library] if r <= a - at]
        system[f"{library} {before[-1] if before else '?'}"] += n
print("\nin system libraries")
for where, n in system.most_common(12):
    print(f"{100 * n / total:6.1f}%  {where}")

# Every address turns into a stack of inlined functions, innermost first.
addresses = sorted(inside, key=lambda a: -inside[a])[:hot] if hot else sorted(inside)
p = subprocess.run([str(BIN / "addr2line.exe"), "-a", "-i", "-f", "-C", "-e", str(EXE)],
                   input="\n".join(f"{a:x}" for a in addresses), capture_output=True, text=True)
stacks, current = {}, None
lines = p.stdout.splitlines()
i = 0
while i < len(lines):
    if lines[i].startswith("0x"):
        current = stacks.setdefault(int(lines[i], 16), [])
        i += 1
    else:
        where = lines[i + 1].replace("\\", "/")
        current.append((lines[i], where.split("/")[-1].split(" ")[0] if "/" in where else where,
                        "boltjson/crates" in where or "race" in where or "/rust/src" in where
                        and "boltjson" in where))
        i += 2

for a in addresses[:hot]:
    # An instruction that has to wait gets the hits, or the one after it.
    text = subprocess.run([str(BIN / "objdump.exe"), "-d", "--no-show-raw-insn", "-M", "intel",
                           f"--start-address={a - 64}", f"--stop-address={a + 16}", str(EXE)],
                          capture_output=True, text=True).stdout
    rows = [m for m in (re.match(r"\s*([0-9a-f]+):\s*(.*)", line) for line in text.splitlines()) if m]
    here = next((i for i, m in enumerate(rows) if int(m[1], 16) == a), None)
    print(f"\n{100 * inside[a] / total:.2f}% at {a:x}: " + " < ".join(f"{s[1]}" for s in stacks.get(a, [])[:6]))
    for i, m in enumerate(rows[max(here - 4, 0):here + 2] if here is not None else []):
        print("   ", ">" if int(m[1], 16) == a else " ", m[2][:110])
if hot:
    sys.exit()

ours, functions, chains = Counter(), Counter(), Counter()
for a, n in inside.items():
    stack = stacks.get(a, [])
    mine = [s for s in stack if s[2]]
    where = mine[0][1] if mine else (stack[0][0][:60] if stack else "?")
    ours[where] += n
    names = []
    for s in mine:
        short = re.sub(r"<.*?>|::h[0-9a-f]+$", "", s[0]).split("::")[-1][:22]
        if short and "closure" not in short and short not in names:
            names.append(short)
    functions[names[0] if names else where] += n
    chains[" < ".join(names[:4]) or where] += n


def show(title, counter, count):
    print(f"\n{title}")
    for where, n in counter.most_common(count):
        print(f"{100 * n / total:6.1f}%  {where}")


show("by innermost function of ours", functions, top)
show("by line of ours", ours, top)
show("by call chain", chains, top)

# And the functions as they are in the machine code.
symbols = []
nm = subprocess.run([str(BIN / "nm.exe"), "-C", "-n", str(EXE)], capture_output=True, text=True).stdout
for line in nm.splitlines():
    m = re.match(r"([0-9a-f]+) [tT] (.*)", line)
    if m:
        symbols.append((int(m[1], 16), m[2]))
sizes, found = {}, Counter()
j = 0
for a in addresses:
    while j + 1 < len(symbols) and symbols[j + 1][0] <= a:
        j += 1
    found[j] += inside[a]
print("\nby machine code function")
for j, n in found.most_common(12):
    size = symbols[j + 1][0] - symbols[j][0] if j + 1 < len(symbols) else 0
    print(f"{100 * n / total:6.1f}%  {symbols[j][0]:x} {size:6} bytes  {symbols[j][1][:110]}")
