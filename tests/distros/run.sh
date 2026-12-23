#!/usr/bin/env bash
# Entry point for the distribution and desktop checks (rootless podman).
#   tests/distros/run.sh build                  release archives + prebuilt widget
#   tests/distros/run.sh install <distro>...    install, fix commands, update, uninstall
#   tests/distros/run.sh desktop <name>...      sway labwc river hyprland kwin gnome x11 none waybar
#   tests/distros/run.sh widget <arch|debian>...  the released widget in a real plasmashell
#   tests/distros/run.sh aur                    both AUR packages built from the checkout
#   tests/distros/run.sh clean                  remove containers and images made here
# Results go to $SR_DISTROS_OUT (default: build/distros).
# Containers see the checkout read-only and the output directory, nothing else.
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
src=$(cd -- "$here/../.." && pwd)
out=${SR_DISTROS_OUT:-$src/build/distros}
label=sunreactor-w8
mkdir -p "$out/logs" "$out/release"

image_for() {
    case "$1" in
        tumbleweed) echo registry.opensuse.org/opensuse/tumbleweed:latest ;;
        fedora) echo registry.fedoraproject.org/fedora:43 ;;
        debian) echo docker.io/library/debian:13 ;;
        ubuntu2404) echo docker.io/library/ubuntu:24.04 ;;
        ubuntu) echo docker.io/library/ubuntu:26.04 ;;
        arch) echo docker.io/library/archlinux:latest ;;
        alpine) echo docker.io/library/alpine:latest ;;
        void) echo ghcr.io/void-linux/void-glibc-full:latest ;;
        devuan) echo docker.io/devuan/devuan:latest ;;
        *) printf 'unknown distribution: %s\n' "$1" >&2; return 1 ;;
    esac
}

run() { podman run --rm --label "$label=1" -v "$src:/src:ro" "$@"; }

build() {
    podman build -q --label "$label=1" -t "localhost/$label/build" -f "$here/Containerfile.build" "$here"
    run -v "$out:/out" "localhost/$label/build" bash /src/tests/distros/build-release.sh /src /out
    local version
    version=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' "$src/Cargo.toml")
    run -e WIDGET_INSTALL_DEPS=1 -e CMAKE_BUILD_PARALLEL_LEVEL=4 -v "$out:/out" docker.io/library/debian:13 \
        bash -c "mkdir -p /out/widget && /src/scripts/build-widget.sh $version x86_64 /out/widget /src"
    # What the publish job assembles.
    cp "$out"/widget/*.tar.gz "$out/release/"
    cat "$out/widget/ABI-METADATA" "$out/ABI-METADATA" >"$out/release/ABI-METADATA"
    (cd "$out/release" && sha256sum ./*.tar.gz ABI-METADATA | sed 's| \./| |' >SHA256SUMS)
}

connector_evidence() {
    python3 -I - "$1/edid" "$2" <<'PY'
import sys
edid = bytearray(128)
edid[:8] = b"\x00" + b"\xff" * 6 + b"\x00"
edid[54:72] = b"\0\0\0\xff\0" + (sys.argv[2].encode() + b"\n").ljust(13)
edid[127] = -sum(edid[:127]) % 256
open(sys.argv[1], "wb").write(edid)
PY
    mkdir "$1/i2c-$3"
}

# The last published release, for the update check.
previous() {
    [[ -f $out/previous/version ]] && return
    local tag=${SR_PREVIOUS:-$(git -C "$src" tag --sort=-v:refname | head -1)} version file
    version=${tag#v}
    mkdir -p "$out/previous"
    for file in "sunreactor-$version-linux-x86_64-gnu.tar.gz" "sunreactor-$version-linux-x86_64-musl.tar.gz" \
        SHA256SUMS ABI-METADATA; do
        curl -fsSL -o "$out/previous/$file" "https://github.com/arcanorca/SunReactor/releases/download/$tag/$file"
    done
    git -C "$src" show "$tag:install.sh" >"$out/previous/install.sh"
    echo "$version" >"$out/previous/version"
}

# A headless desktop. The fake panel and connectors are mounted over the real
# sysfs classes, so nothing in the container can reach a real display.
desktop_run() {
    local fake="$out/fake/$1" connector
    rm -rf "$fake"
    mkdir -p "$fake/drm" "$fake/backlight/intel_backlight"
    for connector in card1-DP-1 card1-DP-3; do
        mkdir "$fake/drm/$connector"
        echo connected >"$fake/drm/$connector/status"
    done
    # What the kernel shows for a monitor: without an EDID that names it and its
    # bus, the daemon's quick probe leaves a DDC monitor unread.
    connector_evidence "$fake/drm/card1-DP-1" SN1 7
    connector_evidence "$fake/drm/card1-DP-3" SN2 9
    echo 700 >"$fake/backlight/intel_backlight/brightness"
    echo 700 >"$fake/backlight/intel_backlight/actual_brightness"
    echo 1000 >"$fake/backlight/intel_backlight/max_brightness"
    echo raw >"$fake/backlight/intel_backlight/type"
    # Hyprland's headless backend still wants a render node; it cannot modeset.
    local gpu=()
    [[ $1 != hyprland ]] || gpu=(--device /dev/dri/renderD128)
    timeout 600 podman run --rm --label "$label=1" --name "$label-desktop-$1" --userns=keep-id:uid=1000,gid=1000 \
        --cap-add SYS_NICE "${gpu[@]}" \
        --user 1000:1000 -v "$src:/src:ro" -v "$out/bin:/sr:ro" \
        -v "$fake/drm:/sys/class/drm" -v "$fake/backlight:/sys/class/backlight" -v "$fake:/out" \
        "localhost/$label/desktops" bash -c \
        "dbus-run-session -- /usr/bin/python3 /src/tests/distros/desktop/driver.py $1; status=\$?
         cp -r /tmp/scenario/out /out/; cp /tmp/scenario/ddc/writes /out/out/; exit \$status" \
        >"$out/logs/desktop-$1.log" 2>&1 || true
    echo "$out/logs/desktop-$1.log"
}

cmd=${1:-}
shift || true
case "$cmd" in
    build) build ;;
    install)
        previous
        status=0
        for distro; do
            image=$(image_for "$distro")
            run --cap-add SYS_ADMIN -v "$out/release:/release:ro" -v "$out/previous:/previous:ro" "$image" \
                sh /src/tests/distros/inside-install.sh >"$out/logs/install-$distro.log" 2>&1 || status=1
            echo "$distro $(tail -1 "$out/logs/install-$distro.log") $out/logs/install-$distro.log"
        done
        exit $status ;;
    desktop)
        podman image exists "localhost/$label/desktops" ||
            podman build -q --label "$label=1" -t "localhost/$label/desktops" -f "$here/Containerfile.desktops" "$here"
        mkdir -p "$out/bin"
        tar xzf "$out"/release/sunreactor-*-x86_64-gnu.tar.gz -C "$out/bin"
        for desktop; do desktop_run "$desktop"; done ;;
    widget)
        [[ -d $out/harness-qml ]] ||
            run -v "$out:/out" docker.io/library/debian:13 bash /src/tests/distros/build-harness.sh
        for plasma; do
            case "$plasma" in
                arch) name=desktops ;;
                debian) name="plasma-debian" ;;
                *) printf 'unknown Plasma image: %s\n' "$plasma" >&2; exit 2 ;;
            esac
            podman image exists "localhost/$label/$name" ||
                podman build -q --label "$label=1" -t "localhost/$label/$name" -f "$here/Containerfile.$name" "$here"
            rm -rf "${out:?}/widget-$plasma" && mkdir -p "$out/widget-$plasma"
            # KWin needs GL to take a picture; a render node cannot modeset.
            timeout "${SR_TIMEOUT:-900}" podman run --rm --label "$label=1" --name "$label-widget-$plasma" --userns=keep-id:uid=1000,gid=1000 --user 1000:1000 \
                --cap-add SYS_NICE --device /dev/dri/renderD128 -e HOME=/tmp -e SR_THEMES -e SR_SCHEMES -e SR_PLUGINS -e SR_PAGES -v "$src:/src:ro" -v "$out/release:/release:ro" \
                -v "$out/harness-qml:/harness-qml:ro" -v "$out/widget-$plasma:/out" "localhost/$label/$name" bash /src/tests/distros/inside-widget.sh \
                >"$out/logs/widget-$plasma.log" 2>&1 || true
            echo "$out/logs/widget-$plasma.log"
        done ;;
    aur)
        run -v "$out/logs:/out" "localhost/$label/desktops" bash /src/tests/distros/inside-aur.sh \
            >"$out/logs/aur.log" 2>&1 || true
        tail -1 "$out/logs/aur.log" ;;
    clean)
        podman ps -aq --filter "label=$label=1" | xargs -r podman rm -f
        podman images -q --filter "label=$label=1" | xargs -r podman rmi ;;
    *) sed -n '2,10p' "$0" >&2; exit 2 ;;
esac
