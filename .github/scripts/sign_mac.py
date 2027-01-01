"""Sign the two tested direct-download images on a clean hosted Mac."""

import base64
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import shlex
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "apple"))
from signing_identity import import_p12


G2 = Path(__file__).resolve().with_name("DeveloperIDG2CA.pem")
G2_SHA256 = "F16CD3C54C7F83CEA4BF1A3E6A0819C8AAA8E4A1528FD144715F350643D2DF3A"


def signing_failure(stderr):
    message = stderr.lower()
    for category, phrases in (
        ("disk space", (b"no space left", b"disk full")),
        ("certificate trust", (b"unable to build chain", b"not trusted", b"cssmerr_tp_")),
        ("key access", (b"interaction is not allowed", b"errsecinteractionnotallowed",
                        b"authorization denied", b"private key")),
        ("identity lookup", (b"no identity found", b"item could not be found", b"ambiguous")),
        ("timestamp service", (b"timestamp service", b"timestamp authority", b"timestamp server")),
        ("bundle metadata", (b"resource fork", b"finder information", b"detritus")),
        ("filesystem access", (b"read-only file system", b"permission denied", b"operation not permitted")),
        ("signature allocation", (b"codesign_allocate", b"allocate code signature")),
        ("security framework", (b"errsecinternalcomponent",)),
    ):
        if any(phrase in message for phrase in phrases):
            return category
    return "unclassified"


def run(*args):
    result = subprocess.run(args, capture_output=True)
    if result.returncode:
        if args[0] == "codesign":
            raise RuntimeError(f"codesign failed: {signing_failure(result.stderr)}")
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
    size_mb = writable.stat().st_size // (1024 * 1024)
    image("resize", "-size", f"{2 * size_mb + 64}m", writable)
    with mounted(writable, directory / "mnt", "-readwrite") as app:
        check_app(app, chip, version)
        sign(app)
    image("resize", "-sectors", "min", writable)
    image("convert", writable, "-format", "UDZO", "-o", output)
    writable.unlink()


@contextmanager
def signing_keychain(directory, data, password):
    keychain = directory / "direct.keychain-db"
    unlock = secrets.token_hex(32)
    search = ("security", "list-keychains", "-d", "user")
    previous = shlex.split(run(*search))
    run("security", "create-keychain", "-p", unlock, keychain)
    try:
        run(*search, "-s", keychain, *previous)
        run("security", "set-keychain-settings", "-lut", "3600", keychain)
        run("security", "unlock-keychain", "-p", unlock, keychain)
        import_p12(run, keychain, data, password)
        run("security", "set-key-partition-list", "-S", "apple-tool:,apple:",
            "-s", "-k", unlock, keychain)
        if G2_SHA256 not in run("security", "find-certificate", "-a", "-Z", keychain):
            run("security", "import", G2, "-t", "cert", "-k", keychain)
        yield keychain
    finally:
        try:
            run(*search, "-s", *previous)
        finally:
            run("security", "delete-keychain", keychain)


@contextmanager
def identity(directory, team, p12, password):
    with signing_keychain(directory, base64.b64decode(p12, validate=True), password) as keychain:
        identities = run("security", "find-identity", "-v", "-p", "codesigning", keychain)
        matches = re.findall(r'([A-F0-9]{40}) "Developer ID Application: [^"]+ \(' + team + r'\)"',
                             identities)
        if len(matches) != 1:
            raise ValueError("Expected one valid Developer ID Application identity for MAC_TEAM")
        yield ["--keychain", keychain, "--sign", matches[0]]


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
