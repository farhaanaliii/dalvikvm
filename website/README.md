# dalvikvm website

Static site generator. Content lives in `docs-src/` as markdown templates with
`{{version}}`-style placeholders. `scripts/render-docs.py` renders
committed `docs/*.md` for GitHub; this generator renders the same
templates for the website. One source, values from `Cargo.toml`. This folder holds
only the generator, template and assets.

```bash
$ python3 website/build.py
built 12 pages, 115 search entries, 70 terminal commands audited -> website/dist
```

Output is `website/dist/`, generated and never committed. CSS and JS
are inlined into every page at build time so a stale cached asset can
never break a fresh page. The build fails if any terminal command in
the docs lacks its full output.

GitHub Pages deploys from `.github/workflows/pages.yml`: build, then
publish `website/dist`.
