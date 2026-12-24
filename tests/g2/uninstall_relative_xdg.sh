#!/bin/sh
# G2 I1: `uninstall.sh --purge` follows a relative XDG_DATA_HOME. Run from the
# repository root; works in a temporary HOME with no systemd and leaves it behind.
script=$PWD/uninstall.sh
top=$(mktemp -d)
mkdir -p "$top/rel/sunreactor-backups" "$top/home"
echo x >"$top/rel/sunreactor-backups/keep"
cd "$top" || exit 1
bwrap --ro-bind / / --bind "$top" "$top" --dev /dev --proc /proc --unshare-pid --unshare-net --tmpfs /run \
    env -i PATH=/usr/bin:/bin HOME="$top/home" XDG_DATA_HOME=rel sh "$script" --purge
if [ -f "$top/rel/sunreactor-backups/keep" ]; then echo "kept"; else echo "DELETED under the working directory"; fi
