#!/usr/bin/env python3
"""Verify the one version source and generated docs agree.

Cargo.toml [package] version + [package.metadata.dalvikvm]
pinned_rev feed scripts/render-docs.py templates. This checks
Cargo.lock, the CHANGELOG latest heading, and that committed
README.md/docs/*.md exactly match the rendered templates (so no
placeholder leaks and no hand-edited repeats). Historical
changelog/release-notes literals are not checked.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main():
    cargo = (ROOT / "Cargo.toml").read_bytes().decode("utf-8").replace("\r\n", "\n")
    version = re.search(r'(?m)^version = "([^"]+)"', cargo).group(1)
    lock = re.search(r'(?ms)^name = "dalvikvm"\nversion = "([^"]+)"',
                     (ROOT / "Cargo.lock").read_bytes().decode("utf-8").replace("\r\n", "\n")).group(1)
    changelog = re.search(r"(?m)^## \[(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\]",
                          (ROOT / "CHANGELOG.md").read_bytes().decode("utf-8").replace("\r\n", "\n")).group(1)
    bad = [f"{name} {found} != Cargo.toml {version}"
           for name, found in [("Cargo.lock", lock), ("CHANGELOG.md", changelog)]
           if found != version]
    if bad:
        print("\n".join(bad), file=sys.stderr)
        sys.exit(1)
    subprocess.run([sys.executable, str(ROOT / "scripts/render-docs.py"), "--check"],
                   check=True)
    print(f"version {version} single-sourced in Cargo.toml; generated docs current")


if __name__ == "__main__":
    main()
