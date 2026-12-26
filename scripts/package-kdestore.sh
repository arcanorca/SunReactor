#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
PKG_DIR="$ROOT/plasma/org.sunreactor.plasma/package"
DIST_DIR="${1:-$ROOT/dist}"

version=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["KPlugin"]["Version"])' "$PKG_DIR/metadata.json")
out_file="$DIST_DIR/org.sunreactor.plasma-v${version}.plasmoid"
desc_file="$DIST_DIR/KDE_STORE_DESCRIPTION.md"

# The translations are compiled into a staged copy, not into the source tree.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp -R "$PKG_DIR" "$work/package"
PKG_DIR="$work/package"
# Discard any locally built catalogs before compiling the current set.
rm -rf -- "$PKG_DIR/contents/locale"
for catalog in "$ROOT"/plasma/org.sunreactor.plasma/po/*/*.po; do
    folder="$PKG_DIR/contents/locale/$(basename "$(dirname "$catalog")")/LC_MESSAGES"
    mkdir -p "$folder"
    msgfmt -o "$folder/$(basename "${catalog%.po}").mo" "$catalog"
done
"$ROOT/scripts/check-widget-locales.sh" "$PKG_DIR/contents"

mkdir -p "$DIST_DIR"

if command -v kpackagetool6 >/dev/null 2>&1; then
    stage="$work/installed"
    kpackagetool6 --type Plasma/Applet --packageroot "$stage" --install "$PKG_DIR" >/dev/null
fi

python3 - "$PKG_DIR" "$out_file" <<'PY'
import os
import sys
import zipfile
from pathlib import Path

pkg = Path(sys.argv[1])
out = Path(sys.argv[2])

fixed_dt = (2026, 1, 1, 0, 0, 0)
with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED) as zf:
    for root, dirs, files in os.walk(pkg):
        dirs[:] = sorted(d for d in dirs if not d.startswith("."))
        for fname in sorted(files):
            if fname.startswith(".") or fname.endswith(("~", ".bak", ".orig")):
                continue
            full = Path(root) / fname
            rel = full.relative_to(pkg).as_posix()
            if rel != "metadata.json" and not rel.startswith("contents/"):
                continue
            zi = zipfile.ZipInfo(rel, date_time=fixed_dt)
            zi.external_attr = (0o644 & 0xFFFF) << 16
            zf.writestr(zi, full.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
PY

cat >"$desc_file" <<'EOF'
SunReactor works alongside Plasma’s Night Light. Night Light adjusts colour temperature, while SunReactor controls the hardware brightness of your monitors and laptop screen.

Set a range for each display. Brightness rises from dawn to solar noon and gradually drops back to your minimum after sunset. Add an OpenWeather key to see the forecast and let cloud cover dim your screens.

From your panel or desktop, you can check the day’s curve, adjust any display or pause automation. If you change brightness manually, SunReactor keeps your setting for 30 minutes by default.

Breeze follows your Plasma colour scheme. The widget and terminal interface share 53 themes and 68 language options.

## Installation

The KDE Store download contains only the widget interface. Run both commands to install SunReactor, including the background service and native Plasma plugin, then restart Plasma Shell.

```bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
systemctl --user restart plasma-plasmashell.service
```

External monitors need DDC/CI enabled in the monitor’s settings.

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
```

[Source and documentation](https://github.com/arcanorca/SunReactor) · [Report an issue](https://github.com/arcanorca/SunReactor/issues)
EOF

printf 'Packaged KDE Store plasmoid: %s\n' "$out_file"
printf 'Listing description: %s\n' "$desc_file"
