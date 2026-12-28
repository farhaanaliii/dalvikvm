#!/usr/bin/env python3
"""Build the dalvikvm website from docs-src/ templates.

One source: docs-src/*.md templates render to committed docs/*.md
for GitHub (scripts/render-docs.py) and here as the website. Curated guides and reference summaries only; repo files such
as changelog, contributing, security and license stay GitHub links.
Output: website/dist (generated, never committed).
"""
import html, importlib.util, json, re, shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = Path(__file__).resolve().parent
DOCS = ROOT / "docs-src"
OUT = SITE / "dist"
GH = "https://github.com/farhaanaliii/dalvikvm"
_spec = importlib.util.spec_from_file_location("render_docs", ROOT / "scripts/render-docs.py")
_render = importlib.util.module_from_spec(_spec); _spec.loader.exec_module(_render)
VALUES = _render.values(ROOT)
VERSION = VALUES["version"]
def read_doc(name):
    return _render.render_text((DOCS / name).read_text(), VALUES)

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
        u=rewrite_link(html.unescape(m.group(2)), src_dir, page_dir); ext=' rel="noopener"' if u.startswith(('http://','https://')) else ''; return f'<a href="{html.escape(u, quote=True)}"{ext}>{m.group(1)}</a>'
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
    if lang in ("bash", "sh", "console", "terminal", "powershell"):
        out = []
        for line in code.splitlines():
            if line.startswith(("$ ", "PS> ")):
                prompt, cmd = ("$", line[2:]) if line.startswith("$ ") else ("PS&gt;", line[4:])
                out.append(f'<span class="t-prompt">{prompt}</span> '
                           f'<span class="t-cmd">{html.escape(cmd)}</span>')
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

def numbered_lines(rendered):
    """Wrap each highlighted line so CSS can number it.

    Highlight spans can cross lines (raw strings, block comments),
    so open spans are closed at each newline and reopened on the
    next line instead of splitting tags blindly.
    """
    lines, stack, cur = [], [], ""
    for part in re.split(r"(<[^>]+>)", rendered):
        if part.startswith("<"):
            if part.startswith("</"):
                if stack: stack.pop()
            elif not part.endswith("/>"):
                stack.append(part)
            cur += part
            continue
        chunks = part.split("\n")
        for n, chunk in enumerate(chunks):
            if n:
                lines.append(cur + "</span>" * len(stack))
                cur = "".join(stack)
            cur += chunk
    lines.append(cur)
    return "".join(f'<span class="cline">{line}</span>' for line in lines)

def code_block(lang, code):
    term = " terminal" if lang in ("bash", "sh", "console", "terminal", "powershell") else ""
    if term:
        cmds, cur = [], None
        for line in code.splitlines():
            if line.startswith(("$ ", "PS> ")):
                if cur is not None: cmds.append(cur)
                cur = line[2:] if line.startswith("$ ") else line[4:]
            elif cur is not None and cur.rstrip().endswith("\\"):
                cur = cur.rstrip()[:-1] + line.strip()
        if cur is not None: cmds.append(cur)
        copy_text = "\n".join(cmds)
    else:
        copy_text = code
    label = "Copy"
    return (f'<div class="codeblock{term}"><div class="codehead">'
            f'<button class="copy" type="button" '
            f'aria-label="{label}" data-label="{label}" '
            f'data-copy="{html.escape(copy_text, quote=True)}">{label}</button></div>'
            f'<pre tabindex="0"><code class="language-{html.escape(lang)}">'
            f'{highlight(code, lang) if term else numbered_lines(highlight(code, lang))}</code></pre></div>')

def diagram():
    boxes = [
        ("Classpath", ".dex / .smali, jar, apk, directory"),
        ("Frontends", "dex parser and smali parser"),
        ("Canonical Program IR", "interned ids, instruction indexes"),
        ("Linker + predecode", "targets resolved, caches baked in"),
        ("Register interpreter", "one execution path, no JIT"),
    ]
    parts = ['<figure class="diagram" role="img" aria-label="Execution pipeline diagram">']
    for i, (title, sub) in enumerate(boxes):
        if i:
            parts.append('<div class="darrow" aria-hidden="true">&#8595;</div>')
        parts.append(f'<div class="dbox"><strong>{title}</strong><span>{sub}</span></div>')
    parts.append('<div class="dside"><strong>Native Rust bodies</strong> serve '
                 "class-library calls from inside the interpreter while guest "
                 "bytecode runs. They are not a pipeline stage after it.</div>")
    parts.append("<figcaption>Builder, struct, macro and raw-opcode programs "
                 "enter at the IR.</figcaption></figure>")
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
            th = "".join(f'<th scope="col">{inline(c, src_dir, page_dir)}</th>' for c in head)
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
        if not line.strip() or line.strip().startswith(("<!--", "<div", "</div>", "<br")):
            i += 1; continue
        buf = [line.strip()]; i += 1
        while i < len(lines) and lines[i].strip() and not re.match(r"(#{1,6}\s|```|>|\s*([-*+]|\d+\.)\s|\||\s*(-{3,}|\*{3,})\s*$)", lines[i]):
            buf.append(lines[i].strip()); i += 1
        out.append(f"<p>{inline(' '.join(buf), src_dir, page_dir)}</p>")
    return "\n".join(out), toc


def sidebar(current, root):
    parts = ['<input class="search" id="search" type="search" placeholder="Search docs  ( / )" aria-label="Search docs">'
             '<div class="results" id="results" role="listbox" aria-label="Search results"></div>']
    group = None
    for g, title, _, page in PAGES:
        if g != group:
            parts.append(f"<h4>{g}</h4>"); group = g
        on = ' class="on" aria-current="page"' if page == current else ""
        parts.append(f'<a{on} href="{root}{page}">{title}</a>')
    return "".join(parts)

def footer(root):
    return f"""<footer><div class="footin"><div class="footgrid">
<div><div class="footbrand">dalvikvm</div>
<p>Run Dalvik dex without Android or a JDK. One Rust binary for
Windows and Linux, and a library for Rust programs that execute dex.</p>
<p>Beta software. Coverage is partial and failures are named, never faked.</p>
<p>Built and maintained by <a href="https://github.com/farhaanaliii">Farhan Ali</a>.</p></div>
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
<li><a href="{root}docs/ir-spec.html">Canonical IR spec</a></li>
<li><a href="{root}docs/opcode-coverage.html">Opcode coverage</a></li></ul></div>
<div><h4>Project</h4><ul>
<li><a href="{GH}">GitHub</a></li>
<li><a href="{GH}/blob/main/CHANGELOG.md">Changelog</a></li>
<li><a href="{GH}/blob/main/CONTRIBUTING.md">Contributing</a></li>
<li><a href="{GH}/blob/main/SECURITY.md">Security</a></li>
<li><a href="{GH}/blob/main/CODE_OF_CONDUCT.md">Code of conduct</a></li>
<li><a href="{GH}/blob/main/LICENSE">Licence (GPL-3.0-only)</a></li></ul></div>
</div>
<div class="footbase"><span>dalvikvm {VERSION}, GPL-3.0-only</span>
<span>Independent clean-room reimplementation. Not affiliated with Google LLC
or the Android Open Source Project.</span>
<span>Android, Dalvik and ART are trademarks of Google LLC, used only to
describe compatibility.</span></div>
</div></footer>"""

TEMPLATE = (SITE / "templates/page.html").read_text()
CSS = (SITE / "assets/style.css").read_text()
JS = (SITE / "assets/site.js").read_text()

DESCRIPTIONS = {"dalvikvm":"Run Dalvik dex and smali without Android or a JDK, as a binary or embedded in Rust.","Install":"Install dalvikvm on Linux, Windows or Termux, or use it as a Rust library.","First run":"Run your first dex or smali program with dalvikvm.","Classpath":"How dalvikvm classpath entries, archives, resources and duplicates work.","Examples":"Standalone dalvikvm examples, smallest first, with commands and output.","Embedding in Rust":"Embed dalvikvm in a Rust program and call guest methods.","IR builder":"Build dalvikvm programs in Rust with the IR builder, structs and raw opcodes.","Compatibility":"What dalvikvm proves, what is partial, and how failures are named.","Canonical IR spec":"The canonical Program IR every dalvikvm front door lowers into.","Opcode coverage":"Dalvik opcode coverage and canonicalisation in dalvikvm.","Page not found":"This dalvikvm page does not exist.","Documentation":"dalvikvm documentation guides and reference."}
def shell(title, body, current, root, toc=(), pager="", layout=True, search_index="[]"):
    toc_html = ""
    if toc:
        toc_html = '<aside class="toc"><h4>On this page</h4>' + "".join(
            f'<a class="l{l}" href="#{s}">{html.escape(re.sub(r"[`*]", "", t))}</a>' for l, t, s in toc) + "</aside>"
    main = (f'<div class="layout"><aside class="side" aria-label="Documentation">{sidebar(current, root)}</aside>'
            f'<main id="main">{body}{pager}</main>{toc_html}</div>') if layout else f'<div class="home">{body}</div>'
    page = TEMPLATE.replace("{{TITLE}}", html.escape(title)).replace("{{ROOT}}", root).replace("{{DESCRIPTION}}", html.escape(DESCRIPTIONS.get(title, DESCRIPTIONS["dalvikvm"]), quote=True))
    page = page.replace("{{VERSION}}", VERSION).replace("{{CSS}}", CSS).replace("{{JS}}", JS)
    page = page.replace("{{MAIN}}", main).replace("{{FOOTER}}", footer(root))
    return page.replace("{{SEARCH_INDEX}}", search_index)

def clean_text(md):
    md = re.sub(r"<!--.*?-->", " ", md, flags=re.S)
    md = re.sub(r"(?m)^\|.*$", " ", md)
    md = re.sub(r"```.*?```", " ", md, flags=re.S)
    md = md.replace("{{DIAGRAM}}", " ")
    md = re.sub(r"!\[([^\]]*)\]\([^)]*\)", r"\1", md)
    md = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", md)
    md = re.sub(r"\[!(NOTE|IMPORTANT|WARNING|TIP|CAUTION)\]", " ", md)
    md = re.sub(r"(?m)^\s*#{1,6}\s+", " ", md)
    md = re.sub(r"(?m)^\s*\|?[\s:|-]+\|\s*$", " ", md)
    md = md.replace("|", " ").replace("`", "").replace("**", "").replace("~~", "")
    md = re.sub(r"(?m)^\s*(?:[-*+]|\d+\.)\s+", " ", md)
    md = re.sub(r"\s+", " ", md).strip()
    md = re.sub(r"\s+([.,;:!?])(?=\s|$)", r"\1", md)
    md = re.sub(r"\(\s+", "(", md)
    md = re.sub(r"\s+\)", ")", md)
    return md

def snippet(text, limit=170):
    if len(text) <= limit:
        return text
    cut = text[:limit].rsplit(" ", 1)[0].rstrip(".,;:!?")
    return cut + "\u2026"

SILENT_COMMANDS = ("cd ", "mkdir ", "cp ", "mv ", "rm ", "export ", "tar ", "cat > ", "Expand-Archive ")
BARE_COMMAND = re.compile(r"^(?:git|cd|cargo|pkg|sha256sum|tar|mkdir|cp|mv|rm|export)\s|^(?:dalvikvm\s+-|\./|\.\\|Get-|Expand-Archive\s|\(Get-)|^cat\s+>")

def audit_terminal_outputs():
    """Terminal blocks show real output, never fake output labels.

    Silent commands (cd, tar, heredoc writes, D8/ECJ compiling) are
    shown with no output line; their success is described in prose.
    Commands whose output is the reader's own program are described
    in prose too. Fake "(no output)" / "(expected: ...)" lines and
    truncation markers fail the build, as does a known-printing
    command shown with no output at all. Every command carries its
    prompt: "$ " for Unix shells, "PS> " for PowerShell. A terminal
    block with no prompt, a bare command line, or the wrong prompt
    for the shell fails the build.
    """
    problems, commands = [], 0
    for md_path in sorted(DOCS.glob("*.md")):
        lines = md_path.read_text().splitlines()
        lang, block_start, block_prompts = None, 0, 0
        for i, line in enumerate(lines):
            if line.strip().startswith("```"):
                if lang is None:
                    fence = line.strip()[3:].strip()
                    lang = fence if fence in ("bash", "sh", "console", "terminal", "powershell") else ""
                    block_start, block_prompts = i + 1, 0
                else:
                    if lang and not block_prompts:
                        problems.append(f"{md_path.name}:{block_start}: terminal block without prompt")
                    lang = None
                continue
            if not lang:
                continue
            prompt = "PS> " if lang == "powershell" else "$ "
            wrong = "$ " if lang == "powershell" else "PS> "
            if line.startswith(prompt):
                block_prompts += 1
            elif line.startswith(wrong):
                problems.append(f"{md_path.name}:{i+1}: wrong prompt for {lang}: {line}")
            elif BARE_COMMAND.match(line) and not lines[i - 1].rstrip().endswith("\\"):
                problems.append(f"{md_path.name}:{i+1}: bare command without prompt: {line}")
            if "(no output" in line or "(expected:" in line:
                problems.append(f"{md_path.name}:{i+1}: fake output label: {line}")
            if "..." in line and "(output varies)" not in line:
                problems.append(f"{md_path.name}:{i+1}: truncated output marker: {line}")
            if not line.startswith(("$ ", "PS> ")):
                continue
            commands += 1
            j = i
            while lines[j].rstrip().endswith("\\"):
                j += 1
            command = " ".join(lines[k].strip() for k in range(i, j + 1))
            nxt = lines[j + 1].strip() if j + 1 < len(lines) else ""
            has_output = bool(nxt) and not nxt.startswith(("$ ", "PS> ", "```"))
            body = command[2:].strip() if command.startswith("$ ") else command[4:].strip()
            silent = body.startswith(SILENT_COMMANDS) or "D8 --output" in command or "D8 \\" in command or ("ecj.jar" in command and "-version" not in command)
            reader_output = "com.example." in command or "run_dex" in command or "inspect_dex" in command or "pkg update" in command or "Get-FileHash" in command or "Get-Content" in command or "dalvikvm.exe -version" in command or "ecj.jar" in command or body.startswith(("git clone ", "cargo build ")) or "com.android.tools.r8.R8" in command or "ApkSignerTool" in command or "install.sh" in command or "install.ps1" in command
            if not has_output and not silent and not reader_output and "-version" not in command:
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
    for name in ("install.sh", "install.ps1"):
        shutil.copy(ROOT / name, OUT / name)
    shutil.copy(SITE / "latest.json", OUT / "latest.json")
    rendered, index = [], []
    home_md = read_doc("index.md")
    home_body, home_toc = render_md(home_md, "", "")
    # {{DIAGRAM}} paragraph becomes the rendered diagram under its heading.
    home_body = home_body.replace("<p>{{DIAGRAM}}</p>", diagram())
    rendered.append(("dalvikvm", home_body, "", "", home_toc, "", True))
    home_clean = clean_text(home_md)
    index.append({"title": "dalvikvm", "page": "Home", "url": "index.html", "text": home_clean[:4000], "snippet": snippet(home_clean)})
    home_sections = re.split(r"(?m)^(#{2,3})\s+(.+)$", home_md)
    for k in range(1, len(home_sections) - 2, 3):
        t = home_sections[k+1].strip(); body_text = clean_text(home_sections[k+2])
        index.append({"title": re.sub(r"[`*]", "", t), "page": "Home",
                      "url": f"index.html#{slug(t)}", "text": body_text[:2000],
                      "snippet": snippet(body_text)})
    flat = [(t, p) for _, t, _, p in PAGES]
    for idx, (group, title, src, page) in enumerate(PAGES):
        md = read_doc(src)
        body, toc = render_md(md, "", "docs")
        pager = '<div class="pager">'
        pager += f'<a href="../{flat[idx-1][1]}"><small>Previous</small>{flat[idx-1][0]}</a>' if idx else "<span></span>"
        pager += f'<a href="../{flat[idx+1][1]}" class="next"><small>Next</small>{flat[idx+1][0]}</a>' if idx + 1 < len(flat) else "<span></span>"
        pager += "</div>"
        rendered.append((title, body, page, "../", toc, pager, True))
        index.append({"title": title, "page": group, "url": page, "text": clean_text(md)[:4000], "snippet": snippet(clean_text(md))})
        sections = re.split(r"(?m)^(#{2,3})\s+(.+)$", md)
        # sections: pre, hashes, title, body, hashes, title, body...
        for k in range(1, len(sections) - 2, 3):
            t = sections[k+1].strip(); body_text = clean_text(sections[k+2])
            index.append({"title": re.sub(r"[`*]", "", t), "page": title,
                          "url": f"{page}#{slug(t)}", "text": body_text[:2000], "snippet": snippet(body_text)})
    docs_index = f"<h1>Documentation</h1><p>Guides first, reference when you need exact shapes. Beta {VERSION} is the downloadable release; smali, builder and other dev front doors are labelled where they differ.</p>" + "".join(f'<h2>{g}</h2><ul>' + "".join(f'<li><a href="{p.split("/")[1]}">{t}</a></li>' for gg,t,_,p in PAGES if gg==g) + "</ul>" for g in dict.fromkeys(g for g,_,_,_ in PAGES))
    rendered.append(("Documentation", docs_index, "docs/index.html", "../", (), "", True))
    rendered.append(("Page not found", "<h1>Page not found</h1><p>That page does not exist. Start with <a href=\"/docs/install.html\">Install</a>, <a href=\"/docs/first-run.html\">First run</a>, the <a href=\"/docs/index.html\">documentation index</a>, or the <a href=\"/index.html\">home page</a>.</p>", "404.html", "", (), "", True))
    for entry in index:
        s = entry["snippet"]
        if any(c in s for c in "`|{}") or "http" in s or " ," in s or " ;" in s:
            raise SystemExit(f"search snippet leak: {entry['url']}: {s}")
    search_index = json.dumps(index)
    for title, body, current, root, toc, pager, layout in rendered:
        page_html = shell(title, body, current, root, toc, pager, layout, search_index)
        if re.search(r"\{\{(version|tag|rev)", page_html) or "opcode-table:" in page_html or "linecount" in page_html or re.search(r">\d+ lines?<", page_html):
            raise SystemExit(f"generated marker leak in {current or 'index.html'}")
        out = OUT / (current if current else "index.html")
        out.write_text(page_html)
    (OUT / "search-index.json").write_text(search_index)
    print(f"built {len(rendered)} pages, {len(index)} search entries, "
          f"{commands} terminal commands audited -> {OUT}")

if __name__ == "__main__":
    main()
