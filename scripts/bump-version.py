#!/usr/bin/env python3
"""Single source of truth for the version is Cargo.toml [package] version.

Usage: python3 scripts/bump-version.py 0.2.0
       python3 scripts/bump-version.py 0.1.0-beta.1

Syncs every other place that repeats the version:
- Cargo.lock (the dalvikvm package entry, via cargo update -p dalvikvm)
- README.md version badge and version-output example
- CHANGELOG.md (renames [Unreleased] to the new version with today's date)

It does not commit, tag, or release. Review the diff, commit, then tag
v<version> and push the tag to trigger the release workflow.
"""

import re
import shutil
import subprocess
import sys
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def replace_once(pattern: str, replacement: str, text: str, place: str) -> str:
    text, count = re.subn(pattern, replacement, text, count=1)

    if count != 1:
        sys.exit(f"bump-version: {place} not found, nothing was written")

    return text


def main() -> None:
    if len(sys.argv) != 2 or not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?", sys.argv[1]):
        sys.exit("usage: bump-version.py X.Y.Z[-prerelease]")

    version = sys.argv[1]

    if shutil.which("cargo") is None:
        sys.exit("bump-version: cargo is not on PATH, nothing was written")

    cargo = ROOT / "Cargo.toml"
    readme = ROOT / "README.md"
    changelog = ROOT / "CHANGELOG.md"
    cargo_text = replace_once(r'(?m)^version = "[^"]+"', f'version = "{version}"', cargo.read_text(), "Cargo.toml package version")
    badge_version = version.replace("-", "--")
    readme_text = replace_once(r"badge/version-.+?-blue", f"badge/version-{badge_version}-blue", readme.read_text(), "README.md version badge")
    readme_text = replace_once(r"(?m)^dalvikvm [0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.]+)? \(independent Dalvik VM in Rust\)$", f"dalvikvm {version} (independent Dalvik VM in Rust)", readme_text, "README.md version-output example")
    changelog_text = changelog.read_text()

    if "## [Unreleased]" in changelog_text:
        changelog_text = changelog_text.replace(
            "## [Unreleased]",
            f"## [Unreleased]\n\n## [{version}] - {date.today().isoformat()}",
            1,
        )

    cargo.write_text(cargo_text)
    readme.write_text(readme_text)
    changelog.write_text(changelog_text)
    subprocess.run(["cargo", "update", "-p", "dalvikvm"], cwd=ROOT, check=True)
    print(f"version set to {version} in Cargo.toml, Cargo.lock, README.md, CHANGELOG.md")
    print("next: review diff, commit, tag v" + version + ", push tag for draft release")


if __name__ == "__main__":
    main()
