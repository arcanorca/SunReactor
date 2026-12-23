#!/usr/bin/env bash
# Local rehearsal of the release workflow's build jobs (x86_64 only). Run by
# run.sh inside Ubuntu 22.04: build-release.sh <source-dir> <output-dir>
set -euo pipefail

src="$1" out="$2"
version=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' "$src/Cargo.toml")
export CARGO_TARGET_DIR="$out/target"
cd "$src"
: >"$out/ABI-METADATA"
for target in x86_64-unknown-linux-gnu x86_64-unknown-linux-musl; do
    (
        if [[ $target == *-musl ]]; then
            export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=musl-gcc CC_x86_64_unknown_linux_musl=musl-gcc \
                TARGET_CC=musl-gcc RUSTFLAGS='-C link-arg=-Wl,--no-dynamic-linker'
        fi
        cargo build --release --locked -j4 --target "$target"
    )
    "$src/scripts/release.sh" "$version" "$target" "$out/release" "$src"
    cat "$out/release/ABI-METADATA" >>"$out/ABI-METADATA"
    rm "$out/release/ABI-METADATA" "$out"/release/*.meta
done
