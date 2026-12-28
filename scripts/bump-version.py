#!/usr/bin/env python3
"""Single source of truth for the version is Cargo.toml [package] version.

Usage: python3 scripts/bump-version.py 0.2.0-beta.1
       python3 scripts/bump-version.py --rev <40-hex-commit> 0.2.0-beta.1

Syncs every other place that repeats the version:
- Cargo.lock (the dalvikvm package entry, via cargo update -p dalvikvm)
- README.md badge, version-output example and release archive names
- docs/*.md guides and reference summaries (banner, archive names,
  prerelease shorthand such as beta.3, and pinned git revs with --rev)
- website/ generator, template, assets and README (the generator reads
  Cargo.toml for the footer/header version, so it needs no repeat)
- CHANGELOG.md (adds the new version heading under [Unreleased])

Historical release notes and old changelog headings never change.
The release workflow and binary banner read Cargo.toml, so they carry
no hardcoded repeat; the workflow derives archive names, checksums,
prerelease flag and the tag check from the pushed tag. There is no
installer script; release archive names in README and docs are the
installer-facing repeats.

Still manual, by design: the new .github/release-notes/v<version>.md
file and its compare link, the CHANGELOG.md body under the new
heading, docs wording that contrasts the downloadable release with
dev, test counts, binary sizes, and Built date/rustc example lines.
The tag itself is created by hand after the bump commit lands; a
pinned rev can only be synced once that commit exists, hence --rev.

Dry run, writes nothing:
  python3 scripts/bump-version.py --dry-run 0.2.0-beta.1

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


def shorthand(version: str) -> str | None:
    match = re.search(r"-(beta|rc)\.(\d+)$", version)
    return f"{match.group(1)}.{match.group(2)}" if match else None


def main() -> None:
    args = sys.argv[1:]
    dry_run = "--dry-run" in args
    args = [arg for arg in args if arg != "--dry-run"]
    new_rev = None
    if "--rev" in args:
        at = args.index("--rev")
        if at + 1 >= len(args) or not re.fullmatch(r"[0-9a-f]{40}", args[at + 1]):
            sys.exit("usage: bump-version.py [--dry-run] [--rev <40-hex-commit>] X.Y.Z[-prerelease]")
        new_rev = args[at + 1]
        args = args[:at] + args[at + 2:]
    if len(args) != 1 or not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?", args[0]):
        sys.exit("usage: bump-version.py [--dry-run] [--rev <40-hex-commit>] X.Y.Z[-prerelease]")

    version = args[0]
    old_version = re.search(r'(?m)^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text()).group(1)
    old_short, new_short = shorthand(old_version), shorthand(version)
    if old_short and not new_short:
        sys.exit(f"bump-version: docs use {old_short} shorthand; a stable {version} needs that wording rewritten by hand first, nothing was written")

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
    if "## [Unreleased]" not in changelog_text or f"## [{version}]" in changelog_text:
        sys.exit("bump-version: CHANGELOG.md needs [Unreleased] and no existing heading for the new version, nothing was written")
    changelog_text = changelog_text.replace(
        "## [Unreleased]",
        f"## [Unreleased]\n\n## [{version}] - {date.today().isoformat()}",
        1,
    )

    texts = {path: (readme_text if path == readme else path.read_text(errors="ignore")) for path in scoped_files()}
    old_revs = sorted({rev for text in texts.values() for rev in re.findall(r'rev = "([0-9a-f]{40})"', text)})
    if new_rev and len(old_revs) != 1:
        sys.exit(f"bump-version: expected one pinned rev to replace, found {old_revs}, nothing was written")

    def sync(text: str) -> tuple[str, int]:
        count = text.count(old_version) + text.count(old_version.replace("-", "--"))
        text = text.replace(old_version, version).replace(old_version.replace("-", "--"), version.replace("-", "--"))
        if old_short and new_short and old_short != new_short:
            pattern = re.compile(rf"(?<![0-9-])\b{re.escape(old_short)}\b", re.I)
            text, found = pattern.subn(lambda m: new_short.capitalize() if m.group(0)[0].isupper() else new_short, text)
            count += found
        if new_rev:
            old_rev = old_revs[0]
            count += text.count(old_rev)
            text = text.replace(old_rev, new_rev)
            text, found = re.subn(rf"(?<![0-9a-f]){old_rev[:7]}(?![0-9a-f])", new_rev[:7], text)
            count += found
        return text, count

    scoped = []
    for path, text in texts.items():
        synced, count = sync(text)
        if path == readme:
            count += 2  # badge and banner, already replaced above
        if count or synced != text:
            scoped.append((path, synced, count))
    if dry_run:
        print(f"dry run: {old_version} -> {version}, nothing written")
        print("  Cargo.toml: 1, Cargo.lock: 1 (cargo update), CHANGELOG.md: new heading")
        for path, _, count in scoped:
            print(f"  {path.relative_to(ROOT)}: {count}")
        if old_revs and not new_rev:
            print(f"  pinned rev {old_revs[0]} unchanged; pass --rev <new commit> once it exists")
        print(f"  manual: .github/release-notes/v{version}.md + compare link, CHANGELOG body,")
        print("          dev-vs-release wording, test counts, binary sizes, Built lines, tag")
        return
    cargo.write_text(cargo_text)
    changelog.write_text(changelog_text)
    for path, text, _ in scoped:
        path.write_text(text)
    subprocess.run(["cargo", "update", "-p", "dalvikvm"], cwd=ROOT, check=True)
    print(f"version set to {version} in Cargo.toml, Cargo.lock, README.md, docs/, website/, CHANGELOG.md")
    if old_revs and not new_rev:
        print(f"pinned rev {old_revs[0]} unchanged; rerun with --rev <new commit> once it exists")
    print(f"manual: .github/release-notes/v{version}.md, CHANGELOG body, counts/sizes/Built lines")
    print("next: review diff, commit, tag v" + version + ", push tag for draft release")


if __name__ == "__main__":
    main()
