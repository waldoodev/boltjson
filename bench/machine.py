"""Starts a program so that its times mean something: on one core, and with a high priority where that is allowed.

BENCH_CORE says which core that is. Processors with fast and slow cores often have the fast ones first, and programs that
do not care get the very first ones, so this takes the ninth if there are that many.

macOS has no way to choose one. There, it picks a core by itself, mostly a fast one if nothing else is going on.
"""
import os
import subprocess
import sys

CORES = os.cpu_count() or 1
CORE = int(os.environ.get("BENCH_CORE", 8 if CORES > 8 else CORES - 1))


def start(command, core=CORE, **options):
    """The same as `subprocess.Popen`. With `core=None`, all of them can be used."""
    process = subprocess.Popen([str(part) for part in command], **options)
    if sys.platform == "win32":
        import ctypes
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        kernel32.SetPriorityClass.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
        handle = int(process._handle)
        if core is not None:
            kernel32.SetProcessAffinityMask(handle, 1 << core)
        kernel32.SetPriorityClass(handle, 0x80)  # high
    elif sys.platform == "linux" and core is not None:
        os.sched_setaffinity(process.pid, {core})
    return process


def output(command, timeout=600, **options):
    """Waits for the end and returns what the program has printed. If it has failed, this raises an error with the last
    line that it has written."""
    process = start(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, **options)
    text, error = process.communicate(timeout=timeout)
    if process.returncode:
        raise RuntimeError(((error or text).strip().splitlines() or [f"ended with {process.returncode}"])[-1])
    return text
