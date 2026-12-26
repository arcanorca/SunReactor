#!/usr/bin/env bash
# Prefer a short release summary. Older releases use their changelog section.
set -euo pipefail

[[ $# -eq 1 ]] || { printf 'usage: %s <version>\n' "$0" >&2; exit 2; }
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
if [[ "$1" != */* && -s "$root/docs/releases/$1.md" ]]; then
    cat "$root/docs/releases/$1.md"
    exit 0
fi
awk -v heading="## [$1]" '
    index($0, "## [") == 1 { inside = index($0, heading) == 1; next }
    inside { print; if ($0 != "") found = 1 }
    END { exit !found }
' "$root/CHANGELOG.md" ||
    { printf 'CHANGELOG.md has no section for %s\n' "$1" >&2; exit 1; }
