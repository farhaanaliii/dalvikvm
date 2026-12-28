#!/usr/bin/env python3
"""Verify every repeated version matches Cargo.toml, the single source.

Places checked: Cargo.lock dalvikvm entry, README.md badge,
version-output example and archive names, docs/*.md, website/
(generator, template, assets, README), CHANGELOG.md latest release
heading. Historical release notes and old changelog headings are
excluded. Run in CI and before tagging. `--list` prints every repeat.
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
    scoped = [ROOT / "README.md", *sorted((ROOT / "docs").glob("*.md"))]
    scoped += [path for path in sorted((ROOT / "website").rglob("*"))
               if path.is_file() and "dist" not in path.parts]
    pattern = re.compile(r"\d+\.\d+\.\d+(?:--[0-9A-Za-z.]+|-[0-9A-Za-z.]+)?")
    repeats = []
    for path in scoped:
        for found in pattern.findall(path.read_text(errors="ignore")):
            normalized = found.replace("--", "-")
            # Only dalvikvm-shaped repeats: current version family or beta/rc tags.
            if normalized == version or re.search(r"-(beta|rc)\.", normalized):
                repeats.append((path.relative_to(ROOT), normalized))
                if normalized != version:
                    bad[f"{path.relative_to(ROOT)} repeat"] = normalized
    if bad:
        for name, found in bad.items():
            print(f"{name}: {found} != Cargo.toml {version}", file=sys.stderr)
        sys.exit(1)
    if "--list" in sys.argv[1:]:
        for path, found in repeats:
            print(f"{path}: {found}")
    print(f"version {version} consistent in Cargo.toml, Cargo.lock, README.md, "
          f"docs/, website/, CHANGELOG.md ({len(repeats)} repeats)")


if __name__ == "__main__":
    main()
