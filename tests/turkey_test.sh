#!/usr/bin/env bash
# End-to-end Linux locale & Unicode path smoke test (table-driven, dry_run only).
# Never touches the caller's real config, service manager, or monitors.
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${SUNREACTOR_BIN_DIR:-$ROOT_DIR/target/debug}"
DAEMON_BIN="$BIN_DIR/sunreactord"
CTL_BIN="$BIN_DIR/sunreactorctl"

if [[ ! -x "$DAEMON_BIN" || ! -x "$CTL_BIN" ]]; then
    printf 'FAIL: expected built binaries in %s (sunreactord, sunreactorctl)\n' "$BIN_DIR" >&2
    exit 1
fi

TOP="$(mktemp -d)"
ACTIVE_PID=""
cleanup() {
    if [[ -n "$ACTIVE_PID" ]] && kill -0 "$ACTIVE_PID" 2>/dev/null; then
        kill "$ACTIVE_PID" 2>/dev/null || true
        wait "$ACTIVE_PID" 2>/dev/null || true
    fi
    rm -rf "$TOP"
}
trap cleanup EXIT

fail() {
    printf 'FAIL [%s]: %s\n' "${CASE_NAME:-setup}" "$1" >&2
    exit 1
}

pick_turkish_locale() {
    local avail
    avail="$(locale -a 2>/dev/null || true)"
    for cand in tr_TR.UTF-8 tr_TR.utf8; do
        if printf '%s\n' "$avail" | grep -qxF "$cand"; then
            printf '%s\n' "$cand"
            return 0
        fi
    done
    printf 'C.UTF-8\n'
}

TR_LOCALE="$(pick_turkish_locale)"

# Table: "<user folder>|<locale>|<verify installer checkout path>"
CASES=(
    "Şükrü Iğdır İ|$TR_LOCALE|yes"
    "Дмитрий|C.UTF-8|no"
    "山田 太郎|C.UTF-8|no"
    "O'Brien & Söhne 100%|C.UTF-8|no"
)

# Minimal fake systemctl/ddcutil so setup uses XDG autostart and never touches hardware.
FAKE_BIN="$TOP/fake-bin"
mkdir -p "$FAKE_BIN"
printf '#!/bin/sh\nexit 1\n' >"$FAKE_BIN/systemctl"
printf '#!/bin/sh\nexit 1\n' >"$FAKE_BIN/ddcutil"
chmod 755 "$FAKE_BIN/systemctl" "$FAKE_BIN/ddcutil"

HOST_NAME="$(hostname 2>/dev/null || true)"

wait_for_status() {
    local ctl="$1"
    shift
    local i
    for ((i = 0; i < 60; i++)); do
        if "$@" "$ctl" status 2>/dev/null | grep -qxF 'daemon_alive: true'; then
            return 0
        fi
        sleep 0.1
    done
    return 1
}

run_case() {
    local user_folder="$1"
    local case_locale="$2"
    local check_checkout="$3"
    CASE_NAME="$user_folder"

    local home="$TOP/$user_folder"
    local cfg_home="$home/.config"
    local state_home="$home/.local/state"
    local cache_home="$home/.cache"
    local data_home="$home/.local/share"
    local tmp_dir="$home/tmp"
    local run_dir="$home/run"
    local pkg_dir="$home/pkg"
    local stage="$home/stage"

    mkdir -p "$cfg_home/sunreactor" "$state_home" "$cache_home" "$data_home" \
        "$tmp_dir" "$run_dir" "$pkg_dir" "$stage"
    chmod 700 "$run_dir"

    cp "$DAEMON_BIN" "$pkg_dir/sunreactord"
    cp "$CTL_BIN" "$pkg_dir/sunreactorctl"
    chmod 755 "$pkg_dir/sunreactord" "$pkg_dir/sunreactorctl"

    local -a base_env=(
        env -i
        "HOME=$home"
        "USER=$user_folder"
        "LOGNAME=$user_folder"
        "HOSTNAME=${HOST_NAME:-test-host}"
        "XDG_CONFIG_HOME=$cfg_home"
        "XDG_STATE_HOME=$state_home"
        "XDG_CACHE_HOME=$cache_home"
        "XDG_DATA_HOME=$data_home"
        "TMPDIR=$tmp_dir"
        "XDG_RUNTIME_DIR=$run_dir"
        "LANG=$case_locale"
        "PATH=$FAKE_BIN:/usr/bin:/bin"
    )

    if [[ "$check_checkout" == "yes" ]]; then
        local checkout="$home/checkout Şükrü"
        mkdir -p "$checkout"
        cp "$ROOT_DIR/install.sh" "$ROOT_DIR/uninstall.sh" "$checkout/"
        "${base_env[@]}" sh "$checkout/install.sh" --help >/dev/null ||
            fail "install.sh --help failed from Turkish checkout path"
    fi

    # 1. Stage systemd unit file via DESTDIR (no real service started) and verify.
    "${base_env[@]}" "DESTDIR=$stage" "$pkg_dir/sunreactorctl" setup --no-plasma --no-service >/dev/null ||
        fail "setup DESTDIR staging failed"
    local staged_unit="$stage${cfg_home}/systemd/user/sunreactord.service"
    [[ -f "$staged_unit" ]] || fail "staged unit file missing: $staged_unit"
    grep -qF 'ExecStart=' "$staged_unit" || fail "ExecStart missing in staged unit"
    if command -v systemd-analyze >/dev/null 2>&1; then
        local verify_out
        verify_out="$("${base_env[@]}" systemd-analyze --user verify "$staged_unit" 2>&1 || true)"
        if printf '%s\n' "$verify_out" | grep -qF "$staged_unit"; then
            fail "systemd-analyze rejected unit: $verify_out"
        fi
    fi

    # 2. Install into this isolated HOME using XDG autostart fallback (fake systemctl fails).
    "${base_env[@]}" "$pkg_dir/sunreactorctl" setup --no-plasma -q >/dev/null ||
        fail "setup --no-plasma failed"
    local desktop="$cfg_home/autostart/sunreactord.desktop"
    [[ -f "$desktop" ]] || fail "autostart desktop entry missing"
    grep -qF 'Exec=' "$desktop" || fail "Exec= missing in autostart desktop entry"
    if [[ "$user_folder" == *%* ]]; then
        grep -qF '100%%' "$desktop" || fail "% not escaped as %% in autostart Exec="
    fi

    local installed_daemon="$home/.local/bin/sunreactord"
    local installed_ctl="$home/.local/bin/sunreactorctl"
    [[ -x "$installed_daemon" && -x "$installed_ctl" ]] || fail "installed binaries missing"

    # 3. Write a safe dry_run config (no monitors, no hardware writes) and start the daemon.
    local config_file="$cfg_home/sunreactor/config.toml"
    cat >"$config_file" <<'EOF'
[daemon]
tick_seconds = 60
dry_run = true

[location]
latitude = 41.0082
longitude = 28.9784
timezone = "Europe/Istanbul"

[weather]
enabled = false
min_multiplier = 0.75
EOF

    "${base_env[@]}" "$installed_daemon" >/dev/null 2>&1 &
    ACTIVE_PID=$!
    wait_for_status "$installed_ctl" "${base_env[@]}" || fail "daemon did not answer status"

    # 4. Verify config & state live under this user's XDG dirs (suspend writes runtime state).
    [[ -f "$config_file" ]] || fail "config file missing"
    "${base_env[@]}" "$installed_ctl" suspend --minutes 5 >/dev/null ||
        fail "suspend failed"
    [[ -f "$state_home/sunreactor/runtime-state.json" ]] || fail "state file missing"
    "${base_env[@]}" "$installed_ctl" resume >/dev/null ||
        fail "resume failed"

    # 5. Change a setting via CLI, restart daemon, confirm it persisted.
    "${base_env[@]}" "$installed_ctl" weather cloud-dimming 15 >/dev/null ||
        fail "setting cloud-dimming failed"
    kill "$ACTIVE_PID" 2>/dev/null || true
    wait "$ACTIVE_PID" 2>/dev/null || true
    ACTIVE_PID=""

    "${base_env[@]}" "$installed_daemon" >/dev/null 2>&1 &
    ACTIVE_PID=$!
    wait_for_status "$installed_ctl" "${base_env[@]}" || fail "restarted daemon did not answer status"
    local persisted
    persisted="$("${base_env[@]}" "$installed_ctl" weather cloud-dimming)" ||
        fail "reading cloud-dimming after restart failed"
    [[ "$persisted" == *"15"* ]] || fail "cloud-dimming did not persist: $persisted"

    # 6. Verify doctor --report redacts user folder name and hostname.
    local report
    report="$("${base_env[@]}" "$installed_ctl" doctor --report)" ||
        fail "doctor --report failed"
    if printf '%s\n' "$report" | grep -qF "$user_folder"; then
        fail "doctor --report leaked user folder name"
    fi
    if [[ -n "$HOST_NAME" && ${#HOST_NAME} -ge 3 ]]; then
        if printf '%s\n' "$report" | grep -qiF "$HOST_NAME"; then
            fail "doctor --report leaked hostname"
        fi
    fi

    # 7. Stop daemon and uninstall cleanly with --purge.
    kill "$ACTIVE_PID" 2>/dev/null || true
    wait "$ACTIVE_PID" 2>/dev/null || true
    ACTIVE_PID=""

    "${base_env[@]}" "$installed_ctl" setup --uninstall --purge -q >/dev/null ||
        fail "setup --uninstall --purge failed"
    [[ ! -e "$installed_daemon" && ! -e "$cfg_home/sunreactor" && ! -e "$desktop" ]] ||
        fail "files remained after uninstall --purge"

    printf 'PASS [%s] (locale=%s)\n' "$user_folder" "$case_locale"
}

for row in "${CASES[@]}"; do
    IFS='|' read -r folder loc check_co <<<"$row"
    run_case "$folder" "$loc" "$check_co"
done

printf 'turkey_test.sh passed\n'
