#!/usr/bin/env bash
# SunReactor Easy Uninstaller
# Usage:
#   curl -sL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash
#   curl -sL https://raw.githubusercontent.com/arcanorca/SunReactor/main/uninstall.sh | bash -s -- --purge

if [ -z "${BASH_VERSION:-}" ]; then
    if command -v bash >/dev/null 2>&1; then
        exec bash "$0" "$@"
    fi
    printf 'Error: SunReactor uninstaller requires bash.\n' >&2
    exit 1
fi

set -euo pipefail

QUIET=0
PURGE=0
HELP=0

BIN_DIR="$HOME/.local/bin"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
STATE_HOME="${XDG_STATE_HOME:-$HOME/.local/state}"
CACHE_HOME="${XDG_CACHE_HOME:-$HOME/.cache}"

CFG_DIR="$CONFIG_HOME/sunreactor"
STATE_DIR="$STATE_HOME/sunreactor"
CACHE_DIR="$CACHE_HOME/sunreactor"
SYSTEMD_DIR="$CONFIG_HOME/systemd/user"
AUTOSTART_FILE="$CONFIG_HOME/autostart/sunreactord.desktop"

PLASMA_ID="org.sunreactor.plasma"
PLASMA_PKG_DIR="$DATA_HOME/plasma/plasmoids/$PLASMA_ID"
PLASMA_QML_DIR="$HOME/.local/lib/qt6/qml/org/sunreactor/plasma"
PLASMA_QML_DIR_64="$HOME/.local/lib64/qt6/qml/org/sunreactor/plasma"
PLASMA_ENV_FILE="$CONFIG_HOME/environment.d/sunreactor-plasma.conf"
PLASMA_QMLCACHE_DIR="$CACHE_HOME/plasmashell/qmlcache"
ICON_DIR="$DATA_HOME/icons/hicolor/scalable/apps"

print_usage() {
    cat <<'EOF'
Usage: uninstall.sh [OPTIONS]

Uninstall SunReactor binaries, service integration, and KDE Plasma widget.

Options:
  --purge       Also remove configuration (~/.config/sunreactor), state, and cache.
  -q, --quiet   Suppress banner animation and informational output.
  -h, --help    Show this help message and exit.
EOF
}

parse_args() {
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --purge) PURGE=1 ;;
            -q|--quiet) QUIET=1 ;;
            -h|--help) HELP=1 ;;
            *)
                printf 'Unknown option: %s\n' "$1" >&2
                print_usage >&2
                return 1
                ;;
        esac
        shift
    done
}

log_info() {
    [[ $QUIET -eq 1 ]] && return
    printf '\033[1;34m[INFO]\033[0m %s\n' "$1"
}

log_success() {
    [[ $QUIET -eq 1 ]] && return
    printf '\033[1;32m[OK]\033[0m %s\n' "$1"
}

systemd_user_manager_available() {
    command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1
}

print_dark_banner() {
    [[ $QUIET -eq 1 ]] && return

    local reset="\033[0m"
    local colors=(
        "\033[38;5;246m" "\033[38;5;243m" "\033[38;5;240m"
        "\033[38;5;238m" "\033[38;5;236m" "\033[38;5;234m"
    )
    local art=(
        "  _____             ____                 _             "
        " / ___| _   _ _ __ |  _ \\ ___  __ _  ___| |_ ___  _ __ "
        " \\___ \\| | | | '_ \\| |_) / _ \\/ _\` |/ __| __/ _ \\| '__|"
        "  ___) | |_| | | | |  _ <  __/ (_| | (__| || (_) | |   "
        " |____/ \\__,_|_| |_|_| \\_\\___|\\__,_|\\___|\\__\\___/|_|   "
        "                                                       "
    )

    printf '\n'
    local i color_idx
    for i in "${!art[@]}"; do
        color_idx=$(( i % ${#colors[@]} ))
        printf '%b%s%b\n' "${colors[$color_idx]}" "${art[$i]}" "$reset"
        sleep 0.1
    done
    printf '   \033[1;3;38;5;242mSun sets forever. rm -rf taking over.\033[0m\n\n'
    sleep 0.5
}

# Stops a daemon started from BIN_DIR by hand or by XDG autostart; without a
# systemd user manager nothing else would.
stop_running_daemon() {
    local exe
    for exe in /proc/[0-9]*/exe; do
        if [[ "$exe" -ef "$BIN_DIR/sunreactord" ]]; then
            exe=${exe%/exe}
            kill "${exe#/proc/}" 2>/dev/null || true
        fi
    done
}

uninstall_sunreactor() {
    local erase=0
    local removed_plasma=0
    [[ $QUIET -eq 0 ]] && erase=1

    erase_line() {
        if [[ $erase -eq 1 ]]; then
            sleep 0.35
            tput cuu 1 2>/dev/null || printf '\033[1A'
            tput el 2>/dev/null || printf '\033[2K'
        fi
    }

    [[ $erase -eq 1 ]] && sleep 0.8

    # Erase empty line and motto in reverse (upwards)
    erase_line
    erase_line

    if systemd_user_manager_available && systemctl --user is-active --quiet sunreactord.service; then
        systemctl --user stop sunreactord.service || true
    fi
    erase_line

    if systemd_user_manager_available && systemctl --user is-enabled --quiet sunreactord.service 2>/dev/null; then
        systemctl --user disable sunreactord.service || true
    fi
    erase_line

    if [[ -f "$SYSTEMD_DIR/sunreactord.service" ]]; then
        rm -f "$SYSTEMD_DIR/sunreactord.service"
        if systemd_user_manager_available; then
            systemctl --user daemon-reload || true
        fi
    fi
    erase_line

    stop_running_daemon
    rm -f "$BIN_DIR/sunreactord" "$BIN_DIR/sunreactorctl"
    rm -f "$AUTOSTART_FILE"
    erase_line

    # Remove KDE Plasma widget, native C++ QML plugin, icons, and caches if present
    if [[ -e "$PLASMA_PKG_DIR" || -e "$PLASMA_QML_DIR" || -e "$PLASMA_QML_DIR_64" || -f "$PLASMA_ENV_FILE" ]]; then
        removed_plasma=1
        rm -rf "$PLASMA_PKG_DIR" "$PLASMA_QML_DIR" "$PLASMA_QML_DIR_64" "$PLASMA_ENV_FILE"
        rm -f "$ICON_DIR/org.sunreactor.plasma.svg" "$ICON_DIR/org.sunreactor.plasma-symbolic.svg"
        rm -rf "$PLASMA_QMLCACHE_DIR"
        rm -f "$CACHE_HOME"/icon-cache.kcache*
    fi
    erase_line

    if [[ $PURGE -eq 1 ]]; then
        rm -rf "$CFG_DIR" "$STATE_DIR" "$CACHE_DIR"
    fi
    erase_line
    erase_line

    if [[ $PURGE -eq 1 ]]; then
        log_success "SunReactor has been successfully uninstalled (purged)."
        [[ $QUIET -eq 0 ]] && printf '\033[1;32mAll configuration and state data have been wiped clean.\033[0m\n'
    else
        log_success "SunReactor has been successfully uninstalled."
        [[ $QUIET -eq 0 ]] && printf '\033[1;33mConfiguration (%s) and state (%s) have been preserved.\033[0m\n' "$CFG_DIR" "$STATE_DIR"
        [[ $QUIET -eq 0 ]] && printf '\033[1;30m(Pass --purge to also remove all configuration and state.)\033[0m\n'
    fi

    if [[ $removed_plasma -eq 1 ]]; then
        log_info "KDE Plasma widget and plugin removed. Restart plasmashell if it is running:"
        log_info "    systemctl --user restart plasma-plasmashell.service"
    fi
}

main() {
    parse_args "$@" || exit $?
    if [[ $HELP -eq 1 ]]; then
        print_usage
        exit 0
    fi
    print_dark_banner
    uninstall_sunreactor
}

if [[ "${SUNREACTOR_UNINSTALLER_LIBRARY:-0}" != 1 ]]; then
    main "$@"
fi
