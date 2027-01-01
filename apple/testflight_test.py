"""Synthetic checks. Never create an identity or contact a service."""

from datetime import datetime
import base64
import hashlib
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import check_archive
import testflight as tf


SHA = "a" * 40
TEAM = "ABC1234567"
APP = "org.example.Notebook"
WIDGET = APP + ".QuickWidget"
CERT = b"synthetic fixture"
FINGERPRINT = hashlib.sha1(CERT).hexdigest().upper()
OWNER = "avinashjoshi"
APPROVAL = f"internal-only {SHA} 1.2.3 42"
EXTERNAL_APPROVAL = f"external-eligible {SHA} 1.2.3 42"


def entitlements(bundle):
    return {
        "application-identifier": f"{TEAM}.{bundle}",
        "com.apple.developer.team-identifier": TEAM,
        "get-task-allow": False,
        "beta-reports-active": True,
    }


class TestFlight(unittest.TestCase):
    def test_diagnostics_never_repeat_command_or_output(self):
        for message, category in (
            (b"unable to build chain to self-signed root", "certificate trust"),
            (b"errSecInternalComponent", "key access"),
            (b"No profiles for fixture", "provisioning"),
            (b"unknown", "command failed"),
        ):
            error = subprocess.CalledProcessError(65, ["private"], b"entitlements\nerror: " + message, b"private")
            self.assertEqual(tf.failure_category(error), category)
        self.assertEqual(tf.failure_category(ValueError("private")), "validation")

    def test_failed_import_restores_keychain_search_before_deletion(self):
        search = ("security", "list-keychains", "-d", "user")
        root = Path("/fixture")
        chain = root / "private.keychain-db"
        with patch.object(tf, "run", return_value=b'"/first chain"\n"/second"') as run, \
             patch.object(tf, "import_p12", side_effect=ValueError), self.assertRaises(ValueError), \
             tf.ExitStack() as stack:
            tf.import_identity(stack, root, b"fixture", "fixture")
        run.assert_any_call(*search, "-s", chain, "/first chain", "/second")
        self.assertEqual(run.call_args_list[-2].args, (*search, "-s", "/first chain", "/second"))
        self.assertEqual(run.call_args.args, ("security", "delete-keychain", chain))

    def test_dispatch(self):
        env = {
            "GITHUB_REPOSITORY": tf.REPO, "GITHUB_ACTOR": OWNER, "GITHUB_EVENT_NAME": "workflow_dispatch",
            "GITHUB_RUN_ATTEMPT": "1", "GITHUB_REF": "refs/heads/main", "GITHUB_SHA": SHA,
            "GITHUB_WORKFLOW_REF": f"{tf.REPO}/.github/workflows/testflight.yml@refs/heads/main",
            "GITHUB_WORKFLOW_SHA": SHA, "REVIEWED_SHA": SHA, "IOS_VERSION": "1.2.3", "IOS_BUILD": "42",
            "IOS_AUDIENCE": "internal-only",
        }
        self.assertEqual(tf.check_dispatch(env), APPROVAL)
        self.assertEqual(tf.check_dispatch({**env, "IOS_AUDIENCE": "external-eligible"}), EXTERNAL_APPROVAL)
        with self.assertRaises(ValueError):
            tf.check_dispatch({k: v for k, v in env.items() if k != "IOS_AUDIENCE"})
        for key, value in (
            ("IOS_AUDIENCE", ""), ("IOS_AUDIENCE", "external-eligible\n"), ("IOS_AUDIENCE", "false"),
            ("GITHUB_REPOSITORY", "fork/omacus"), ("GITHUB_ACTOR", "another"),
            ("GITHUB_EVENT_NAME", "pull_request"), ("GITHUB_RUN_ATTEMPT", "2"),
            ("GITHUB_REF", "refs/tags/main"), ("GITHUB_WORKFLOW_SHA", "b" * 40),
            ("REVIEWED_SHA", SHA[:7]), ("REVIEWED_SHA", "b" * 40), ("IOS_VERSION", "1.2"),
            ("IOS_VERSION", "1.2.3\n"), ("IOS_BUILD", "0"), ("IOS_BUILD", "0001"), ("IOS_BUILD", "10000"),
        ):
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                tf.check_dispatch({**env, key: value})

    def test_owner_only(self):
        reviewer = {"type": "User", "reviewer": {"login": OWNER}}
        rule = {"type": "required_reviewers", "reviewers": [reviewer], "prevent_self_review": False}
        environment = {
            "id": 1, "name": "ios-internal", "protection_rules": [rule],
            "deployment_branch_policy": {"custom_branch_policies": True},
        }
        tf.check_environment(environment)
        for rules in ([], [{**rule, "reviewers": [reviewer, reviewer]}],
                      [{**rule, "reviewers": [{**reviewer, "type": "Team"}]}]):
            with self.assertRaises(ValueError):
                tf.check_environment({**environment, "protection_rules": rules})
        approval = {"state": "approved", "user": {"login": OWNER}, "comment": APPROVAL,
                    "environments": [environment]}
        tf.check_approval(environment, [approval], APPROVAL)
        external = {**approval, "comment": EXTERNAL_APPROVAL}
        tf.check_approval(environment, [external], EXTERNAL_APPROVAL)
        with self.assertRaises(ValueError):
            tf.check_approval(environment, [approval], EXTERNAL_APPROVAL)
        with self.assertRaises(ValueError):
            tf.check_approval(environment, [external], APPROVAL)
        for approvals in ([], [{**approval, "user": {"login": "another"}}], [{**approval, "state": "rejected"}],
                          [{**approval, "comment": APPROVAL + "0"}], [{**approval, "environments": []}],
                          [{**approval, "environments": [{**environment, "id": 2}]}]):
            with self.assertRaises(ValueError):
                tf.check_approval(environment, approvals, APPROVAL)

    def test_internal_only(self):
        profiles = {APP: "first", WIDGET: "second"}
        options = plistlib.loads(plistlib.dumps(tf.export_options(TEAM, profiles, FINGERPRINT, "internal-only")))
        self.assertEqual(options["method"], "app-store-connect")
        self.assertEqual(options["destination"], "upload")
        self.assertIs(options["testFlightInternalTestingOnly"], True)
        self.assertIs(options["manageAppVersionAndBuildNumber"], False)
        self.assertEqual(options["signingStyle"], "manual")
        self.assertEqual(options["signingCertificate"], FINGERPRINT)
        self.assertEqual(options["provisioningProfiles"], profiles)
        external = plistlib.loads(plistlib.dumps(tf.export_options(TEAM, profiles, FINGERPRINT, "external-eligible")))
        self.assertIs(external["testFlightInternalTestingOnly"], False)
        self.assertEqual(external, {**options, "testFlightInternalTestingOnly": False})
        with self.assertRaises(KeyError):
            tf.export_options(TEAM, profiles, FINGERPRINT, "unknown")
        with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess(
            [], 0, "app-store-connect manageAppVersionAndBuildNumber", ""
        )), self.assertRaises(ValueError):
            tf.check_xcode()

    def test_profile_binding(self):
        profile = {
            "TeamIdentifier": [TEAM], "Platform": ["iOS"], "ExpirationDate": datetime.max,
            "Entitlements": entitlements(APP), "DeveloperCertificates": [CERT],
            "UUID": "00000000-0000-0000-0000-000000000001",
        }
        self.assertEqual(tf.check_profile(profile, TEAM, APP, FINGERPRINT), profile["UUID"])
        for change in (
            {"ExpirationDate": datetime.min}, {"TeamIdentifier": ["OTHER"]}, {"Platform": ["OSX"]},
            {"ProvisionedDevices": ["device"]}, {"ProvisionsAllDevices": True}, {"UUID": "../path"},
            {"DeveloperCertificates": [b"other"]}, {"Entitlements": entitlements(WIDGET)},
            {"Entitlements": {**entitlements(APP), "get-task-allow": True}},
            {"Entitlements": {**entitlements(APP), "beta-reports-active": False}},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                tf.check_profile({**profile, **change}, TEAM, APP, FINGERPRINT)

    def test_private_archive_rejects_file_metadata_imports(self):
        for image in ("Omacus", "QuickWidget"):
            for symbol in ("_fstat", "_fstat$INODE64"):
                with self.subTest(image=image, symbol=symbol), patch("builtins.print"), \
                     patch.object(subprocess, "check_output", return_value=symbol), \
                     self.assertRaisesRegex(ValueError, image):
                    check_archive.report_privacy_matches(Path(image), b"", testflight=True)

    def test_signed_archive_requires_both_profiles_signatures_and_entitlements(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive = root / "test.xcarchive"
            app = archive / "Products/Applications/Omacus.app"
            widget = app / "PlugIns/QuickWidget.appex"
            widget.mkdir(parents=True)
            profiles = {APP: b"first", WIDGET: b"second"}
            for path, bundle in ((app, APP), (widget, WIDGET)):
                (path / "embedded.mobileprovision").write_bytes(profiles[bundle])

            def fake(*args):
                if str(args[-2]).startswith("--extract-certificates="):
                    Path(args[-2].split("=", 1)[1] + "0").write_bytes(CERT)
                if "--entitlements" in args:
                    self.assertIn("--xml", args)
                    return plistlib.dumps(entitlements(APP if args[-1] == app else WIDGET))

            args = (root, archive, TEAM, APP, "1.2.3", "42", profiles, FINGERPRINT)
            with patch.object(tf, "run", side_effect=fake) as run:
                tf.verify_archive(*args)
                run.assert_any_call("codesign", "--verify", "--strict", app)
                run.assert_any_call("codesign", "--verify", "--strict", widget)
                run.assert_any_call(tf.sys.executable, "-I", "apple/check_archive.py", "--testflight",
                                    archive, APP, "1.2.3", "42")
                with self.assertRaises(ValueError):
                    tf.verify_archive(*args[:-1], "F" * 40)
                (widget / "embedded.mobileprovision").write_bytes(b"first")
                with self.assertRaises(ValueError):
                    tf.verify_archive(*args)

    def test_missing_gate_never_signs(self):
        with patch.dict(os.environ, {"GH_TOKEN": "fixture"}, clear=True), \
             patch.object(tf.sys, "argv", ["testflight.py", "deliver"]), \
             patch.object(tf, "deliver") as deliver, self.assertRaises(KeyError):
            tf.main()
        deliver.assert_not_called()

    def exercise_upload(self, audience, failure=None):
        encoded = base64.b64encode(b"fixture").decode()
        config = {
            "TF_TEAM": TEAM, "TF_APP_ID": "org.invalid.Notebook", "TF_PASSWORD": "fixture",
            "TF_P12": encoded, "TF_APP_PROFILE": encoded, "TF_WIDGET_PROFILE": encoded,
            "TF_KEY_ID": TEAM, "TF_ISSUER": "00000000-0000-0000-0000-000000000001",
            "TF_KEY": base64.b64encode(b"-----BEGIN PRIVATE KEY-----fixture").decode(),
        }
        exports = []

        def simulate(*args):
            if "-exportArchive" in args:
                options = args[args.index("-exportOptionsPlist") + 1]
                exports.append(plistlib.loads(options.read_bytes()))
                if failure == "upload":
                    raise ValueError(failure)
            return plistlib.dumps({})

        with tempfile.TemporaryDirectory() as tmp, \
             patch.dict(os.environ, {"IOS_AUDIENCE": audience, "IOS_VERSION": "1.2.3", "IOS_BUILD": "42", "RUNNER_TEMP": tmp}), \
             patch.object(Path, "home", return_value=Path(tmp)), patch.object(tf, "check_xcode"), \
             patch("builtins.print"), patch.object(tf, "import_identity", return_value=FINGERPRINT), \
             patch.object(tf, "settings", return_value=[]), patch.object(tf, "check_profile", side_effect=["one", "two"]), \
             patch.object(tf, "run", side_effect=simulate) as run, \
             patch.object(tf, "verify_archive") as verify, patch.object(tf, "check_main") as check:
            if failure in ("verify_archive", "check_main"):
                (verify if failure == "verify_archive" else check).side_effect = ValueError(failure)
            if failure:
                with self.assertRaisesRegex(ValueError, failure):
                    tf.deliver("fixture", config)
            else:
                tf.deliver("fixture", config)
            if failure in ("verify_archive", "check_main"):
                self.assertFalse(any("-exportArchive" in call.args for call in run.call_args_list))
            else:
                verify.assert_called_once()
                check.assert_called_once_with("fixture", approved=True)
                self.assertEqual(len(exports), 1)
                self.assertIs(exports[0]["testFlightInternalTestingOnly"], audience == "internal-only")
            self.assertFalse(list(Path(tmp).rglob("*.mobileprovision")))

    def test_failed_archive_or_changed_main_never_exports(self):
        for audience in ("internal-only", "external-eligible"):
            for failure in ("verify_archive", "check_main"):
                with self.subTest(audience=audience, failure=failure):
                    self.exercise_upload(audience, failure)

    def test_one_export_no_fallback(self):
        for audience in ("internal-only", "external-eligible"):
            for failure in (None, "upload"):
                with self.subTest(audience=audience, failure=failure):
                    self.exercise_upload(audience, failure)


if __name__ == "__main__":
    unittest.main()
