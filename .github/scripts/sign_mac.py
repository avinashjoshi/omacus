"""Sign the two tested direct-download images on a clean hosted Mac."""

import base64
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import subprocess
import sys
from tempfile import TemporaryDirectory


def run(*args):
    result = subprocess.run(args, capture_output=True)
    if result.returncode:
        raise RuntimeError(f"{args[0]} {args[1]} failed ({result.returncode})")
    return result.stdout.decode()


def image(*args):
    run(".github/scripts/dmg-retry.sh", "180", "hdiutil", *args)


@contextmanager
def mounted(path, mount, mode):
    image("attach", "-quiet", "-nobrowse", mode, "-mountpoint", mount, path)
    try:
        yield mount / "Omacus.app"
    finally:
        image("detach", "-quiet", mount)


def check_app(app, chip, version):
    contents = app / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    if (info["CFBundleIdentifier"] != "dev.omacus.Omacus"
            or info["CFBundleShortVersionString"] != version
            or info["CFBundleExecutable"] != "omacus"
            or run("lipo", "-archs", contents / "MacOS/omacus").strip() != chip):
        raise ValueError(f"Unexpected app for {chip} {version}")


def repack(source, output, directory, chip, version, sign):
    writable = directory / f"{chip}.dmg"
    image("convert", source, "-format", "UDRW", "-o", writable)
    with mounted(writable, directory / "mnt", "-readwrite") as app:
        check_app(app, chip, version)
        sign(app)
    image("convert", writable, "-format", "UDZO", "-o", output)
    writable.unlink()


@contextmanager
def identity(directory, team, p12, password):
    keychain = directory / "direct.keychain-db"
    certificate = directory / "direct.p12"
    certificate.write_bytes(base64.b64decode(p12, validate=True))
    unlock = secrets.token_hex(32)
    run("security", "create-keychain", "-p", unlock, keychain)
    try:
        run("security", "set-keychain-settings", "-lut", "3600", keychain)
        run("security", "unlock-keychain", "-p", unlock, keychain)
        run("security", "import", certificate, "-k", keychain, "-P", password,
            "-T", "/usr/bin/codesign")
        run("security", "set-key-partition-list", "-S", "apple-tool:,apple:",
            "-s", "-k", unlock, keychain)
        identities = run("security", "find-identity", "-v", "-p", "codesigning", keychain)
        matches = re.findall(r'([A-F0-9]{40}) "Developer ID Application: [^"]+ \(' + team + r'\)"',
                             identities)
        if len(matches) != 1:
            raise ValueError("Expected one valid Developer ID Application identity for MAC_TEAM")
        yield ["--keychain", keychain, "--sign", matches[0]]
    finally:
        run("security", "delete-keychain", keychain)


def notarize(path, credentials):
    response = json.loads(run("xcrun", "notarytool", "submit", path, *credentials,
                              "--wait", "--timeout", "20m", "--output-format", "json"))
    if response["status"] != "Accepted":
        raise RuntimeError(f"Not accepted by Apple: submission {response['id']}")
    run("xcrun", "stapler", "staple", path)
    run("xcrun", "stapler", "validate", path)


def sign_images(version, directory):
    names = ("MAC_TEAM", "MAC_P12", "MAC_PASSWORD", "MAC_KEY", "MAC_KEY_ID", "MAC_ISSUER")
    team, p12, password, key, key_id, issuer = [os.environ.pop(name, "") for name in names]
    if not all((p12, password, key, key_id, issuer)) or not re.fullmatch("[A-Z0-9]{10}", team):
        raise ValueError("Missing or invalid mac-direct credentials")
    private_key = directory / "notary.p8"
    private_key.write_bytes(base64.b64decode(key, validate=True))
    credentials = ["--key", private_key, "--key-id", key_id, "--issuer", issuer]
    Path("signed").mkdir()
    with identity(directory, team, p12, password) as signer:
        def sign_app(app):
            run("codesign", "--force", "--options", "runtime", "--timestamp", *signer, app)
            run("codesign", "--verify", "--strict", app)

        for chip in ("arm64", "x86_64"):
            print(f"Signing {chip} {version}", flush=True)
            name = f"omacus-macos-{chip}.dmg"
            output = Path("signed") / name
            repack(Path("images") / name, output, directory, chip, version, sign_app)
            run("codesign", "--timestamp", *signer, output)
            notarize(output, credentials)
            run("codesign", "--verify", "--strict", output)
            run("spctl", "--assess", "--type", "open", "--context", "context:primary-signature", output)
            with mounted(output, directory / "mnt", "-readonly") as app:
                check_app(app, chip, version)
                run("codesign", "--verify", "--deep", "--strict", app)
                run("spctl", "--assess", "--type", "execute", app)


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        sign_images(sys.argv[1], Path(temp))
