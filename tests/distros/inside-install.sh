#!/bin/sh
# as_user commands expand in the user's shell: single quotes are meant.
# The check helpers are called through check(); hint lists are split on purpose.
# shellcheck disable=SC2016,SC2329,SC2086,SC2013
# Runs as root in a throwaway container: a clean user installs with install.sh
# (release download served from /release), starts the daemon, runs doctor, runs
# every fix command SunReactor printed, uninstalls, then updates from the last
# release (/previous) and uninstalls again. /src is the checkout.
# It judges results (files, processes, exit statuses), never the installer's
# wording, so it also holds for whatever replaces install.sh.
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
    arch) pacman -Syu --noconfirm --needed curl sudo diffutils >/dev/null ;;
    alpine) apk add -q bash curl doas alpine-conf ;;
    void) xbps-install -Syu xbps >/dev/null 2>&1; xbps-install -y bash curl tar gawk findutils sudo procps-ng diffutils kmod eudev >/dev/null ;;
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

# The release download, served from a local directory.
mkdir -p /opt/shim
cat >/opt/shim/curl <<'SHIM'
#!/bin/sh
out="" url=""
while [ $# -gt 0 ]; do
    case "$1" in -o) out="$2"; shift ;; http*) url="$1" ;; esac
    shift
done
case "$url" in
    *api.github.com*) printf '  "tag_name": "v%s",\n' "$SR_VERSION" ;; # installers before 0.15
    */releases/latest) printf 'https://github.com/arcanorca/SunReactor/releases/tag/v%s' "$SR_VERSION" ;;
    *) [ -f "$SR_RELEASE/${url##*/}" ] || exit 22; cp "$SR_RELEASE/${url##*/}" "$out" ;;
esac
SHIM
chmod 755 /opt/shim/curl

SR_VERSION=$(sed -n '/^version = /{s/^version = "\([^"]*\)"/\1/p;q;}' /src/Cargo.toml)
PREVIOUS_VERSION=$(cat /previous/version)
runtime=/run/user/$(id -u tester)
mkdir -p "$runtime" && chown tester "$runtime" && chmod 700 "$runtime"

# Runs a command as the clean user, with a login-like environment.
as_user() {
    su tester -c "export HOME=/home/tester USER=tester XDG_RUNTIME_DIR=$runtime PATH=\$PATH:/home/tester/.local/bin:/usr/sbin:/sbin; cd; $1"
}
# install.sh from a given path, downloading from a given release.
installer() {
    as_user "SR_VERSION=$3 SR_RELEASE=$2 PATH=/opt/shim:\$PATH bash -s -- $4 < $1"
}
plain() { sed 's/\x1b\[[0-9;]*[mAK]//g' "$1" | grep -v '^ *[|\\/_]' | grep .; }

failed=0
check() { # check <name> <command...>
    name=$1
    shift
    if "$@" >/tmp/check.log 2>&1; then
        echo "PASS $name"
    else
        echo "FAIL $name"
        sed 's/^/  | /' /tmp/check.log | head -8
        failed=1
    fi
}
mode_is() { [ "$(stat -c %a "$2" 2>&1)" = "$1" ] || { echo "$2: $(stat -c '%a' "$2" 2>&1), want $1"; return 1; }; }
daemon_pids() { pgrep -x sunreactord; }
# One daemon, running the binary that is installed now.
daemon_is_current() {
    sleep 2
    pid=$(daemon_pids) || { echo "no daemon"; return 1; }
    exe=$(as_user "readlink /proc/$pid/exe")
    [ "$exe" = /home/tester/.local/bin/sunreactord ] || { echo "pid $pid runs: $exe"; return 1; }
}
status_alive() { as_user 'sunreactorctl status' >/tmp/status.log 2>&1; grep -q 'daemon_alive: *true' /tmp/status.log || { cat /tmp/status.log; return 1; }; }
# Starts what the autostart entry names, as a session login would.
start_daemon() {
    exec_line=$(sed -n 's/^Exec=//p' /home/tester/.config/autostart/sunreactord.desktop)
    as_user "nohup $exec_line >\$HOME/daemon.log 2>&1 &"
    sleep 3
}
installed() {
    check "$1: sunreactord mode 755" mode_is 755 /home/tester/.local/bin/sunreactord
    check "$1: sunreactorctl mode 755" mode_is 755 /home/tester/.local/bin/sunreactorctl
    check "$1: autostart entry mode 644" mode_is 644 /home/tester/.config/autostart/sunreactord.desktop
    check "$1: autostart runs the installed daemon" grep -qx 'Exec=/home/tester/.local/bin/sunreactord' /home/tester/.config/autostart/sunreactord.desktop
}
# Nothing of SunReactor's is left: no file, no process. Empty standard
# directories and ddcutil's own cache are not SunReactor's.
removed() {
    rm -f /home/tester/daemon.log
    as_user 'find "$HOME" ! -type d | grep -v "/\.cache/ddcutil/" | sort' >/tmp/home-after
    left=$(diff /tmp/home-before /tmp/home-after | sed -n 's/^> //p')
    dirs=$(as_user 'find "$HOME" -name "*sunreactor*"')
    check "$1: no files left" test -z "$left$dirs"
    [ -z "$left$dirs" ] || printf '  | %s\n' $left $dirs
    sleep 1
    check "$1: no daemon left" sh -c '! pgrep -x sunreactord'
    pkill -x sunreactord
}

echo "== $PRETTY_NAME"
as_user 'find "$HOME" ! -type d | sort' >/tmp/home-before

echo "== install"
installer /src/install.sh /release "$SR_VERSION" "" >/tmp/install.log 2>&1
status=$?
plain /tmp/install.log
check "install: exit 0" test $status -eq 0
installed install
start_daemon
check "install: daemon runs" daemon_is_current
check "install: status reports a live daemon" status_alive

echo "== doctor without ddcutil"
as_user 'sunreactorctl doctor' >/tmp/doctor1.log 2>&1
status=$?
cat /tmp/doctor1.log
check "doctor: ran to a verdict" grep -q 'Overall Health' /tmp/doctor1.log

# Every command the installer and doctor printed, run exactly as printed. A
# container has no kernel modules to load and no udev to talk to.
# True when the failure is the container's: every program in the command exists,
# and what failed is modprobe without kernel modules or udevadm without a udevd.
container_limit() {
    grep -qE "not found$|: not found|No such package|unable to select|Unable to locate" /tmp/hint.log && return 1
    case "$hint" in
        *modprobe*) grep -q '/lib/modules\|Module .* not found\|modprobe: FATAL' /tmp/hint.log ;;
        *udevadm*) command -v udevadm >/dev/null || [ -x /sbin/udevadm ] ;;
        *setup-devd*) command -v udevadm >/dev/null || [ -x /sbin/udevadm ] ;;
        *) return 1 ;;
    esac
}
run_hints() {
    { sed 's/\x1b\[[0-9;]*m//g' "$1" | sed -n 's/^ *fix: //p; s/^    \([a-z].*\)/\1/p'; } | sort -u >/tmp/hints
    while IFS= read -r hint; do
        case "$hint" in
            sudo\ *|doas\ *|zypper\ *|apt\ *|dnf\ *|pacman\ *|apk\ *|xbps*|'{ '*)
                # zypper refuses to read an answer from a pipe.
                printf '%s\n' "$hint" | sed 's/zypper install/zypper -n install/' >/tmp/hint.sh
                # A person would answer the package manager's question.
                as_user 'yes | sh /tmp/hint.sh' >/tmp/hint.log 2>&1
                status=$?
                if [ $status -eq 0 ]; then
                    echo "PASS fix command: $hint"
                elif container_limit; then
                    echo "SKIP fix command (needs a real kernel or udev): $hint"
                else
                    echo "FAIL fix command (exit $status): $hint"
                    tail -4 /tmp/hint.log | sed 's/^/  | /'
                    failed=1
                fi ;;
            *) printf 'TEXT %s\n' "$hint" ;;
        esac
    done </tmp/hints
}
echo "== fix commands from install.sh and doctor"
cat /tmp/install.log /tmp/doctor1.log >/tmp/all.log
run_hints /tmp/all.log
check "ddcutil is installed by the printed commands" sh -c 'command -v ddcutil && ddcutil --version | head -1'
echo "NOTE $(as_user 'ddcutil --version 2>/dev/null' | head -1)"

echo "== doctor when DDC access is denied"
mkdir -p /opt/denied
printf '#!/bin/sh\ncat /src/tests/fixtures/ddcutil/v3_0_2_denied.txt\n' >/opt/denied/ddcutil
chmod 755 /opt/denied/ddcutil
as_user 'PATH=/opt/denied:$PATH sunreactorctl doctor' >/tmp/doctor2.log 2>&1
cat /tmp/doctor2.log
run_hints /tmp/doctor2.log
for rules in $(sed -n 's/.*tee \(\/etc\/udev\/rules\.d\/[^ ]*\).*/\1/p' /tmp/hints | sort -u); do
    check "the fix wrote $rules" test -s "$rules"
done

echo "== uninstall: install.sh --uninstall --purge"
as_user 'bash -s -- --uninstall --purge --quiet < /src/install.sh' >/tmp/uninstall.log 2>&1
check "install.sh --uninstall: exit 0" test $? -eq 0
removed "install.sh --uninstall"

echo "== a release from before setup existed"
installer /src/install.sh /previous "$PREVIOUS_VERSION" "" >/tmp/old.log 2>&1
check "old release: refused" test $? -eq 1
plain /tmp/old.log | tail -2
removed "old release refused"

echo "== update from v$PREVIOUS_VERSION, daemon running"
installer /previous/install.sh /previous "$PREVIOUS_VERSION" "" >/tmp/previous.log 2>&1
check "previous release: installs" test $? -eq 0
as_user 'mkdir -p $HOME/.config/sunreactor && { [ -f $HOME/.config/sunreactor/config.toml ] || sunreactorctl config init >/dev/null; } && echo "# kept across updates" >>$HOME/.config/sunreactor/config.toml'
start_daemon
installer /src/install.sh /release "$SR_VERSION" "" >/tmp/update.log 2>&1
status=$?
check "update: exit 0" test $status -eq 0
[ $status -eq 0 ] || plain /tmp/update.log | tail -8
installed update
mkdir -p /tmp/new && tar xzf /release/sunreactor-*-x86_64-"$(ldd --version 2>&1 | grep -qi musl && echo musl || echo gnu)".tar.gz -C /tmp/new
check "update: binary is the new one" cmp "$(find /tmp/new -name sunreactord -type f)" /home/tester/.local/bin/sunreactord
check "update: config kept" grep -qx '# kept across updates' /home/tester/.config/sunreactor/config.toml
check "update: the running daemon is the new one" daemon_is_current
check "update: status reports a live daemon" status_alive

echo "== uninstall: uninstall.sh --purge"
as_user 'bash -s -- --purge --quiet < /src/uninstall.sh' >/tmp/uninstall2.log 2>&1
check "uninstall.sh: exit 0" test $? -eq 0
removed "uninstall.sh"

echo "RESULT $([ $failed -eq 0 ] && echo pass || echo FAIL)"
exit $failed
