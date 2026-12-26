#!/usr/bin/env bash
# Builds the prebuilt Plasma widget archive. Run it inside the oldest supported
# Qt distribution (Debian 13): the plugin then loads on every newer Qt 6.
#   podman run --rm -e WIDGET_INSTALL_DEPS=1 -v "$PWD:/src:ro" -v <out>:/out \
#       docker.io/library/debian:13 /src/scripts/build-widget.sh <version> <arch> /out /src
set -euo pipefail

[[ $# -eq 4 ]] || { printf 'usage: %s <version> <arch> <output-dir> <source-dir>\n' "$0" >&2; exit 2; }
version="$1" arch="$2" out_dir="$3" source_dir="$4"

case "$arch" in
    x86_64|aarch64) ;;
    *) printf 'unsupported architecture: %s\n' "$arch" >&2; exit 2 ;;
esac
[[ "$(uname -m)" == "$arch" ]] || { printf 'build host is %s, not %s\n' "$(uname -m)" "$arch" >&2; exit 1; }
cargo_version=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' "$source_dir/Cargo.toml")
[[ "$version" == "$cargo_version" ]] || {
    printf 'release version %s does not match Cargo.toml version %s\n' "$version" "$cargo_version" >&2
    exit 1
}

if [[ "${WIDGET_INSTALL_DEPS:-0}" == 1 ]]; then
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
        binutils cmake extra-cmake-modules g++ gettext make qt6-base-dev qt6-declarative-dev libkf6i18n-dev >/dev/null
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
plasma="$source_dir/plasma/org.sunreactor.plasma"
cmake -S "$plasma" -B "$work/build" -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF \
    -DCMAKE_INSTALL_PREFIX=/usr -DKDE_INSTALL_QMLDIR=qml \
    -DSUNREACTOR_LOCALE_DIR="$work/locale" >&2
cmake --build "$work/build" -j"${CMAKE_BUILD_PARALLEL_LEVEL:-$(nproc)}" --target sunreactorplugin sunreactorpluginplugin >&2
DESTDIR="$work/stage" cmake --install "$work/build" >&2

package="$work/package-root"
mkdir -p "$package/qml/org/sunreactor/plasma" "$package/package"
cp "$work/stage/usr/qml/org/sunreactor/plasma/"* "$package/qml/org/sunreactor/plasma/"
cp -R "$plasma/package/metadata.json" "$plasma/package/contents" "$package/package/"
# The source is mounted read-only: the translations were built beside it.
[[ ! -d "$work/locale" ]] || cp -R "$work/locale" "$package/package/contents/"
"$source_dir/scripts/check-widget-locales.sh" "$package/package/contents"

# A private Qt symbol would tie the binary to one exact Qt build.
: >"$work/versions"
for library in "$package"/qml/org/sunreactor/plasma/*.so; do
    strip --strip-unneeded "$library"
    info=$(readelf -W --version-info "$library")
    if [[ "$info" == *PRIVATE_API* ]]; then
        printf '%s needs private Qt symbols\n' "${library##*/}" >&2
        exit 1
    fi
    grep -oE '(GLIBC|GLIBCXX|Qt)_[0-9][0-9.]*' <<<"$info" >>"$work/versions"
done
floor() { sed -n "s/^$1_//p" "$work/versions" | sort -Vu | tail -n 1; }
glibc=$(floor GLIBC)
# Qt refuses plugins built against a newer minor version than the running one.
core=$(find /usr/lib /usr/lib64 -name 'libQt6Core.so.6.*' -print -quit)
version_suffix=${core##*.so.}
qt=${version_suffix%.*}
[[ -n "$glibc" && "$qt" == 6.* ]] || { printf 'could not read the GLIBC/Qt floor\n' >&2; exit 1; }

archive="sunreactor-widget-${version}-linux-${arch}.tar.gz"
mkdir -p "$out_dir"
tar --sort=name --mtime='UTC 1970-01-01' --owner=0 --group=0 --numeric-owner --mode='u+rw,go=rX' \
    --format=gnu -czf "$out_dir/$archive" -C "$package" package qml
printf '%s %s %s\n' "$archive" "$glibc" "$qt" >"$out_dir/ABI-METADATA"
printf 'artifact=%s qt>=%s glibc>=%s glibcxx>=%s\n' "$archive" "$qt" "$glibc" "$(floor GLIBCXX)" >&2
printf '%s\n' "$out_dir/$archive"
