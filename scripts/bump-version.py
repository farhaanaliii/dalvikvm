#!/usr/bin/env python3
"""Bump the version in Cargo and the known current-version files.

Usage: python3 scripts/bump-version.py [--dry-run] [--rev <40-hex>] X.Y.Z[-pre]

Single docs source: README.md and docs/*.md carry the real current
version. This replaces exact old forms (version, badge, short
prerelease, tag, pinned rev) in those known files only, with a
per-file count. CHANGELOG history is untouched except the new
heading. --dry-run prints counts and writes nothing.
Manual still: release-notes file, changelog body, wording, tag.
"""
import re, shutil, subprocess, sys
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KNOWN = [ROOT / "README.md", *sorted((ROOT / "docs").glob("*.md"))]
# Workspace crates version in lockstep: every manifest carries
# the package version and path-dependency version pins.
MANIFESTS = [ROOT / "Cargo.toml",
             *[ROOT / "crates" / crate / "Cargo.toml"
               for crate in ["dalvikvm-ir", "dalvikvm-dex", "dalvikvm-smali", "dalvikvm-cli"]]]


def forms(version, rev):
    pre = re.search(r"-(beta|rc)\.(\d+)$", version)
    out = [f"v{version}", version.replace("-", "--"), version]
    if pre:
        out.append(f"{pre.group(1)}.{pre.group(2)}")
    return out + [rev, rev[:7]]


def main():
    args = sys.argv[1:]; dry = "--dry-run" in args
    args = [a for a in args if a != "--dry-run"]; rev = None
    if "--rev" in args:
        at = args.index("--rev")
        if at + 1 >= len(args) or not re.fullmatch(r"[0-9a-f]{40}", args[at + 1]):
            sys.exit("usage: bump-version.py [--dry-run] [--rev <40-hex-commit>] X.Y.Z[-prerelease]")
        rev = args[at + 1]; args = args[:at] + args[at + 2:]
    if len(args) != 1 or not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?", args[0]):
        sys.exit("usage: bump-version.py [--dry-run] [--rev <40-hex-commit>] X.Y.Z[-prerelease]")
    version = args[0]
    cargo = (ROOT / "Cargo.toml").read_text()
    old_version = re.search(r'(?m)^version = "([^"]+)"', cargo).group(1)
    old_rev = re.search(r'(?m)^pinned_rev = "([0-9a-f]{40})"', cargo).group(1)
    old_forms = forms(old_version, old_rev)
    new_forms = forms(version, rev or old_rev)
    if len(old_forms) != len(new_forms):
        sys.exit("bump-version: prerelease form changed; rewrite short-version wording manually first, nothing written")
    changelog = (ROOT / "CHANGELOG.md").read_text()
    if "## [Unreleased]" not in changelog or f"## [{version}]" in changelog:
        sys.exit("bump-version: CHANGELOG.md needs [Unreleased] and no heading for the new version, nothing written")
    changed = {}
    for path in KNOWN:
        text = path.read_text(); counts = []
        for old, new in zip(old_forms, new_forms):
            if old == new:
                continue
            pattern = re.compile(r"(?<![0-9A-Za-z.])" + re.escape(old) + r"(?![0-9A-Za-z])")
            text, count = pattern.subn(new, text)
            if count:
                counts.append(f"{old}->{new} x{count}")
        if counts:
            changed[path] = (text, counts)
    for path in MANIFESTS:
        count = path.read_text().count(f'"{old_version}"')
        if count:
            print(f"  {path.relative_to(ROOT)}: {old_version}->{version} x{count}")
    print(f"{'dry run: ' if dry else ''}{old_version} -> {version}, rev {(rev or old_rev)[:7]}")
    for path, (_, counts) in changed.items():
        print(f"  {path.relative_to(ROOT)}: " + ", ".join(counts))
    print(f"  manual: .github/release-notes/v{version}.md, changelog body, wording, counts/sizes, tag")
    if dry:
        print("  nothing written")
        return
    if shutil.which("cargo") is None:
        sys.exit("bump-version: cargo not on PATH, nothing written")
    for path in MANIFESTS:
        path.write_text(path.read_text().replace(f'"{old_version}"', f'"{version}"'))
    if rev:
        text = (ROOT / "Cargo.toml").read_text()
        text = re.sub(r'(?m)^pinned_rev = "[0-9a-f]{40}"', f'pinned_rev = "{rev}"', text, count=1)
        (ROOT / "Cargo.toml").write_text(text)
    (ROOT / "CHANGELOG.md").write_text(changelog.replace("## [Unreleased]", f"## [Unreleased]\n\n## [{version}] - {date.today().isoformat()}", 1))
    for path, (text, _) in changed.items():
        path.write_text(text)
    subprocess.run(["cargo", "update", "-p", "dalvikvm", "-p", "dalvikvm-ir", "-p", "dalvikvm-dex", "-p", "dalvikvm-smali", "-p", "dalvikvm-cli"], cwd=ROOT, check=True)
    print(f"next: review diff, commit, tag v{version}, push tag")


if __name__ == "__main__":
    main()
