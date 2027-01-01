"""Disposable OpenSSL 3 identity; no Apple credentials, trust changes or signing."""

import hashlib
import os
from pathlib import Path
import secrets
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

import signing_identity as signing


def run(*args, data=None):
    result = subprocess.run(args, input=data, capture_output=True)
    if result.returncode:
        raise RuntimeError(f"{args[1]} failed")
    return result.stdout


class SigningIdentity(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        binary = signing.openssl()
        self.assertTrue(run(binary, "version").startswith(b"OpenSSL 3."))
        pem = run(binary, "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                  "-subj", "/CN=Disposable", "-keyout", "-", "-days", "1")
        der = run(binary, "x509", "-outform", "DER", data=pem)
        self.fingerprint = hashlib.sha1(der).hexdigest().upper().encode()
        self.data = run(binary, "pkcs12", "-export", "-passout", "pass:example", data=pem)
        self.unverified = run(binary, "pkcs12", "-export", "-nomac", "-passout", "pass:example", data=pem)

    def test_conversion(self):
        data = signing.rewrap(self.data, "example", "temporary")
        pem = run(signing.openssl(), "pkcs12", "-passin", "pass:temporary", "-nodes", data=data)
        der = run(signing.openssl(), "x509", "-outform", "DER", data=pem)
        self.assertEqual(hashlib.sha1(der).hexdigest().upper().encode(), self.fingerprint)
        self.assertIn(b"BEGIN PRIVATE KEY", pem)
        for bad, password in ((self.data, "wrong"), (b"invalid", "example"), (self.unverified, "example"),
                              (self.data, "example\nignored")):
            with self.assertRaises(signing.IdentityError):
                signing.rewrap(bad, password, "temporary")

    @unittest.skipUnless(sys.platform == "darwin", "requires macOS Keychain")
    def test_import(self):
        chain = self.directory / "fixture.keychain-db"
        key = secrets.token_hex(32)
        run("security", "create-keychain", "-p", key, chain)
        self.addCleanup(run, "security", "delete-keychain", chain)
        run("security", "unlock-keychain", "-p", key, chain)
        attempts = []

        def load(*args):
            attempts.append(args[:2])
            run(*args)

        signing.import_p12(load, chain, self.data, "example")
        self.assertFalse(list(self.directory.glob("*.p12")))
        self.assertIn(self.fingerprint, run("security", "find-identity", chain))
        mode = "native" if len(attempts) == 1 else "compatibility retry"
        if "GITHUB_ACTIONS" in os.environ:
            print(f"::notice::Disposable OpenSSL 3 identity imported via {mode}.")


if __name__ == "__main__":
    unittest.main()
