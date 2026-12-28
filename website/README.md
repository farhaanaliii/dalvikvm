# dalvikvm website

Static site generator. Content lives in [`docs/`](../docs/README.md)
as markdown, one source for GitHub and the website. This folder holds
only the generator, template and assets.

```bash
$ python3 website/build.py
built 10 pages, 68 search entries, 37 terminal commands with output -> website/dist
```

Output is `website/dist/`, generated and never committed. CSS and JS
are inlined into every page at build time so a stale cached asset can
never break a fresh page. The build fails if any terminal command in
the docs lacks its full output.

GitHub Pages deploys from `.github/workflows/pages.yml`: build, then
publish `website/dist`.
