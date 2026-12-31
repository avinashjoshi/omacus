"""Drive the installed editor against one disposable desktop, never a live relay."""

import sys
import subprocess
import time
from pathlib import Path
from urllib.request import urlopen
from xml.etree import ElementTree

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from smoke import adb, key, screen, shell, tap, type_text

package = "com.omacus.syncfixture"
activity = package + "/com.omacus.notebook.SharedTestActivity"
control, relay = map(int, sys.argv[1:])
original = "Ferry\n5 × 6"
draft = original + "\n12 * 50\n18 * 2"


def desktop(action):
    with urlopen(f"http://127.0.0.1:{control}/v1/{action}", timeout=30) as response:
        assert response.status == 200


def start(quick=False):
    args = ["-a", "com.omacus.notebook.QUICK_CALCULATION"] if quick else []
    shell("am", "start", "-W", "-n", activity, *args)


def stop():
    shell("am", "force-stop", package)


def wait(*labels, text=None, absent=None):
    end = time.monotonic() + 90
    seen = []
    while time.monotonic() < end:
        xml = adb("exec-out", "uiautomator", "dump", "/dev/tty")
        if b"</hierarchy>" not in xml:
            continue
        root = ElementTree.fromstring(xml.split(b"</hierarchy>")[0] + b"</hierarchy>")
        nodes = [node for node in root.iter("node") if node.get("package") == package]
        seen = [node.get("text") for node in nodes]
        if text is not None and not any(node.get("class") == "android.widget.EditText"
                                        and node.get("text") == text for node in nodes):
            continue
        if all(label in seen for label in labels) and absent not in seen:
            print("Found", labels, flush=True)
            return nodes
    missing = [label for label in labels if label not in seen]
    raise AssertionError(f"Expected {labels}, missing {missing}, editor match required: {text is not None}")


def click(label, index=0, *, text=None):
    nodes = wait(label, text=text)
    matches = [node for node in nodes if node.get("text") == label]
    tap({label: matches[index]}, label)


def reverse(device, host):
    adb("reverse", f"tcp:{device}", f"tcp:{host}")


def join():
    start()
    click("Pages", text=original)
    click("Sync")
    click("Join code")
    type_text("EXAMPLE")
    click("Request approval")
    wait("000 000", "sample words for testing", "Waiting for approval…",
         absent="Numbers and words match")
    desktop("approve")
    click("Numbers and words match")
    nodes = wait(original, "Ferry\n9 × 7", "Join notebook")
    boxes = [n for n in nodes if n.get("checkable") == "true"]
    assert len(boxes) == 2 and all(n.get("checked") == "false" for n in boxes)
    click(original)
    screen("sync-selection")
    click("Join notebook")
    wait("Exchanged with the server. Other devices may not have received these changes yet.")
    desktop("return")
    click("Done")
    click("Pages", text=original)
    rows = wait("Shared", "On this device", "Ferry")
    assert sum(row.get("text") == "Ferry" for row in rows) == 3
    screen("sync-pages")
    click("Ferry", 0)
    wait("Shared · Exchanged", "Copy 30", text=original)


def edit_offline():
    adb("reverse", "--remove", "tcp:33542")
    key("ENTER")
    type_text("12 * 50")
    wait("Copy 600", "Shared · Pending")
    key("ENTER")
    type_text("18 * 2")
    click("Shared · Pending", text=draft)
    click("Sync now")
    wait("Shared · Offline · Pending", "Copy 36", text=draft)
    stop()
    start()
    wait("Shared · Pending", "Copy 36", text=draft)
    type_text("4")
    wait("Shared · Pending", "Copy 432", text=draft + "4", absent="Copy 600")
    screen("sync-phone-light")
    click("Copy 432")
    start(quick=True)
    wait("Back", text="Scratch\n7 + 3\n")
    key("PASTE")
    wait("Copy 432", text="Scratch\n7 + 3\n432")
    screen("sync-paste")
    click("Back")
    wait("Shared · Pending", "Copy 432", text=draft + "4")
    if scale == 2:
        shell("wm", "user-rotation", "lock", 1)
        wait("Shared", "Shared · Pending", "Line 4", text=draft + "4")
        key("DPAD_LEFT")
        click("Done")
        wait("On this device", "Shared · Pending", "Line 4", text=draft + "4")
        shell("wm", "user-rotation", "lock", 0)
        wait("Pages", "Shared · Pending", text=draft + "4")
        type_text("0")
        wait("Copy 3,672", text=draft + "04")
        key("DEL", "DPAD_RIGHT")
        wait("Copy 432", text=draft + "4")
    shell("cmd", "uimode", "night", "yes")
    click("Done", text=draft + "4")
    time.sleep(1)
    screen("sync-phone-dark")
    shell("wm", "size", wide)
    wait("On this device", "Shared · Pending", "Copy 432", text=draft + "4")
    screen("sync-wide-dark")
    shell("cmd", "uimode", "night", "no")
    wait("On this device", "Shared · Pending", "Copy 432", text=draft + "4")
    screen("sync-wide-light")
    stop()
    reverse(33542, relay)
    start()
    if scale == 2:
        shell("run-as", package, "touch", "no_backup/hold")
    click("Shared · Pending", text=draft + "4")
    click("Sync now")
    if scale == 2:
        wait("Shared · Syncing…", text=draft + "4")
        type_text("+1")
        wait("Copy 433", text=draft + "4+1")
        shell("run-as", package, "rm", "no_backup/hold")
        wait("Shared · Pending", "Copy 433", text=draft + "4+1")
    else:
        wait("Shared · Exchanged", "Copy 432", text=draft + "4")
    desktop("edited")
    if scale == 2:
        click("Shared · Pending")
        click("Sync now")
        wait("Shared · Exchanged", "Copy 433", text=draft + "4+1")
    click("Ferry", 1)
    wait("On this device", "Copy 30", text=original)
    click("Ferry", 2)
    wait("Copy 63", text="Ferry\n9 × 7")
    click("Map")
    wait("Shared · Exchanged", text="Map\nroute 7")


def protect():
    click("Trip")
    wait("Shared · Exchanged", text="Trip\ntrain 8")
    sealed = "no_backup/sync.v1"
    shell("run-as", package, "cp", sealed, sealed + ".previous")
    shell("run-as", package, "mkdir", "no_backup/sync.tmp")
    key("MOVE_END", *(["DEL"] * len("train 8")))
    type_text("11+6")
    wait("Copy 17", "Not saved. Try again", text="Trip\n11+6")
    shell("run-as", package, "rmdir", "no_backup/sync.tmp")
    click("Not saved. Try again")
    wait("Shared · Pending", "Copy 17")
    desktop("conflict")
    click("Shared · Pending")
    click("Sync now")
    wait("Shared · Needs review", "Copy 17")
    desktop("delete")
    stop()
    start()
    click("Shared · Pending")
    click("Sync now")
    wait("Shared · Needs review", "Copy 17")
    desktop("finish")
    screen("sync-review")
    stop()
    shell("run-as", package, "mv", sealed, sealed + ".saved")
    shell("run-as", package, "touch", sealed)
    start()
    wait("Couldn’t open Sync. Try again", "Open local pages", absent="New page")
    shell("run-as", package, "mv", sealed + ".saved", sealed)
    click("Couldn’t open Sync. Try again")
    wait("Shared · Pending", "Copy 17", text="Trip\n11+6")
    shell("run-as", package, "mv", sealed + ".previous", sealed)
    type_text("+1")
    wait("Not saved. Review changes", "Copy 18", text="Trip\n11+6+1")
    stop()


if __name__ == "__main__":
    assert shell("getprop", "ro.kernel.qemu") == "1"
    assert shell("pm", "clear", package) == "Success"
    scale = 1 if shell("getprop", "ro.build.version.sdk") == "30" else 2
    wide = f"{960 * scale}x{700 * scale}"
    shell("wm", "density", 160 * scale)
    shell("wm", "size", f"{400 * scale}x{800 * scale}")
    shell("cmd", "uimode", "night", "no")
    reverse(33541, control)
    reverse(33542, relay)
    try:
        join()
        edit_offline()
        protect()
    except Exception:
        screen("sync-failure")
        raise
    finally:
        for port in (33541, 33542):
            if f"tcp:{port} ".encode() in adb("reverse", "--list"):
                subprocess.run(["adb", "-e", "reverse", "--remove", f"tcp:{port}"])
