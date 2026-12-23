#!/bin/sh
# shellcheck shell=bash

# Keep the entry point POSIX-readable so `sh install.sh` either re-execs the
# required interpreter or explains how to install it before parsing Bash code.
if [ -z "${BASH_VERSION:-}" ]; then
    if command -v bash >/dev/null 2>&1; then
        exec bash "$0" "$@"
    fi
    printf 'Error: SunReactor installer requires bash. Install bash and rerun: bash %s\n' "$0" >&2
    exit 1
fi

# ==========================================
# SUNREACTOR AUTOMATED INSTALLER
# ==========================================
# Adheres to strict mode, SOLID, and KISS.

set -euo pipefail

if [[ -z "${HOME:-}" ]]; then
    printf 'ERROR: HOME must be set for a user-local installation.\n' >&2
    exit 1
fi

# ==========================================
# 1. CONFIGURATION (Readonly Constants)
# ==========================================
readonly REPO="arcanorca/SunReactor"
readonly BIN_DIR="$HOME/.local/bin"
readonly CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
readonly STATE_HOME="${XDG_STATE_HOME:-$HOME/.local/state}"
readonly CACHE_HOME="${XDG_CACHE_HOME:-$HOME/.cache}"
readonly SYSTEMD_DIR="$CONFIG_HOME/systemd/user"
readonly AUTOSTART_DIR="$CONFIG_HOME/autostart"
readonly AUTOSTART_FILE="$AUTOSTART_DIR/sunreactord.desktop"
readonly CFG_DIR="$CONFIG_HOME/sunreactor"
readonly STATE_DIR="$STATE_HOME/sunreactor"
readonly CACHE_DIR="$CACHE_HOME/sunreactor"
SCRIPT_SOURCE="${BASH_SOURCE[0]:-}"
if [[ -n "$SCRIPT_SOURCE" && -f "$SCRIPT_SOURCE" ]]; then
    SCRIPT_DIR="$(cd -- "$(dirname -- "$SCRIPT_SOURCE")" && pwd)"
    HAS_LOCAL_SCRIPT_DIR=1
else
    SCRIPT_DIR=""
    HAS_LOCAL_SCRIPT_DIR=0
fi
readonly SCRIPT_DIR HAS_LOCAL_SCRIPT_DIR
TMP_DIR="$(mktemp -d)"
readonly TMP_DIR
readonly BACKUP_DIR="$TMP_DIR/backup"

# State variables
QUIET=0
HELP=0
UNINSTALL=0
PURGE=0
NO_SERVICE=0
PLASMA_MODE=auto    # auto | on (--with-plasma) | off (--no-plasma)
DRY_RUN=0           # --dry-run: print the Plasma widget plan and exit
PLASMA_DECISION=""
INSTALL_MUTATED=0
INSTALL_COMMITTED=0
INSTALL_ROLLBACK_INCOMPLETE=0
SYSTEMD_UNIT_MUTATED=0
AUTOSTART_FILE_MUTATED=0
SYSTEMD_MANAGER_AVAILABLE=0
SERVICE_WAS_ACTIVE=0
SERVICE_WAS_ENABLED=0
SERVICE_ENABLE_ATTEMPTED=0
SERVICE_START_ATTEMPTED=0

# ==========================================
# 2. SYSTEM MODULE
# ==========================================
cleanup() {
    local exit_status=$?
    if [[ $INSTALL_MUTATED -eq 1 && $INSTALL_COMMITTED -eq 0 ]]; then
        rollback_installation
    fi
    if [[ $INSTALL_ROLLBACK_INCOMPLETE -eq 0 ]]; then
        rm -rf "$TMP_DIR"
    fi
    return "$exit_status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

print_usage() {
    cat <<'EOF'
Usage: install.sh [OPTIONS]

Install or uninstall SunReactor for the current user.

Options:
  -h, --help       Show this help and exit without downloading or installing.
  -q, --quiet      Suppress informational and success messages.
      --uninstall  Remove the installed binaries and service integration.
      --purge      With --uninstall, also remove configuration and state data.
      --no-service Install files without configuring or starting a service.
      --with-plasma Install the KDE Plasma widget even if Plasma is not detected.
      --no-plasma  Skip the KDE Plasma widget.
      --dry-run    Print the Plasma widget installation plan without changing files.
EOF
}

parse_args() {
    for arg in "$@"; do
        case $arg in
            -h|--help) HELP=1 ;;
            -q|--quiet) QUIET=1 ;;
            --uninstall) UNINSTALL=1 ;;
            --purge) PURGE=1 ;;
            --no-service) NO_SERVICE=1 ;;
            --with-plasma) PLASMA_MODE=on ;;
            --no-plasma) PLASMA_MODE=off ;;
            --dry-run) DRY_RUN=1 ;;
            *)
                log_error "Unknown option: $arg"
                print_usage >&2
                return 2
                ;;
        esac
    done
}

check_dependencies() {
    local deps=("curl" "tar" "install" "mkdir" "mktemp" "cp" "mv" "rm" "sleep" "grep" "sed" "awk" "sort")
    for dep in "${deps[@]}"; do
        if ! command -v "$dep" >/dev/null 2>&1; then
            log_error "Missing required dependency: $dep"
            exit 1
        fi
    done
}

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        return 1
    fi
}

normalize_release_version() {
    local tag="$1" version="${1#v}"
    if [[ ! "$version" =~ ^[[:alnum:]][[:alnum:].+-]*$ ]]; then
        log_error "Invalid release tag: $tag"
        return 1
    fi
    printf '%s\n' "$version"
}

release_archive_name() {
    local version arch abi
    version=$(normalize_release_version "$1") || return 1
    arch="$2"
    abi="$3"
    case "$arch" in
        x86_64|aarch64) ;;
        *) log_error "Unsupported release architecture: $arch"; return 1 ;;
    esac
    case "$abi" in
        gnu|musl) ;;
        *) log_error "Unsupported release ABI: $abi"; return 1 ;;
    esac
    printf 'sunreactor-%s-linux-%s-%s.tar.gz\n' "$version" "$arch" "$abi"
}

detect_libc() {
    if command -v getconf >/dev/null 2>&1 && getconf GNU_LIBC_VERSION >/dev/null 2>&1; then
        printf 'gnu\n'
        return 0
    fi
    local ldd_output loader
    if ldd_output=$(ldd --version 2>&1) && [[ "$ldd_output" == *musl* ]]; then
        printf 'musl\n'
        return 0
    fi
    for loader in /lib/ld-musl-*.so.1 /lib64/ld-musl-*.so.1; do
        [[ -e "$loader" ]] && { printf 'musl\n'; return 0; }
    done
    return 1
}

version_at_least() {
    local required="$1" actual="$2"
    awk -v required="$required" -v actual="$actual" '
        function component(value, part_number, parts, part_count) {
            part_count = split(value, parts, /[.]/)
            return (part_number <= part_count) ? (parts[part_number] + 0) : 0
        }
        BEGIN {
            if (required !~ /^[0-9]+([.][0-9]+)*$/ ||
                actual !~ /^[0-9]+([.][0-9]+)*$/) {
                exit 1
            }
            for (i = 1; i <= 8; i++) {
                r = component(required, i)
                a = component(actual, i)
                if (a > r) exit 0
                if (a < r) exit 1
            }
            exit 0
        }
    ' </dev/null
}

verify_checksum() {
    local archive_path="$1" sums_path="$2" artifact_name="$3"
    local expected actual
    expected=$(awk -v name="$artifact_name" '$2 == name || $2 == "*" name { print $1; found=1 } END { exit !found }' "$sums_path") || {
        log_error "Checksum manifest does not contain the downloaded artifact: $artifact_name"
        return 1
    }
    actual=$(sha256_file "$archive_path") || {
        log_error "No SHA-256 utility (sha256sum or shasum) is available."
        return 1
    }
    if [[ "$actual" != "$expected" ]]; then
        log_error "SHA-256 mismatch for $artifact_name (expected $expected, got $actual)."
        return 1
    fi
    log_success "SHA-256 verified for $artifact_name."
}

validate_xdg_paths() {
    local name value
    for name in CONFIG_HOME STATE_HOME CACHE_HOME; do
        value=${!name}
        if [[ "$value" != /* ]]; then
            log_error "$name must be an absolute path: $value"
            exit 1
        fi
        if [[ "$value" == *$'\n'* || "$value" == *$'\r'* ]]; then
            log_error "$name must not contain newlines"
            exit 1
        fi
        if [[ "$value" == *'"'* ]]; then
            log_error "$name must not contain double quotes"
            exit 1
        fi
    done
}

# ==========================================
# 3. LOGGER MODULE
# ==========================================
log_info() {
    [[ $QUIET -eq 1 ]] && return
    echo -e "\033[1;34m==>\033[0m \033[1m$1\033[0m" >&2
}

log_success() {
    [[ $QUIET -eq 1 ]] && return
    echo -e "\033[1;32m==>\033[0m \033[1;32m$1\033[0m" >&2
}

log_error() {
    echo -e "\033[1;31m==> ERROR:\033[0m \033[1m$1\033[0m" >&2
}

log_warning() {
    echo -e "\033[1;33m==> WARNING:\033[0m \033[1m$1\033[0m" >&2
}

# Return the first available privilege helper. User-local installs do not need
# it, but dependency instructions and future privileged operations must not
# assume that sudo is installed.
privilege_helper() {
    if [[ ${EUID:-$(id -u 2>/dev/null || echo 1)} -eq 0 ]]; then
        return 0
    fi
    local helper
    for helper in sudo doas run0; do
        if command -v "$helper" >/dev/null 2>&1; then
            printf '%s\n' "$helper"
            return 0
        fi
    done
    return 1
}

run_privileged() {
    if [[ ${EUID:-$(id -u 2>/dev/null || echo 1)} -eq 0 ]]; then
        "$@"
        return
    fi
    local helper
    if helper=$(privilege_helper); then
        "$helper" "$@"
        return
    fi
    log_warning "Root privileges are required for this command; run it manually: $*"
    return 1
}

detect_package_manager() {
    local distro_id="" distro_like=""
    if [[ -r /etc/os-release ]]; then
        # shellcheck disable=SC1091
        . /etc/os-release
        distro_id="${ID:-}"
        distro_like="${ID_LIKE:-}"
    fi
    case " $distro_id $distro_like " in
        *' arch '*|*' manjaro '*|*' cachyos '*) printf 'pacman\n' ;;
        *' debian '*|*' ubuntu '*|*' linuxmint '*|*' pop '*) printf 'apt\n' ;;
        *' fedora '*|*' rhel '*|*' centos '*|*' rocky '*|*' alma '*) printf 'dnf\n' ;;
        *' suse '*|*' opensuse '*|*' sles '*) printf 'zypper\n' ;;
        *' void '*) printf 'xbps-install\n' ;;
        *' alpine '*) printf 'apk\n' ;;
        *' gentoo '*) printf 'emerge\n' ;;
        *' nixos '*|*' nix '*) printf 'nix\n' ;;
        *)
            if command -v pacman >/dev/null 2>&1; then printf 'pacman\n'
            elif command -v apt-get >/dev/null 2>&1; then printf 'apt\n'
            elif command -v dnf >/dev/null 2>&1; then printf 'dnf\n'
            elif command -v zypper >/dev/null 2>&1; then printf 'zypper\n'
            elif command -v xbps-install >/dev/null 2>&1; then printf 'xbps-install\n'
            elif command -v apk >/dev/null 2>&1; then printf 'apk\n'
            elif command -v emerge >/dev/null 2>&1; then printf 'emerge\n'
            elif command -v nix >/dev/null 2>&1; then printf 'nix\n'
            else return 1
            fi
            ;;
    esac
}

package_install_command() {
    local manager="$1" helper command_text
    shift
    command_text=$(package_install_command_without_helper "$manager" "$@") || return 1
    if [[ "$manager" == nix ]]; then
        printf '%s\n' "$command_text"
        return 0
    fi
    if helper=$(privilege_helper 2>/dev/null) && [[ -n "$helper" ]]; then
        printf '%s %s\n' "$helper" "$command_text"
    else
        printf '%s\n' "$command_text"
    fi
}

package_install_command_without_helper() {
    local manager="$1" package
    shift
    case "$manager" in
        pacman) printf 'pacman -S --needed %s' "$*" ;;
        apt) printf 'apt install %s' "$*" ;;
        dnf) printf 'dnf install %s' "$*" ;;
        zypper) printf 'zypper install %s' "$*" ;;
        xbps-install) printf 'xbps-install -S %s' "$*" ;;
        apk) printf 'apk add %s' "$*" ;;
        emerge)
            printf 'emerge'
            for package; do
                case "$package" in
                    i2c-tools) printf ' sys-apps/i2c-tools' ;;
                    *) printf ' app-misc/%s' "$package" ;;
                esac
            done
            ;;
        nix)
            printf 'nix profile install'
            for package; do printf ' nixpkgs#%s' "$package"; done
            ;;
        *) return 1 ;;
    esac
}

i2c_nodes() {
    compgen -G '/dev/i2c-*' || true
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

# After an upgrade without systemd the replaced daemon would run until the next
# login. Restarts the one that was running; the unit does this elsewhere.
restart_replaced_daemon() {
    local dir exe link pid old=() tries
    dir=$(cd -- "$BIN_DIR" && pwd -P) || return 0
    for exe in /proc/[0-9]*/exe; do
        link=$(readlink "$exe" 2>/dev/null) || continue
        if [[ "$link" == "$dir/sunreactord (deleted)" ]]; then
            pid=${exe%/exe}
            pid=${pid#/proc/}
            kill "$pid" 2>/dev/null && old+=("$pid")
        fi
    done
    [[ ${#old[@]} -gt 0 ]] || return 0
    # The new one refuses to start while the old one holds the instance lock.
    for pid in "${old[@]}"; do
        for ((tries = 0; tries < 50; tries++)); do
            kill -0 "$pid" 2>/dev/null || break
            sleep 0.1
        done
    done
    nohup "$BIN_DIR/sunreactord" >/dev/null 2>&1 </dev/null &
    log_success "Restarted the running daemon on the new version."
}

# Tests real access, so a logind "uaccess" ACL counts as much as the i2c group.
i2c_access_ok() {
    local node
    while IFS= read -r node; do
        [[ -n "$node" && -r "$node" && -w "$node" ]] && return 0
    done < <(i2c_nodes)
    return 1
}

# openSUSE ships ddcutil's uaccess rule and i2c-dev autoload separately.
ddcutil_udev_rules_present() {
    compgen -G '/usr/lib/udev/rules.d/*ddcutil-i2c*' >/dev/null 2>&1 ||
        compgen -G '/etc/udev/rules.d/*ddcutil-i2c*' >/dev/null 2>&1
}

# Prints what is missing for display access and the commands that fix it
# without a reboot. Prints nothing when nothing is missing. Never runs them.
print_dependency_hints() {
    local missing=() packages=() commands=() manager="" helper="" root_note="" command_text
    manager=$(detect_package_manager) || manager=""
    if ! command -v ddcutil >/dev/null 2>&1; then
        missing+=(ddcutil)
        packages+=(ddcutil)
    fi
    if [[ "$manager" == zypper ]] && ! ddcutil_udev_rules_present; then
        missing+=(udev-rules)
        packages+=(ddcutil-i2c-udev-rules)
    fi
    if [[ ${EUID:-1} -ne 0 ]]; then
        if helper=$(privilege_helper 2>/dev/null); then
            helper+=" "
        else
            helper=""
            root_note=" (run as root)"
        fi
    fi
    if ! i2c_access_ok; then
        if [[ -z "$(i2c_nodes)" ]]; then missing+=("no /dev/i2c-* device"); else missing+=("no access to /dev/i2c-*"); fi
    fi
    [[ ${#missing[@]} -gt 0 ]] || return 0

    if [[ ${#packages[@]} -gt 0 ]]; then
        if [[ -z "$manager" ]]; then
            commands+=("install with your package manager: ${packages[*]}")
        else
            command_text=$(package_install_command_without_helper "$manager" "${packages[@]}")
            [[ "$manager" == nix ]] && commands+=("$command_text") || commands+=("$helper$command_text")
        fi
    fi
    if ! i2c_access_ok; then
        commands+=("${helper}modprobe i2c-dev")
        # Alpine starts with mdev, which has no udevadm and reads no udev rules.
        if [[ "$manager" == apk ]] && ! command -v udevadm >/dev/null 2>&1; then
            commands+=("${helper}setup-devd udev")
        fi
        commands+=("${helper}udevadm control --reload")
        # No --settle: eudev's udevadm (Devuan, Void, Gentoo) rejects it.
        commands+=("${helper}udevadm trigger --subsystem-match=i2c-dev")
    fi

    local IFS=,
    log_warning "Display access is incomplete: ${missing[*]}. Run$root_note:"
    printf '    %s\n' "${commands[@]}" >&2
    if ! i2c_access_ok; then
        # doctor knows each distribution's group tools; one place to keep right.
        printf '    If /dev/i2c-* is still not writable: %s/sunreactorctl doctor prints the fix.\n' \
            "$BIN_DIR" >&2
    fi
}

# ==========================================
# 4. NETWORK MODULE
# ==========================================
fetch_latest_version() {
    local tag
    tag=$(curl -s "https://api.github.com/repos/$REPO/releases/latest" | grep '"tag_name":' | sed -E 's/.*"([^"]+)".*/\1/')
    
    if [[ -z "$tag" ]]; then
        log_error "Failed to fetch the latest release version from GitHub."
        exit 1
    fi
    echo "$tag"
}

download_release() {
    local version="$1"
    local normalized_version
    normalized_version=$(normalize_release_version "$version") || exit 1
    local arch
    local target
    
    arch=$(uname -m)
    case "$arch" in
        x86_64|amd64)
            target="x86_64"
            ;;
        aarch64|arm64)
            target="aarch64"
            ;;
        *)
            log_error "Unsupported architecture: $arch"
            exit 1
            ;;
    esac

    local libc
    if ! libc=$(detect_libc); then
        log_error "Could not determine whether this Linux system uses glibc or musl."
        exit 1
    fi
    local tarball
    tarball=$(release_archive_name "$version" "$target" "$libc") || exit 1
    local url="https://github.com/$REPO/releases/download/${version}/${tarball}"
    local dest="$TMP_DIR/$tarball"
    local sums="$TMP_DIR/SHA256SUMS"
    local abi_metadata="$TMP_DIR/ABI-METADATA"

    log_info "Downloading SunReactor ${normalized_version} for ${target}-${libc}..."
    if ! curl -# -fL "$url" -o "$dest"; then
        log_error "Download failed. Check your connection or the release asset existence."
        exit 1
    fi
    if ! curl -fsSL "https://github.com/$REPO/releases/download/${version}/SHA256SUMS" -o "$sums"; then
        log_error "Checksum manifest download failed; nothing was installed."
        exit 1
    fi
    if ! curl -fsSL "https://github.com/$REPO/releases/download/${version}/ABI-METADATA" -o "$abi_metadata"; then
        log_error "ABI metadata download failed; nothing was installed."
        exit 1
    fi
    verify_checksum "$dest" "$sums" "$tarball" || exit 1
    verify_checksum "$abi_metadata" "$sums" "ABI-METADATA" || exit 1
    local required_glibc host_glibc
    if [[ "$libc" == gnu ]]; then
        required_glibc=$(awk -v name="$tarball" '$1 == name { print $2; found=1 } END { exit !found }' "$abi_metadata") || {
            log_error "ABI metadata does not contain the downloaded artifact: $tarball"
            exit 1
        }
        host_glibc=$(getconf GNU_LIBC_VERSION | awk '{print $2}') || {
            log_error "Could not determine the host glibc version."
            exit 1
        }
        if ! version_at_least "$required_glibc" "$host_glibc"; then
            log_error "The GNU artifact requires glibc >= $required_glibc; this host has glibc $host_glibc."
            exit 1
        fi
    fi
    echo "$dest"
}

# ==========================================
# 5. FILE OPERATIONS MODULE
# ==========================================
extract_archive() {
    local archive_path="$1"
    log_info "Extracting..."
    local member members
    if ! members=$(tar tzf "$archive_path"); then
        log_error "Could not inspect archive members."
        return 1
    fi
    while IFS= read -r member; do
        case "$member" in
            sunreactord|sunreactorctl|sunreactord.service|LICENSE|README.md) ;;
            *) log_error "Unexpected or unsafe archive member: $member"; return 1 ;;
        esac
    done <<< "$members"
    rm -rf "$TMP_DIR/extracted"
    mkdir -p "$TMP_DIR/extracted"
    tar xzf "$archive_path" -C "$TMP_DIR/extracted"
    for member in sunreactord sunreactorctl sunreactord.service; do
        [[ -f "$TMP_DIR/extracted/$member" ]] || { log_error "Archive is missing $member."; return 1; }
    done
    ARTIFACT_DIR="$TMP_DIR/extracted"
}

verify_binary_versions() {
    local artifact_dir="$1" version="$2" binary reported_version
    for binary in sunreactord sunreactorctl; do
        if [[ ! -x "$artifact_dir/$binary" ]]; then
            log_error "Release archive is missing executable $binary."
            return 1
        fi
        if ! reported_version=$("$artifact_dir/$binary" --version 2>&1); then
            log_error "Could not read the version reported by $binary."
            return 1
        fi
        local version_matches=0 hash_suffix
        if [[ "$reported_version" == "$binary $version" ]]; then
            version_matches=1
        elif [[ "$reported_version" == "$binary $version ("*")" && "$reported_version" != *-dirty* ]]; then
            hash_suffix="${reported_version#"$binary $version ("}"
            hash_suffix="${hash_suffix%)}"
            if [[ "$hash_suffix" =~ ^[0-9a-f]+$ ]]; then
                version_matches=1
            fi
        fi
        if [[ "$version_matches" -ne 1 ]]; then
            log_error "Release $binary reports '$reported_version'; expected '$binary $version'."
            return 1
        fi
        if ! "$artifact_dir/$binary" --help >/dev/null 2>&1; then
            log_error "Release $binary failed its --help smoke test."
            return 1
        fi
    done
}

backup_file() {
    local source="$1" backup="$2"
    if [[ -f "$source" ]]; then
        cp -p -- "$source" "$backup"
    else
        : >"$backup.absent"
    fi
}

begin_install_transaction() {
    local target_bin="${DESTDIR:-}$BIN_DIR"
    local target_systemd="${DESTDIR:-}$SYSTEMD_DIR"

    mkdir -p "$BACKUP_DIR"
    backup_file "$target_bin/sunreactord" "$BACKUP_DIR/sunreactord"
    backup_file "$target_bin/sunreactorctl" "$BACKUP_DIR/sunreactorctl"
    if [[ $NO_SERVICE -eq 0 || -n "${DESTDIR:-}" ]]; then
        backup_file "$target_systemd/sunreactord.service" "$BACKUP_DIR/sunreactord.service"
    fi
    if [[ -z "${DESTDIR:-}" && $NO_SERVICE -eq 0 ]]; then
        backup_file "$AUTOSTART_FILE" "$BACKUP_DIR/sunreactord.desktop"
    fi

    if [[ -z "${DESTDIR:-}" && $NO_SERVICE -eq 0 ]] && systemd_user_manager_available; then
        SYSTEMD_MANAGER_AVAILABLE=1
        if systemctl --user is-active --quiet sunreactord.service; then
            SERVICE_WAS_ACTIVE=1
        fi
        if systemctl --user is-enabled --quiet sunreactord.service; then
            SERVICE_WAS_ENABLED=1
        fi
    fi
}

atomic_install() {
    local source="$1" destination="$2" mode="$3"
    local temporary

    if ! temporary=$(mktemp "${destination}.sunreactor-new.XXXXXXXX"); then
        return 1
    fi
    INSTALL_MUTATED=1
    if ! install -m "$mode" "$source" "$temporary"; then
        rm -f -- "$temporary"
        return 1
    fi
    if ! mv -f -- "$temporary" "$destination"; then
        rm -f -- "$temporary"
        return 1
    fi
}

restore_file() {
    local backup="$1" destination="$2" mode="$3"
    if [[ -f "$backup.absent" ]]; then
        if ! rm -f -- "$destination"; then
            log_error "Could not remove the failed installation file: $destination"
            return 1
        fi
        return 0
    fi
    if [[ ! -f "$backup" ]]; then
        log_error "The saved installation file is missing: $backup"
        return 1
    fi

    if ! atomic_install "$backup" "$destination" "$mode"; then
        log_error "Could not restore the previous installation file: $destination"
        return 1
    fi
}

rollback_installation() {
    local target_bin="${DESTDIR:-}$BIN_DIR"
    local target_systemd="${DESTDIR:-}$SYSTEMD_DIR"
    local rollback_failed=0

    if [[ $SYSTEMD_MANAGER_AVAILABLE -eq 1 && $SERVICE_START_ATTEMPTED -eq 1 ]] \
        && systemctl --user is-active --quiet sunreactord.service; then
        if ! systemctl --user stop sunreactord.service >/dev/null 2>&1; then
            log_error "Could not stop the replacement daemon during rollback."
            rollback_failed=1
        fi
    fi

    restore_file "$BACKUP_DIR/sunreactord" "$target_bin/sunreactord" 755 || rollback_failed=1
    restore_file "$BACKUP_DIR/sunreactorctl" "$target_bin/sunreactorctl" 755 || rollback_failed=1
    if [[ $SYSTEMD_UNIT_MUTATED -eq 1 ]]; then
        restore_file "$BACKUP_DIR/sunreactord.service" \
            "$target_systemd/sunreactord.service" 644 || rollback_failed=1
    fi
    if [[ $AUTOSTART_FILE_MUTATED -eq 1 ]]; then
        restore_file "$BACKUP_DIR/sunreactord.desktop" "$AUTOSTART_FILE" 644 || rollback_failed=1
    fi

    if [[ $SYSTEMD_MANAGER_AVAILABLE -eq 1 ]]; then
        if [[ $SYSTEMD_UNIT_MUTATED -eq 1 ]] \
            && ! systemctl --user daemon-reload >/dev/null 2>&1; then
            log_error "Could not reload the restored systemd unit during rollback."
            rollback_failed=1
        fi
        if [[ $SERVICE_ENABLE_ATTEMPTED -eq 1 && $SERVICE_WAS_ENABLED -eq 1 ]]; then
            if ! systemctl --user enable sunreactord.service >/dev/null 2>&1; then
                log_error "Could not restore the previous service enablement state."
                rollback_failed=1
            fi
        elif [[ $SERVICE_ENABLE_ATTEMPTED -eq 1 ]] \
            && systemctl --user is-enabled --quiet sunreactord.service \
            && ! systemctl --user disable sunreactord.service >/dev/null 2>&1; then
            log_error "Could not restore the previous service enablement state."
            rollback_failed=1
        fi
        if [[ $SERVICE_START_ATTEMPTED -eq 1 && $SERVICE_WAS_ACTIVE -eq 1 ]] \
            && ! systemctl --user start sunreactord.service >/dev/null 2>&1; then
            log_error "Could not restart the previous daemon during rollback."
            rollback_failed=1
        fi
    fi

    if [[ $rollback_failed -eq 1 ]]; then
        INSTALL_ROLLBACK_INCOMPLETE=1
        log_error "Installation rollback was incomplete; recovery files were retained at $BACKUP_DIR."
    else
        log_error "The previous installation was restored."
    fi
    INSTALL_MUTATED=0
}

wait_for_daemon() {
    local attempts="${SUNREACTOR_IPC_READY_ATTEMPTS:-100}"
    [[ $attempts =~ ^[1-9][0-9]*$ ]] || attempts=100

    while (( attempts > 0 )); do
        if grep -Fxq 'daemon_alive: true' <<<"$("$BIN_DIR/sunreactorctl" status 2>/dev/null)"; then
            return 0
        fi
        attempts=$((attempts - 1))
        if (( attempts > 0 )); then
            sleep 0.1
        fi
    done
    return 1
}

install_binaries() {
    local target_bin="${DESTDIR:-}$BIN_DIR"
    log_info "Installing binaries to $target_bin..."
    mkdir -p "$target_bin"
    local artifact_dir="${ARTIFACT_DIR:-$TMP_DIR}"
    atomic_install "$artifact_dir/sunreactord" "$target_bin/sunreactord" 755
    atomic_install "$artifact_dir/sunreactorctl" "$target_bin/sunreactorctl" 755
}

# ==========================================
# 6. SYSTEMD MODULE
# ==========================================
install_systemd_unit() {
    local target_systemd="${DESTDIR:-}$SYSTEMD_DIR"
    if ! render_service_unit "$TMP_DIR/sunreactord.service"; then
        log_error "Failed to render the systemd user service."
        return 1
    fi
    if ! mkdir -p "$target_systemd"; then
        log_error "Failed to create the systemd user unit directory: $target_systemd"
        return 1
    fi
    SYSTEMD_UNIT_MUTATED=1
    if ! atomic_install "$TMP_DIR/sunreactord.service" "$target_systemd/sunreactord.service" 644; then
        log_error "Failed to install the systemd user unit: $target_systemd/sunreactord.service"
        return 1
    fi
    log_success "Service unit installed: $target_systemd/sunreactord.service"
}

install_autostart_entry() {
    local entry="$TMP_DIR/sunreactord.desktop"
    mkdir -p "$AUTOSTART_DIR" || {
        log_error "Failed to create the XDG autostart directory: $AUTOSTART_DIR"
        return 1
    }
    cat >"$entry" <<EOF
[Desktop Entry]
Type=Application
Name=SunReactor daemon
Comment=SunReactor adaptive display brightness daemon
Exec=$BIN_DIR/sunreactord
X-GNOME-Autostart-enabled=true
NoDisplay=true
EOF
    AUTOSTART_FILE_MUTATED=1
    if ! atomic_install "$entry" "$AUTOSTART_FILE" 644; then
        log_error "Failed to install the XDG autostart entry: $AUTOSTART_FILE"
        return 1
    fi
    log_success "XDG autostart entry installed: $AUTOSTART_FILE"
    log_info "Start the daemon now with: $BIN_DIR/sunreactord"
}

setup_systemd() {
    local start_action=start
    log_info "Setting up systemd service..."

    if ! systemctl --user daemon-reload; then
        log_error "Systemd user manager could not reload the installed unit."
        return 1
    fi
    log_success "Systemd user manager reloaded."
    local installed_unit="$SYSTEMD_DIR/sunreactord.service"
    local fragment_path
    if ! fragment_path=$(systemctl --user show --property=FragmentPath --value sunreactord.service); then
        log_error "Systemd user manager could not resolve sunreactord.service."
        return 1
    fi
    if [[ "$fragment_path" != "$installed_unit" ]]; then
        log_error "Systemd user manager resolved sunreactord.service to an unexpected unit: $fragment_path"
        return 1
    fi
    if ! systemctl --user cat sunreactord.service >/dev/null; then
        log_error "Systemd user manager could not discover sunreactord.service by name."
        return 1
    fi
    log_success "Service unit is discoverable by the systemd user manager at the installed path."
    SERVICE_ENABLE_ATTEMPTED=1
    if ! systemctl --user enable sunreactord.service; then
        log_error "Systemd user manager could not enable sunreactord.service."
        return 1
    fi
    log_success "Service enabled."
    if [[ $SERVICE_WAS_ACTIVE -eq 1 ]]; then
        start_action=restart
    fi
    SERVICE_START_ATTEMPTED=1
    if ! systemctl --user "$start_action" sunreactord.service; then
        log_error "Systemd user manager could not $start_action sunreactord.service."
        return 1
    fi
    if ! wait_for_daemon; then
        log_error "The daemon did not become ready on IPC after installation."
        systemctl --user status sunreactord.service --no-pager >&2 || true
        return 1
    fi
    log_success "Service is ready and responding on IPC."
}

systemd_user_manager_available() {
    command -v systemctl >/dev/null 2>&1 || return 1
    systemctl --user show-environment >/dev/null 2>&1
}

systemd_user_unit_paths() {
    # UnitPath is reported by the running manager. Do not derive this from the
    # installer's XDG environment, or from systemd-analyze's environment.
    command -v systemctl >/dev/null 2>&1 || return 1
    systemctl --user show -p UnitPath --value
}

unit_path_is_discoverable() {
    local intended_path="$1" manager_paths="$2"
    # UnitPath is an array rendered with shell quoting. Keep this helper only
    # for diagnostics; FragmentPath is the authoritative postcondition.
    [[ "$manager_paths" == *"$intended_path"* ]] && return 0
    return 1
}

systemd_escape_value() {
    local value="$1"
    value=${value//\\/\\\\}
    value=${value//"/\\\\"}
    value=${value//%/%%}
    value=${value// /\\x20}
    value=${value//$'\t'/\\x09}
    printf '%s' "$value"
}

render_service_unit() {
    local destination="$1"
    local config state cache bin template template_path
    config=$(systemd_escape_value "$CONFIG_HOME")
    state=$(systemd_escape_value "$STATE_HOME")
    cache=$(systemd_escape_value "$CACHE_HOME")
    bin=$(systemd_escape_value "$BIN_DIR")
    if [[ -n "${ARTIFACT_DIR:-}" ]]; then
        template_path="$ARTIFACT_DIR/sunreactord.service"
    else
        template_path="$SCRIPT_DIR/contrib/systemd/sunreactord.service"
    fi
    if [[ ! -r "$template_path" ]]; then
        log_error "Systemd service template is missing: $template_path"
        return 1
    fi
    template=$(<"$template_path")
    template=${template//@CONFIG_HOME@/$config}
    template=${template//@STATE_HOME@/$state}
    template=${template//@CACHE_HOME@/$cache}
    template=${template//@BIN_DIR@/$bin}
    printf '%s\n' "$template" >"$destination"
}

# ==========================================
# 7. PRESENTATION MODULE
# ==========================================
print_banner() {
    [[ $QUIET -eq 1 ]] && return

    local colors
    local reset="\033[0m"
    local art=(
        "  _____             ____                 _             "
        " / ___| _   _ _ __ |  _ \ ___  __ _  ___| |_ ___  _ __ "
        " \___ \| | | | '_ \| |_) / _ \/ _\` |/ __| __/ _ \| '__|"
        "  ___) | |_| | | | |  _ <  __/ (_| | (__| || (_) | |   "
        " |____/ \__,_|_| |_|_| \_\___|\__,_|\___|\__\___/|_|   "
        "                                                       "
    )

    echo ""
    if [[ $UNINSTALL -eq 1 ]]; then
        colors=(
            "\033[38;5;246m" "\033[38;5;243m" "\033[38;5;240m"
            "\033[38;5;238m" "\033[38;5;236m" "\033[38;5;234m"
        )
        for i in "${!art[@]}"; do
            local color_idx=$(( i % ${#colors[@]} ))
            echo -e "${colors[$color_idx]}${art[$i]}$reset"
            sleep 0.1
        done
        echo -e "   \033[1;3;38;5;242mSun sets forever. rm -rf taking over.\033[0m\n"
    else
        colors=(
            "\033[38;5;220m" "\033[38;5;214m" "\033[38;5;208m"
            "\033[38;5;202m" "\033[38;5;196m" "\033[38;5;160m"
        )
        for i in "${!art[@]}"; do
            local color_idx=$(( i % ${#colors[@]} ))
            echo -e "${colors[$color_idx]}${art[$i]}$reset"
            sleep 0.1
        done
        echo -e "   \033[1;3mAutomate Monitor Brightness, Synced with the Sun\033[0m\n"
    fi
    sleep 0.5
}

# Names of the controllable displays in `discover --json` (one key per line).
discovered_display_names() {
    awk '
        /"(model|device_name)": / {
            name = $0
            sub(/^[^:]*: */, "", name)
            sub(/,$/, "", name)
            gsub(/^"|"$/, "", name)
        }
        /"backend_viable": / {
            if ($0 ~ /true/) print (name == "" || name == "null") ? "unnamed display" : name
            name = ""
        }
    '
}

ddcutil_status_message() {
    awk '
        /"ddcutil": *[{]/ { inside = 1 }
        inside && /"message": / {
            sub(/^[^:]*: *"/, "")
            sub(/",?$/, "")
            print
            exit
        }
    '
}

# Saves found displays to a config that has none. The daemon must be running:
# `discover --apply` verifies the reload and restores the old file otherwise.
configure_monitors() {
    if [[ -f "$CFG_DIR/config.toml" ]] && grep -q '^\[\[monitors\]\]' "$CFG_DIR/config.toml"; then
        return 0
    fi
    if "$BIN_DIR/sunreactorctl" discover --apply >/dev/null; then
        log_success "Displays saved to $CFG_DIR/config.toml."
    else
        log_warning "Displays are not in the config yet. With sunreactord running, run: sunreactorctl discover --apply"
    fi
}

# The last word of the install: the displays found, or why there are none.
report_displays() {
    local json names count reason
    if ! json=$("$BIN_DIR/sunreactorctl" discover --json); then
        log_warning "Display detection failed. Run: sunreactorctl doctor"
        return 1
    fi
    names=$(discovered_display_names <<<"$json")
    if [[ -n "$names" ]]; then
        configure_monitors
        print_dependency_hints
        count=$(grep -c . <<<"$names")
        log_success "Displays found: $count ($(paste -sd, <<<"$names" | sed 's/,/, /g'))."
        return 0
    fi
    reason=$(ddcutil_status_message <<<"$json")
    log_warning "No controllable display found. ${reason:-}"
    if command -v ddcutil >/dev/null 2>&1 && i2c_access_ok; then
        log_warning "Enable DDC/CI in the monitor's on-screen menu, then run: sunreactorctl doctor"
    else
        print_dependency_hints
        log_warning "Then run: sunreactorctl discover --apply"
    fi
    return 1
}

launch_dashboard() {
    local found=1
    log_success "Files installed successfully."
    report_displays || found=0

    if [[ $found -eq 1 && -t 1 && $QUIET -eq 0 ]]; then
        echo -e "Launching dashboard in 3 seconds..."
        sleep 3
        "$BIN_DIR/sunreactorctl" tui
    elif [[ $QUIET -eq 0 ]]; then
        echo -e "You can open the dashboard by running: \033[1;36msunreactorctl\033[0m"
        echo -e "\033[1;33mNote:\033[0m Make sure \033[1m$BIN_DIR\033[0m is in your \$PATH.\n"
    fi
}

# ==========================================
# 9. PLASMA WIDGET MODULE (optional)
# ==========================================
# Installs the KDE Plasma 6 widget (C++ plugin + QML package) under the user's
# prefix: the release's prebuilt archive when it fits this system, otherwise a
# source build (always for a local checkout). It never restarts
# plasmashell, never runs for staged (DESTDIR) installs, and never fails the
# installation: a skipped or failed widget is reported and the install goes on.
readonly PLASMA_ID="org.sunreactor.plasma"
readonly PLASMA_PREFIX="$HOME/.local"
readonly PLASMA_SRC_DIR="${SCRIPT_DIR:+$SCRIPT_DIR/plasma/$PLASMA_ID}"
readonly DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
readonly PLASMA_PKG_DIR="$DATA_HOME/plasma/plasmoids/$PLASMA_ID"
readonly PLASMA_BACKUP_ROOT="$DATA_HOME/sunreactor-backups"
readonly PLASMA_QMLCACHE_DIR="$CACHE_HOME/plasmashell/qmlcache"
readonly PLASMA_RESTART_CMD="systemctl --user restart plasma-plasmashell.service"
readonly PLASMA_REPLACE_CMD="plasmashell --replace"

has_local_plasma_source() {
    [[ $HAS_LOCAL_SCRIPT_DIR -eq 1 && -n "$PLASMA_SRC_DIR" && -f "$PLASMA_SRC_DIR/CMakeLists.txt" && -f "$PLASMA_SRC_DIR/package/metadata.json" ]]
}

# Sets PLASMA_DECISION to "install" or "skip: <reason>". Returns 0 to install.
plasma_widget_decision() {
    PLASMA_DECISION="install"
    if [[ "$PLASMA_MODE" == off ]]; then
        PLASMA_DECISION="skip: disabled by --no-plasma"
    elif ! has_local_plasma_source && ! command -v curl >/dev/null 2>&1; then
        PLASMA_DECISION="skip: curl is needed to download the widget"
    elif [[ "$PLASMA_MODE" == auto ]] &&
        ! { command -v plasmashell >/dev/null 2>&1 && command -v kpackagetool6 >/dev/null 2>&1; }; then
        PLASMA_DECISION="skip: plasmashell or kpackagetool6 not found (--with-plasma tries anyway)"
    fi
    [[ "$PLASMA_DECISION" == install ]]
}

print_plasma_widget_plan() {
    local tool state tools="" qml_system_dir qml_relative_dir scan_root
    plasma_widget_decision || true
    qml_system_dir=$(qt6_qml_system_dir)
    qml_relative_dir=$(qml_install_relative_dir "$qml_system_dir")
    for tool in cmake plasmashell kpackagetool6; do
        if command -v "$tool" >/dev/null 2>&1; then state=found; else state=missing; fi
        tools+="$tool=$state "
    done
    printf 'Plasma widget plan (dry run: nothing is built, copied or restarted)\n'
    printf '  decision: %s\n' "$PLASMA_DECISION"
    printf '  tools:    %s\n' "${tools% }"
    if has_local_plasma_source; then
        printf '  source:   %s\n' "$PLASMA_SRC_DIR"
    else
        printf '  source:   prebuilt sunreactor-widget-<version>-linux-<arch>.tar.gz (Qt here: %s), else a build of https://github.com/%s/archive/refs/tags/<version>.tar.gz -> plasma/%s\n' \
            "$(qt6_runtime_version || echo unknown)" "$REPO" "$PLASMA_ID"
    fi
    printf '  plugin:   CMake install layout under %s (lib/, %s/org/sunreactor/plasma/)\n' "$PLASMA_PREFIX" "$qml_relative_dir"
    printf '  qml-dir:  %s (system Qt path: %s)\n' "$PLASMA_PREFIX/$qml_relative_dir" "$qml_system_dir"
    printf '  package:  %s\n' "$PLASMA_PKG_DIR"
    printf '  backups:  %s/plasma-widget-<timestamp>-<pid>/\n' "$PLASMA_BACKUP_ROOT"
    printf '  stale:    org/sunreactor/plasma copies in these roots move to %s/stale-plugin-<timestamp>-<pid>/\n' "$PLASMA_BACKUP_ROOT"
    while IFS= read -r scan_root; do
        printf '            scan: %s\n' "$scan_root"
    done < <(plasma_stale_scan_roots "$PLASMA_PREFIX/$qml_relative_dir")
    printf '  qmlcache: %s (cleared after install)\n' "$PLASMA_QMLCACHE_DIR"
    printf '  restart:  %s (never run by the installer)\n' "$PLASMA_RESTART_CMD"
    if [[ $NO_SERVICE -eq 1 ]]; then
        printf '  service:  disabled by --no-service\n'
    else
        printf '  service:  systemd user manager when systemctl --user show-environment succeeds\n'
        printf '  fallback: XDG autostart entry %s (Exec=%s)\n' "$AUTOSTART_FILE" "$BIN_DIR/sunreactord"
        printf '  start:    %s\n' "$BIN_DIR/sunreactord"
    fi
}

# Keeps the build log after the temporary directory is gone.
plasma_widget_failure() {
    local log="$1" kept="$CACHE_DIR/plasma-widget-build.log"
    mkdir -p "$CACHE_DIR" && cp "$log" "$kept" || kept="(log could not be saved)"
    log_error "$2 Full log: $kept"
}

# The installed Qt 6 runtime version, without qmake or any devel package.
qt6_runtime_version() {
    local library version
    for library in /usr/lib64/libQt6Core.so.6.* /usr/lib/libQt6Core.so.6.* /usr/lib/*-linux-gnu/libQt6Core.so.6.*; do
        version=${library##*.so.}
        if [[ -e "$library" && "$version" =~ ^6\.[0-9]+(\.[0-9]+)?$ ]]; then
            printf '%s\n' "$version"
            return 0
        fi
    done
    command -v qtpaths6 >/dev/null 2>&1 && qtpaths6 --qt-version 2>/dev/null
}

widget_build_packages() {
    case "$1" in
        pacman) echo "base-devel cmake extra-cmake-modules gettext qt6-base qt6-declarative" ;;
        apt) echo "cmake extra-cmake-modules g++ gettext make qt6-base-dev qt6-declarative-dev" ;;
        dnf) echo "cmake extra-cmake-modules gcc-c++ gettext make qt6-qtbase-devel qt6-qtdeclarative-devel" ;;
        zypper) echo "cmake kf6-extra-cmake-modules gcc-c++ gettext-tools make qt6-core-devel qt6-gui-devel qt6-network-devel qt6-qml-devel qt6-quick-devel" ;;
        *) return 1 ;;
    esac
}

print_widget_build_requirements() {
    local manager packages
    if manager=$(detect_package_manager) && packages=$(widget_build_packages "$manager"); then
        # shellcheck disable=SC2086
        log_info "Building the widget needs: $(package_install_command "$manager" $packages)"
    else
        log_info "Building the widget needs CMake, extra-cmake-modules, a C++20 compiler and the Qt 6 Core, Gui, Qml, Quick and Network development files."
    fi
}

# Copies a file or directory into the backup tree; $2 is relative to it.
plasma_widget_backup() {
    mkdir -p "$backup_dir/$(dirname "$2")" && cp -a "$1" "$backup_dir/$2"
}

qt6_qml_system_dir() {
    local qml_dir candidate
    if command -v qtpaths6 >/dev/null 2>&1; then
        qml_dir=$(qtpaths6 --query QT_INSTALL_QML 2>/dev/null || true)
        if [[ "$qml_dir" == /* && "$qml_dir" != *$'\n'* ]]; then
            printf '%s\n' "$qml_dir"
            return 0
        fi
    fi
    if command -v qmake6 >/dev/null 2>&1; then
        qml_dir=$(qmake6 -query QT_INSTALL_QML 2>/dev/null || true)
        if [[ "$qml_dir" == /* && "$qml_dir" != *$'\n'* ]]; then
            printf '%s\n' "$qml_dir"
            return 0
        fi
    fi
    for candidate in /usr/lib64/qt6/qml /usr/lib/qt6/qml /lib64/qt6/qml /lib/qt6/qml; do
        if [[ -d "$candidate" ]]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    # Keep the conventional Qt layout when the distro has no Qt tools yet.
    printf '/usr/lib/qt6/qml\n'
}

qml_install_relative_dir() {
    local system_dir="$1" relative
    if [[ "$system_dir" == /usr/* ]]; then
        relative=${system_dir#/usr/}
    elif [[ "$system_dir" == /* ]]; then
        relative=${system_dir#/}
    else
        relative="lib/qt6/qml"
    fi
    [[ -n "$relative" ]] || relative="lib/qt6/qml"
    printf '%s\n' "$relative"
}

# Prints the user-owned QML import roots that may hold a stale SunReactor
# plugin: every QML_IMPORT_PATH/QML2_IMPORT_PATH entry plus the two user-local
# Qt directories. Only directories under $HOME are printed, each once, and the
# directory the plugin was just installed to ($1) is skipped.
plasma_stale_scan_roots() {
    local installed="${1%/}" entry seen=":"
    while IFS= read -r entry; do
        entry="${entry%/}"
        [[ "$entry" == "$HOME"/* && "$entry" != "$installed" ]] || continue
        [[ "$seen" != *":$entry:"* ]] || continue
        seen+="$entry:"
        printf '%s\n' "$entry"
    done < <(printf '%s\n' "${QML_IMPORT_PATH:-}" "${QML2_IMPORT_PATH:-}" \
        "$HOME/.local/lib/qt6/qml" "$HOME/.local/lib/qml" | tr ':' '\n')
}

# Moves org/sunreactor/plasma copies found in the other scanned roots into a
# stale-plugin-<timestamp> directory under the widget backup root. Only that
# subtree is touched. Never fails the install: problems are logged as warnings.
sweep_stale_plasma_copies() {
    local installed="$1" root stale dest stale_root=""
    while IFS= read -r root; do
        stale="$root/org/sunreactor/plasma"
        [[ -d "$stale" && ! -L "$stale" ]] || continue
        if [[ -z "$stale_root" ]]; then
            stale_root="$PLASMA_BACKUP_ROOT/stale-plugin-$(date +%Y%m%d-%H%M%S)-$$"
            if ! mkdir -p "$stale_root"; then
                log_warning "Cannot create $stale_root; stale plugin copies were left in place."
                return 0
            fi
        fi
        dest="$stale_root$root/org/sunreactor/plasma"
        if mkdir -p "$(dirname "$dest")" && mv "$stale" "$dest"; then
            log_warning "Moved stale SunReactor plugin copy out of the QML import path: $stale (backup: $dest)"
        else
            log_warning "Could not move stale SunReactor plugin copy: $stale"
        fi
    done < <(plasma_stale_scan_roots "$installed")
    return 0
}

shell_single_quote() {
    local value="$1"
    value=${value//\'/\'\\\'\'}
    printf "'%s'" "$value"
}

prepend_path_once() {
    local directory="$1" existing="${2:-}"
    case ":$existing:" in
        *":$directory:"*) printf '%s\n' "$existing" ;;
        "::") printf '%s\n' "$directory" ;;
        *) printf '%s:%s\n' "$directory" "$existing" ;;
    esac
}

write_plasma_environment() {
    local qml_dir="$1" env_d="$CONFIG_HOME/environment.d"
    local plasma_env="$CONFIG_HOME/plasma-workspace/env"
    local env_file="$plasma_env/sunreactor.sh" quoted

    mkdir -p "$env_d" "$plasma_env" "$CFG_DIR"
    # Keep an environment.d drop-in for login managers, but never overwrite a
    # file owned by the user or another package.
    if [[ ! -f "$env_d/10-qml-import-path.conf" ]]; then
        printf 'QML2_IMPORT_PATH="%s"\nQML_IMPORT_PATH="%s"\n' "$qml_dir" "$qml_dir" \
            >"$env_d/10-qml-import-path.conf"
    fi
    quoted=$(shell_single_quote "$qml_dir")
    cat >"$env_file" <<EOF
#!/bin/sh
sunreactor_qml_dir=$quoted
case ":\${QML2_IMPORT_PATH:-}:" in
    *":\$sunreactor_qml_dir:"*) ;;
    *) QML2_IMPORT_PATH="\$sunreactor_qml_dir\${QML2_IMPORT_PATH:+:\$QML2_IMPORT_PATH}" ;;
esac
case ":\${QML_IMPORT_PATH:-}:" in
    *":\$sunreactor_qml_dir:"*) ;;
    *) QML_IMPORT_PATH="\$sunreactor_qml_dir\${QML_IMPORT_PATH:+:\$QML_IMPORT_PATH}" ;;
esac
export QML_IMPORT_PATH QML2_IMPORT_PATH
EOF
    chmod 755 "$env_file"
    printf '%s\n' "$qml_dir" >"$CFG_DIR/plasma-qml-dir"
    log_info "Qt QML import directory recorded: $qml_dir"
}

clear_plasma_qmlcache() {
    if [[ -d "$PLASMA_QMLCACHE_DIR" ]]; then
        rm -rf "$PLASMA_QMLCACHE_DIR"
        log_info "Cleared Plasma QML cache: $PLASMA_QMLCACHE_DIR"
    fi
}

plasmashell_is_running() {
    if command -v pgrep >/dev/null 2>&1; then
        pgrep -u "$(id -u)" -x plasmashell >/dev/null 2>&1
    else
        return 1
    fi
}

# Rejects links and paths that could escape the extraction directory.
check_archive_members() {
    local members line perms member
    if ! members=$(tar tvzf "$1"); then
        log_error "Could not inspect the downloaded widget archive."
        return 1
    fi
    while IFS= read -r line; do
        [[ -n "$line" ]] || continue
        perms="${line%% *}"
        member="${line##* }"
        if [[ "$perms" == l* ]] || [[ "$perms" == h* ]]; then
            log_error "Unexpected link entry in Plasma widget archive: $member"
            return 1
        fi
        if [[ "$member" == /* ]] || [[ "/$member/" == */../* ]]; then
            log_error "Unexpected or unsafe widget archive member: $member"
            return 1
        fi
    done <<< "$members"
}

# Downloads the release's prebuilt widget into $2/widget. The checksum manifest
# was fetched with the daemon. Returns 1 when no archive fits this system (build
# from source instead) and 2 when the download is not what the release signed.
fetch_prebuilt_widget() {
    local version="$1" work_dir="$2"
    local arch archive required_qt host_qt library
    case "$(uname -m)" in
        x86_64|amd64) arch=x86_64 ;;
        aarch64|arm64) arch=aarch64 ;;
        *) return 1 ;;
    esac
    [[ -n "$version" && "$(detect_libc)" == gnu ]] || return 1
    archive="sunreactor-widget-$(normalize_release_version "$version")-linux-$arch.tar.gz" || return 1
    required_qt=$(awk -v name="$archive" '$1 == name { print $3 }' "$TMP_DIR/ABI-METADATA" 2>/dev/null)
    if [[ -z "$required_qt" ]]; then
        log_info "This release has no prebuilt widget for $arch."
        return 1
    fi
    if ! host_qt=$(qt6_runtime_version) || ! version_at_least "$required_qt" "$host_qt"; then
        log_info "The prebuilt widget needs Qt $required_qt or newer (found: ${host_qt:-none})."
        return 1
    fi

    log_info "Downloading the prebuilt Plasma widget..."
    if ! curl -fsSL "https://github.com/$REPO/releases/download/${version}/$archive" -o "$work_dir/$archive"; then
        log_info "Could not download $archive."
        return 1
    fi
    verify_checksum "$work_dir/$archive" "$TMP_DIR/SHA256SUMS" "$archive" || return 2
    check_archive_members "$work_dir/$archive" || return 2
    mkdir -p "$work_dir/widget" && tar xzf "$work_dir/$archive" -C "$work_dir/widget" || return 2
    # ldd reports missing libraries and too old GLIBC/GLIBCXX/Qt symbol versions.
    for library in "$work_dir"/widget/qml/org/sunreactor/plasma/*.so; do
        if [[ ! -f "$library" || "$(ldd "$library" 2>&1)" == *'not found'* ]]; then
            log_info "The prebuilt widget does not load on this system."
            return 1
        fi
    done
}

download_plasma_source() {
    local version="$1" work_dir="$2"
    local normalized_version archive url plasma_src
    if [[ -z "$version" ]]; then
        log_error "Release version is required to download Plasma widget source."
        return 1
    fi
    normalized_version=$(normalize_release_version "$version") || return 1
    url="https://github.com/$REPO/archive/refs/tags/${version}.tar.gz"
    archive="$work_dir/plasma-source.tar.gz"

    log_info "Downloading Plasma widget source for ${normalized_version}..."
    if ! curl -fsSL "$url" -o "$archive"; then
        log_error "Could not download Plasma widget source archive: $url"
        return 1
    fi
    check_archive_members "$archive" || return 1

    mkdir -p "$work_dir/source" || return 1
    if ! tar xzf "$archive" -C "$work_dir/source"; then
        log_error "Could not extract Plasma widget source archive."
        return 1
    fi
    plasma_src=$(find "$work_dir/source" -mindepth 2 -maxdepth 3 -type d -path "*/plasma/$PLASMA_ID" -print -quit 2>/dev/null || true)
    if [[ -z "$plasma_src" || ! -f "$plasma_src/CMakeLists.txt" || ! -f "$plasma_src/package/metadata.json" ]]; then
        log_error "Downloaded source archive does not contain plasma/$PLASMA_ID."
        return 1
    fi
    printf '%s\n' "$plasma_src"
}

# Builds the plugin from plasma source $1 and stages it under $2$PLASMA_PREFIX.
build_plasma_widget() {
    local plasma_src="$1" stage="$2" qml_relative_dir="$3" log="$4"
    local jobs build="${2%/*}/build"
    print_widget_build_requirements
    if ! command -v cmake >/dev/null 2>&1 ||
        ! { command -v c++ || command -v g++ || command -v clang++; } >/dev/null 2>&1; then
        log_error "CMake or a C++ compiler is missing. Install the packages above, then rerun with --with-plasma."
        return 1
    fi
    jobs=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)
    log_info "Building the Plasma widget plugin (usually under a minute)..."
    if ! cmake -S "$plasma_src" -B "$build" -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF \
            -DCMAKE_INSTALL_PREFIX="$PLASMA_PREFIX" -DKDE_INSTALL_QMLDIR="$qml_relative_dir" >"$log" 2>&1 ||
        ! cmake --build "$build" --target sunreactorplugin sunreactorpluginplugin -j"$jobs" >>"$log" 2>&1 ||
        ! DESTDIR="$stage" cmake --install "$build" >>"$log" 2>&1; then
        plasma_widget_failure "$log" "The widget build failed."
        return 1
    fi
}

# Lays an extracted prebuilt archive out like a staged source build.
stage_prebuilt_widget() {
    local widget="$1" staged_root="$2" qml_relative_dir="$3"
    mkdir -p "$staged_root/$qml_relative_dir/org/sunreactor/plasma" \
        "$staged_root/share/icons/hicolor/scalable/apps" &&
        cp "$widget"/qml/org/sunreactor/plasma/* "$staged_root/$qml_relative_dir/org/sunreactor/plasma/" &&
        cp "$widget"/package/contents/icons/org.sunreactor.plasma*.svg "$staged_root/share/icons/hicolor/scalable/apps/"
}

# Gets, stages and installs the widget. Every step before the first change to
# the user's files is a check, so a failure leaves the previous widget alone.
install_plasma_widget() {
    local version="${1:-}"
    local work="" plasma_src package_dir stage staged_root qmldir log rel src dest pkg_new backup_dir
    local qml_system_dir qml_relative_dir qml_dir qml2_environment qml_environment prebuilt=1

    work=$(mktemp -d "$TMP_DIR/plasma.XXXXXX") || return 1
    stage="$work/stage"
    staged_root="$stage$PLASMA_PREFIX"
    log="$work/build.log"
    qml_system_dir=$(qt6_qml_system_dir)
    qml_relative_dir=$(qml_install_relative_dir "$qml_system_dir")
    qml_dir="$PLASMA_PREFIX/$qml_relative_dir"
    log_info "Using Qt QML layout: $qml_system_dir -> $qml_relative_dir"

    if ! has_local_plasma_source; then
        prebuilt=0
        fetch_prebuilt_widget "$version" "$work" || prebuilt=$?
        [[ $prebuilt -ne 2 ]] || return 1
    fi
    if [[ $prebuilt -eq 0 ]]; then
        package_dir="$work/widget/package"
        stage_prebuilt_widget "$work/widget" "$staged_root" "$qml_relative_dir" || return 1
    else
        if has_local_plasma_source; then
            plasma_src="$PLASMA_SRC_DIR"
        else
            plasma_src=$(download_plasma_source "$version" "$work") || return 1
        fi
        package_dir="$plasma_src/package"
        build_plasma_widget "$plasma_src" "$stage" "$qml_relative_dir" "$log" || return 1
    fi

    qmldir=$(find "$staged_root" -path '*/org/sunreactor/plasma/qmldir' -print -quit 2>/dev/null)
    if [[ -z "$qmldir" || -z "$(find "$staged_root" -name 'libsunreactorplugin.so*' -print -quit 2>/dev/null)" ]]; then
        log_error "The widget is missing plugin files (libsunreactorplugin.so, qmldir)."
        return 1
    fi

    if command -v kpackagetool6 >/dev/null 2>&1; then
        mkdir -p "$work/validate"
        if ! kpackagetool6 --type Plasma/Applet --packageroot "$work/validate" \
                --install "$package_dir" >>"$log" 2>&1; then
            plasma_widget_failure "$log" "kpackagetool6 rejected the widget package."
            return 1
        fi
    else
        log_info "kpackagetool6 not found: the widget package was not validated."
    fi

    # The new package is copied next to the old one first, so a failed copy
    # never leaves the widget half-written.
    mkdir -p "$(dirname "$PLASMA_PKG_DIR")" || return 1
    pkg_new="$PLASMA_PKG_DIR.new-$$"
    if ! cp -a "$package_dir" "$pkg_new"; then
        rm -rf "$pkg_new"
        return 1
    fi

    backup_dir="$PLASMA_BACKUP_ROOT/plasma-widget-$(date +%Y%m%d-%H%M%S)-$$"
    mkdir -p "$backup_dir" || return 1
    if [[ -e "$PLASMA_PKG_DIR" ]] && ! mv "$PLASMA_PKG_DIR" "$backup_dir/package"; then
        rm -rf "$pkg_new"
        return 1
    fi
    if ! mv "$pkg_new" "$PLASMA_PKG_DIR"; then
        [[ -e "$backup_dir/package" ]] && mv "$backup_dir/package" "$PLASMA_PKG_DIR"
        rm -rf "$pkg_new"
        return 1
    fi

    # Plugin files: everything CMake put under the prefix except the plasmoid
    # package (installed above). Each file is copied to a sibling and renamed
    # over the old one; the old file goes to the backup tree first.
    while IFS= read -r -d '' rel; do
        rel=${rel#./}
        src="$staged_root/$rel"
        dest="$PLASMA_PREFIX/$rel"
        mkdir -p "$(dirname "$dest")" || return 1
        if [[ -e "$dest" ]] && ! plasma_widget_backup "$dest" "files/$rel"; then
            return 1
        fi
        if ! cp -a "$src" "$dest.sunreactor-new" || ! mv -f "$dest.sunreactor-new" "$dest"; then
            rm -f "$dest.sunreactor-new"
            log_error "Could not install $dest. The previous widget files are in $backup_dir."
            return 1
        fi
    done < <(cd "$staged_root" && find . -type f ! -path './share/plasma/*' -print0)

    sweep_stale_plasma_copies "$qml_dir"

    rmdir "$backup_dir" 2>/dev/null || true
    log_success "Plasma widget installed: $PLASMA_PKG_DIR"
    if [[ -d "$backup_dir" ]]; then
        log_info "The previous widget files are kept in $backup_dir"
    fi

    write_plasma_environment "$qml_dir"
    if systemd_user_manager_available; then
        qml2_environment=$(prepend_path_once "$qml_dir" "${QML2_IMPORT_PATH:-}")
        qml_environment=$(prepend_path_once "$qml_dir" "${QML_IMPORT_PATH:-}")
        if ! systemctl --user set-environment "QML2_IMPORT_PATH=$qml2_environment" >/dev/null 2>&1; then
            log_warning "systemctl --user set-environment QML2_IMPORT_PATH failed; log in again to load the Plasma QML path."
        fi
        if ! systemctl --user set-environment "QML_IMPORT_PATH=$qml_environment" >/dev/null 2>&1; then
            log_warning "systemctl --user set-environment QML_IMPORT_PATH failed; log in again to load the Plasma QML path."
        fi
    fi

    clear_plasma_qmlcache

    if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ -d "$DATA_HOME/icons/hicolor" ]]; then
        gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
    fi
    rm -f "$CACHE_HOME"/icon-cache.kcache*
    if command -v kbuildsycoca6 >/dev/null 2>&1; then
        kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
    fi

    if plasmashell_is_running; then
        log_warning "plasmashell is currently running with the previous QML/plugin in memory."
        log_warning "Restart it to load the updated widget (the installer does not restart it automatically):"
        log_info "    $PLASMA_RESTART_CMD"
        log_info "    or: $PLASMA_REPLACE_CMD"
    else
        log_info "Restart plasmashell to load the widget (the installer does not restart it):"
        log_info "    $PLASMA_RESTART_CMD"
        log_info "    or: $PLASMA_REPLACE_CMD"
    fi
    return 0
}

# Runs after the daemon is committed. A widget problem is reported and the
# installation still succeeds, so it can never trigger the rollback.
run_plasma_widget_step() {
    local version="${1:-}"
    [[ -z "${DESTDIR:-}" ]] || return 0
    if plasma_widget_decision; then
        if ! install_plasma_widget "$version"; then
            log_error "Plasma widget not installed. The daemon and CLI are unaffected; fix the error above and rerun with --with-plasma."
        fi
    else
        log_info "Plasma widget skipped: ${PLASMA_DECISION#skip: }."
    fi
    return 0
}

# ==========================================
# 8. ORCHESTRATION MODULE
# ==========================================
uninstall_sunreactor() {
    local erase=0
    [[ $QUIET -eq 0 ]] && erase=1

    erase_line() {
        if [[ $erase -eq 1 ]]; then
            sleep 0.4
            tput cuu 1 2>/dev/null || echo -ne "\033[1A"
            tput el 2>/dev/null || echo -ne "\033[2K"
        fi
    }

    [[ $erase -eq 1 ]] && sleep 1
    
    # 9 lines total to erase:
    # Erase empty line and motto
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
            systemctl --user daemon-reload
        fi
    fi
    erase_line

    stop_running_daemon
    rm -f "$BIN_DIR/sunreactord" "$BIN_DIR/sunreactorctl"
    erase_line

    if [[ -f "$AUTOSTART_FILE" ]]; then
        rm -f "$AUTOSTART_FILE"
        erase_line
    fi

    if [[ $PURGE -eq 1 ]]; then
        rm -rf "$CFG_DIR"
        rm -rf "$STATE_DIR" "$CACHE_DIR"
        erase_line
        # Erase remaining art lines and top padding
        erase_line
        erase_line
        erase_line
        log_success "SunReactor has been successfully uninstalled (purged)."
        echo -e "\033[1;32mAll configuration and state data have been wiped clean.\033[0m"
    else
        erase_line
        # Erase remaining art lines and top padding
        erase_line
        erase_line
        erase_line
        log_success "SunReactor has been successfully uninstalled."
        echo -e "\033[1;33mConfiguration ($CFG_DIR) and state ($STATE_DIR) have been preserved.\033[0m"
        echo -e "\033[1;30m(Pass --purge with --uninstall to remove all configuration and state.)\033[0m"
    fi
    if [[ -e "$PLASMA_PKG_DIR" ]]; then
        log_info "The Plasma widget was left in place. Remove it with: kpackagetool6 --type Plasma/Applet --remove $PLASMA_ID"
    fi
    exit 0
}

main() {
    parse_args "$@" || exit $?

    if [[ $HELP -eq 1 ]]; then
        print_usage
        exit 0
    fi

    if [[ $DRY_RUN -eq 1 ]]; then
        print_plasma_widget_plan
        exit 0
    fi

    if [[ $UNINSTALL -eq 1 ]]; then
        print_banner
        uninstall_sunreactor
    fi

    validate_xdg_paths
    check_dependencies
    print_banner

    local version
    version=$(fetch_latest_version)

    local normalized_version
    normalized_version=$(normalize_release_version "$version") || exit 1

    local archive
    archive=$(download_release "$version")

    extract_archive "$archive"
    verify_binary_versions "$ARTIFACT_DIR" "$normalized_version" || exit 1
    begin_install_transaction
    install_binaries
    verify_binary_versions "${DESTDIR:-}$BIN_DIR" "$normalized_version" || exit 1
    if [[ -n "${DESTDIR:-}" ]]; then
        install_systemd_unit || exit 1
        log_success "Staged installation into DESTDIR=$DESTDIR complete."
        INSTALL_COMMITTED=1
        exit 0
    fi
    if [[ $NO_SERVICE -eq 1 ]]; then
        log_info "Files installed. Service setup disabled (--no-service); run $BIN_DIR/sunreactord manually."
    elif ! install_systemd_unit; then
        log_error "Systemd user unit installation failed; rollback will restore the previous installation."
        exit 1
    elif systemd_user_manager_available; then
        if ! systemd_user_unit_paths >/dev/null; then
            log_info "Running systemd user manager UnitPath could not be inspected; FragmentPath will remain authoritative."
        fi
        if setup_systemd; then
            log_success "Systemd user service installed and verified."
        else
            log_error "Systemd user service setup failed; rollback will restore the previous installation."
            exit 1
        fi
    else
        if ! install_autostart_entry; then
            log_error "XDG autostart fallback installation failed; rollback will restore the previous installation."
            exit 1
        fi
        log_info "No usable systemd user manager found; XDG autostart will start the daemon in the next graphical session."
        restart_replaced_daemon
    fi
    INSTALL_COMMITTED=1
    run_plasma_widget_step "$version"
    launch_dashboard
}

# ==========================================
# BOOTSTRAP
# ==========================================
if [[ "${SUNREACTOR_INSTALLER_LIBRARY:-0}" != 1 ]]; then
    main "$@"
fi
