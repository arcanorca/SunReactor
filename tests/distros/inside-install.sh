#!/bin/sh
# as_user commands expand in the user's shell: single quotes are meant.
# shellcheck disable=SC2016
# Runs as root in a throwaway container: a clean user installs with install.sh
# (release download served from /release), starts the daemon, runs doctor, runs
# every fix command SunReactor printed, then uninstalls. /src is the checkout.
# POSIX sh: Alpine has no bash until it is installed here.
set -u
# shellcheck disable=SC1091
. /etc/os-release

# What the distribution's own base install already has, plus bash and curl from
# the README's one-liner.
case "$ID" in
    opensuse*) zypper -n -q install bash curl tar gzip gawk findutils shadow sudo procps util-linux diffutils kmod udev ;;
    fedora) dnf install -y -q curl tar gawk findutils shadow-utils sudo procps-ng util-linux diffutils kmod systemd-udev ;;
    debian|ubuntu|devuan) apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq curl sudo procps kmod udev >/dev/null ;;
    arch) pacman -Syu --noconfirm --needed curl sudo >/dev/null ;;
    alpine) apk add -q bash curl doas ;;
    void) xbps-install -Syu xbps >/dev/null 2>&1; xbps-install -y bash curl tar gawk findutils sudo procps-ng >/dev/null ;;
    *) echo "unsupported distribution: $ID"; exit 1 ;;
esac >/tmp/prereq.log 2>&1 || { cat /tmp/prereq.log; echo "FAIL prerequisites"; exit 1; }
# A container image may carry a stale package list; a real install does not.
case "$ID" in
    void) xbps-install -S >/dev/null 2>&1 ;;
esac

if command -v useradd >/dev/null; then useradd -m -s /bin/sh tester; else adduser -D tester; fi
if [ "$ID" = alpine ]; then
    mkdir -p /etc/doas.d
    echo 'permit nopass tester' >/etc/doas.d/tester.conf
else
    echo 'tester ALL=(ALL) NOPASSWD: ALL' >/etc/sudoers.d/tester
    chmod 440 /etc/sudoers.d/tester
fi

# SunReactor words its fixes differently inside a container. The commands to test
# are the ones a real machine gets.
# (SYS_ADMIN here reaches no further than the rootless container.)
mount -t tmpfs tmpfs /run
unset container

# The release download, served from the local build.
mkdir -p /opt/shim
cat >/opt/shim/curl <<'SHIM'
#!/bin/sh
out="" url=""
while [ $# -gt 0 ]; do
    case "$1" in -o) out="$2"; shift ;; http*) url="$1" ;; esac
    shift
done
case "$url" in
    */releases/latest) printf '  "tag_name": "v%s",\n' "$SR_VERSION" ;;
    *) [ -f "/release/${url##*/}" ] || exit 22; cp "/release/${url##*/}" "$out" ;;
esac
SHIM
chmod 755 /opt/shim/curl

SR_VERSION=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' /src/Cargo.toml)
runtime=/run/user/$(id -u tester)
mkdir -p "$runtime" && chown tester "$runtime" && chmod 700 "$runtime"

# Runs a command as the clean user, with a login-like environment.
as_user() {
    su tester -c "export HOME=/home/tester USER=tester XDG_RUNTIME_DIR=$runtime SR_VERSION=$SR_VERSION PATH=\$PATH:/home/tester/.local/bin:/usr/sbin:/sbin; cd; $1"
}

echo "== $PRETTY_NAME"
as_user 'find "$HOME" | sort' >/tmp/home-before
echo "== install"
as_user 'PATH=/opt/shim:$PATH bash -s < /src/install.sh' >/tmp/install.log 2>&1
echo "exit=$?"
sed 's/\x1b\[[0-9;]*m//g' /tmp/install.log | grep -v '^ *[|\\/_]' | grep .

echo "== daemon"
if [ -f /home/tester/.config/autostart/sunreactord.desktop ]; then
    exec_line=$(sed -n 's/^Exec=//p' /home/tester/.config/autostart/sunreactord.desktop)
    as_user "nohup $exec_line >\$HOME/daemon.log 2>&1 &"
    sleep 3
fi
as_user 'sunreactorctl status' 2>&1 | head -20
echo "== doctor without ddcutil"
as_user 'sunreactorctl doctor' 2>&1 | tee /tmp/doctor1.log

# Every command the installer and doctor printed, run exactly as printed.
run_hints() {
    { sed 's/\x1b\[[0-9;]*m//g' "$1" | sed -n 's/^ *fix: //p; s/^    \([a-z].*\)/\1/p'; } | sort -u >/tmp/hints
    while IFS= read -r hint; do
        case "$hint" in
            sudo\ *|doas\ *|zypper\ *|apt\ *|dnf\ *|pacman\ *|apk\ *|xbps*|'{ '*)
                printf 'HINT %s\n' "$hint"
                # zypper refuses to read an answer from a pipe.
                printf '%s\n' "$hint" | sed 's/zypper install/zypper -n install/' >/tmp/hint.sh
                # A person would answer the package manager's question.
                as_user 'yes | sh /tmp/hint.sh' >/tmp/hint.log 2>&1
                status=$?
                if [ $status -eq 0 ]; then echo "  ok"; else echo "  exit=$status"; tail -4 /tmp/hint.log | sed 's/^/  | /'; fi ;;
            *) printf 'TEXT %s\n' "$hint" ;;
        esac
    done </tmp/hints
}
echo "== hints from install.sh and doctor"
cat /tmp/install.log /tmp/doctor1.log >/tmp/all.log
run_hints /tmp/all.log
echo "== ddcutil after the hints: $(command -v ddcutil && ddcutil --version | head -1)"

echo "== doctor when DDC access is denied"
mkdir -p /opt/denied
printf '#!/bin/sh\ncat /src/tests/fixtures/ddcutil/v3_0_2_denied.txt\n' >/opt/denied/ddcutil
chmod 755 /opt/denied/ddcutil
as_user 'PATH=/opt/denied:$PATH sunreactorctl doctor' >/tmp/doctor2.log 2>&1
cat /tmp/doctor2.log
run_hints /tmp/doctor2.log

# Both removal paths, each from a running installation.
leftovers() {
    rm -f /home/tester/daemon.log
    as_user 'find "$HOME" | sort' >/tmp/home-after
    echo "left behind:"
    diff /tmp/home-before /tmp/home-after | sed -n 's/^> //p'
    echo "still running: $(pgrep -x sunreactord || echo none)"
}
echo "== uninstall: install.sh --uninstall --purge"
as_user 'bash -s -- --uninstall --purge --quiet < /src/install.sh' 2>&1 | sed 's/\x1b\[[0-9;]*[mAK]//g' | grep .
leftovers
pkill -x sunreactord
echo "== uninstall: uninstall.sh --purge"
as_user 'PATH=/opt/shim:$PATH bash -s -- --quiet < /src/install.sh' >/tmp/install2.log 2>&1
as_user 'nohup $HOME/.local/bin/sunreactord >$HOME/daemon.log 2>&1 &'
sleep 3
as_user 'bash -s -- --purge --quiet < /src/uninstall.sh' 2>&1 | sed 's/\x1b\[[0-9;]*[mAK]//g' | grep .
leftovers
