from pathlib import Path
import re

root = Path(__file__).resolve().parent
css = (root.parent / "site/css/tokens.css").read_text()
output = root / "Generated/Palette.swift"
output.parent.mkdir(exist_ok=True)


def palette(theme):
    block = css.split(f'[data-app-theme="{theme}"] {{')[1].split("}")[0]
    return dict(re.findall(r"--app-([\w-]+): #([0-9a-f]{6});", block))


light, dark = palette("light"), palette("dark")
with output.open("w") as file:
    print("import UIKit\n\nextension Theme {", file=file)
    for role in ["bg", "side", "fg", "dim", "line", "accent", "on-accent", "sel", "danger"]:
        name = "onAccent" if role == "on-accent" else role
        print(f"    static let {name} = color({int(light[role], 16)}, {int(dark[role], 16)})", file=file)
    print("}", file=file)
