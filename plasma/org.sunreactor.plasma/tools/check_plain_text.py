#!/usr/bin/env python3
"""No text of the settings or the widget may be read as markup: theme files, the daemon and the
network supply some of them, and Qt's rich text loads remote images."""
import pathlib
import re
import sys

UI = pathlib.Path(__file__).resolve().parent.parent / "package/contents/ui"
FOLDERS = ("config", "components", "modules", "skins")
ELEMENT = re.compile(r"^(\s*)(?:[\w.]+:\s*)?(?:\w+\.)?(Text|Label|SelectableLabel|InlineMessage)\s*\{\s*$")
# A tooltip cannot be told the format: catalogued words, or escaped text.
TOOLTIP = re.compile(r"ToolTip\.text:(.*)")

problems = []
for path in sorted(p for folder in FOLDERS for p in (UI / folder).rglob("*.qml")):
    lines = path.read_text().splitlines()
    for number, line in enumerate(lines):
        where = f"{path.relative_to(UI)}:{number + 1}"
        tip = TOOLTIP.search(line)
        if tip and not (tip[1].strip() == "text" or tip[1].strip().startswith(("i18nd(", "Tr.srI18nd(", "Format.literal(", "root.literal("))):
            problems.append(f"{where}: a tooltip with text that is not from the catalog")
        element = ELEMENT.match(line)
        if not element:
            continue
        indent = element[1]
        end = next(n for n in range(number + 1, len(lines)) if lines[n] == indent + "}")
        own = [body.strip() for body in lines[number + 1 : end] if re.match(indent + r"    \S", body)]
        if element[2] == "InlineMessage":
            if not any(body.startswith("text: root.literal(") for body in own):
                problems.append(f"{where}: InlineMessage without root.literal()")
        elif "textFormat: Text.PlainText" not in own:
            problems.append(f"{where}: {element[2]} without textFormat: Text.PlainText")

print("\n".join(problems))
sys.exit(1 if problems else 0)
