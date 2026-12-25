#!/bin/sh
# SunReactor installer: find the release, download it, check its SHA-256, unpack
# it and hand over to the unpacked `sunreactorctl setup`, which installs.
#   curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash
# shellcheck disable=SC2015
set -eu

case "${HOME:-}" in
    /*) ;;
    *)
        printf 'ERROR: HOME must be set to an absolute path for a user-local installation.\n' >&2
        exit 1
        ;;
esac
REPO="arcanorca/SunReactor"
QUIET=0

print_usage() {
    cat <<'USAGE'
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
USAGE
}

log_info() {
    [ "$QUIET" -eq 1 ] || printf '\033[1;34m==>\033[0m \033[1m%s\033[0m\n' "$1" >&2
}
log_success() {
    [ "$QUIET" -eq 1 ] || printf '\033[1;32m==>\033[0m \033[1;32m%s\033[0m\n' "$1" >&2
}
log_error() {
    printf '\033[1;31m==> ERROR:\033[0m \033[1m%s\033[0m\n' "$1" >&2
}
die() {
    log_error "$1"
    exit 1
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

# Checked against the downloaded manifest by a tool of this system, never by
# anything from the release itself.
verify_checksum() {
    expected=$(awk -v name="$3" '$2 == name || $2 == "*" name { print $1; found=1 } END { exit !found }' "$2") || {
        log_error "Checksum manifest does not contain the downloaded artifact: $3"
        return 1
    }
    actual=$(sha256_file "$1") || {
        log_error "No SHA-256 utility (sha256sum or shasum) is available."
        return 1
    }
    [ "$actual" = "$expected" ] || {
        log_error "SHA-256 mismatch for $3 (expected $expected, got $actual)."
        return 1
    }
    log_success "SHA-256 verified for $3."
}

normalize_release_version() {
    version=${1#v}
    case "$version" in
        '' | [!0-9A-Za-z]* | *[!0-9A-Za-z.+-]*)
            log_error "Invalid release tag: $1"
            return 1
            ;;
    esac
    printf '%s\n' "$version"
}

release_archive_name() {
    version=$(normalize_release_version "$1") || return 1
    case "$2" in
        x86_64 | aarch64) ;;
        *) log_error "Unsupported release architecture: $2" && return 1 ;;
    esac
    case "$3" in
        gnu | musl) ;;
        *) log_error "Unsupported release ABI: $3" && return 1 ;;
    esac
    printf 'sunreactor-%s-linux-%s-%s.tar.gz\n' "$version" "$2" "$3"
}

detect_libc() {
    if command -v getconf >/dev/null 2>&1 && getconf GNU_LIBC_VERSION >/dev/null 2>&1; then
        echo gnu
        return
    fi
    case "$(ldd --version 2>&1)" in *musl*) echo musl && return ;; esac
    for loader in /lib/ld-musl-*.so.1 /lib64/ld-musl-*.so.1; do
        [ ! -e "$loader" ] || { echo musl && return; }
    done
    return 1
}

version_at_least() {
    awk -v required="$1" -v actual="$2" '
        function component(value, n, parts, count) {
            count = split(value, parts, /[.]/)
            return n <= count ? parts[n] + 0 : 0
        }
        BEGIN {
            if (required !~ /^[0-9]+([.][0-9]+)*$/ || actual !~ /^[0-9]+([.][0-9]+)*$/) exit 1
            for (i = 1; i <= 8; i++) {
                r = component(required, i)
                a = component(actual, i)
                if (a > r) exit 0
                if (a < r) exit 1
            }
        }
    ' </dev/null
}

# Only HTTPS, also after a redirect, and three more tries when the network fails.
fetch() {
    curl -fL --proto '=https' --retry 3 --connect-timeout 20 "$@"
}

# The release page's own redirect names the tag; unlike the API it has no hourly limit.
fetch_latest_version() {
    page=$(fetch -sSI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest") ||
        die "Could not reach GitHub to find the latest release; nothing was installed."
    case "$page" in
        */releases/tag/?*) printf '%s\n' "${page##*/}" ;;
        *) die "GitHub names no latest release of $REPO; nothing was installed." ;;
    esac
}

# Leaves the checked archive and its two manifests in TMP_DIR.
download_release() {
    case "$(uname -m)" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) die "Unsupported architecture: $(uname -m)" ;;
    esac
    libc=$(detect_libc) || die "Could not determine whether this Linux system uses glibc or musl."
    tarball=$(release_archive_name "$1" "$arch" "$libc") || exit 1
    base="https://github.com/$REPO/releases/download/$1"
    log_info "Downloading SunReactor ${1#v} for $arch-$libc..."
    progress=-#
    [ "$QUIET" -eq 0 ] || progress=-sS
    fetch "$progress" "$base/$tarball" -o "$TMP_DIR/$tarball" ||
        die "Download failed; nothing was installed: $base/$tarball"
    fetch -sS "$base/SHA256SUMS" -o "$TMP_DIR/SHA256SUMS" ||
        die "Checksum manifest download failed; nothing was installed."
    fetch -sS "$base/ABI-METADATA" -o "$TMP_DIR/ABI-METADATA" ||
        die "ABI metadata download failed; nothing was installed."
    verify_checksum "$TMP_DIR/$tarball" "$TMP_DIR/SHA256SUMS" "$tarball" || exit 1
    verify_checksum "$TMP_DIR/ABI-METADATA" "$TMP_DIR/SHA256SUMS" ABI-METADATA || exit 1
    [ "$libc" = gnu ] || return 0
    required=$(awk -v name="$tarball" '$1 == name { print $2; found=1 } END { exit !found }' "$TMP_DIR/ABI-METADATA") ||
        die "ABI metadata does not contain the downloaded artifact: $tarball"
    host=$(getconf GNU_LIBC_VERSION | awk '{print $2}')
    version_at_least "$required" "$host" ||
        die "The GNU artifact requires glibc >= $required; this host has glibc $host."
}

extract_archive() {
    log_info "Extracting..."
    members=$(tar tzf "$1") || die "Could not inspect archive members."
    printf '%s\n' "$members" | while IFS= read -r member; do
        case "$member" in
            sunreactord | sunreactorctl | sunreactord.service | LICENSE | README.md) ;;
            *) die "Unexpected or unsafe archive member: $member" ;;
        esac
    done || exit 1
    ARTIFACT_DIR="$TMP_DIR/extracted"
    mkdir -p "$ARTIFACT_DIR"
    tar xzf "$1" -C "$ARTIFACT_DIR"
    for member in sunreactord sunreactorctl sunreactord.service; do
        [ -f "$ARTIFACT_DIR/$member" ] && [ ! -L "$ARTIFACT_DIR/$member" ] ||
            die "Archive is missing $member."
    done
}

# Releases before 0.15 have no `setup`; their `--help` exits 0 all the same.
has_setup() {
    "$1" setup --help 2>/dev/null | grep -q -- --no-plasma
}

# The programs that can remove or describe an installation without a download.
installed_setup() {
    for ctl in "$HOME/.local/bin/sunreactorctl" "$(command -v sunreactorctl || true)"; do
        if [ -n "$ctl" ] && [ -x "$ctl" ] && has_setup "$ctl"; then
            printf '%s\n' "$ctl"
            return 0
        fi
    done
    return 1
}

# The XDG base directory rule: an empty or relative value is ignored.
xdg_dir() {
    case "$1" in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s\n' "$HOME/$2" ;;
    esac
}

# For an installation from before 0.15, or one whose program is already gone.
remove_known_files() {
    config=$(xdg_dir "${XDG_CONFIG_HOME:-}" .config)
    state=$(xdg_dir "${XDG_STATE_HOME:-}" .local/state)
    cache=$(xdg_dir "${XDG_CACHE_HOME:-}" .cache)
    log_info "No installed sunreactorctl can do it: removing the known files."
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
    if [ "$1" -eq 1 ]; then
        rm -rf "$config/sunreactor" "$state/sunreactor" "$cache/sunreactor" \
            "$(xdg_dir "${XDG_DATA_HOME:-}" .local/share)/sunreactor-backups"
        log_success "SunReactor has been successfully uninstalled (purged)."
    else
        log_success "SunReactor has been successfully uninstalled."
        log_info "Configuration and state were kept; --purge removes them."
    fi
}

main() {
    uninstall=0
    purge=0
    dry_run=0
    for arg in "$@"; do
        case "$arg" in
            -h | --help) print_usage && exit 0 ;;
            -q | --quiet) QUIET=1 ;;
            --uninstall) uninstall=1 ;;
            --purge) purge=1 ;;
            --dry-run) dry_run=1 ;;
            --no-service | --with-plasma | --no-plasma) ;;
            *)
                log_error "Unknown option: $arg"
                print_usage >&2
                exit 2
                ;;
        esac
    done

    if [ "$purge" -eq 1 ] && [ "$uninstall" -eq 0 ]; then
        log_error "--purge only works when uninstalling: add --uninstall"
        exit 2
    fi

    # From a checkout the widget is built from the local source.
    case "$0" in
        *install.sh)
            checkout=$(cd -- "$(dirname -- "$0")" && pwd)/plasma/org.sunreactor.plasma
            [ ! -f "$checkout/CMakeLists.txt" ] || set -- "$@" --plasma-source "$checkout"
            ;;
    esac

    if [ "$uninstall" -eq 1 ] && [ "$dry_run" -eq 0 ]; then
        if ctl=$(installed_setup); then
            exec_setup "$ctl" "$@"
        fi
        remove_known_files "$purge"
        exit 0
    fi
    if [ "$dry_run" -eq 1 ] && ctl=$(installed_setup); then
        exec_setup "$ctl" "$@"
    fi

    for tool in curl tar awk sed grep uname; do
        command -v "$tool" >/dev/null 2>&1 || die "Missing required dependency: $tool"
    done
    tag=$(fetch_latest_version)
    normalize_release_version "$tag" >/dev/null || exit 1
    download_release "$tag"
    extract_archive "$TMP_DIR/$tarball"
    ctl="$ARTIFACT_DIR/sunreactorctl"
    "$ctl" --version >/dev/null 2>&1 ||
        die "The downloaded sunreactorctl does not run on this system; nothing was installed."
    has_setup "$ctl" || die "Release $tag is older than this installer; nothing was installed. Use its own: curl -fsSL https://raw.githubusercontent.com/$REPO/$tag/install.sh | bash"
    exec_setup "$ctl" "$@" --release "$tag" --manifests "$TMP_DIR"
}

# Runs setup and leaves with its exit status; the temporary files go either way.
exec_setup() {
    program=$1
    shift
    status=0
    "$program" setup "$@" || status=$?
    exit "$status"
}

TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT
trap 'exit 130' INT TERM HUP

if [ "${SUNREACTOR_INSTALLER_LIBRARY:-0}" != 1 ]; then
    main "$@"
fi
