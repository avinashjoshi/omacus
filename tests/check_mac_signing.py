"""Exercise the release gate without Apple credentials or network access."""

import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import ssl
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import call, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import sign_mac as mac
from signing_identity import openssl


class DirectMac(unittest.TestCase):
    def test_intermediate(self):
        der = ssl.PEM_cert_to_DER_cert(mac.G2.read_text())
        self.assertEqual(hashlib.sha256(der).hexdigest().upper(), mac.G2_SHA256)

    @patch.object(subprocess, "run")
    def test_safe_failures(self, run):
        for detail, category in (
            (b"No space left on device", "disk space"),
            (b"unable to build chain to self-signed root\nerrSecInternalComponent", "certificate trust"),
            (b"User interaction is not allowed.", "key access"),
            (b"no identity found", "identity lookup"),
            (b"The timestamp service is not available", "timestamp service"),
            (b"resource fork, Finder information", "bundle metadata"),
            (b"Read-only file system", "filesystem access"),
            (b"codesign_allocate", "signature allocation"),
            (b"errSecInternalComponent", "security framework"),
            (b"\xff::warning::fixture", "unclassified"),
        ):
            run.return_value = subprocess.CompletedProcess([], 1, b"private", b"private " + detail)
            with self.assertRaises(RuntimeError) as error:
                mac.run("codesign", "--force", "private")
            self.assertEqual(str(error.exception), "codesign failed: " + category)

    def test_activation_only_for_confirmed_new_version(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        version = workflow.split("      - id: version\n", 1)[1].split("      - name:", 1)[0]
        mode = re.search(r"MAC_MODE: (\S+)", version)[1]
        script = version.split("run: |\n", 1)[1].replace("${{ needs.wait.outputs.sha || github.sha }}", "built")
        with TemporaryDirectory() as temp:
            output = Path(temp, "output")
            for action, status, release in (("", 0, "false"), ("build", 0, "false"),
                                            ("", 2, "true"), ("", 128, None),
                                            ("notarize", 2, "false"), ("notarize", 0, "false")):
                output.write_text("")
                result = subprocess.run(
                    ["bash", "-ec", f'git() {{ return {status}; }}\ncurl() {{ echo \'{{"version":"old"}}\'; }}\n' + script],
                    env={**os.environ, "GITHUB_OUTPUT": str(output), "MAC_MODE": mode, "ACTION": action,
                         "GITHUB_ACTOR": "owner", "GITHUB_REPOSITORY_OWNER": "owner"}, cwd=ROOT)
                self.assertEqual(result.returncode == 0, release is not None)
                if action == "notarize":
                    self.assertIn("web_catchup=false\n", output.read_text())
                if release is not None:
                    self.assertIn(f"release={release}\n", output.read_text())
                else:
                    self.assertNotIn("release=true", output.read_text())
        self.assertEqual(mode, "developer-id")

    def test_only_owner_can_approve_built_sha(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        step = workflow.split("      - name: Require owner approval", 1)[1].split("      - uses:", 1)[0]
        script = step.split("run: |\n", 1)[1]
        sha = "a" * 40
        approval = dict(user={"login": "owner"}, state="approved", comment=f"mac-direct {sha}",
                        environments=[{"name": "mac-direct"}])
        for action, attempt, change, allowed in (
            ("", "1", {}, True), ("", "2", {}, False),
            ("", "1", {"user": {"login": "other"}}, False),
            ("", "1", {"state": "rejected"}, False),
            ("", "1", {"comment": "mac-direct " + "b" * 40}, False),
            ("", "1", {"environments": [{"name": "release"}]}, False),
            ("notarize", "1", {}, False),
            ("notarize", "1", {"comment": f"mac-notarize {sha}"}, True),
            ("build", "1", {"comment": f"mac-notarize {sha}"}, False),
        ):
            result = subprocess.run(
                ["bash", "-ec", 'git() { echo "$SHA"; }\ngh() { echo "$REVIEWS"; }\n' + script],
                env={**os.environ, "GITHUB_REPOSITORY_OWNER": "owner", "SHA": sha, "ACTION": action,
                     "GITHUB_REPOSITORY": "owner/project", "GITHUB_RUN_ID": "1", "GITHUB_RUN_ATTEMPT": attempt,
                     "REVIEWS": json.dumps([{**approval, **change}])})
            self.assertEqual(result.returncode == 0, allowed)

    def test_release_gate(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        check, rest = workflow.split("\n  sign-mac:")
        sign, publish = rest.split("\n  publish:")
        self.assertIn("steps.version.outputs.mac_mode == 'adhoc'", check)
        self.assertIn("needs.build.result == 'success'", sign)
        self.assertIn("needs.check.outputs.release == 'true' || inputs.action == 'notarize'", sign)
        self.assertIn("inputs.action != 'notarize' && needs.check.outputs.release == 'true'", publish)
        self.assertIn("github.ref == 'refs/heads/main'", sign)
        self.assertIn("environment: mac-direct", sign)
        self.assertLess(sign.index(".user.login == $owner"), sign.index("secrets.MAC_P12"))
        self.assertIn("needs.check.outputs.mac_mode == 'developer-id' && needs.sign-mac.result == 'success'", publish)
        self.assertLess(publish.index('mv "signed/$image" dist/'), publish.index("sha256sum"))

        stage = publish.split("set -euo pipefail\n", 1)[1].split("(cd dist", 1)[0]
        with TemporaryDirectory() as temp:
            dist, signed = Path(temp, "dist"), Path(temp, "signed")
            dist.mkdir()
            signed.mkdir()
            names = ["omacus-macos-arm64.dmg", "omacus-macos-x86_64.dmg"]
            for mode, count, success in (("adhoc", 0, True), ("unknown", 0, False),
                                         ("developer-id", 1, False), ("developer-id", 2, True)):
                for name in names:
                    (dist / name).write_bytes(b"original")
                for name in names[:count]:
                    (signed / name).write_bytes(b"replacement")
                result = subprocess.run(["bash", "-euc", stage], cwd=temp,
                                        env={**os.environ, "MAC_MODE": mode})
                self.assertEqual(result.returncode == 0, success)
                if success:
                    for name in names:
                        self.assertEqual((dist / name).read_bytes(), b"replacement" if count else b"original")

    @patch.dict(os.environ, {}, clear=True)
    @patch.object(mac, "run")
    def test_missing_credentials(self, run):
        with self.assertRaises(ValueError):
            mac.sign_images("1.2.3", Path("."))
        run.assert_not_called()

    @patch.object(mac, "run")
    def test_wrong_identity_and_cleanup(self, run):
        search = ("security", "list-keychains", "-d", "user")
        for label in ("Apple Distribution: Example (ABCDEFGHIJ)",
                      "Developer ID Application: Example (KLMNOPQRST)"):
            run.side_effect = lambda *args: ('"first path"\n"second"' if args == search
                                             else f'1) {"A" * 40} "{label}"')
            with TemporaryDirectory() as temp, self.assertRaises(ValueError):
                with mac.identity(Path(temp), "ABCDEFGHIJ", "YQ==", "fixture"):
                    self.fail("accepted wrong identity")
            self.assertEqual(run.call_args.args[:2], ("security", "delete-keychain"))
            self.assertEqual(run.call_args_list[-2], call(*search, "-s", "first path", "second"))

    @patch.object(mac, "run")
    def test_notary_decision(self, run):
        run.return_value = '{"status":"Invalid","id":"fixture"}'
        with self.assertRaises(RuntimeError):
            mac.notarize("fixture.dmg", [])
        self.assertEqual(run.call_count, 1)
        run.return_value = '{"status":"Accepted"}'
        mac.notarize("fixture.dmg", [])
        self.assertEqual(run.call_args_list[-2:], [
            call("xcrun", "stapler", "staple", "fixture.dmg"),
            call("xcrun", "stapler", "validate", "fixture.dmg"),
        ])

    @patch.dict(os.environ, MAC_TEAM="ABCDEFGHIJ", MAC_P12="YQ==", MAC_PASSWORD="fixture",
                MAC_KEY="Yg==", MAC_KEY_ID="fixture", MAC_ISSUER="fixture")
    @patch.object(mac, "check_app")
    @patch.object(mac, "run")
    def test_both_images(self, run, check):
        def fake(*args):
            if args[1] in ("find-certificate", "list-keychains"):
                return ""
            if args[:2] == ("security", "find-identity"):
                return f'1) {"B" * 40} "Developer ID Application: Example (ABCDEFGHIJ)"'
            if args[2:4] == ("hdiutil", "convert"):
                args[-1].touch()
            if args[:2] == ("xcrun", "notarytool"):
                return '{"status":"Accepted"}'
        run.side_effect = fake
        with TemporaryDirectory() as temp:
            previous = Path.cwd()
            try:
                os.chdir(temp)
                mac.sign_images("1.2.3", Path(temp))
            finally:
                os.chdir(previous)
        self.assertEqual([c.args[1] for c in check.call_args_list], ["arm64"] * 2 + ["x86_64"] * 2)
        signatures = [c.args for c in run.call_args_list if "--sign" in c.args]
        operations = [c.args[3] if c.args[2:3] == ("hdiutil",) else c.args[1]
                      for c in run.call_args_list]
        self.assertEqual(operations[operations.index("convert"):operations.index("notarytool")],
                         ["convert", "resize", "attach", "--force", "--verify", "detach",
                          "resize", "convert", "--timestamp"])
        self.assertEqual(len(signatures), 4)
        for index, args in enumerate(signatures):
            self.assertIn("--timestamp", args)
            self.assertIn("B" * 40, args)
            if index % 2 == 0:
                self.assertIn("runtime", args)
            else:
                run.assert_any_call("xcrun", "stapler", "validate", args[-1])

    @unittest.skipUnless(sys.platform == "darwin", "requires hosted Mac debug image")
    def test_disposable_keychain(self):
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            pem = subprocess.run(
                [openssl(), "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                 "-subj", "/CN=Disposable", "-addext", "basicConstraints=critical,CA:FALSE",
                 "-addext", "extendedKeyUsage=critical,codeSigning", "-keyout", "-"],
                capture_output=True, check=True).stdout
            data = subprocess.run([openssl(), "pkcs12", "-export", "-passout", "pass:example"],
                                  input=pem, capture_output=True, check=True).stdout
            with mac.signing_keychain(directory, data, "example") as chain:
                paths = mac.run("security", "list-keychains", "-d", "user")
                self.assertTrue(any(Path(p).resolve() == chain.resolve() for p in re.findall(r'"([^"]+)"', paths)))
                self.assertTrue(mac.G2_SHA256 in mac.run("security", "find-certificate", "-a", "-Z", chain))
                self.assertTrue('"Disposable"' in mac.run("security", "find-identity", "-p", "codesigning", chain))
            self.assertFalse(chain.exists())

    @unittest.skipUnless(sys.platform == "darwin", "requires hosted Mac debug image")
    def test_replace_signature(self):
        version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
        chip = platform.machine()
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            signer = ["--sign", "-", "--timestamp=none"]

            def sign(app):
                mac.run("codesign", "--force", "--options", "runtime", *signer, app)
                mac.run("codesign", "--verify", "--strict", app)

            source = Path("omacus-macos-debug.dmg")
            small = directory / "small.dmg"
            mac.image("convert", source, "-format", "UDRW", "-o", small)
            with mac.mounted(small, directory / "mnt", "-readwrite") as app:
                fits = shutil.disk_usage(app).free >= (app / "Contents/MacOS/omacus").stat().st_size
                print(f"Original volume has room for another executable: {fits}")
                try:
                    sign(app)
                except RuntimeError as error:
                    print(f"Original volume: {error}")
                else:
                    print("Original volume: signed")
            output = directory / "repacked.dmg"
            mac.repack(source, output, directory, chip, version, sign)
            mac.run("codesign", *signer, output)
            mac.run("codesign", "--verify", "--strict", output)
            with mac.mounted(output, directory / "mnt", "-readonly") as app:
                mac.run("codesign", "--verify", "--deep", "--strict", app)

    @unittest.skipUnless(sys.platform == "darwin", "requires hosted Mac debug image")
    def test_unsigned_roundtrip(self):
        version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
        chip = platform.machine()
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            output = directory / "repacked.dmg"
            def mark(app):
                (app / "fixture").write_text("modified")
            mac.repack(Path("omacus-macos-debug.dmg"), output, directory, chip, version, mark)
            with mac.mounted(output, directory / "mnt", "-readonly") as app:
                mac.check_app(app, chip, version)
                self.assertEqual((app / "fixture").read_text(), "modified")
                self.assertTrue((app.parent / ".DS_Store").is_file())
                self.assertEqual(os.readlink(app.parent / "Applications"), "/Applications")


if __name__ == "__main__":
    unittest.main()
