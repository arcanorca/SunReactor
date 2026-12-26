#!/usr/bin/env bash
# Runs as root in a clean Arch container: both AUR PKGBUILDs built by makepkg
# sed scripts write PKGBUILD text: single quotes are meant.
# shellcheck disable=SC2016,SC2012
# from this checkout (standing in for the tag and the git remote, which only a
# publish provides), installed, run and removed.
set -euo pipefail

pacman -Syu --noconfirm --needed base-devel git namcap cargo cmake extra-cmake-modules \
    qt6-base qt6-declarative ki18n libplasma kirigami kcmutils >/dev/null
useradd -m builder
version=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' /src/Cargo.toml)

copy=/tmp/SunReactor-$version
mkdir "$copy"
tar -C /src --exclude=./target --exclude=./build --exclude=./.git --exclude='./plasma/*/build' -cf - . |
    tar -C "$copy" -xf -
tar -C /tmp -czf /tmp/release.tar.gz "SunReactor-$version"
cp -R "$copy" /tmp/repo
git -C /tmp/repo init -q
git -C /tmp/repo add -A
git -C /tmp/repo -c user.name=rehearsal -c user.email=rehearsal@invalid commit -qm rehearsal
git -C /tmp/repo tag "v$version"

for name in sunreactor sunreactor-git; do
    echo "== $name"
    work=/home/builder/$name
    cp -R "/src/packaging/aur/$name" "$work"
    if [[ $name == sunreactor ]]; then
        sed -i 's|^source=.*|source=("$pkgbase-$pkgver.tar.gz::file:///tmp/release.tar.gz")|' "$work/PKGBUILD"
    else
        sed -i 's|^source=.*|source=("$pkgbase::git+file:///tmp/repo")|' "$work/PKGBUILD"
    fi
    chown -R builder /home/builder
    chown -R builder /tmp/repo
    su builder -c "cd $work && CARGO_BUILD_JOBS=4 CMAKE_BUILD_PARALLEL_LEVEL=4 makepkg --noconfirm" >"/out/aur-$name.log" 2>&1 ||
        { tail -30 "/out/aur-$name.log"; echo "RESULT FAIL makepkg $name"; exit 1; }
    grep -E '^test result:' "/out/aur-$name.log" | awk '{p += $4; f += $6} END {print "cargo test in check(): " p " passed, " f " failed"}'
    ls "$work"/*.pkg.tar.zst | sed 's|.*/|built |'
    namcap "$work"/*.pkg.tar.zst | grep -E ' E: ' || echo "namcap: no errors"
    pacman -U --noconfirm "$work"/*.pkg.tar.zst >/dev/null
    sunreactorctl --version
    sunreactord --version
    grep -E '^ExecStart' /usr/lib/systemd/user/sunreactord.service
    ls /usr/lib/qt6/qml/org/sunreactor/plasma/*.so
    # The per-user part of a packaged installation, beside an older per-user one.
    (
        cd /home/builder
        as_builder() { su builder -c "HOME=/home/builder $1"; }
        find . ! -type d | sort >/tmp/home-before
        as_builder "sunreactorctl setup --no-plasma --quiet"
        grep -qx 'Exec=/usr/bin/sunreactord' .config/autostart/sunreactord.desktop
        [[ ! -e .local/bin ]]
        as_builder "mkdir -p .local/bin && cp /usr/bin/sunreactord .local/bin/"
        ! as_builder "sunreactorctl setup --no-plasma" >/tmp/shadow.log 2>&1
        grep -q 'setup --remove' /tmp/shadow.log
        as_builder "sunreactorctl setup --remove --purge --quiet"
        find . ! -type d | sort | diff /tmp/home-before -
    ) || { cat /tmp/shadow.log; echo "RESULT FAIL per-user setup of $name"; exit 1; }
    echo "per-user setup: autostart, shadowing refused, removal leaves nothing"
    mapfile -t installed < <(pacman -Qq | grep sunreactor)
    pacman -Qlq "${installed[@]}" | grep -v '/$' >/tmp/files
    pacman -R --noconfirm "${installed[@]}" >/dev/null
    left=$(while read -r file; do [[ ! -e $file ]] || echo "$file"; done </tmp/files)
    [[ -z $left ]] || { echo "$left"; echo "RESULT FAIL files left by $name"; exit 1; }
    echo "installed $(wc -l </tmp/files) files, none left after removal"
done
echo "RESULT pass"
