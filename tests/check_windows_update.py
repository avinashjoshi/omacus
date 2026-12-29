#!/usr/bin/env python3
"""Run the Windows update check's extraction and path handoff without unzip."""

import os
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
workflow = (ROOT / ".github/workflows/install-test.yml").read_text()
windows = workflow.split("Install the previous release (Windows)", 1)[1].split("- name:", 1)[0]
after_download = windows.split("omacus-windows-x86_64.zip", 1)[1].split("\n", 1)[1]
bash = sys.argv[1] if len(sys.argv) > 1 else "bash"

with TemporaryDirectory() as directory:
    work = Path(directory)
    with ZipFile(work / "omacus.zip", "w") as archive:
        archive.writestr("omacus.exe", b"previous release")
    script = 'unzip() { echo "unzip: command not found" >&2; return 127; }\n' + after_download
    subprocess.run(
        [bash, "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", script],
        cwd=work, env={**os.environ, "RUNNER_TEMP": directory}, check=True,
    )
    exe = Path((work / "omacus-path").read_text().strip())
    if exe != work / "omacus/omacus.exe" or exe.read_bytes() != b"previous release":
        raise SystemExit("the update check must run the executable from the previous release ZIP")
print("Windows update ZIP and executable path ok")
