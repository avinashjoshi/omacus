"""Manual GitHub-hosted TestFlight uploads. See TESTFLIGHT.md."""

import base64
from contextlib import ExitStack
from datetime import datetime, timezone
import hashlib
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

sys.path.insert(0, str(Path(__file__).resolve().parent))
from signing_identity import import_p12


REPO = "avinashjoshi/omacus"
ENVIRONMENT = "ios-internal"
INTERNAL_ONLY = {"internal-only": True, "external-eligible": False}
PROJECT = ["xcodebuild", "-project", "apple/Omacus.xcodeproj", "-configuration", "Release"]
UUID = r"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}"


def require(condition):
    if not condition:
        raise ValueError("TestFlight check failed")


def run(*args, **kwargs):
    return subprocess.run(args, check=True, capture_output=True, **kwargs).stdout


def failure_category(error):
    if not isinstance(error, subprocess.CalledProcessError):
        return "local file operation" if isinstance(error, OSError) else "validation"
    stderr = error.stderr or b""
    stdout = error.stdout or b""
    if isinstance(stderr, str) or isinstance(stdout, str):
        return "command failed"
    output = stderr.lower() + b"\n" + b"\n".join(
        line for line in stdout.lower().splitlines() if b"error:" in line or b"failed" in line
    )
    for category, patterns in (
        ("certificate trust", (b"unable to build chain", b"not trusted", b"cssmerr_tp")),
        ("key access", (b"errsecinternalcomponent", b"interaction is not allowed", b"keychain")),
        ("provisioning", (b"provisioning profile", b"no profiles for")),
        ("identity", (b"signing certificate", b"signing identity")),
        ("entitlements", (b"entitlements",)),
        ("signature", (b"command codesign failed", b"invalid signature")),
        ("linking", (b"ld: ", b"linker command failed")),
        ("compilation", (b"command swiftcompile failed", b"command compileswift failed")),
        ("privacy review", (b"review required-reason apis",)),
        ("authorization", (b"http 403", b"http 401", b"authentication failed")),
    ):
        if any(pattern in output for pattern in patterns):
            return category
    return "command failed"


def check_dispatch(env):
    sha = env["REVIEWED_SHA"]
    require(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_ACTOR"] == REPO.split("/")[0])
    require(env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and env["GITHUB_RUN_ATTEMPT"] == "1")
    require(env["GITHUB_REF"] == "refs/heads/main")
    require(env["GITHUB_WORKFLOW_REF"] == f"{REPO}/.github/workflows/testflight.yml@refs/heads/main")
    require(re.fullmatch("[0-9a-f]{40}", sha) and sha == env["GITHUB_SHA"] == env["GITHUB_WORKFLOW_SHA"])
    require(re.fullmatch(r"(0|[1-9][0-9]{0,3})(\.(0|[1-9][0-9]?)){2}", env["IOS_VERSION"]))
    require(re.fullmatch("[1-9][0-9]{0,3}", env["IOS_BUILD"]))
    require(env.get("IOS_AUDIENCE") in INTERNAL_ONLY)
    return f"{env['IOS_AUDIENCE']} {sha} {env['IOS_VERSION']} {env['IOS_BUILD']}"


def check_environment(environment):
    require(environment["name"] == ENVIRONMENT)
    require(environment["deployment_branch_policy"]["custom_branch_policies"] is True)
    rules = environment["protection_rules"]
    [gate] = [rule for rule in rules if rule["type"] == "required_reviewers"]
    [owner] = gate["reviewers"]
    require(owner["type"] == "User" and owner["reviewer"]["login"] == REPO.split("/")[0])
    require(gate["prevent_self_review"] is False)


def check_approval(environment, approvals, expected):
    [approval] = approvals
    require(approval["state"] == "approved" and approval["comment"] == expected)
    require(approval["user"]["login"] == REPO.split("/")[0])
    [approved] = approval["environments"]
    require(approved["id"] == environment["id"] and approved["name"] == ENVIRONMENT)


def check_main(token, approved):
    def api(path):
        return json.loads(run("gh", "api", f"repos/{REPO}/{path}", env={**os.environ, "GH_TOKEN": token}))

    expected = check_dispatch(os.environ)
    sha = os.environ["REVIEWED_SHA"]
    require(run("git", "rev-parse", "HEAD").decode().strip() == sha)
    require(api("git/ref/heads/main")["object"]["sha"] == sha)
    environment = api(f"environments/{ENVIRONMENT}")
    check_environment(environment)
    if approved:
        check_approval(environment, api(f"actions/runs/{os.environ['GITHUB_RUN_ID']}/approvals"), expected)
    else:
        print("After the owner checks in apple/TESTFLIGHT.md, approve with this exact comment:")
        print(expected)


def check_xcode():
    result = subprocess.run(["xcodebuild", "-help"], capture_output=True, text=True, check=True)
    help_text = result.stdout + result.stderr
    option = re.search(r"(?m)^\s*testFlightInternalTestingOnly\s*:\s*Bool\s*\n\s*(.+)", help_text)
    require(option and "When enabled, this build cannot be distributed via external TestFlight or the App Store" in option[1])
    require("app-store-connect" in help_text and "manageAppVersionAndBuildNumber" in help_text)
    print("Xcode supports the required TestFlight export controls.", flush=True)


def link_settings():
    resources = run("xcrun", "--sdk", "iphoneos", "clang", "-print-resource-dir").decode().strip()
    runtime = Path(resources) / "lib/darwin/libclang_rt.ios.a"
    require(runtime.is_file())
    return [
        f"LIBRARY_SEARCH_PATHS={Path.cwd()}/target/testflight/aarch64-apple-ios/release",
        f'OTHER_LDFLAGS="{runtime}" $(inherited)',
    ]


def archive_command(directory, archive, args):
    return [*PROJECT, "-scheme", "Omacus", "-destination", "generic/platform=iOS",
            "-derivedDataPath", directory / "DerivedData", "-archivePath", archive, *args, "archive"]


def settings(team, app, version, build, profiles):
    args = [
        *link_settings(),
        "CODE_SIGN_STYLE=Manual", "CODE_SIGN_IDENTITY=Apple Distribution",
        f"DEVELOPMENT_TEAM={team}", f"OMACUS_BUNDLE_ID={app}",
        f"MARKETING_VERSION={version}", f"CURRENT_PROJECT_VERSION={build}",
        "PROVISIONING_PROFILE_SPECIFIER=$(PROFILE_$(TARGET_NAME))",
        f"PROFILE_Omacus={profiles[app]}", f"PROFILE_QuickWidget={profiles[app + '.QuickWidget']}",
    ]
    for target, bundle in (("Omacus", app), ("QuickWidget", app + ".QuickWidget")):
        [record] = json.loads(run(*PROJECT, "-target", target, "-sdk", "iphoneos",
                                  *args, "-showBuildSettings", "-json"))
        values = record["buildSettings"]
        require(values["PRODUCT_BUNDLE_IDENTIFIER"] == bundle and values["DEVELOPMENT_TEAM"] == team)
        require(values["PROVISIONING_PROFILE_SPECIFIER"] == profiles[bundle])
        require(values["CODE_SIGN_STYLE"] == "Manual" and values["CODE_SIGN_IDENTITY"] == "Apple Distribution")
        require(values["MARKETING_VERSION"] == version and values["CURRENT_PROJECT_VERSION"] == build)
    return args


def export_options(team, profiles, fingerprint, audience):
    return {
        "method": "app-store-connect",
        "destination": "upload",
        "testFlightInternalTestingOnly": INTERNAL_ONLY[audience],
        "manageAppVersionAndBuildNumber": False,
        "uploadSymbols": False,
        "signingStyle": "manual",
        "teamID": team,
        "signingCertificate": fingerprint,
        "provisioningProfiles": profiles,
    }


def check_entitlements(entitlements, team, bundle):
    require(entitlements["application-identifier"] == f"{team}.{bundle}")
    require(entitlements["com.apple.developer.team-identifier"] == team)
    require(entitlements.get("get-task-allow", False) is False)


def check_profile(profile, team, bundle, fingerprint):
    require(profile["TeamIdentifier"] == [team] and "iOS" in profile["Platform"])
    require(profile["ExpirationDate"] > datetime.now(timezone.utc).replace(tzinfo=None))
    require("ProvisionedDevices" not in profile and "ProvisionsAllDevices" not in profile)
    check_entitlements(profile["Entitlements"], team, bundle)
    require(profile["Entitlements"]["beta-reports-active"] is True)
    [certificate] = profile["DeveloperCertificates"]
    require(hashlib.sha1(certificate).hexdigest().upper() == fingerprint)
    require(re.fullmatch(UUID, profile["UUID"]))
    return profile["UUID"]


def signing_keychain(stack, directory, p12, password):
    keychain = directory / "private.keychain-db"
    key = secrets.token_hex(32)
    search = ("security", "list-keychains", "-d", "user")
    previous = shlex.split(run(*search).decode())
    run("security", "create-keychain", "-p", key, keychain)
    stack.callback(run, "security", "delete-keychain", keychain)
    stack.callback(run, *search, "-s", *previous)
    run(*search, "-s", keychain, *previous)
    run("security", "set-keychain-settings", "-lut", "3600", keychain)
    run("security", "unlock-keychain", "-p", key, keychain)
    import_p12(run, keychain, p12, password)
    run("security", "set-key-partition-list", "-S", "apple-tool:,apple:", "-s", "-k", key, keychain)
    return keychain


def import_identity(stack, directory, p12, password):
    keychain = signing_keychain(stack, directory, p12, password)
    print("Checking certificate trust and default signing identity lookup.", flush=True)
    find = ("security", "find-identity", "-v", "-p", "codesigning")
    identities = run(*find, keychain).decode()
    [fingerprint] = re.findall(r'\d+\) ([A-F0-9]{40}) "Apple Distribution: ', identities)
    require(fingerprint in run(*find).decode())
    return fingerprint


def signing_fingerprint(directory, path, bundle):
    prefix = str(directory / bundle) + ".cert"
    run("codesign", "-d", f"--extract-certificates={prefix}", path)
    return hashlib.sha1(Path(prefix + "0").read_bytes()).hexdigest().upper()


def signed_entitlements(path):
    return plistlib.loads(run("codesign", "-d", "--entitlements", "-", "--xml", path))


def verify_signature(directory, path, team, bundle, fingerprint):
    print("Checking signature integrity.", flush=True)
    run("codesign", "--verify", "--strict", path)
    print("Checking signing certificate.", flush=True)
    require(signing_fingerprint(directory, path, bundle) == fingerprint)
    print("Checking signed entitlements.", flush=True)
    check_entitlements(signed_entitlements(path), team, bundle)


def verify_archive(directory, archive, team, app, version, build, embedded, fingerprint):
    print("Checking archive products and privacy.", flush=True)
    run(sys.executable, "-I", "apple/check_archive.py", "--testflight", archive, app, version, build)
    host = archive / "Products/Applications/Omacus.app"
    require(list(archive.glob("Products/**/*.app")) == [host])
    for bundle, path in ((app + ".QuickWidget", host / "PlugIns/QuickWidget.appex"), (app, host)):
        print("Checking embedded app profile." if bundle == app else "Checking embedded widget profile.", flush=True)
        require((path / "embedded.mobileprovision").read_bytes() == embedded[bundle])
        verify_signature(directory, path, team, bundle, fingerprint)


def deliver(token, config):
    def decode(name):
        return base64.b64decode(config[name], validate=True)

    team, app = config["TF_TEAM"], config["TF_APP_ID"]
    version, build = os.environ["IOS_VERSION"], os.environ["IOS_BUILD"]
    require(re.fullmatch("[A-Z0-9]{10}", team) and config["TF_PASSWORD"])
    require(re.fullmatch(r"[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+", app))
    require(not app.lower().startswith(("com.omacus.local.", "org.example.")))
    require(re.fullmatch("[A-Z0-9]{10}", config["TF_KEY_ID"]) and re.fullmatch(UUID, config["TF_ISSUER"]))
    key = decode("TF_KEY")
    require(key.startswith(b"-----BEGIN PRIVATE KEY-----"))
    embedded = {app: decode("TF_APP_PROFILE"), app + ".QuickWidget": decode("TF_WIDGET_PROFILE")}
    check_xcode()
    with TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as tmp, ExitStack() as stack:
        directory = Path(tmp)
        print("Checking distribution identity and both profiles.", flush=True)
        fingerprint = import_identity(stack, directory, decode("TF_P12"), config["TF_PASSWORD"])
        profiles = {}
        install = Path.home() / "Library/Developer/Xcode/UserData/Provisioning Profiles"
        install.mkdir(parents=True, exist_ok=True)
        for bundle, data in embedded.items():
            print("Installing app profile." if bundle == app else "Installing widget profile.", flush=True)
            source = directory / "profile.mobileprovision"
            source.write_bytes(data)
            profile = plistlib.loads(run("security", "cms", "-D", "-i", source))
            uuid = check_profile(profile, team, bundle, fingerprint)
            profiles[bundle] = uuid
            path = install / (uuid + ".mobileprovision")
            with path.open("xb") as file:
                stack.callback(path.unlink)
                file.write(data)
        print("Checking Xcode target settings and profile mapping.", flush=True)
        args = settings(team, app, version, build, profiles)
        archive = directory / "Omacus.xcarchive"
        print("Creating signed archive.", flush=True)
        run(*archive_command(directory, archive, args))
        verify_archive(directory, archive, team, app, version, build, embedded, fingerprint)
        print("Preparing export options and upload key.", flush=True)
        options = directory / "ExportOptions.plist"
        audience = os.environ["IOS_AUDIENCE"]
        options.write_bytes(plistlib.dumps(export_options(team, profiles, fingerprint, audience)))
        private = directory / "AuthKey.p8"
        private.write_bytes(key)
        print("Rechecking main and owner approval.", flush=True)
        check_main(token, approved=True)
        print(f"Uploading to App Store Connect: {audience}.", flush=True)
        run("xcodebuild", "-exportArchive", "-archivePath", archive, "-exportOptionsPlist", options,
            "-exportPath", directory / "export", "-allowProvisioningUpdates", "-authenticationKeyPath", private,
            "-authenticationKeyID", config["TF_KEY_ID"], "-authenticationKeyIssuerID", config["TF_ISSUER"])
        print("Upload command completed. Check processing, audience and compliance in App Store Connect.", flush=True)


def main():
    os.umask(0o077)
    config = {name: os.environ.pop(name) for name in list(os.environ) if name.startswith("TF_")}
    token = os.environ.pop("GH_TOKEN")
    [mode] = sys.argv[1:]
    require(mode in ("preflight", "deliver"))
    print("Checking dispatch and owner controls.", flush=True)
    check_main(token, approved=mode == "deliver")
    if mode == "deliver":
        print("Checking delivery inputs and Xcode support.", flush=True)
        deliver(token, config)


if __name__ == "__main__":
    if sys.argv[1:] == ["unsigned"]:
        root = Path(os.environ["RUNNER_TEMP"])
        subprocess.run(archive_command(root, root / "Internal.xcarchive", [
            *link_settings(), "CODE_SIGNING_ALLOWED=NO", "OMACUS_BUNDLE_ID=org.example.Notebook",
            "MARKETING_VERSION=1.2.3", "CURRENT_PROJECT_VERSION=42",
        ]), check=True)
    elif sys.argv[1:] == ["dry-run"]:
        check_xcode()
        profiles = {
            "org.example.Notebook": "00000000-0000-0000-0000-000000000001",
            "org.example.Notebook.QuickWidget": "00000000-0000-0000-0000-000000000002",
        }
        settings("ABC1234567", "org.example.Notebook", "1.2.3", "42", profiles)
        for audience in INTERNAL_ONLY:
            options = export_options("ABC1234567", profiles, "A" * 40, audience)
            flag = plistlib.loads(plistlib.dumps(options))["testFlightInternalTestingOnly"]
            require(flag is (audience == "internal-only"))
            print(f"{audience}: app-store-connect upload, testFlightInternalTestingOnly={flag}")
        print("Separate manual app and widget settings verified. No signing or upload.")
    else:
        try:
            main()
        except Exception as error:
            print(f"Failure category: {failure_category(error)}.", flush=True)
            sys.exit("Delivery stopped. Check prerequisites and processing; never switch audiences to retry.")
