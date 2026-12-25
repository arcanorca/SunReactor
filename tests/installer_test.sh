#!/usr/bin/env bash
# The two shell scripts only: download, verification, unpacking, the hand-over
# to `sunreactorctl setup`, and removal when no program can do it. What setup
# itself does is tested in Rust (src/setup/tests.rs).
set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
TOP=$(mktemp -d)
trap 'rm -rf "$TOP"' EXIT

FAKE="$TOP/bin"       # the network and the service manager
ASSETS="$TOP/assets"  # what the fake release serves
mkdir -p "$FAKE" "$ASSETS" "$TOP/home"

fail() {
    printf 'FAIL: %s\n' "$1" >&2
    [[ ! -f "$TOP/log" ]] || cat "$TOP/log" >&2
    exit 1
}
has() { grep -qF -- "$2" "$1" || fail "$1 does not contain: $2"; }

cat >"$FAKE/curl" <<SH
#!/bin/sh
printf '%s\n' "\$*" >>"$TOP/network"
out='' url=''
while [ \$# -gt 0 ]; do
    case "\$1" in -o) out=\$2; shift ;; http*) url=\$1 ;; esac
    shift
done
case "\$url" in
    */releases/latest) printf 'https://github.com/arcanorca/SunReactor/releases%s' "\${LATEST-/tag/v9.9.9}" ;;
    *) cp "$ASSETS/\${url##*/}" "\$out" ;;
esac
SH
# No test reaches a real service manager.
printf '#!/bin/sh\nexit 1\n' >"$FAKE/systemctl"
chmod 755 "$FAKE/curl" "$FAKE/systemctl"

# A sunreactorctl that records what it is asked; `old` has no `setup`, as 0.14.
fake_ctl() {
    cat >"$1" <<SH
#!/bin/sh
[ "\$*" != --version ] || { echo 'sunreactorctl 9.9.9'; exit 0; }
if [ '${2:-new}' = old ]; then echo 'Usage: sunreactorctl <COMMAND>'; exit 0; fi
[ "\$*" != 'setup --help' ] || { echo '  --no-plasma'; exit 0; }
printf '%s\n' "\$@" >"$TOP/setup-args"
exit \${SETUP_STATUS:-0}
SH
    chmod 755 "$1"
}

# release [new|old] [required-glibc] [extra member]
release() {
    local content="$TOP/content" abi name arch
    rm -rf "$content" "$ASSETS" && mkdir -p "$content" "$ASSETS"
    fake_ctl "$content/sunreactorctl" "${1:-new}"
    printf '#!/bin/sh\n' >"$content/sunreactord"
    chmod 755 "$content/sunreactord"
    touch "$content/sunreactord.service" "$content/LICENSE" "$content/README.md"
    local members=(sunreactord sunreactorctl sunreactord.service LICENSE README.md)
    if [[ -n "${3:-}" ]]; then
        touch "$content/$3"
        members+=("$3")
    fi
    for arch in x86_64 aarch64; do
        for abi in gnu musl; do
            name="sunreactor-9.9.9-linux-$arch-$abi.tar.gz"
            tar czf "$ASSETS/$name" -C "$content" "${members[@]}"
            printf '%s %s\n' "$name" "${2:-2.17}" >>"$ASSETS/ABI-METADATA"
        done
    done
    (cd "$ASSETS" && sha256sum ./*.tar.gz ABI-METADATA | sed 's| \./| |' >SHA256SUMS)
}

# run <home> <command...>: the script's status lands in STATUS, its output in log.
run() {
    local home=$1
    shift
    rm -f "$TOP/setup-args" "$TOP/network" "$TOP/log"
    STATUS=0
    env -i HOME="$home" PATH="$FAKE:/usr/bin:/bin" TMPDIR="$TOP" SETUP_STATUS="${SETUP_STATUS:-0}" LATEST="${LATEST-/tag/v9.9.9}" \
        "$@" >"$TOP/log" 2>&1 || STATUS=$?
}
nothing_ran() { [[ ! -e "$TOP/setup-args" ]] || fail "setup was run"; }

test_help_and_unknown_options_touch_nothing() {
    for script in install.sh uninstall.sh; do
        run "$TOP/home" sh "$ROOT_DIR/$script" --help
        [[ $STATUS -eq 0 && ! -e "$TOP/network" ]] || fail "$script --help"
        has "$TOP/log" "Usage: $script"
        run "$TOP/home" sh "$ROOT_DIR/$script" --nonsense
        [[ $STATUS -ne 0 && ! -e "$TOP/network" ]] || fail "$script accepted --nonsense"
        nothing_ran
    done
}

test_a_checked_release_is_handed_to_setup() {
    release
    local shell
    for shell in sh bash; do
        run "$TOP/home" "$shell" "$ROOT_DIR/install.sh" --no-plasma -q
        [[ $STATUS -eq 0 ]] || fail "$shell install.sh: $STATUS"
        for argument in setup --no-plasma -q --release v9.9.9 --manifests --plasma-source \
            "$ROOT_DIR/plasma/org.sunreactor.plasma"; do
            grep -qxF -- "$argument" "$TOP/setup-args" || fail "setup did not get $argument"
        done
    done
    # Piped, there is no checkout to build from.
    run "$TOP/home" sh -c "cd '$ROOT_DIR' && bash <install.sh"
    [[ $STATUS -eq 0 && -e "$TOP/setup-args" ]] || fail "piped install"
    ! grep -q -- --plasma-source "$TOP/setup-args" || fail "piped install used a local source"
    SETUP_STATUS=130 run "$TOP/home" bash "$ROOT_DIR/install.sh"
    [[ $STATUS -eq 130 ]] || fail "setup's exit status was lost: $STATUS"
    local left
    left=$(find "$TOP" -mindepth 1 -maxdepth 1 -name 'tmp.*')
    [[ -z "$left" ]] || fail "temporary files left: $left"
}

refused() {
    run "$TOP/home" sh "$ROOT_DIR/install.sh"
    [[ $STATUS -eq 1 ]] || fail "expected a refusal ($1): $STATUS"
    has "$TOP/log" "$1"
    nothing_ran
}

test_a_bad_release_runs_nothing() {
    release
    for archive in "$ASSETS"/*.tar.gz; do printf x >>"$archive"; done
    refused 'SHA-256 mismatch'
    release
    sed -i '/ABI-METADATA/d' "$ASSETS/SHA256SUMS"
    refused 'does not contain the downloaded artifact'
    release new 2.17 extra
    refused 'Unexpected or unsafe archive member: extra'
    LATEST='' refused 'names no latest release'
    release old
    refused 'older than this installer'
    has "$TOP/log" 'raw.githubusercontent.com/arcanorca/SunReactor/v9.9.9/install.sh'
    if getconf GNU_LIBC_VERSION >/dev/null 2>&1; then
        release new 99.0
        refused 'requires glibc >= 99.0'
    fi
}

# Copies of `bash`, waiting on a pipe nobody writes to: the installed daemon and
# somebody else's. (`sleep` is no use: a multi-call coreutils goes by its name.)
installation() {
    local home="$TOP/$1" path
    mkdir -p "$home/.local/bin" "$home/elsewhere"
    cp "$(command -v bash)" "$home/.local/bin/sunreactord"
    cp "$(command -v bash)" "$home/elsewhere/sunreactord"
    mkfifo "$home/never"
    for path in .config/systemd/user/sunreactord.service .config/autostart/sunreactord.desktop \
        .config/sunreactor/config.toml .config/environment.d/sunreactor-plasma.conf \
        .local/share/plasma/plasmoids/org.sunreactor.plasma/metadata.json \
        .local/lib/libsunreactorplugin.so .local/lib/x86_64-linux-gnu/qt6/qml/org/sunreactor/plasma/qmldir \
        .local/share/sunreactor-backups/old/file; do
        mkdir -p "$home/$(dirname "$path")"
        touch "$home/$path"
    done
    printf '%s\n' "$home"
}

test_removal_without_a_program() {
    local script home ours other
    for script in "uninstall.sh --purge" "install.sh --uninstall --purge"; do
        home=$(installation "${script%% *}")
        # shellcheck disable=SC2016
        "$home/.local/bin/sunreactord" -c 'read -rt 60 <>"$0"' "$home/never" &
        ours=$!
        # shellcheck disable=SC2016
        "$home/elsewhere/sunreactord" -c 'read -rt 60 <>"$0"' "$home/never" &
        other=$!
        # A relative XDG value is ignored: nothing below the working directory goes.
        mkdir -p "$TOP/cwd/rel/sunreactor-backups" "$TOP/cwd/rel/sunreactor"
        # shellcheck disable=SC2086
        (cd "$TOP/cwd" && XDG=rel && run "$home" env XDG_CONFIG_HOME=$XDG XDG_STATE_HOME=$XDG \
            XDG_CACHE_HOME=$XDG XDG_DATA_HOME=$XDG sh "$ROOT_DIR"/$script &&
            echo "$STATUS" >"$TOP/status")
        STATUS=$(cat "$TOP/status")
        [[ -d "$TOP/cwd/rel/sunreactor-backups" && -d "$TOP/cwd/rel/sunreactor" ]] ||
            fail "$script purged a relative XDG directory"
        [[ $STATUS -eq 0 && ! -e "$TOP/network" ]] || fail "$script: $STATUS"
        has "$TOP/log" 'removing the known files'
        wait "$ours" 2>/dev/null || true
        ! kill -0 "$ours" 2>/dev/null || fail "$script left the daemon running"
        kill -0 "$other" || fail "$script stopped somebody else's daemon"
        kill "$other"
        [[ ! -e "$home/.local/bin/sunreactord" && ! -e "$home/.config/sunreactor" &&
            ! -e "$home/.config/systemd/user/sunreactord.service" &&
            ! -e "$home/.config/autostart/sunreactord.desktop" &&
            ! -e "$home/.local/share/sunreactor-backups" ]] || fail "$script left files"
        if [[ $script == uninstall.sh* ]]; then
            [[ ! -e "$home/.local/share/plasma/plasmoids/org.sunreactor.plasma" &&
                ! -e "$home/.local/lib/libsunreactorplugin.so" &&
                ! -e "$home/.local/lib/x86_64-linux-gnu/qt6/qml/org/sunreactor/plasma" &&
                ! -e "$home/.config/environment.d/sunreactor-plasma.conf" ]] || fail "widget left"
        fi
    done
}

test_purge_alone_and_a_relative_home_are_refused() {
    run "$TOP/home" sh "$ROOT_DIR/install.sh" --purge
    [[ $STATUS -eq 2 && ! -e "$TOP/network" ]] || fail "--purge alone: $STATUS"
    has "$TOP/log" 'add --uninstall'
    local script
    for script in install.sh uninstall.sh; do
        run relative sh "$ROOT_DIR/$script"
        [[ $STATUS -ne 0 && ! -e "$TOP/network" ]] || fail "$script with a relative HOME"
        has "$TOP/log" 'absolute path'
    done
    nothing_ran
}

test_removal_uses_the_installed_program() {
    local home="$TOP/installed"
    mkdir -p "$home/.local/bin"
    fake_ctl "$home/.local/bin/sunreactorctl"
    run "$home" sh "$ROOT_DIR/uninstall.sh" --purge
    [[ $STATUS -eq 0 ]] || fail "uninstall.sh"
    [[ "$(tr '\n' ' ' <"$TOP/setup-args")" == 'setup --remove --widget --purge ' ]] || fail "uninstall.sh arguments"
    run "$home" bash "$ROOT_DIR/install.sh" --uninstall
    [[ $STATUS -eq 0 && ! -e "$TOP/network" ]] || fail "install.sh --uninstall used the network"
    has "$TOP/setup-args" --uninstall
    run "$home" sh "$ROOT_DIR/install.sh" --dry-run
    [[ $STATUS -eq 0 && ! -e "$TOP/network" ]] || fail "install.sh --dry-run used the network"
    has "$TOP/setup-args" --dry-run
}

test_versions_compare_by_number() {
    # shellcheck disable=SC2016
    run "$TOP/home" env SUNREACTOR_INSTALLER_LIBRARY=1 sh -c '
        . "$1"
        version_at_least 2.9 2.35 && version_at_least 2.35 2.35 && ! version_at_least 2.44 2.35
    ' _ "$ROOT_DIR/install.sh"
    [[ $STATUS -eq 0 ]] || fail "version comparison"
}

test_help_and_unknown_options_touch_nothing
test_a_checked_release_is_handed_to_setup
test_a_bad_release_runs_nothing
test_removal_without_a_program
test_purge_alone_and_a_relative_home_are_refused
test_removal_uses_the_installed_program
test_versions_compare_by_number
printf 'installer tests passed\n'
