import os, tempfile
G = tempfile.mkdtemp(prefix="g2b-cases-")
print(G)
SRC = "/home/arcanorca/orca/workspaces/SunReactor/w8-distros/tests/fixtures/ddcutil/"
OK = """#!/bin/sh
case "$*" in *--version*) echo "ddcutil 2.2.1";; *detect*) printf 'Display 1\\n   I2C bus:          /dev/i2c-7\\n   DRM connector:    card1-DP-1\\n   Monitor:          AAA:Fake Left:SECRETSN123\\n';;
*capabilities*) echo '   Feature: 10 (Brightness)';; *getvcp*) echo 'VCP 10 C 40 100';; *) echo "$*" >>/w/unexpected;; esac
"""
def ddc(detect, rc=0):
    return f"#!/bin/sh\ncase \"$*\" in *--version*) echo ddcutil 2.2.1;; *detect*) cat <<'X'\n{detect}X\nexit {rc};; *) echo \"$*\" >>/w/unexpected; exit 1;; esac\n"
def w(path, text, mode=None):
    os.makedirs(os.path.dirname(path), exist_ok=True); open(path, "w").write(text)
    if mode is not None: os.chmod(path, mode)
def case(name, external=True, panel=False, node=0o600, ddcutil=OK, group=None, idg="u video", config=None):
    d = f"{G}/{name}"
    os.makedirs(d + "/sys/class/drm"); os.makedirs(d + "/sys/class/backlight"); os.makedirs(d + "/home"); os.makedirs(d + "/dev")
    if external:
        w(f"{d}/sys/class/drm/card1-DP-1/status", "connected\n"); os.makedirs(f"{d}/sys/class/drm/card1-DP-1/i2c-7")
    if panel:
        w(f"{d}/sys/class/drm/card1-eDP-1/status", "connected\n")
        b = f"{d}/sys/class/backlight/intel_backlight"
        for k, v in (("max_brightness", "1000"), ("actual_brightness", "700"), ("type", "raw"), ("brightness", "700")): w(f"{b}/{k}", v + "\n")
        os.chmod(f"{b}/brightness", 0o444)
    if node is not None:
        w(f"{d}/dev/i2c-7", "", node); os.makedirs(d + "/sys/class/i2c-dev/i2c-7")
    if ddcutil: w(d + "/bin/ddcutil", ddcutil, 0o755)
    w(d + "/bin/id", f"#!/bin/sh\necho '{idg}'\n", 0o755)
    for t in ("sh", "cat"): os.symlink("/usr/bin/" + t, f"{d}/bin/{t}")
    if group: w(d + "/etc/group", group)
    if config is not None: w(d + "/home/.config/sunreactor/config.toml", config)
NONE = "No displays found.\n"
case("1-no-ddcutil", ddcutil=None)
case("2-no-i2c-module", node=None, ddcutil=ddc(open(SRC + "v3_0_2_no_nodes.txt").read(), 1))
denied = "Device /dev/i2c-7 is not readable and writable.  Error = EACCES(13): Permission denied\nNo displays found.\n"
case("3-no-permission", node=0, ddcutil=ddc(denied))
case("4-group-not-relogged", node=0, ddcutil=ddc(denied), group="root:x:0:\ni2c:x:999:u\n")
case("5-ddc-off", ddcutil=ddc("Invalid display\n   I2C bus:  /dev/i2c-7\n   DRM connector:           card1-DP-1\n   EDID synopsis:\n      Mfg id:               AAA\n      Model:                Fake Left\n      Serial number:        SECRETSN123\n   DDC communication failed\n"))
case("6-only-dock", ddcutil=ddc(NONE))
case("7-panel-readonly", external=False, panel=True, node=None)
case("8-wrong-config", config='[location]\nlatitude = 41.01384x\ncity = "Gizlikent"\n')
case("8b-wrong-key", config='[location]\nlatitud = 41.01384\ncity = "Gizlikent"\nlatitude = 41.01384\nlongitude=28.94966\n[[monitors]]\nlogical_id="desk"\nbackend="ddc"\nserial="NOPE999"\n')
case("9-no-daemon", config='[location]\ncity="Gizlikent"\nlatitude = 41.01384\nlongitude=28.94966\ntimezone="Europe/Istanbul"\n[weather]\nenabled=true\napi_key="0123456789abcdef0123456789abcdef"\n[[monitors]]\nlogical_id="desk"\nbackend="ddc"\nserial="SECRETSN123"\n')
case("d6-random", ddcutil="#!/bin/sh\ncase \"$*\" in *detect*) /usr/bin/head -c 300000 /dev/urandom;; *) echo ddcutil 2.2.1;; esac\n")
