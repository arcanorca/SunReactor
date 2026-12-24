#!/usr/bin/env bash
set -euo pipefail

# Builds and packages SunReactor for Windows x64 with a statically linked C
# runtime (-C target-feature=+crt-static) so no Visual C++ Redistributable is
# needed. Works natively on Windows (Git Bash) with `cargo` and on Linux with
# `cargo xwin`.
#
# Usage: scripts/package-windows.sh [output-dir] [source-dir]

source_dir="${2:-$(cd "$(dirname "$0")/.." && pwd)}"
out_dir="${1:-$source_dir/target/windows-pkg}"
target="x86_64-pc-windows-msvc"
target_dir="${CARGO_TARGET_DIR:-$source_dir/target}"
pkg_dir="$out_dir/SunReactor-windows-x64"

if command -v cargo-xwin >/dev/null 2>&1 && [[ "$(uname -s)" != MINGW* && "$(uname -s)" != MSYS* && "$(uname -s)" != CYGWIN* ]]; then
    cargo_cmd=(cargo xwin)
else
    cargo_cmd=(cargo)
fi

crt_flag="-C target-feature=+crt-static"
if [[ -n "${RUSTFLAGS:-}" ]]; then
    export RUSTFLAGS="$RUSTFLAGS $crt_flag"
else
    export RUSTFLAGS="$crt_flag"
fi

"${cargo_cmd[@]}" build \
    --manifest-path "$source_dir/Cargo.toml" \
    --release \
    --locked \
    --target "$target" \
    -p sunreactor \
    -p sunreactor-tray \
    --bins

rm -rf "$pkg_dir"
mkdir -p "$pkg_dir"

release_dir="$target_dir/$target/release"
for exe in sunreactor-tray.exe sunreactord.exe sunreactorctl.exe; do
    install -m 755 "$release_dir/$exe" "$pkg_dir/$exe"
done

install -m 644 "$source_dir/LICENSE" "$pkg_dir/LICENSE"
install -m 644 "$source_dir/README-WINDOWS.txt" "$pkg_dir/README-WINDOWS.txt"

fonts_dir="$source_dir/plasma/org.sunreactor.plasma/package/contents/fonts"
install -m 644 "$fonts_dir/FONTS-LICENSES.txt" "$pkg_dir/FONTS-LICENSES.txt"
for lic in "$fonts_dir"/OFL-*.txt; do
    install -m 644 "$lic" "$pkg_dir/$(basename "$lic")"
done

# Inspect PE import tables directly (no dumpbin/objdump required) and fail if
# any binary depends on a dynamic Visual C++ runtime DLL.
python3 - "$pkg_dir" <<'PY'
import pathlib, re, struct, sys

def pe_imports(path: pathlib.Path) -> list[str]:
    data = path.read_bytes()
    if data[:2] != b"MZ":
        raise SystemExit(f"{path.name}: not a PE file")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe_off:pe_off + 4] != b"PE\0\0":
        raise SystemExit(f"{path.name}: invalid PE signature")
    num_sections, _, _, _, opt_size, _ = struct.unpack_from("<HIIIHH", data, pe_off + 6)
    opt_off = pe_off + 24
    magic = struct.unpack_from("<H", data, opt_off)[0]
    if magic != 0x20B:
        raise SystemExit(f"{path.name}: expected PE32+ (x64), got magic 0x{magic:x}")
    # Import directory RVA is data directory index 1 (offset 112 + 8 in PE32+).
    import_rva, import_size = struct.unpack_from("<II", data, opt_off + 120)
    if import_rva == 0 or import_size == 0:
        return []
    sec_off = opt_off + opt_size
    sections = []
    for i in range(num_sections):
        off = sec_off + i * 40
        vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", data, off + 8)
        sections.append((vaddr, max(vsize, rsize), rptr))
    def rva_to_off(rva: int) -> int:
        for vaddr, span, rptr in sections:
            if vaddr <= rva < vaddr + span:
                return rptr + (rva - vaddr)
        raise SystemExit(f"{path.name}: unmapped RVA 0x{rva:x}")
    dlls = []
    cur = rva_to_off(import_rva)
    while True:
        ilt, _, _, name_rva, iat = struct.unpack_from("<IIIII", data, cur)
        if ilt == 0 and name_rva == 0 and iat == 0:
            break
        n_off = rva_to_off(name_rva)
        end = data.index(b"\0", n_off)
        dlls.append(data[n_off:end].decode("ascii", errors="replace"))
        cur += 20
    return dlls

forbidden = re.compile(r"^(vcruntime|msvcp|concrt|vcomp)", re.IGNORECASE)
pkg = pathlib.Path(sys.argv[1])
failed = False
for exe in ["sunreactor-tray.exe", "sunreactord.exe", "sunreactorctl.exe"]:
    dlls = sorted(pe_imports(pkg / exe), key=str.lower)
    print(f"{exe} imports ({len(dlls)}): {', '.join(dlls)}")
    bad = [d for d in dlls if forbidden.match(d)]
    if bad:
        print(f"ERROR: {exe} imports dynamic CRT DLL(s): {', '.join(bad)}", file=sys.stderr)
        failed = True
if failed:
    raise SystemExit(1)
PY

printf 'Packaged %s\n' "$pkg_dir"
ls -lh "$pkg_dir"
