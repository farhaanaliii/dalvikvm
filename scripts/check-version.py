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


def main() -> None:
    cargo = (ROOT / "Cargo.toml").read_text()
    version = re.search(r'(?m)^version = "([^"]+)"', cargo).group(1)

    lock = (ROOT / "Cargo.lock").read_text()
    lock_version = re.search(r'(?ms)^name = "dalvikvm"\nversion = "([^"]+)"', lock).group(1)

    readme = (ROOT / "README.md").read_text()
    badge_version = re.search(r"badge/version-([0-9.]+)-", readme).group(1)
    example_version = re.search(r"(?m)^dalvikvm ([0-9]+\.[0-9]+\.[0-9]+) \(independent Dalvik VM in Rust\)$", readme).group(1)

    changelog = (ROOT / "CHANGELOG.md").read_text()
    changelog_version = re.search(r"(?m)^## \[(\d+\.\d+\.\d+)\]", changelog).group(1)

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
