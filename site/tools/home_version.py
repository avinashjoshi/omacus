#!/usr/bin/env python3
"""Stamp the homepage with the release behind the download links, not the checkout."""

import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

import gen
import updates


def download_version(release, required):
    if (not isinstance(release, dict) or release.get("draft") is not False
            or release.get("prerelease") is not False or not release.get("published_at")):
        return None
    tag = release.get("tag_name")
    if not isinstance(tag, str) or not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        return None
    assets = release.get("assets")
    if not isinstance(assets, list):
        return None
    uploaded = {
        a["name"] for a in assets
        if isinstance(a, dict) and isinstance(a.get("name"), str)
        and a.get("state") == "uploaded" and isinstance(a.get("size"), int) and a["size"] > 0
    }
    return tag[1:] if required <= uploaded else None


def latest_version(required, expect):
    expected = updates.version_tuple(expect)
    if expect and not expected:
        raise SystemExit("homepage: invalid expected version")
    deadline = time.monotonic() + updates.expect_wait_seconds(expect)
    while True:
        try:
            raw = subprocess.check_output(["gh", "api", f"repos/{updates.REPO}/releases/latest"], timeout=10)
            version = download_version(json.loads(raw), required)
        except (OSError, subprocess.SubprocessError, ValueError):
            version = None
        if not expected or (version and updates.version_tuple(version) >= expected):
            return version
        if time.monotonic() >= deadline:
            raise SystemExit("homepage: expected release is not available for download yet")
        time.sleep(3)


def fill(out):
    downloads = (out / "download/index.html").read_text()
    required = set(re.findall(rf'{re.escape(gen.DL)}/([^"]+)"', downloads))
    if not required:
        raise SystemExit("homepage: no download links found")
    version = latest_version(required, os.environ.get("OMACUS_EXPECT_VERSION", ""))
    home = out / "index.html"
    page = home.read_text()
    if version:
        print(f"homepage: v{version}")
        page = page.replace("{{version}}", version)
    else:
        print("homepage: could not verify downloads; omitting the version", file=sys.stderr)
        page = page.replace('   "softwareVersion": "{{version}}",\n', "")
        page = page.replace('<span class="tag" data-version>v{{version}}</span>', "")
    home.write_text(page)


if __name__ == "__main__":
    fill(Path(sys.argv[1]))
