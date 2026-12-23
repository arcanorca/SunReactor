#!/usr/bin/env bash
# Runs inside a container with Plasma 6: the released widget package in a real
# plasmashell under kwin_wayland --virtual, against the fake daemon, once per
# color scheme, in the widget's own nest harness (tools/nest).
#   released: the prebuilt plugin from /release, widget placed on the desktop.
#   popup:    the harness build from /harness-qml opens the panel popup.
# SR_THEMES, SR_SCHEMES, SR_PLUGINS and SR_PAGES narrow what is shown.
set -u

work=$(mktemp -d)
mkdir -p "$work/release"
tar xzf /release/sunreactor-widget-*.tar.gz -C "$work/release"

for plugin in released popup; do
    cp -R /src/plasma/org.sunreactor.plasma "$work/$plugin"
    mkdir -p "$work/$plugin/build/qml"
    if [[ $plugin == released ]]; then
        cp -R "$work/release/qml/org" "$work/$plugin/build/qml/"
    else
        cp -R /harness-qml/org "$work/$plugin/build/qml/"
    fi
    python3 -I /src/tests/distros/desktop/patch_nest.py "$work/$plugin/tools/nest" "$plugin"
done

status=0
echo "== Plasma $(pacman -Q plasma-workspace 2>/dev/null || dpkg-query -W -f='${Version}' plasma-workspace), Qt $(pacman -Q qt6-base 2>/dev/null || dpkg-query -W -f='${Version}' libqt6core6t64)"
# check <plugin> <scheme> <theme> <page>
check() {
    local plugin=$1 scheme=$2 theme=$3 page=$4 out errors known requests
    out="/out/$plugin-$theme-$page-$scheme"
    SR_SCHEME=$scheme bash "$work/$plugin/tools/nest/run.sh" --theme "$theme" \
        --config "tabs=$page reopen=0" --out "$out" >"$out.log" 2>&1 || status=1
    errors=$(grep -E 'org\.sunreactor|SunReactor' "$out/plasmashell.log" 2>/dev/null |
        grep -E 'Error|is not (defined|a type)|unavailable|Expected token|Cyclic dependency|Unable to|Cannot|failed|loop detected' || true)
    # Plasma 6.3's own TabButton loops on its padding; harmless, so only counted.
    known=$(grep -c 'native/Tabs.qml.*Binding loop' <<<"$errors")
    errors=$(grep -v 'native/Tabs.qml.*Binding loop' <<<"$errors" || true)
    [[ $known -eq 0 ]] || echo "WARN $plugin $scheme: $known TabButton binding loop warnings"
    requests=$(wc -l <"$out/requests.log" 2>/dev/null)
    echo "$plugin $theme $page $scheme: daemon_requests=${requests:-0} qml_errors=$(grep -c . <<<"$errors")"
    [[ -z "$errors" ]] || { head -10 <<<"$errors"; status=1; }
    if [[ ${requests:-0} -eq 0 || ! -s "$out/shot-6.png" ]]; then
        status=1
        grep -E 'Error:|Exception:' "$out.log" | tail -3
    fi
}

for theme in ${SR_THEMES:-breeze}; do
    for scheme in ${SR_SCHEMES:-BreezeLight BreezeDark}; do
        for plugin in ${SR_PLUGINS:-released popup}; do
            if [[ $plugin == released ]]; then
                check released "$scheme" "$theme" brightness
                continue
            fi
            for page in ${SR_PAGES:-brightness weather}; do
                check popup "$scheme" "$theme" "$page"
            done
        done
    done
done
echo "RESULT $([[ $status -eq 0 ]] && echo pass || echo FAIL)"
exit $status
