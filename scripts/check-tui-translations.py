#!/usr/bin/env python3
"""Extract the TUI source strings and verify each shipped translation."""
import ast
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TUI = ROOT / "src/tui"
LANGUAGES = ROOT / "plasma/org.sunreactor.plasma/package/contents/data/languages.tsv"
STRING = r'"(?:[^"\\]|\\.)*"'


def extract():
    keys = set()
    for path in TUI.rglob("*.rs"):
        if path.name == "i18n.rs" or "tests" in path.parts:
            continue
        data = path.read_text().split("#[cfg(test)]\nmod tests")[0]
        data = re.sub(r"\\\n\s*", "", data)
        pattern = r'(?:\btr\(|\btr_format!\(|\b(?:action|footer_label|meaning):|UNREADABLE_DAEMON: &str =)\s*(' + STRING + ')'
        keys.update(map(ast.literal_eval, re.findall(pattern, data)))
    for source, function in [("theme/mod", "title"), ("weather/types", "label"),
                             ("config/model", "label"), ("policy/milestones", "label"),
                             ("backends/mod", "display_label")]:
        body = (ROOT / f"src/{source}.rs").read_text().split(f"fn {function}(")[1].split("\n    }")[0]
        keys.update(map(ast.literal_eval, re.findall(STRING, body)))
    diagnosis = (ROOT / "src/diagnosis.rs").read_text().split("pub fn problem(")[1].split("pub fn classify_ddcutil_output")[0]
    keys.update(map(ast.literal_eval, re.findall(STRING, diagnosis)))
    return sorted(keys)


def signature(text):
    return (
        len(text) - len(text.lstrip()),
        len(text) - len(text.rstrip()),
        sorted(re.findall(r"{[^{}]*}", text)),
        sorted(re.findall(r"sunreactorctl reload|sunreactord|ddcutil|config\.toml|OpenWeather|DDC/CI|SunReactor", text)),
        re.findall(r"{(?::[^}]*)?}", text),
    )


if __name__ == "__main__":
    keys = extract()
    if "--extract" in sys.argv:
        print(json.dumps(keys, ensure_ascii=False, indent=2))
        sys.exit()
    codes = [line.split("\t")[0] for line in LANGUAGES.read_text().splitlines()]
    failures = []
    if len(set(codes)) != len(codes) or "en_US" not in codes:
        failures.append("Duplicate languages or missing English source")
    actual = {path.stem for path in (TUI / "locales").glob("*.json")}
    if actual != set(codes) - {"en_US"}:
        failures.append("TUI catalogs differ from the language selector")
    for code in codes:
        if code == "en_US":
            continue
        data = json.loads((TUI / "locales" / f"{code}.json").read_text())
        if sorted(data) != keys:
            failures.append((code, "keys differ", set(data) ^ set(keys)))
        for key, value in data.items():
            if (not value.strip() or "⁇" in value or any(ord(ch) < 32 for ch in value)
                    or signature(key) != signature(value)):
                failures.append((code, key, value))
    print(f"{len(codes)} languages, {len(keys)} TUI messages, {len(failures)} problems")
    for error in failures[:20]:
        print(error)
    sys.exit(bool(failures))
