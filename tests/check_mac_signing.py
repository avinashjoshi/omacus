"""Exercise the release gate without a signing identity or network access."""

import os
from pathlib import Path
import platform
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import call, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / ".github/scripts"))
import sign_mac as mac


class DirectMac(unittest.TestCase):
    def test_release_gate(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        check, rest = workflow.split("\n  sign-mac:")
        sign, publish = rest.split("\n  publish:")
        self.assertIn("steps.version.outputs.mac_mode == 'adhoc'", check)
        self.assertIn("needs.build.result == 'success'", sign)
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
        for label in ("Apple Distribution: Example (ABCDEFGHIJ)",
                      "Developer ID Application: Example (KLMNOPQRST)"):
            run.return_value = f'1) {"A" * 40} "{label}"'
            with TemporaryDirectory() as temp, self.assertRaises(ValueError):
                with mac.identity(Path(temp), "ABCDEFGHIJ", "YQ==", "fixture"):
                    self.fail("accepted wrong identity")
            self.assertEqual(run.call_args.args[:2], ("security", "delete-keychain"))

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
        self.assertEqual(len(signatures), 4)
        for index, args in enumerate(signatures):
            self.assertIn("--timestamp", args)
            self.assertIn("B" * 40, args)
            if index % 2 == 0:
                self.assertIn("runtime", args)
            else:
                run.assert_any_call("xcrun", "stapler", "validate", args[-1])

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
