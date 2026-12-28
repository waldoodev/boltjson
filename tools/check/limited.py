"""Runs a program that can only use so much memory and time, together with all others it starts.

A random test with a mistake in it can ask for more and more memory, and a script can start itself
again and again. Without a limit, that is the end of everything else on the computer.

    python tools/check/limited.py [--gb 6] [--seconds 600] [--processes 300] PROGRAM ARGUMENTS...
"""

import argparse
import subprocess
import sys

GB = 1 << 30


def limited_here(gb, processes=300):
    """Limits this process and everything it starts. Returns what has to be kept until the end."""
    if sys.platform != "win32":
        import resource

        # This is for each of them on its own, there is nothing simple for all of them together. And their
        # number can only be limited for everything that the same user has started.
        resource.setrlimit(resource.RLIMIT_AS, (gb * GB, gb * GB))
        return None

    import ctypes
    from ctypes import wintypes

    class Basic(ctypes.Structure):
        _fields_ = [
            ("PerProcessUserTimeLimit", ctypes.c_int64),
            ("PerJobUserTimeLimit", ctypes.c_int64),
            ("LimitFlags", wintypes.DWORD),
            ("MinimumWorkingSetSize", ctypes.c_size_t),
            ("MaximumWorkingSetSize", ctypes.c_size_t),
            ("ActiveProcessLimit", wintypes.DWORD),
            ("Affinity", ctypes.c_size_t),
            ("PriorityClass", wintypes.DWORD),
            ("SchedulingClass", wintypes.DWORD),
        ]

    class Extended(ctypes.Structure):
        _fields_ = [
            ("BasicLimitInformation", Basic),
            ("IoInfo", ctypes.c_uint64 * 6),
            ("ProcessMemoryLimit", ctypes.c_size_t),
            ("JobMemoryLimit", ctypes.c_size_t),
            ("PeakProcessMemoryUsed", ctypes.c_size_t),
            ("PeakJobMemoryUsed", ctypes.c_size_t),
        ]

    active_processes, job_memory, kill_on_close, extended = 0x8, 0x200, 0x2000, 9
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = wintypes.HANDLE
    kernel.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
    kernel.SetInformationJobObject.argtypes = [
        wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD,
    ]
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    kernel.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]

    job = kernel.CreateJobObjectW(None, None)
    limits = Extended()
    limits.BasicLimitInformation.LimitFlags = active_processes | job_memory | kill_on_close
    limits.BasicLimitInformation.ActiveProcessLimit = processes
    limits.JobMemoryLimit = gb * GB
    size = ctypes.sizeof(limits)
    if (
        not job
        or not kernel.SetInformationJobObject(job, extended, ctypes.byref(limits), size)
        or not kernel.AssignProcessToJobObject(job, kernel.GetCurrentProcess())
    ):
        raise ctypes.WinError(ctypes.get_last_error())
    return job


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--gb", type=int, default=6)
    parser.add_argument("--seconds", type=float, default=600)
    parser.add_argument("--processes", type=int, default=300)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    options = parser.parse_args()
    if not options.command:
        parser.error("which program?")
    # Whatever happens to this process, all others end with it on Windows.
    job = limited_here(options.gb, options.processes)
    try:
        code = subprocess.run(options.command, timeout=options.seconds, check=False).returncode
    except subprocess.TimeoutExpired:
        print(f"this took more than {options.seconds:g} seconds", file=sys.stderr, flush=True)
        code = 124
    del job
    return code


if __name__ == "__main__":
    sys.exit(main())
