#!/usr/bin/env python3
"""Bump the one version source; everything else renders from it.

Usage: python3 scripts/bump-version.py [--dry-run] [--rev <40-hex>] X.Y.Z[-pre]

Writes only: Cargo.toml version (and pinned_rev with --rev),
Cargo.lock via cargo update, CHANGELOG new heading, then renders
README.md and docs/*.md from templates (scripts/render-docs.py).
No repeat hunting. Historical literals never change.
Manual still: release-notes file + compare link, changelog body,
dev-vs-release wording, counts/sizes/Built lines, the tag itself.
A stable bump while templates use {{version_short}} prerelease
wording is refused until that wording is rewritten.
"""
import importlib.util, re, shutil, subprocess, sys
from datetime import date
from pathlib import Path
ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("render_docs", ROOT / "scripts/render-docs.py")
render_docs = importlib.util.module_from_spec(spec); spec.loader.exec_module(render_docs)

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
    version = args[0]; old = render_docs.values()
    templates = [ROOT / "README.template.md", *sorted((ROOT / "docs-src").glob("*.md"))]
    if re.search(r"-(beta|rc)\.", old["version"]) and not re.search(r"-(beta|rc)\.", version):
        if any("{{version_short}}" in p.read_text() for p in templates):
            sys.exit("bump-version: templates use {{version_short}} prerelease wording; rewrite it for stable first, nothing written")
    changelog = (ROOT / "CHANGELOG.md").read_text()
    if "## [Unreleased]" not in changelog or f"## [{version}]" in changelog:
        sys.exit("bump-version: CHANGELOG.md needs [Unreleased] and no heading for the new version, nothing written")
    vals = render_docs.values(version=version, rev=rev or old["rev"])
    rendered = render_docs.outputs(vals=vals)
    changed = [str(p.relative_to(ROOT)) for p, text in rendered.items() if not p.exists() or p.read_text() != text]
    if dry:
        print(f"dry run: {old['version']} -> {version}, rev {vals['rev_short']}, nothing written")
        print("  writes: Cargo.toml, Cargo.lock, CHANGELOG heading, rendered: " + (", ".join(changed) or "none"))
        print(f"  manual: .github/release-notes/v{version}.md, changelog body, dev wording, counts/sizes/Built lines, tag")
        return
    if shutil.which("cargo") is None:
        sys.exit("bump-version: cargo not on PATH, nothing written")
    cargo = ROOT / "Cargo.toml"
    text = re.sub(r'(?m)^version = "[^"]+"', f'version = "{version}"', cargo.read_text(), count=1)
    if rev:
        text = re.sub(r'(?m)^pinned_rev = "[0-9a-f]{40}"', f'pinned_rev = "{rev}"', text, count=1)
    cargo.write_text(text)
    (ROOT / "CHANGELOG.md").write_text(changelog.replace("## [Unreleased]", f"## [Unreleased]\n\n## [{version}] - {date.today().isoformat()}", 1))
    for path, text in rendered.items(): path.write_text(text)
    subprocess.run(["cargo", "update", "-p", "dalvikvm"], cwd=ROOT, check=True)
    print(f"version {version} in Cargo.toml; rendered {len(changed)} generated files")
    print(f"manual: .github/release-notes/v{version}.md, changelog body, counts/sizes/Built lines")
    print(f"next: review diff, commit, tag v{version}, push tag")

if __name__ == "__main__": main()
