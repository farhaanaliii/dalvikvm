#!/usr/bin/env python3
"""Render README.md and docs/*.md from templates.

One source: Cargo.toml [package] version plus
[package.metadata.dalvikvm] pinned_rev. Templates are
README.template.md and docs-src/*.md; they use {{version}},
{{version_short}}, {{version_badge}}, {{tag}}, {{rev}} and
{{rev_short}}. Generated files are committed so GitHub markdown
reads correctly. Edit templates, then run this script.
Historical facts (old changelog, release notes, shipped counts)
stay literal in templates and are never templated.
{{DIAGRAM}} is a website-only marker and passes through.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PASSTHROUGH = {"DIAGRAM"}


def values(root=ROOT, version=None, rev=None):
    cargo = (root / "Cargo.toml").read_bytes().decode("utf-8").replace("\r\n", "\n")
    version = version or re.search(r'(?m)^version = "([^"]+)"', cargo).group(1)
    rev = rev or re.search(r'(?m)^pinned_rev = "([0-9a-f]{40})"', cargo).group(1)
    pre = re.search(r"-(beta|rc)\.(\d+)$", version)
    return {
        "version": version,
        "version_short": f"{pre.group(1)}.{pre.group(2)}" if pre else version,
        "version_badge": version.replace("-", "--"),
        "tag": f"v{version}",
        "rev": rev,
        "rev_short": rev[:7],
    }


def render_text(text, vals):
    def sub(match):
        name = match.group(1)
        if name in PASSTHROUGH:
            return match.group(0)
        if name not in vals:
            raise SystemExit(f"render-docs: unknown placeholder {{{{{name}}}}}")
        return vals[name]
    return re.sub(r"\{\{([a-z_]+)\}\}", sub, text)


def outputs(root=ROOT, vals=None):
    vals = vals or values(root)
    pairs = [(root / "README.template.md", root / "README.md")]
    pairs += [(p, root / "docs" / p.name) for p in sorted((root / "docs-src").glob("*.md"))]
    rendered = {}
    for src, dst in pairs:
        header = (f"<!-- Generated from {src.relative_to(root).as_posix()} by "
                  f"scripts/render-docs.py. Edit the template, not this file. -->\n\n")
        template = src.read_bytes().decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")
        rendered[dst] = header + render_text(template, vals)
    return rendered


def main():
    check = "--check" in sys.argv[1:]
    stale = []
    for dst, text in outputs().items():
        if check:
            current = dst.read_bytes().decode("utf-8").replace("\r\n", "\n").replace("\r", "\n") if dst.exists() else None
            if current != text:
                stale.append(dst.relative_to(ROOT))
        else:
            dst.parent.mkdir(exist_ok=True)
            dst.write_bytes(text.encode("utf-8"))
    if stale:
        print("stale generated docs, run scripts/render-docs.py: "
              + ", ".join(map(str, stale)), file=sys.stderr)
        sys.exit(1)
    print(f"{'checked' if check else 'rendered'} README.md and docs/*.md "
          f"from templates ({values()['version']}, rev {values()['rev_short']})")


if __name__ == "__main__":
    main()
