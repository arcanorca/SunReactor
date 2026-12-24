#!/bin/sh
# box.sh <workdir> <command...>: no network, no real HOME, /run, processes or udev rules.
G=$HOME/.cache/sunreactor/g2b
W=$1; shift
exec bwrap --unshare-all --die-with-parent --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib \
  --symlink usr/lib /lib64 --symlink usr/bin /sbin --ro-bind /etc /etc --proc /proc --dev /dev --tmpfs /tmp --tmpfs /run \
  --tmpfs /usr/lib/udev/rules.d --bind "$W" /w --ro-bind "$G/distros/target/x86_64-unknown-linux-gnu/release" /sr \
  --ro-bind "$G/distros/target/x86_64-unknown-linux-gnu/release" /nix/store/sr/bin --ro-bind /home/arcanorca/orca/workspaces/SunReactor/w8-distros /src \
  --ro-bind "$G/distros/release" /release --clearenv --setenv HOME /w/home --setenv PATH /w/bin:/usr/bin --setenv LANG C.UTF-8 --chdir /w "$@"
