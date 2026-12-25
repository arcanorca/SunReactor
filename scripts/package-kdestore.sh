#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
PKG_DIR="$ROOT/plasma/org.sunreactor.plasma/package"
DIST_DIR="$ROOT/dist"

version=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["KPlugin"]["Version"])' "$PKG_DIR/metadata.json")
out_file="$DIST_DIR/org.sunreactor.plasma-v${version}.plasmoid"
desc_file="$DIST_DIR/KDE_STORE_DESCRIPTION.md"

# The translations are compiled into a staged copy, not into the source tree.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp -R "$PKG_DIR" "$work/package"
PKG_DIR="$work/package"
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
            zf.writestr(zi, full.read_bytes())
PY

cat >"$desc_file" <<EOF
# SunReactor v${version}

Sets the brightness of monitors (DDC/CI) and laptop panels from the sun's elevation where you live, with optional weather. This widget shows the day's curve and controls each display, from the panel or on the desktop. It works with the \`sunreactord\` user service.

## Installation

The KDE Store package holds only the QML part. The service, the command line tool and the widget's native plugin come from the install script:

\`\`\`bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
systemctl --user restart plasma-plasmashell.service
\`\`\`

### Uninstall
\`\`\`bash
curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
\`\`\`

- **Source & Docs:** https://github.com/arcanorca/SunReactor
- **License:** GPL-3.0-or-later
EOF

printf 'Packaged KDE Store plasmoid: %s\n' "$out_file"
printf 'Listing description: %s\n' "$desc_file"
