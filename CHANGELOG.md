# Changelog

Notable changes to dalvikvm are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
The single source of truth for the version is `Cargo.toml`;
`scripts/bump-version.py` syncs the badge, lockfile, and this file.

## [Unreleased]

## [0.1.0] - 2026-12-13

### Added

- First release. Standalone Dalvik interpreter in Rust: runs dex, jar,
  and apk inputs on Windows and Linux with no JDK or Android runtime,
  including real ECJ, D8, and apksigner workloads end to end.
- GitHub Actions CI (Linux x64, Windows x64, Linux arm64; macOS
  experimental) and a tag-triggered draft release workflow with
  per-platform archives and SHA-256 checksums.
- Complete `AGENTS.md` contributor and coding-agent guidance, with
  `GEMINI.md` pointing at it.
- `SECURITY.md`, `CODE_OF_CONDUCT.md`, this changelog, and GitHub issue
  and pull request templates.

### Fixed

- Examples compile and run against the current library API again.
- README and compatibility documentation match the current test suite
  and known limitations.
