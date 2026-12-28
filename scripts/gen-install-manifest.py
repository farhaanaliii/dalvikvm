#!/usr/bin/env python3
"""Generate or check website/latest.json for the installers.

One asset per line so install.sh can read it without a JSON parser.
URLs are direct GitHub Release downloads, never api.github.com.
Hashes come from the release .sha256 files, local or fetched direct.
"""
import argparse, hashlib, json, re, sys, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLATFORMS = {"linux-x64": "tar.gz", "linux-arm64": "tar.gz", "windows-x64": "zip"}
BASE = "https://github.com/farhaanaliii/dalvikvm/releases/download"
SHA = re.compile(r"^[0-9a-f]{64}$")

def asset_name(version, platform):
    return f"dalvikvm-v{version}-{platform}.{PLATFORMS[platform]}"

def read_sha(text, asset):
    parts = text.split()
    if len(parts) < 2 or parts[1].lstrip("*") != asset or not SHA.match(parts[0].lower()):
        raise SystemExit(f"bad checksum file for {asset}: {text.strip()!r}")
    return parts[0].lower()

def build(version, assets_dir, base_url):
    assets = {}
    for platform in PLATFORMS:
        asset = asset_name(version, platform)
        if assets_dir:
            archive = Path(assets_dir) / asset
            checksum = Path(assets_dir) / f"{asset}.sha256"
            if not archive.is_file() or not checksum.is_file():
                raise SystemExit(f"missing {archive} or {checksum}")
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            if read_sha(checksum.read_text(), asset) != digest:
                raise SystemExit(f"checksum file disagrees with {asset}")
            sha = digest
        else:
            url = f"{base_url}/v{version}/{asset}.sha256"
            with urllib.request.urlopen(url) as response:
                sha = read_sha(response.read().decode(), asset)
        assets[platform] = {"url": f"{base_url}/v{version}/{asset}", "sha256": sha}
    return {"version": version, "tag": f"v{version}", "assets": assets}

def render(manifest):
    lines = ["{", f'  "version": {json.dumps(manifest["version"])},',
             f'  "tag": {json.dumps(manifest["tag"])},', '  "assets": {']
    items = list(manifest["assets"].items())
    for i, (platform, entry) in enumerate(items):
        comma = "," if i + 1 < len(items) else ""
        lines.append(f'    {json.dumps(platform)}: {{"url": {json.dumps(entry["url"])}, '
                     f'"sha256": {json.dumps(entry["sha256"])}}}{comma}')
    lines += ["  }", "}"]
    return "\n".join(lines) + "\n"

def check(path):
    manifest = json.loads(Path(path).read_text())
    version = manifest["version"]
    if manifest["tag"] != f"v{version}":
        raise SystemExit("tag does not match version")
    if set(manifest["assets"]) != set(PLATFORMS):
        raise SystemExit(f"assets must be exactly {sorted(PLATFORMS)}")
    for platform, entry in manifest["assets"].items():
        asset = asset_name(version, platform)
        if "api.github.com" in entry["url"] or not entry["url"].endswith(f"/v{version}/{asset}"):
            raise SystemExit(f"{platform} url is not a direct release URL: {entry['url']}")
        if not SHA.match(entry["sha256"]):
            raise SystemExit(f"{platform} sha256 is not 64 lowercase hex")
    print(f"latest.json ok: {version}, {len(manifest['assets'])} assets, direct URLs")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", help="release version without the v, e.g. 0.1.0-beta.3")
    parser.add_argument("--assets-dir", help="local dist dir with archives and .sha256 files")
    parser.add_argument("--base-url", default=BASE)
    parser.add_argument("--out", default=str(ROOT / "website/latest.json"))
    parser.add_argument("--check", metavar="PATH", help="validate an existing manifest and exit")
    args = parser.parse_args()
    if args.check:
        check(args.check)
        return
    if not args.version:
        parser.error("--version is required unless --check is used")
    manifest = build(args.version.lstrip("v"), args.assets_dir, args.base_url.rstrip("/"))
    Path(args.out).write_text(render(manifest))
    check(args.out)
    print(f"wrote {args.out}")

if __name__ == "__main__":
    main()
