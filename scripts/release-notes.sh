#!/usr/bin/env bash
# Prints one version's section of CHANGELOG.md, without its heading.
set -euo pipefail

[[ $# -eq 1 ]] || { printf 'usage: %s <version>\n' "$0" >&2; exit 2; }
awk -v heading="## [$1]" '
    index($0, "## [") == 1 { inside = index($0, heading) == 1; next }
    inside { print; if ($0 != "") found = 1 }
    END { exit !found }
' "$(dirname -- "${BASH_SOURCE[0]}")/../CHANGELOG.md" ||
    { printf 'CHANGELOG.md has no section for %s\n' "$1" >&2; exit 1; }
