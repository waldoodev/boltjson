"""Finds functions that use vector operations but are not compiled for them.

Each operation is a function call there. It happens if a function is not inlined and has no
`simd.vectorize` in it. A build with target-cpu=native hides this.

Usage: python -I tools/check/outside.py FILE   (a program or library for x86, with the names of its functions)
"""
import re
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path

OWN = Path(__file__).resolve().parents[2] / "bench/tools/gcc16/mingw64/bin/objdump.exe"

text = subprocess.run([str(OWN) if OWN.exists() else "objdump", "-d", "-C", "--no-show-raw-insn", sys.argv[1]],
                      capture_output=True, text=True, errors="replace", check=True).stdout
kernels, calls, inside, vectorized = set(), defaultdict(Counter), None, 0
for line in text.splitlines():
    m = re.match(r"([0-9a-f]+) <(.*)>:$", line)
    if m:
        inside = m[2]
        vectorized += "vectorize" in inside
        if re.search(r"__fearless_simd_kernel|simd_types.*::try_map|simd_trait::Simd>::(?!vectorize)", inside):
            kernels.add(inside)
        continue
    m = re.search(r"\b(?:call|jmp)\s+[0-9a-f]+ <(.*?)>$", line)
    if m and inside:
        calls[m[1]][inside] += 1

callers = Counter()
for kernel in kernels:
    for caller, n in calls[kernel].items():
        if caller not in kernels:
            callers[caller] += n
if not vectorized:
    sys.exit("There are no functions for vectors in it, or no names of functions.")
print(f"{vectorized} functions for vectors, {len(kernels)} vector operations are functions of their own")
for caller, n in callers.most_common():
    print(f"{n:5}  {re.sub(r'fearless_simd::generated::(avx2::|simd_trait::|simd_types::)?', '', caller)[:230]}")
sys.exit(bool(callers))
