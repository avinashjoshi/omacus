"""Check the device products of an Omacus Release archive, before distribution."""

import argparse
from pathlib import Path
import plistlib
import subprocess


def info(bundle):
    return plistlib.loads((bundle / "Info.plist").read_bytes())


def report_privacy_matches(binary, contents, testflight):
    imports = subprocess.check_output(["nm", "-uj", binary], text=True).splitlines()
    functions = {
        "_stat", "_fstat", "_fstatat", "_lstat", "_getattrlist", "_getattrlistbulk",
        "_fgetattrlist", "_getattrlistat", "_mach_absolute_time",
        "_statfs", "_fstatfs", "_statvfs", "_fstatvfs",
    }
    hits = sorted(symbol for symbol in imports if symbol.split("$")[0] in functions)
    markers = (
        "creationDate", "modificationDate", "fileModificationDate", "contentModificationDate",
        "systemUptime", "volumeAvailableCapacity", "volumeTotalCapacity", "systemFreeSize",
        "systemSize", "activeInputModes", "UserDefaults",
    )
    lower = contents.lower()
    hits.extend(name for name in markers if name.lower().encode() in lower)
    print(f"{binary.name}: privacy API matches for review: {', '.join(hits) or 'none'}")
    if testflight and hits:
        raise ValueError(f"Review required-reason APIs in {binary.name} before TestFlight")


def check_bundle(bundle, identifier, version, build, display_name, testflight):
    data = info(bundle)
    assert data["CFBundleIdentifier"] == identifier, f"{bundle.name}: wrong bundle ID"
    assert data["CFBundleDisplayName"] == display_name
    assert data["CFBundleShortVersionString"] == version
    assert data["CFBundleVersion"] == build
    assert data["CFBundleSupportedPlatforms"] == ["iPhoneOS"]
    assert sorted(data["UIDeviceFamily"]) == [1, 2]
    assert "NSAppTransportSecurity" not in data
    for resource in [*data["UIAppFonts"], "icon-256.png"]:
        assert (bundle / resource).is_file(), f"{bundle.name}: missing {resource}"

    binary = bundle / data["CFBundleExecutable"]
    assert subprocess.check_output(["lipo", "-archs", binary], text=True).strip() == "arm64"
    commands = subprocess.check_output(["xcrun", "vtool", "-show-build", binary], text=True)
    platforms = [line.split()[-1].upper() for line in commands.splitlines() if "platform " in line]
    assert platforms in (["IOS"], ["2"]), commands
    contents = binary.read_bytes()
    report_privacy_matches(binary, contents, testflight)
    for marker in (b"OMACUS_TEST_", b"SimulatorPeer", b"http://127.0.0.1", b"XCTest.framework",
                   b"/etc/localtime", b"/usr/share/zoneinfo", b"mobile bridge unwind probe"):
        assert marker not in contents, f"{bundle.name}: found {marker!r}"
    print(f"{bundle.name}: arm64 iOS, {version} ({build}), {display_name}")
    return data


def check(archive, identifier, version, build, testflight):
    app = archive / "Products/Applications/Omacus.app"
    widget = app / "PlugIns/QuickWidget.appex"
    assert info(archive)["ApplicationProperties"]["ApplicationPath"] == "Applications/Omacus.app"
    assert list(archive.glob("Products/**/*.appex")) == [widget]
    assert not list(app.rglob("*.xctest")) and not list(app.rglob("*.debug.dylib"))

    host = check_bundle(app, identifier, version, build, "Omacus", testflight)
    assert host["CFBundlePackageType"] == "APPL"
    assert host["CFBundleURLTypes"][0]["CFBundleURLSchemes"] == ["omacus"]
    assert (app / "Assets.car").is_file()
    for key in ("CFBundleIcons", "CFBundleIcons~ipad"):
        assert host[key]["CFBundlePrimaryIcon"]["CFBundleIconName"] == "AppIcon", key
    extension = check_bundle(widget, identifier + ".QuickWidget", version, build, "Quick calculation", testflight)
    assert extension["CFBundlePackageType"] == "XPC!"
    assert extension["NSExtension"]["NSExtensionPointIdentifier"] == "com.apple.widgetkit-extension"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--testflight", action="store_true")
    parser.add_argument("archive", type=Path)
    parser.add_argument("identifier")
    parser.add_argument("version")
    parser.add_argument("build")
    check(**vars(parser.parse_args()))
