"""Exercise a fresh debug install on a disposable, booted API 35 emulator."""

import re
import shlex
import subprocess
import time
from pathlib import Path
from xml.etree import ElementTree

package = "com.omacus.notebook"
screens = Path("target/android/screens")


def adb(*args):
    return subprocess.check_output(["adb", "-e", *args], timeout=45)


def shell(*args):
    return adb("shell", shlex.join(map(str, args))).decode().strip()


def private(*args):
    return shell("run-as", package, *args)


def start():
    shell("am", "start", "-W", "-n", package + "/.NotebookActivity")


def stop():
    shell("am", "force-stop", package)


def screen(name):
    screens.mkdir(parents=True, exist_ok=True)
    (screens / (name + ".png")).write_bytes(adb("exec-out", "screencap", "-p"))


def wait(*labels, text=None, absent=None, description=None):
    end = time.monotonic() + 35
    nodes = {}
    while time.monotonic() < end:
        xml = adb("exec-out", "uiautomator", "dump", "/dev/tty")
        if b"</hierarchy>" not in xml:
            continue
        root = ElementTree.fromstring(xml.split(b"</hierarchy>")[0] + b"</hierarchy>")
        nodes = {node.get("text"): node for node in root.iter("node")
                 if node.get("package") == package}
        if text is not None and not any(node.get("class") == "android.widget.EditText"
                                        and node.get("text") == text for node in root.iter("node")):
            continue
        if description is not None and not any(node.get("content-desc") == description for node in nodes.values()):
            continue
        if all(label in nodes for label in labels) and absent not in nodes:
            print("Found", labels, repr(text), flush=True)
            return nodes
    raise AssertionError(f"Expected {labels}, {text!r}; visible: {list(nodes)}")


def tap(nodes, label):
    x, y, right, bottom = map(int, re.findall(r"\d+", nodes[label].get("bounds")))
    shell("input", "tap", (x + right) // 2, (y + bottom) // 2)


def type_text(value):
    shell("input", "text", value.replace(" ", "%s"))


def key(*codes):
    shell("input", "keyevent", *codes)


def run():
    adb("install", "--no-incremental", "target/android/x86_64/omacus-debug.apk")
    shell("wm", "density", 320)
    shell("wm", "size", "800x1600")
    shell("wm", "user-rotation", "lock", 0)
    shell("cmd", "uimode", "night", "no")
    start()
    wait("Pages", "Line 1")
    type_text("Trip Budget")
    key("ENTER")
    type_text("12 * 50")
    wait("Copy 600")
    key("ENTER")
    type_text("18 * 24")
    first = "Trip Budget\n12 * 50\n18 * 24"
    tap(wait("Copy 432", "Line 3", text=first, absent="Copy 600"), "Copy 432")
    key("ENTER")
    key("PASTE")
    first += "\n432"
    wait("Copy 432", text=first)
    key("ENTER")
    type_text("1 / 3")
    wait("Copy 0.33")
    key("ENTER")
    type_text("2 m in cm")
    first += "\n1 / 3\n2 m in cm"
    wait("Copy 200 cm", text=first)
    screen("phone-light")
    shell("cmd", "uimode", "night", "yes")
    tap(wait("Copy 200 cm", text=first), "New page")
    wait("Line 1", "Untitled page", absent="Copy 200 cm")
    type_text("Ferry")
    key("ENTER")
    type_text("2+4")
    second = "Ferry\n2+4"
    wait("Copy 6", text=second)
    key("DPAD_LEFT", "DPAD_LEFT")
    shell("wm", "user-rotation", "lock", 1)
    wait("On this device", "Copy 6", text=second)
    type_text("1")
    second = "Ferry\n21+4"
    wait("Copy 25", text=second)
    shell("wm", "user-rotation", "lock", 0)
    tap(wait("Pages", "Copy 25", text=second), "Pages")
    tap(wait("On this device", "Trip Budget"), "Trip Budget")
    tap(wait("Copy 200 cm", text=first), "Done")
    time.sleep(1)
    screen("phone-dark")
    shell("wm", "size", "1920x1400")
    wait("On this device", "Copy 200 cm", text=first)
    screen("tablet-dark")
    shell("cmd", "uimode", "night", "no")
    wait("On this device", "Copy 200 cm", text=first)
    screen("tablet-light")
    tap(wait("Ferry"), "Ferry")
    wait("Copy 25", text=second)
    key("HOME")
    stop()
    start()
    wait("Copy 25", text=second)
    type_text("2")
    wait("Copy 216", text="Ferry\n212+4")
    screen("continued")

    path = "no_backup/notebook"
    before = private("sha256sum", path)
    private("mkdir", path + ".tmp")
    type_text("3")
    error = "Not saved. Try again"
    nodes = wait(error, text="Ferry\n2123+4")
    assert before == private("sha256sum", path)
    screen("failed-write")
    private("rmdir", path + ".tmp")
    tap(nodes, error)
    wait("Line 2", absent=error)
    assert before != private("sha256sum", path)
    stop()
    start()
    tap(wait("Trip Budget", text="Ferry\n2123+4"), "Trip Budget")
    wait("Copy 200 cm", text=first)
    stop()
    private("mv", path, path + ".saved")
    private("touch", path)
    start()
    wait("Couldn’t open pages. Try again", absent="New page")
    assert private("stat", "-c", "%s", path) == "0"
    private("mv", path + ".saved", path)
    tap(wait("Couldn’t open pages. Try again"), "Couldn’t open pages. Try again")
    wait("Copy 200 cm", text=first)
    key("ENTER")
    type_text("100000!")
    nodes = wait("Line 7", text=first + "\n100000!",
                 description="Line 7. Timed out. Try a smaller calculation.")
    assert not any(label.startswith("Copy ") for label in nodes)
    screen("timed-out")
    key(*(["DEL"] * 7))
    type_text("5!")
    wait("Copy 120", text=first + "\n5!")


if __name__ == "__main__":
    assert shell("getprop", "ro.kernel.qemu") == "1"
    assert not shell("pm", "list", "packages", package), "Use a fresh emulator, not an existing notebook"
    try:
        run()
    except Exception:
        screen("failure")
        raise
