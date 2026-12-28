#!/usr/bin/env python3
"""Build the dalvikvm website from docs/ markdown.

One source: docs/*.md render on GitHub as markdown and here as the
website. Curated guides and reference summaries only; repo files such
as changelog, contributing, security and license stay GitHub links.
Output: website/dist (generated, never committed).
"""
import html, json, re, shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = Path(__file__).resolve().parent
DOCS = ROOT / "docs"
OUT = SITE / "dist"
GH = "https://github.com/farhaanaliii/dalvikvm"
VERSION = re.search(r'(?m)^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text()).group(1)

# group, title, markdown source, output page
PAGES = [
    ("Start", "Install", "install.md", "docs/install.html"),
    ("Start", "First run", "first-run.md", "docs/first-run.html"),
    ("Start", "Classpath", "classpath.md", "docs/classpath.html"),
    ("Start", "Examples", "examples.md", "docs/examples.html"),
    ("Embed", "Embedding in Rust", "embedding.md", "docs/embedding.html"),
    ("Embed", "IR builder", "ir-builder.md", "docs/ir-builder.html"),
    ("Reference", "Compatibility", "compatibility.md", "docs/compatibility.html"),
    ("Reference", "Canonical IR spec", "ir-spec.md", "docs/ir-spec.html"),
    ("Reference", "Opcode coverage", "opcode-coverage.md", "docs/opcode-coverage.html"),
]
PAGE_BY_MD = {src: page for _, _, src, page in PAGES}
PAGE_BY_MD["index.md"] = "index.html"

def slug(text):
    text = re.sub(r"`([^`]*)`", r"\1", text)
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")

def rewrite_link(url, src_dir, page_dir):
    if url.startswith(("http://", "https://", "mailto:", "#")):
        return url
    path, _, anchor = url.partition("#")
    if path.endswith(".html"):
        return url
    target = (Path(src_dir) / path).as_posix() if path else ""
    target = re.sub(r"(^|/)\./", r"\1", target)
    while "/../" in target:
        target = re.sub(r"[^/]+/\.\./", "", target, count=1)
    if target in PAGE_BY_MD:
        rel = Path(PAGE_BY_MD[target]).name if page_dir else PAGE_BY_MD[target]
        return rel + ("#" + anchor if anchor else "")
    if path:
        return f"{GH}/blob/main/{target}" + ("#" + anchor if anchor else "")
    return "#" + anchor

def inline(text, src_dir, page_dir):
    codes = []
    def stash(m):
        codes.append(m.group(1)); return f"\x00{len(codes)-1}\x00"
    text = re.sub(r"`([^`]+)`", stash, text)
    text = html.escape(text)
    text = re.sub(r"!\[([^\]]*)\]\(([^)]+)\)", r"\1", text)
    def link(m):
        return f'<a href="{html.escape(rewrite_link(html.unescape(m.group(2)), src_dir, page_dir), quote=True)}">{m.group(1)}</a>'
    text = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", link, text)
    text = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", text)
    text = re.sub(r"(?<!\w)\*([^*\n]+)\*(?!\w)", r"<em>\1</em>", text)
    text = re.sub(r"~~([^~]+)~~", r"<del>\1</del>", text)
    for i, c in enumerate(codes):
        text = text.replace(f"\x00{i}\x00", f"<code>{html.escape(c)}</code>")
    return text

KEYWORDS = (r"fn|let|mut|pub|struct|impl|enum|match|if|else|for|while|return|use|const|"
            r"static|void|class|public|private|new|int|long|boolean|true|false|null|"
            r"None|Some|Ok|Err|method|registers|super|end|cargo|git|cd")
TOKEN = re.compile(
    r"(?P<com>#[^\n]*|//[^\n]*)"
    r"|(?P<str>\"[^\"\n]*\"|'[^'\n]*')"
    r"|(?P<kw>\b(?:" + KEYWORDS + r")\b)"
    r"|(?P<num>\b\d[\d_]*\b)"
    r"|(?P<typ>\b[A-Z][A-Za-z0-9_]+\b)"
    r"|(?P<flag>--?[a-zA-Z][\w-]*)")

def highlight(code, lang):
    if lang in ("bash", "sh", "console", "terminal"):
        out = []
        for line in code.splitlines():
            if line.startswith("$ "):
                out.append('<span class="t-prompt">$</span> '
                           f'<span class="t-cmd">{html.escape(line[2:])}</span>')
            elif line.strip():
                out.append(f'<span class="t-out">{html.escape(line)}</span>')
            else:
                out.append("")
        return "\n".join(out)
    out, pos = [], 0
    for m in TOKEN.finditer(code):
        out.append(html.escape(code[pos:m.start()]))
        kind = m.lastgroup
        out.append(f'<span class="tok-{kind}">{html.escape(m.group())}</span>')
        pos = m.end()
    out.append(html.escape(code[pos:]))
    return "".join(out)

def code_block(lang, code):
    term = " terminal" if lang in ("bash", "sh", "console", "terminal") else ""
    return (f'<div class="codeblock{term}"><button class="copy" type="button">Copy</button>'
            f'<pre><code class="language-{html.escape(lang)}">{highlight(code, lang)}</code></pre></div>')

def diagram():
    boxes = [
        ("Classpath", ".dex / .smali, jar, apk, directory"),
        ("Frontends", "dex parser and smali parser"),
        ("Canonical Program IR", "interned ids, instruction indexes"),
        ("Linker + predecode", "targets resolved, caches baked in"),
        ("Register interpreter", "one execution path, no JIT"),
        ("Native Rust bodies", "class library as host code"),
    ]
    parts = ['<figure class="diagram" role="img" aria-label="Execution pipeline diagram">']
    for i, (title, sub) in enumerate(boxes):
        if i:
            parts.append('<div class="darrow" aria-hidden="true">&#8595;</div>')
        parts.append(f'<div class="dbox"><strong>{title}</strong><span>{sub}</span></div>')
    parts.append("<figcaption>Dex and smali lower to one IR and execute through "
                 "one interpreter. Builder and struct programs enter at the IR.</figcaption></figure>")
    return "".join(parts)

def render_md(md, src_dir, page_dir):
    lines, out, toc, i = md.splitlines(), [], [], 0
    seen = {}
    while i < len(lines):
        line = lines[i]
        if line.strip().startswith("```"):
            lang = line.strip()[3:].strip() or "text"; buf = []; i += 1
            while i < len(lines) and not lines[i].strip().startswith("```"):
                buf.append(lines[i]); i += 1
            i += 1
            if lang == "mermaid":
                out.append(diagram())
            else:
                out.append(code_block(lang, "\n".join(buf)))
            continue
        m = re.match(r"(#{1,6})\s+(.*)", line)
        if m:
            level, title = len(m.group(1)), m.group(2).strip()
            s = slug(title); seen[s] = seen.get(s, 0) + 1
            if seen[s] > 1: s = f"{s}-{seen[s]-1}"
            if level in (2, 3): toc.append((level, title, s))
            out.append(f'<h{level} id="{s}">{inline(title, src_dir, page_dir)}'
                       f'<a class="anchor" href="#{s}" aria-label="Link to this section">#</a></h{level}>')
            i += 1; continue
        if re.match(r"\s*(-{3,}|\*{3,})\s*$", line):
            out.append("<hr>"); i += 1; continue
        if line.strip().startswith("|") and i + 1 < len(lines) and re.match(r"\s*\|[\s:|-]+\|\s*$", lines[i+1]):
            head = [c.strip() for c in line.strip().strip("|").split("|")]; i += 2; rows = []
            while i < len(lines) and lines[i].strip().startswith("|"):
                rows.append([c.strip() for c in lines[i].strip().strip("|").split("|")]); i += 1
            th = "".join(f"<th>{inline(c, src_dir, page_dir)}</th>" for c in head)
            trs = "".join("<tr>" + "".join(f"<td>{inline(c, src_dir, page_dir)}</td>" for c in r) + "</tr>" for r in rows)
            out.append(f'<div class="tablewrap"><table><thead><tr>{th}</tr></thead><tbody>{trs}</tbody></table></div>')
            continue
        if line.strip().startswith(">"):
            buf = []
            while i < len(lines) and lines[i].strip().startswith(">"):
                buf.append(re.sub(r"^\s*>\s?", "", lines[i])); i += 1
            body = " ".join(b for b in buf if b.strip())
            m2 = re.match(r"\[!(NOTE|IMPORTANT|WARNING|TIP|CAUTION)\]\s*", body)
            label = f"<strong>{m2.group(1).title()}.</strong> " if m2 else ""
            if m2: body = body[m2.end():]
            out.append(f'<div class="callout">{label}{inline(body, src_dir, page_dir)}</div>')
            continue
        if re.match(r"\s*([-*+]|\d+\.)\s+", line):
            ordered = bool(re.match(r"\s*\d+\.", line)); items = []
            while i < len(lines) and re.match(r"\s*([-*+]|\d+\.)\s+", lines[i]):
                item = re.sub(r"^\s*([-*+]|\d+\.)\s+", "", lines[i]); i += 1
                while i < len(lines) and lines[i].startswith(("  ", "\t")) and lines[i].strip():
                    item += " " + lines[i].strip(); i += 1
                items.append(f"<li>{inline(item, src_dir, page_dir)}</li>")
            tag = "ol" if ordered else "ul"
            out.append(f"<{tag}>{''.join(items)}</{tag}>")
            continue
        if "img.shields.io" in line:
            i += 1; continue
        if not line.strip() or line.strip().startswith(("<div", "</div>", "<br")):
            i += 1; continue
        buf = [line.strip()]; i += 1
        while i < len(lines) and lines[i].strip() and not re.match(r"(#{1,6}\s|```|>|\s*([-*+]|\d+\.)\s|\|)", lines[i]):
            buf.append(lines[i].strip()); i += 1
        out.append(f"<p>{inline(' '.join(buf), src_dir, page_dir)}</p>")
    return "\n".join(out), toc


def sidebar(current, root):
    parts = ['<input class="search" id="search" type="search" placeholder="Search docs  ( / )" aria-label="Search docs">'
             '<div class="results" id="results"></div>']
    group = None
    for g, title, _, page in PAGES:
        if g != group:
            parts.append(f"<h4>{g}</h4>"); group = g
        on = ' class="on"' if page == current else ""
        parts.append(f'<a{on} href="{root}{page}">{title}</a>')
    return "".join(parts)

def footer(root):
    return f"""<footer><div class="footin"><div class="footgrid">
<div><div class="footbrand">dalvikvm</div>
<p>Run Dalvik dex without Android or a JDK. One Rust binary for
Windows and Linux, and a library for Rust programs that execute dex.</p>
<p>Beta software. Coverage is partial and failures are named, never faked.</p></div>
<div><h4>Product</h4><ul>
<li><a href="{root}docs/install.html">Install</a></li>
<li><a href="{GH}/releases">Download</a></li>
<li><a href="{root}docs/examples.html">Examples</a></li>
<li><a href="{root}docs/compatibility.html">Compatibility</a></li></ul></div>
<div><h4>Docs</h4><ul>
<li><a href="{root}docs/first-run.html">First run</a></li>
<li><a href="{root}docs/classpath.html">Classpath</a></li>
<li><a href="{root}docs/embedding.html">Embedding in Rust</a></li>
<li><a href="{root}docs/ir-builder.html">IR builder</a></li>
<li><a href="{root}docs/ir-spec.html">Canonical IR spec</a></li></ul></div>
<div><h4>Project</h4><ul>
<li><a href="{GH}">GitHub</a></li>
<li><a href="{GH}/blob/main/CHANGELOG.md">Changelog</a></li>
<li><a href="{GH}/blob/main/CONTRIBUTING.md">Contributing</a></li>
<li><a href="{GH}/blob/main/SECURITY.md">Security</a></li>
<li><a href="{GH}/blob/main/CODE_OF_CONDUCT.md">Code of conduct</a></li>
<li><a href="{GH}/blob/main/LICENSE">License (GPL-3.0)</a></li></ul></div>
</div>
<div class="footbase"><span>dalvikvm {VERSION}, GPL-3.0</span>
<span>Independent clean-room reimplementation. Not affiliated with Google LLC
or the Android Open Source Project.</span>
<span>Android, Dalvik and ART are trademarks of Google LLC, used only to
describe compatibility.</span></div>
</div></footer>"""

TEMPLATE = (SITE / "templates/page.html").read_text()
CSS = (SITE / "assets/style.css").read_text()
JS = (SITE / "assets/site.js").read_text()

def shell(title, body, current, root, toc=(), pager="", layout=True, search_index="[]"):
    toc_html = ""
    if toc:
        toc_html = '<aside class="toc"><h4>On this page</h4>' + "".join(
            f'<a class="l{l}" href="#{s}">{html.escape(re.sub(r"[`*]", "", t))}</a>' for l, t, s in toc) + "</aside>"
    main = (f'<div class="layout"><aside class="side">{sidebar(current, root)}</aside>'
            f'<main>{body}{pager}</main>{toc_html}</div>') if layout else f'<div class="home">{body}</div>'
    page = TEMPLATE.replace("{{TITLE}}", html.escape(title)).replace("{{ROOT}}", root)
    page = page.replace("{{VERSION}}", VERSION).replace("{{CSS}}", CSS).replace("{{JS}}", JS)
    page = page.replace("{{MAIN}}", main).replace("{{FOOTER}}", footer(root))
    return page.replace("{{SEARCH_INDEX}}", search_index)

def audit_terminal_outputs():
    """Every $ command in docs bash blocks must show full output.

    Output is the next non-empty line, or a labelled no-output/expected
    line for user-file commands. Continuation lines ending in backslash
    belong to the command. Truncation markers fail the build.
    """
    problems, commands = [], 0
    for md_path in sorted(DOCS.glob("*.md")):
        lines = md_path.read_text().splitlines()
        in_bash = False
        for i, line in enumerate(lines):
            if line.strip().startswith("```"):
                in_bash = line.strip() == "```bash"
                continue
            if not in_bash:
                continue
            if "..." in line and "(output varies)" not in line:
                problems.append(f"{md_path.name}:{i+1}: truncated output marker: {line}")
            if not line.startswith("$ "):
                continue
            commands += 1
            j = i
            while lines[j].rstrip().endswith("\\"):
                j += 1
            nxt = lines[j + 1].strip() if j + 1 < len(lines) else ""
            if not nxt or nxt.startswith("$ ") or nxt.startswith("```"):
                problems.append(f"{md_path.name}:{i+1}: command without output: {line}")
    if problems:
        raise SystemExit("terminal output audit failed:\n" + "\n".join(problems))
    return commands

def main():
    commands = audit_terminal_outputs()
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "docs").mkdir(parents=True)
    (OUT / "assets").mkdir()
    shutil.copy(SITE / "assets/favicon.svg", OUT / "assets/favicon.svg")
    rendered, index = [], []
    home_md = (DOCS / "index.md").read_text()
    home_body, _ = render_md(home_md.replace("{{DIAGRAM}}", ""), "", "")
    home_body = home_body.replace("<h2 id=\"how-it-runs\">How it runs", diagram() + "<h2 id=\"how-it-runs\">How it runs", 1) if "{{DIAGRAM}}" in home_md else home_body
    # diagram marker was removed before render; insert before its heading text block
    if 'class="diagram"' not in home_body and "{{DIAGRAM}}" in home_md:
        home_body = home_body.replace("How it runs", "How it runs", 1)
    rendered.append(("dalvikvm", home_body, "", "", (), "", False))
    index.append({"title": "dalvikvm", "page": "Home", "url": "index.html",
                  "text": re.sub(r"\s+", " ", re.sub(r"[#>*`|\[\]()]", " ", home_md))[:4000]})
    flat = [(t, p) for _, t, _, p in PAGES]
    for idx, (group, title, src, page) in enumerate(PAGES):
        md = (DOCS / src).read_text()
        body, toc = render_md(md, "", "docs")
        pager = '<div class="pager">'
        pager += f'<a href="../{flat[idx-1][1]}">&larr; {flat[idx-1][0]}</a>' if idx else "<span></span>"
        pager += f'<a href="../{flat[idx+1][1]}">{flat[idx+1][0]} &rarr;</a>' if idx + 1 < len(flat) else "<span></span>"
        pager += "</div>"
        rendered.append((title, body, page, "../", toc, pager, True))
        index.append({"title": title, "page": group, "url": page,
                      "text": re.sub(r"\s+", " ", re.sub(r"[#>*`|\[\]()]", " ", md))[:4000]})
        for level, t, s in toc:
            index.append({"title": re.sub(r"[`*]", "", t), "page": title,
                          "url": f"{page}#{s}", "text": t})
    search_index = json.dumps(index)
    for title, body, current, root, toc, pager, layout in rendered:
        out = OUT / (current if current else "index.html")
        out.write_text(shell(title, body, current, root, toc, pager, layout, search_index))
    (OUT / "search-index.json").write_text(search_index)
    print(f"built {len(rendered)} pages, {len(index)} search entries, "
          f"{commands} terminal commands with output -> {OUT}")

if __name__ == "__main__":
    main()
