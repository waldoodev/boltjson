"""Makes the links in the README work outside of GitHub.

PyPI shows the README too, but there, `docs/repair.md` leads nowhere. The release workflow runs this before it builds the
packages. The file in the repository stays as it is.

Usage: python tools/build/absolute_links.py [--print]
"""
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def absolute(text, repository, version):
    """Links go to the pages for this version, and pictures to the files themselves."""
    files = repository.replace("https://github.com/", "https://raw.githubusercontent.com/")

    def link(found):
        start, path, end = found.groups()
        is_picture = path.endswith((".svg", ".png", ".gif"))
        return f"{start}{files if is_picture else repository + '/blob'}/v{version}/{path}{end}"

    # What starts with a name of a file or folder, and not with `https:` or `#`.
    text = re.sub(r"(\]\()((?!https?:|#)[^)\s]+)(\))", link, text)
    return re.sub(r"((?:src|srcset|href)=\")((?!https?:|#)[^\"]+)(\")", link, text)


def main():
    package = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]
    path = ROOT / "README.md"
    text = absolute(path.read_text(encoding="utf-8"), package["repository"], package["version"])
    if "--print" in sys.argv:
        sys.stdout.reconfigure(encoding="utf-8")
        print(text)
    else:
        path.write_text(text, encoding="utf-8", newline="\n")


main()
