#!/usr/bin/env python3
"""Single source of truth for the version is Cargo.toml [package] version.

Usage: python3 scripts/bump-version.py 0.2.0
       python3 scripts/bump-version.py 0.1.0-beta.1

Syncs every other place that repeats the version:
- Cargo.lock (the dalvikvm package entry, via cargo update -p dalvikvm)
- README.md badge, version-output example and release archive names
- docs/*.md guides and reference summaries (banner and archive names)
- website/ generator, template, assets and README
- CHANGELOG.md (adds the new version heading under [Unreleased])

Historical release notes and old changelog headings never change.
The release workflow and binary banner read Cargo.toml, so they carry
no hardcoded repeat. There is no installer script; release archive
names in README and docs are the installer-facing repeats.

Dry run, writes nothing:
  python3 scripts/bump-version.py --dry-run 0.2.0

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


def scoped_files() -> list[Path]:
    files = [ROOT / "README.md"]
    files += sorted((ROOT / "docs").glob("*.md"))
    files += [path for path in sorted((ROOT / "website").rglob("*"))
              if path.is_file() and "dist" not in path.parts]
    return files


def main() -> None:
    args = sys.argv[1:]
    dry_run = args[:1] == ["--dry-run"]
    if dry_run:
        args = args[1:]
    if len(args) != 1 or not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?", args[0]):
        sys.exit("usage: bump-version.py [--dry-run] X.Y.Z[-prerelease]")

    version = args[0]
    old_version = re.search(r'(?m)^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text()).group(1)

    if not dry_run and shutil.which("cargo") is None:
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

    scoped = []
    for path in scoped_files():
        if path == readme:
            continue
        text = path.read_text(errors="ignore")
        count = text.count(old_version) + text.count(old_version.replace("-", "--"))
        if count:
            scoped.append((path, text.replace(old_version, version)
                           .replace(old_version.replace("-", "--"), version.replace("-", "--")), count))
    readme_count = readme_text.count(version) + readme_text.count(version.replace("-", "--")) + readme_text.count(old_version)
    if dry_run:
        print(f"dry run: {old_version} -> {version}, nothing written")
        print(f"  Cargo.toml: 1, Cargo.lock: 1 (cargo update), CHANGELOG.md: new heading")
        print(f"  README.md: {readme_count} repeats (badge, banner, archive names)")
        for path, _, count in scoped:
            print(f"  {path.relative_to(ROOT)}: {count}")
        return
    cargo.write_text(cargo_text)
    readme.write_text(readme_text.replace(old_version, version))
    changelog.write_text(changelog_text)
    for path, text, _ in scoped:
        path.write_text(text)
    subprocess.run(["cargo", "update", "-p", "dalvikvm"], cwd=ROOT, check=True)
    print(f"version set to {version} in Cargo.toml, Cargo.lock, README.md, docs/, website/, CHANGELOG.md")
    print("next: review diff, commit, tag v" + version + ", push tag for draft release")


if __name__ == "__main__":
    main()
