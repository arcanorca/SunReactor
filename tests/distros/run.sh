#!/usr/bin/env bash
# Entry point for the distribution and desktop checks (rootless podman).
#   tests/distros/run.sh build                  release archives + prebuilt widget
#   tests/distros/run.sh install <distro>...    install.sh, hints, doctor, uninstall
#   tests/distros/run.sh desktop <name>...      sway labwc river hyprland kwin gnome x11 none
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
        for distro; do
            image=$(image_for "$distro")
            run --cap-add SYS_ADMIN -v "$out/release:/release:ro" "$image" sh /src/tests/distros/inside-install.sh \
                >"$out/logs/install-$distro.log" 2>&1 || true
            echo "$out/logs/install-$distro.log"
        done ;;
    desktop)
        podman image exists "localhost/$label/desktops" ||
            podman build -q --label "$label=1" -t "localhost/$label/desktops" -f "$here/Containerfile.desktops" "$here"
        mkdir -p "$out/bin"
        tar xzf "$out"/release/sunreactor-*-x86_64-gnu.tar.gz -C "$out/bin"
        for desktop; do desktop_run "$desktop"; done ;;
    clean)
        podman ps -aq --filter "label=$label=1" | xargs -r podman rm -f
        podman images -q --filter "label=$label=1" | xargs -r podman rmi ;;
    *) sed -n '2,8p' "$0" >&2; exit 2 ;;
esac
