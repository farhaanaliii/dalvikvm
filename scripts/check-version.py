#!/usr/bin/env python3
"""Verify every repeated version matches Cargo.toml, the single source.

Places checked: Cargo.lock dalvikvm entry, README.md badge and
version-output example,
CHANGELOG.md latest release heading. Run in CI and before tagging.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def find(pattern: str, text: str, place: str) -> str:
    match = re.search(pattern, text)

    if match is None:
        print(f"{place}: version pattern not found, cannot verify", file=sys.stderr)
        sys.exit(1)

    return match.group(1)


def main() -> None:
    cargo = (ROOT / "Cargo.toml").read_text()
    version = find(r'(?m)^version = "([^"]+)"', cargo, "Cargo.toml")

    lock = (ROOT / "Cargo.lock").read_text()
    lock_version = find(r'(?ms)^name = "dalvikvm"\nversion = "([^"]+)"', lock, "Cargo.lock")

    readme = (ROOT / "README.md").read_text()
    badge_version = find(r"badge/version-(.+?)-blue", readme, "README.md badge").replace("--", "-")
    example_version = find(r"(?m)^dalvikvm ([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.]+)?) \(independent Dalvik VM in Rust\)$", readme, "README.md version example")

    changelog = (ROOT / "CHANGELOG.md").read_text()
    changelog_version = find(r"(?m)^## \[(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\]", changelog, "CHANGELOG.md")

    places = {
        "Cargo.lock": lock_version,
        "README.md badge": badge_version,
        "README.md version example": example_version,
        "CHANGELOG.md": changelog_version,
    }
    bad = {name: found for name, found in places.items() if found != version}
    if bad:
        for name, found in bad.items():
            print(f"{name}: {found} != Cargo.toml {version}", file=sys.stderr)
        sys.exit(1)
    print(f"version {version} consistent in Cargo.toml, Cargo.lock, README.md, CHANGELOG.md")


if __name__ == "__main__":
    main()
