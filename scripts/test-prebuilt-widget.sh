#!/usr/bin/env bash
# Proves a prebuilt widget archive on a clean distribution: installs the Qt
# runtime only (no compiler), runs `sunreactorctl setup` as an unprivileged
# user and loads the installed module offscreen. Run as root in a container:
#   podman run --rm -v "$PWD:/src:ro" -v <out>:/out <image> \
#       bash /src/scripts/test-prebuilt-widget.sh /src /out /programs
# <out> holds what build-widget.sh wrote (archive and ABI-METADATA), <programs>
# the release's sunreactord and sunreactorctl (the static musl build runs
# everywhere).
set -euo pipefail

[[ $# -eq 3 ]] || { printf 'usage: %s <source-dir> <widget-dir> <programs-dir>\n' "$0" >&2; exit 2; }
source_dir="$1" widget_dir="$2" programs="$3"

if [[ $EUID -eq 0 ]]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    case "$ID" in
        debian|ubuntu)
            apt-get update -qq
            DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
                curl ca-certificates qml-qt6 qml6-module-qtquick qml6-module-qtqml-workerscript \
                libqt6network6 libkf6i18n6 >/dev/null ;;
        fedora)
            dnf install -y -q curl tar gawk findutils util-linux shadow-utils cpio qt6-qtbase-gui qt6-qtdeclarative kf6-ki18n >/dev/null
            # The qml tool ships in -devel, which would pull in a compiler: take the one file.
            rpm_dir=$(mktemp -d)
            (cd "$rpm_dir" && dnf download -q "qt6-qtdeclarative-devel.$(uname -m)" >/dev/null &&
                rpm2cpio ./*.rpm | cpio -idm --quiet './usr/lib64/qt6/bin/qml' &&
                install -m 755 usr/lib64/qt6/bin/qml /usr/local/bin/qml) ;;
        opensuse*)
            zypper -n -q install -y curl tar gzip gawk findutils \
                libQt6Network6 libQt6Quick6 qt6-declarative-tools qt6-declarative-imports libKF6I18n6 >/dev/null ;;
        arch) pacman -Syu --noconfirm --needed curl qt6-base qt6-declarative ki18n >/dev/null ;;
        *) printf 'unsupported distribution: %s\n' "$ID" >&2; exit 1 ;;
    esac
    for tool in cc c++ gcc g++ clang++ cmake; do
        ! command -v "$tool" >/dev/null || { printf 'not a clean system: %s is installed\n' "$tool" >&2; exit 1; }
    done
    useradd --create-home tester
    exec su tester -c "bash '$0' '$source_dir' '$widget_dir' '$programs'"
fi

export HOME="${HOME:?}" XDG_RUNTIME_DIR=/nonexistent/sunreactor-test
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
version=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' "$source_dir/Cargo.toml")
work=$(mktemp -d)
mkdir "$work/manifests" "$work/bin"
cp "$widget_dir/ABI-METADATA" "$work/manifests/"
(cd "$widget_dir" && sha256sum sunreactor-widget-*.tar.gz ABI-METADATA) >"$work/manifests/SHA256SUMS"
# The release download, served from the local build; no source to fall back on.
cat >"$work/bin/curl" <<SH
#!/bin/sh
out='' url=''
while [ \$# -gt 0 ]; do
    case "\$1" in -o) out=\$2; shift ;; http*) url=\$1 ;; esac
    shift
done
cp "$widget_dir/\${url##*/}" "\$out"
SH
chmod 755 "$work/bin/curl"

PATH="$work/bin:$PATH" "$programs/sunreactorctl" setup --no-service --with-plasma \
    --release "v$version" --manifests "$work/manifests"
"$source_dir/scripts/check-widget-locales.sh" "$XDG_DATA_HOME/plasma/plasmoids/org.sunreactor.plasma/contents"

# console.warn: some distributions mute debug output by default.
cat >"$work/load.qml" <<'QML'
import QtQuick
import org.sunreactor.plasma

Item {
    SunReactorClient { id: client }
    Component.onCompleted: { console.warn("LOADED " + client); Qt.callLater(Qt.quit) }
}
QML
qml=$(command -v qml6 || command -v qml || compgen -G '/usr/lib*/qt6/bin/qml' | head -n 1)
[[ -n "$qml" ]] || qml=$(compgen -G '/usr/lib/*/qt6/bin/qml' | head -n 1)
output=$(QT_QPA_PLATFORM=offscreen QT_FORCE_STDERR_LOGGING=1 QML_IMPORT_PATH="$(<"$XDG_CONFIG_HOME/sunreactor/plasma-qml-dir")" \
    timeout 60 "$qml" "$work/load.qml" 2>&1) || { printf '%s\n' "$output" >&2; exit 1; }
printf '%s\n' "$output"
[[ "$output" == *'LOADED SunReactorClient'* ]]
# shellcheck disable=SC1091
. /etc/os-release
printf 'PASS %s\n' "$PRETTY_NAME"
