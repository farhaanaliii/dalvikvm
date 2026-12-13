#!/usr/bin/env python3
"""Single source of truth for the version is Cargo.toml [package] version.

Usage: python3 scripts/bump-version.py 0.2.0

Syncs every other place that repeats the version:
- Cargo.lock (the dalvikvm package entry, via cargo update -p dalvikvm)
- README.md version badge and version-output example
- CHANGELOG.md (renames [Unreleased] to the new version with today's date)

It does not commit, tag, or release. Review the diff, commit, then tag
v<version> and push the tag to trigger the release workflow.
"""

import re
import subprocess
import sys
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> None:
    if len(sys.argv) != 2 or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        sys.exit("usage: bump-version.py X.Y.Z")
    version = sys.argv[1]

    cargo = ROOT / "Cargo.toml"
    text = cargo.read_text()
    text, count = re.subn(r'(?m)^version = "[^"]+"', f'version = "{version}"', text, count=1)
    assert count == 1, "Cargo.toml package version not found"
    cargo.write_text(text)

    readme = ROOT / "README.md"
    text = readme.read_text()
    text, count = re.subn(r"badge/version-[0-9.]+-", f"badge/version-{version}-", text, count=1)
    assert count == 1, "README.md version badge not found"
    text, count = re.subn(r"(?m)^dalvikvm [0-9]+\.[0-9]+\.[0-9]+ \(independent Dalvik VM in Rust\)$", f"dalvikvm {version} (independent Dalvik VM in Rust)", text, count=1)
    assert count == 1, "README.md version-output example not found"
    readme.write_text(text)

    changelog = ROOT / "CHANGELOG.md"
    text = changelog.read_text()
    if "## [Unreleased]" in text:
        text = text.replace(
            "## [Unreleased]",
            f"## [Unreleased]\n\n## [{version}] - {date.today().isoformat()}",
            1,
        )
        changelog.write_text(text)

    subprocess.run(["cargo", "update", "-p", "dalvikvm"], cwd=ROOT, check=True)
    print(f"version set to {version} in Cargo.toml, Cargo.lock, README.md, CHANGELOG.md")
    print("next: review diff, commit, tag v" + version + ", push tag for draft release")


if __name__ == "__main__":
    main()
