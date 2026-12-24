#!/bin/sh
# dbox.sh <casedir> <os-release-file>: doctor's world is <casedir>/{sys,dev,etc,bin,home}.
G=$HOME/.cache/sunreactor/g2b
W=$1; OSR=$2; shift 2
devs=""; for n in "$W"/dev/i2c-*; do [ -e "$n" ] && devs="$devs --bind $n /dev/${n##*/}"; done
grp=""; [ -f "$W/etc/group" ] && grp="--ro-bind $W/etc/group /etc/group"
exec bwrap --unshare-all --die-with-parent --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib \
  --symlink usr/lib /lib64 --symlink usr/bin /sbin --ro-bind /etc /etc --ro-bind "$OSR" /etc/os-release $grp --proc /proc --dev /dev $devs --tmpfs /tmp --tmpfs /run --dir /run/systemd/system --perms 0700 --dir /tmp/rt \
  --tmpfs /usr/lib/udev/rules.d --bind "$W" /w --ro-bind "$W/sys" /sys --ro-bind "$G/distros/target/x86_64-unknown-linux-gnu/release" /sr \
  --clearenv --setenv HOME /w/home --setenv PATH /w/bin --setenv LANG C.UTF-8 --setenv USER u --setenv XDG_RUNTIME_DIR /tmp/rt --chdir /w "$@"
