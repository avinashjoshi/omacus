"""Import a signing identity into an already unlocked, disposable keychain."""

from pathlib import Path
import secrets
import subprocess
from tempfile import NamedTemporaryFile


class IdentityError(ValueError):
    pass


def openssl():
    for prefix in ("/opt/homebrew", "/usr/local"):
        binary = Path(prefix) / "opt/openssl@3/bin/openssl"
        if binary.is_file():
            return binary
    return "openssl"


def rewrap(data, password, temporary):
    if any(c in password for c in "\r\n"):
        raise IdentityError("Expected a single-line PKCS#12 password")
    command = [openssl(), "pkcs12"]
    pem = subprocess.run(
        [*command, "-info", "-aes256", "-passin", "env:SOURCE", "-passout", "env:TEMPORARY"],
        env={"SOURCE": password, "TEMPORARY": temporary}, input=data, capture_output=True)
    if pem.returncode or not pem.stderr.startswith(b"MAC: "):
        raise IdentityError("Cannot verify PKCS#12 integrity or password")
    before, marker, after = pem.stdout.partition(b"-----BEGIN ENCRYPTED PRIVATE KEY-----")
    if not marker or marker in after:
        raise IdentityError("Expected one private key in PKCS#12")
    key_first = marker + after + before
    result = subprocess.run(
        [*command, "-export", "-keypbe", "PBE-SHA1-3DES", "-certpbe", "PBE-SHA1-3DES",
         "-macalg", "sha1", "-passin", "env:TEMPORARY", "-passout", "env:TEMPORARY"],
        env={"TEMPORARY": temporary}, input=key_first, capture_output=True)
    if result.returncode:
        raise IdentityError("Cannot package a matching certificate and private key")
    return result.stdout


def import_p12(run, keychain, data, password):
    def load(blob, phrase):
        with NamedTemporaryFile(dir=keychain.parent, suffix=".p12") as file:
            file.write(blob)
            file.flush()
            run("security", "import", file.name, "-k", keychain, "-P", phrase, "-T", "/usr/bin/codesign")

    try:
        load(data, password)
        return
    except (RuntimeError, subprocess.CalledProcessError):
        pass
    print("Native PKCS#12 import failed; checking compatibility.", flush=True)
    temporary = secrets.token_hex(32)
    try:
        load(rewrap(data, password, temporary), temporary)
    except IdentityError as error:
        print(str(error), flush=True)
        raise
    except (RuntimeError, subprocess.CalledProcessError):
        print("Keychain rejected compatible PKCS#12.", flush=True)
        raise RuntimeError("Keychain import failed") from None
