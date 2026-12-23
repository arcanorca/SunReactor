#!/usr/bin/env bash
# Fails unless a packaged widget holds the compiled translation of every
# language in po/: without msgfmt a build is English only, silently.
#   scripts/check-widget-locales.sh <the widget package's contents folder>
set -euo pipefail

[[ $# -eq 1 ]] || { printf 'usage: %s <contents-dir>\n' "$0" >&2; exit 2; }
domain=plasma_applet_org.sunreactor.plasma
po="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../plasma/org.sunreactor.plasma/po" && pwd)"
missing=()
for catalog in "$po"/*/"$domain.po"; do
    language=$(basename -- "$(dirname -- "$catalog")")
    [[ -s "$1/locale/$language/LC_MESSAGES/$domain.mo" ]] || missing+=("$language")
done
[[ ${#missing[@]} -eq 0 ]] || {
    printf 'translations missing from %s (is gettext installed?): %s\n' "$1" "${missing[*]}" >&2
    exit 1
}
