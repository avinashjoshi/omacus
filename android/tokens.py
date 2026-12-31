import re
import sys
from pathlib import Path

css = Path("site/css/tokens.css").read_text()
for theme, folder in [("light", "values"), ("dark", "values-night")]:
    block = css.split(f'[data-app-theme="{theme}"] {{')[1].split("}")[0]
    colors = dict(re.findall(r"--app-([\w-]+): (#[0-9a-f]{6});", block))
    output = Path(sys.argv[1]) / folder
    output.mkdir(exist_ok=True)
    with (output / "theme.xml").open("w") as file:
        print("<resources>", file=file)
        for role in ["bg", "side", "fg", "dim", "line", "accent", "on-accent", "sel", "danger"]:
            print(f'<color name="{role.replace("-", "_")}">{colors[role]}</color>', file=file)
        if theme == "light":
            for name, value in re.findall(r"--(space-\d|type-\w+|radius-sm|radius-md): ([\d.]+)px;", css):
                unit = "sp" if name.startswith("type") else "dp"
                print(f'<dimen name="{name.replace("-", "_")}">{value}{unit}</dimen>', file=file)
        parent = "Material.Light" if theme == "light" else "Material"
        print(f'<style name="Notebook" parent="android:style/Theme.{parent}.NoActionBar">', file=file)
        for key, role in [("colorAccent", "accent"), ("windowBackground", "bg"),
                          ("statusBarColor", "bg"), ("navigationBarColor", "bg")]:
            print(f'<item name="android:{key}">@color/{role}</item>', file=file)
        print("</style></resources>", file=file)
