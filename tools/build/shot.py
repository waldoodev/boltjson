"""Takes pictures of SVG files with the browser that comes with Windows, to look at them.

Usage: python -I tools/build/shot.py FOLDER FILE.svg[@MILLISECONDS] ...

Animations are shown as they are after so many milliseconds, or at their end.
"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

EDGE = Path("C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe")


def shot(folder, name):
    file, _, at = name.partition("@")
    file = Path(file).resolve()
    width, height = re.search(r'width="(\d+)" height="(\d+)"', file.read_text(encoding="utf-8")).groups()
    picture = folder / f"{file.stem}{'-' + at if at else ''}.png"
    picture.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        command = [EDGE, "--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars",
                   f"--user-data-dir={profile}", f"--window-size={width},{height}",
                   f"--virtual-time-budget={at or 20000}", f"--screenshot={picture}", file.as_uri()]
        process = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            # It has taken the picture long ago, but does not always end.
            subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"], capture_output=True)
    print(picture if picture.exists() else f"no picture of {file.name}")


folder = Path(sys.argv[1])
folder.mkdir(parents=True, exist_ok=True)
for name in sys.argv[2:]:
    shot(folder, name)
