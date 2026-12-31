"""Test the installed route and Launcher widget on a fresh API 35 emulator."""

import re
import time
from xml.etree import ElementTree

from smoke import adb, key, package, screen, shell, start, stop, tap, type_text, wait

title = "Quick calculation"
action = package + ".QUICK_CALCULATION"


def quick(*args):
    shell("am", "start", "-W", "-n", package + "/.NotebookActivity", "-a", action, *args)


def keyboard(visible):
    end = time.monotonic() + 10
    while time.monotonic() < end:
        if f"mInputShown={str(visible).lower()}" in shell("dumpsys", "input_method"):
            return
        time.sleep(0.25)
    raise AssertionError(f"Expected keyboard visible={visible}")


def route():
    start()
    wait("Untitled page")
    type_text(title)
    key("ENTER")
    type_text("2+4")
    key("DPAD_LEFT", "DPAD_LEFT")
    original = title + "\n2+4"
    wait("Copy 6", text=original)
    quick("-d", "omacus://quick?page=other")
    wait("Copy 6", text=original, absent="Back")
    key("HOME")
    stop()

    quick()
    wait(title, "Back", "Line 1")
    keyboard(True)
    type_text("12 * 50")
    tap(wait("Copy 600", text="12 * 50"), "Done")
    keyboard(False)
    tap(wait("Back"), "Back")
    wait("Copy 6", text=original, absent="Back")
    type_text("1")
    original = title + "\n21+4"
    tap(wait("Copy 25", text=original), "Pages")
    wait("On this device")
    key("HOME")
    quick()
    wait("Back", "Line 2", text="12 * 50\n", absent="On this device")
    keyboard(True)
    quick("--es", "page", "other", "--es", "text", "1+1")
    wait("Back", "Line 2", text="12 * 50\n", absent="Copy 600")
    type_text("18 * 24")
    text = "12 * 50\n18 * 24"
    nodes = wait("Copy 432", "Line 2", text=text, absent="Copy 600")
    screen("quick-light")
    tap(nodes, "Copy 432")
    key("ENTER")
    key("PASTE")
    text += "\n432"
    wait("Copy 432", text=text)
    screen("quick-paste")
    shell("wm", "user-rotation", "lock", 1)
    wait("On this device", "Back", text=text)
    key("ENTER")
    type_text("2+3")
    text += "\n2+3"
    tap(wait("Copy 5", text=text), "Done")
    keyboard(False)
    shell("wm", "user-rotation", "lock", 0)
    shell("wm", "size", "1920x1400")
    wait("On this device", "Copy 5", "Back", text=text)
    keyboard(False)
    screen("quick-wide")
    shell("cmd", "uimode", "night", "yes")
    wait("On this device", "Copy 5", "Back", text=text)
    keyboard(False)
    screen("quick-wide-dark")
    shell("wm", "size", "800x1600")
    wait("Pages", "Copy 5", "Back", text=text)
    keyboard(False)
    screen("quick-dark")
    key("BACK")
    wait("Copy 25", text=original, absent="Back")
    quick()
    wait("Line 5", text=text + "\n")
    key("HOME")
    stop()
    start()
    wait("Copy 25", text=original, absent="Back")
    type_text("2")
    wait("Copy 216", text=title + "\n212+4")
    screen("quick-return")


def find(label, expand=None):
    end = time.monotonic() + 15
    nodes = []
    while time.monotonic() < end:
        xml = adb("exec-out", "uiautomator", "dump", "/dev/tty")
        if b"</hierarchy>" not in xml:
            continue
        root = ElementTree.fromstring(xml.split(b"</hierarchy>")[0] + b"</hierarchy>")
        nodes = list(root.iter("node"))
        for node in nodes:
            if label in (node.get("content-desc"), node.get("text"),
                         node.get("resource-id").split("/")[-1]):
                return node
        if expand:
            for node in nodes:
                if node.get("text") == expand and node.get("class") == "android.widget.TextView":
                    tap({expand: node}, expand)
                    expand = None
                    break
    ids = {node.get("resource-id") for node in nodes}
    raise AssertionError(f"Launcher: expected {label}, visible: {ids}")


def launcher():
    shell("cmd", "uimode", "night", "no")
    key("HOME")
    time.sleep(2)
    shell("input", "swipe", 400, 640, 400, 640, 900)
    tap({"Widgets": find("Widgets")}, "Widgets")
    tap({"Search": find("widgets_search_bar_edit_text")}, "Search")
    type_text("Omacus")
    preview = find("widget_name", expand="Omacus")
    assert preview.get("text") == title
    screen("widget-picker")
    x, y, right, _ = map(int, re.findall(r"\d+", preview.get("bounds")))
    shell("input", "draganddrop", (x + right) // 2, y - 100, 400, 650, 1200)
    time.sleep(2)
    key("HOME")
    widget = find("quick")
    assert widget.get("resource-id") == package + ":id/quick"
    assert any(n.get("text") == "Quick\ncalculation" for n in widget.iter("node"))
    screen("widget-light")
    tap({"widget": widget}, "widget")
    wait("Back", title, "Line 5", text="12 * 50\n18 * 24\n432\n2+3\n")
    keyboard(True)
    type_text("9+7")
    wait("Copy 16")
    screen("widget-entry")
    shell("cmd", "uimode", "night", "yes")
    key("HOME")
    find("quick")
    screen("widget-dark")


if __name__ == "__main__":
    assert shell("getprop", "ro.kernel.qemu") == "1"
    assert not shell("pm", "list", "packages", package), "Use a fresh emulator"
    adb("install", "--no-incremental", "target/android/x86_64/omacus-debug.apk")
    try:
        shell("wm", "density", 320)
        shell("wm", "size", "800x1600")
        shell("wm", "user-rotation", "lock", 0)
        shell("cmd", "uimode", "night", "no")
        route()
        launcher()
    except Exception:
        screen("quick-failure")
        raise
    finally:
        adb("uninstall", package)
