#!/usr/bin/env python3
"""Prints the release notes of the workspace's version, for the release workflow:
python3 scripts/release-notes.py [<tag>]

They are the section of docs/src/release-notes.md under the version's heading. Fails if
there is none, or if a tag is given and is not v<version>, so a release never goes out
under the wrong number or with no notes.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main():
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'^\[workspace\.package\][^\[]*?^version = "([^"]+)"', cargo, re.M).group(1)
    if len(sys.argv) > 1 and sys.argv[1] != f"v{version}":
        sys.exit(f"release-notes: the tag is {sys.argv[1]}, and Cargo.toml's version is {version}")
    text = (ROOT / "docs/src/release-notes.md").read_text(encoding="utf-8")
    section = re.search(rf"^## {re.escape(version)}\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if section is None or not section.group(1).strip():
        sys.exit(f"release-notes: docs/src/release-notes.md has no section {version}")
    sys.stdout.buffer.write((section.group(1).strip() + "\n").encode("utf-8"))


if __name__ == "__main__":
    main()
