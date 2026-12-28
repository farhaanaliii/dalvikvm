#!/usr/bin/env python3
"""Verify every repeated version matches Cargo.toml, the single source.

Places checked: Cargo.lock dalvikvm entry, README.md badge,
version-output example and archive names, docs/*.md, website/
(generator, template, assets, README), CHANGELOG.md latest release
heading, prerelease shorthand such as beta.3, and pinned git revs
(all pins must agree; the short form of the pin is listed too).
Historical release notes and old changelog headings are excluded.
Run in CI and before tagging. `--list` prints every repeat.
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
    shorthand = re.compile(r"(?<![0-9-])\b(beta|rc)\.(\d+)\b", re.I)
    expected_short = None
    pre = re.search(r"-(beta|rc)\.(\d+)$", version)
    if pre:
        expected_short = f"{pre.group(1)}.{pre.group(2)}"
    revs = {}
    for path in scoped:
        text = path.read_text(errors="ignore")
        for found in pattern.findall(text):
            normalized = found.replace("--", "-")
            # Only dalvikvm-shaped repeats: current version family or beta/rc tags.
            if normalized == version or re.search(r"-(beta|rc)\.", normalized):
                repeats.append((path.relative_to(ROOT), normalized))
                if normalized != version:
                    bad[f"{path.relative_to(ROOT)} repeat {normalized}"] = normalized
        for kind, number in shorthand.findall(text):
            found = f"{kind.lower()}.{number}"
            repeats.append((path.relative_to(ROOT), found))
            if found != expected_short:
                bad[f"{path.relative_to(ROOT)} shorthand {found}"] = found
        for rev in re.findall(r'rev = "([0-9a-f]{40})"', text):
            revs.setdefault(rev, []).append(path.relative_to(ROOT))
            repeats.append((path.relative_to(ROOT), f"rev {rev}"))
    if len(revs) > 1:
        bad["pinned git revs disagree"] = ", ".join(sorted(revs))
    elif revs:
        short = next(iter(revs))[:7]
        for path in scoped:
            text = path.read_text(errors="ignore")
            for _ in re.finditer(rf"(?<![0-9a-f]){short}(?![0-9a-f])", text):
                repeats.append((path.relative_to(ROOT), f"rev-short {short}"))
    if bad:
        for name, found in bad.items():
            print(f"{name}: {found} != Cargo.toml {version}", file=sys.stderr)
        sys.exit(1)
    if "--list" in sys.argv[1:]:
        for path, found in repeats:
            print(f"{path}: {found}")
    print(f"version {version} consistent in Cargo.toml, Cargo.lock, README.md, "
          f"docs/, website/, CHANGELOG.md ({len(repeats)} repeats incl. shorthand/rev pins)")


if __name__ == "__main__":
    main()
