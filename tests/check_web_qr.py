#!/usr/bin/env python3
"""Check the on-demand QR decoder in a finished web distribution."""

import hashlib
import json
import sys
from pathlib import Path

dist = Path(sys.argv[1])
version = json.loads((dist / "version.json").read_text())["version"]
checksums = (dist / "SHA256SUMS.txt").read_text().splitlines()
source = (Path(__file__).resolve().parents[1] / "site/app/jsqr.js").read_bytes()
digest = hashlib.sha256(source).hexdigest()

for folder in (dist / "v" / version, dist):
    decoder = folder / "jsqr.js"
    if not decoder.is_file() or decoder.read_bytes() != source:
        raise SystemExit(f"Missing or incorrect QR decoder: {decoder}")
    if f"{digest}  ./{decoder.relative_to(dist).as_posix()}" not in checksums:
        raise SystemExit(f"Missing QR decoder checksum: {decoder}")
    if 'import("./jsqr.js")' not in (folder / "sync.js").read_text():
        raise SystemExit(f"{folder / 'sync.js'} must load the QR decoder on demand")

if "jsqr.js" in (dist / "sw.js").read_text():
    raise SystemExit("The offline shell must not fetch the QR decoder at startup")
