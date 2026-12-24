#!/usr/bin/env python3
"""Generates SHA256SUMS.txt and latest.json matching `pasting_protocol::ReleaseManifest`."""

import datetime
import hashlib
import json
import os
import sys
from pathlib import Path


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> None:
    if len(sys.argv) < 4:
        print(
            "Usage: generate-latest-manifest.py <version> <repo_slug> <artifacts_dir> [tag_name]",
            file=sys.stderr,
        )
        sys.exit(1)

    version = sys.argv[1].lstrip("v")
    repo_slug = sys.argv[2]  # e.g. VerstandTech/pasting
    artifacts_dir = Path(sys.argv[3])
    tag_name = sys.argv[4] if len(sys.argv) >= 5 and sys.argv[4] else f"v{version}"
    base_url = f"https://github.com/{repo_slug}/releases/download/{tag_name}"

    files = sorted(p for p in artifacts_dir.iterdir() if p.is_file() and p.name not in ("latest.json", "SHA256SUMS.txt"))

    checksums = []
    by_name = {}
    for path in files:
        digest = sha256_file(path)
        checksums.append(f"{digest}  {path.name}")
        by_name[path.name] = digest

    (artifacts_dir / "SHA256SUMS.txt").write_text("\n".join(checksums) + "\n", encoding="utf-8")

    # Map platform keys expected by `pasting_protocol::current_platform_key()`
    platform_rules = [
        ("macos-aarch64", f"Pasting-{version}-macos-aarch64.tar.gz", f"Pasting-{version}-macos-aarch64.dmg"),
        ("macos-x86_64", f"Pasting-{version}-macos-x86_64.tar.gz", f"Pasting-{version}-macos-x86_64.dmg"),
        ("windows-x86_64", f"Pasting-{version}-windows-x86_64-setup.exe", f"Pasting-{version}-windows-x86_64-setup.exe"),
        ("linux-x86_64", f"Pasting-{version}-linux-x86_64.AppImage", f"pasting_{version}_amd64.deb"),
    ]

    artifacts_map = {}
    for key, update_file, installer_file in platform_rules:
        if update_file in by_name:
            entry = {
                "url": f"{base_url}/{update_file}",
                "sha256": by_name[update_file],
                "installer_url": f"{base_url}/{installer_file}" if installer_file in by_name else None,
            }
            artifacts_map[key] = entry

    manifest = {
        "version": version,
        "published_at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "notes": os.environ.get("RELEASE_NOTES", f"Pasting v{version}"),
        "artifacts": artifacts_map,
    }

    out_path = artifacts_dir / "latest.json"
    out_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path} with platforms: {list(artifacts_map.keys())}")


if __name__ == "__main__":
    main()
