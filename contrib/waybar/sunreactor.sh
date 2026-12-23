#!/bin/sh
# SunReactor for Waybar and for keyboard shortcuts. Needs jq.
#   sunreactor.sh            one line of Waybar JSON
#   sunreactor.sh up|down    brightness of all displays by 5 points, held
#   sunreactor.sh toggle     pause the sun, or follow it again
#   sunreactor.sh auto       drop holds and pauses
set -eu

ctl=${SUNREACTORCTL:-$(command -v sunreactorctl || echo "$HOME/.local/bin/sunreactorctl")}
status() { "$ctl" status --json 2>/dev/null || echo '{"daemon_alive":false}'; }

# What the displays show now: the override, else their average.
shown='.global_override_percent // ([.monitors[]? | .override_percent // .last_applied_percent // empty]
    | if length == 0 then null else add / length | round end)'

case "${1:-}" in
    "")
        status | jq -c '
            if .daemon_alive != true then
                {text: "off", class: "offline", tooltip: "SunReactor is not running"}
            else
                ('"$shown"') as $percent
                | ([.display_problem.message // empty, (.monitors[] | .problem.message // empty)] | unique) as $problems
                | {
                    text: (if .suspended then "paused" elif $percent == null then "--" else "\($percent)%" end),
                    percentage: ($percent // 0),
                    class: (if ($problems | length) > 0 then "problem" elif .suspended then "paused"
                            elif .manual_override_active then "held" else "auto" end),
                    tooltip: (([.monitors[] | "\(.logical_id): \(.override_percent // .last_applied_percent // "--")%"]
                              + $problems) | join("\n"))
                  }
            end' ;;
    up | down)
        step=5
        [ "$1" = up ] || step=-5
        percent=$(status | jq -r "($shown) // empty")
        [ -n "$percent" ] || exit 1
        percent=$((percent + step))
        [ "$percent" -ge 0 ] || percent=0
        [ "$percent" -le 100 ] || percent=100
        "$ctl" set --global "$percent" >/dev/null ;;
    toggle)
        if [ "$(status | jq -r .suspended)" = true ]; then
            "$ctl" resume >/dev/null
        else
            "$ctl" suspend >/dev/null
        fi ;;
    auto) "$ctl" resume >/dev/null ;;
    *) echo "usage: sunreactor.sh [up|down|toggle|auto]" >&2; exit 2 ;;
esac
