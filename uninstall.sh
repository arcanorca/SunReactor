#!/bin/sh
# SunReactor uninstaller: a wrapper around `sunreactorctl setup --remove`.
#   curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash -s -- --purge
# shellcheck disable=SC2015
set -eu

QUIET=0
PURGE=0

print_usage() {
    cat <<'USAGE'
Usage: uninstall.sh [OPTIONS]

Uninstall SunReactor binaries, service integration, and KDE Plasma widget.

Options:
  --purge       Also remove configuration (~/.config/sunreactor), state, and cache.
  -q, --quiet   Suppress informational output.
  -h, --help    Show this help message and exit.
USAGE
}

say() {
    [ "$QUIET" -eq 1 ] || printf '%s\n' "$1"
}

# The XDG base directory rule: an empty or relative value is ignored.
xdg_dir() {
    case "$1" in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s\n' "$HOME/$2" ;;
    esac
}

# Removes what an installation is known to leave, when no program can.
remove_known_files() {
    config=$(xdg_dir "${XDG_CONFIG_HOME:-}" .config)
    data=$(xdg_dir "${XDG_DATA_HOME:-}" .local/share)
    cache=$(xdg_dir "${XDG_CACHE_HOME:-}" .cache)
    say "No installed sunreactorctl can do it: removing the known files."
    manager=0
    if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
        manager=1
        systemctl --user disable --now sunreactord.service >/dev/null 2>&1 || true
    fi
    rm -f "$config/systemd/user/sunreactord.service" "$config/autostart/sunreactord.desktop"
    [ "$manager" -eq 0 ] || systemctl --user daemon-reload || true
    for exe in /proc/[0-9]*/exe; do
        # shellcheck disable=SC3013
        if [ "$exe" -ef "$HOME/.local/bin/sunreactord" ]; then
            pid=${exe#/proc/}
            kill "${pid%/exe}" 2>/dev/null || true
        fi
    done
    rm -f "$HOME/.local/bin/sunreactord" "$HOME/.local/bin/sunreactorctl"

    # The Plasma widget, its plugin, icons and environment files.
    rm -rf "$data/plasma/plasmoids/org.sunreactor.plasma" \
        "$HOME/.local/lib/qt6/qml/org/sunreactor/plasma" \
        "$HOME/.local/lib64/qt6/qml/org/sunreactor/plasma" \
        "$HOME"/.local/lib/*/qt6/qml/org/sunreactor/plasma \
        "$cache/plasmashell/qmlcache"
    rm -f "$HOME/.local/lib/libsunreactorplugin.so" "$HOME/.local/lib64/libsunreactorplugin.so" \
        "$HOME"/.local/lib/*/libsunreactorplugin.so \
        "$data/icons/hicolor/scalable/apps/org.sunreactor.plasma.svg" \
        "$data/icons/hicolor/scalable/apps/org.sunreactor.plasma-symbolic.svg" \
        "$config/environment.d/sunreactor-plasma.conf" \
        "$config/plasma-workspace/env/sunreactor.sh" \
        "$config/sunreactor/plasma-qml-dir" "$cache"/icon-cache.kcache*

    if [ "$PURGE" -eq 1 ]; then
        rm -rf "$config/sunreactor" "$(xdg_dir "${XDG_STATE_HOME:-}" .local/state)/sunreactor" \
            "$cache/sunreactor" "$data/sunreactor-backups"
        say "SunReactor has been successfully uninstalled (purged)."
    else
        say "SunReactor has been successfully uninstalled."
        say "Configuration and state were kept; --purge removes them."
    fi
}

main() {
    for arg in "$@"; do
        case "$arg" in
            --purge) PURGE=1 ;;
            -q | --quiet) QUIET=1 ;;
            -h | --help) print_usage && exit 0 ;;
            *)
                printf 'Unknown option: %s\n' "$arg" >&2
                print_usage >&2
                exit 1
                ;;
        esac
    done
    case "${HOME:-}" in
        /*) ;;
        *)
            printf 'ERROR: HOME must be set to an absolute path for a user-local installation.\n' >&2
            exit 1
            ;;
    esac
    for ctl in "$HOME/.local/bin/sunreactorctl" "$(command -v sunreactorctl || true)"; do
        # Releases before 0.15 have no `setup`; their `--help` exits 0 all the same.
        if [ -n "$ctl" ] && [ -x "$ctl" ] && "$ctl" setup --help 2>/dev/null | grep -q -- --no-plasma; then
            status=0
            "$ctl" setup --remove --widget "$@" || status=$?
            exit "$status"
        fi
    done
    remove_known_files
}

main "$@"
