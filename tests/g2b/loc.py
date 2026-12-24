"""What `doctor --report` gives away about made-up places. No deletes: a new folder per run."""
import datetime as dt
import math
import os
import re
import subprocess
import tempfile

SCRATCH = tempfile.gettempdir()
G = os.path.expanduser("~/.cache/sunreactor/g2b")
PLACES = [("north", 52.3712, 4.8913), ("south", -33.8651, 151.2093), ("tropic", 10.4806, -66.9036),
          ("high", 64.1466, -21.9426), ("mid", 35.6895, 139.6917)]
INNER = """export PATH=/w/bin
/sr/sunreactord >/w/d.log 2>&1 &
pid=$!
/usr/bin/sleep 3
/sr/sunreactorctl doctor --report >/w/report.md 2>/w/err
kill $pid
"""


def report_for(lat, lon):
    case = tempfile.mkdtemp(prefix="loc-", dir=SCRATCH)
    for d in ("sys/class/drm", "sys/class/backlight", "home/.config/sunreactor", "bin", "dev"):
        os.makedirs(f"{case}/{d}")
    for tool in ("sh", "cat", "env"):
        os.symlink(f"/usr/bin/{tool}", f"{case}/bin/{tool}")
    with open(f"{case}/inner.sh", "w") as f:
        f.write(INNER)
    with open(f"{case}/home/.config/sunreactor/config.toml", "w") as f:
        f.write(f'[location]\nlatitude = {lat}\nlongitude = {lon}\ntimezone = "UTC"\n')
    subprocess.run([f"{G}/probe/dbox.sh", case, f"{G}/os/arch", "sh", "/w/inner.sh"], timeout=40)
    with open(f"{case}/report.md") as f:
        return f.read()


def sun(day):
    """NOAA: equation of time (minutes) and declination (radians)."""
    g = 2 * math.pi / 365 * (day.timetuple().tm_yday - 1 + (day.hour - 12) / 24)
    eot = 229.18 * (0.000075 + 0.001868 * math.cos(g) - 0.032077 * math.sin(g)
                    - 0.014615 * math.cos(2 * g) - 0.040849 * math.sin(2 * g))
    dec = (0.006918 - 0.399912 * math.cos(g) + 0.070257 * math.sin(g) - 0.006758 * math.cos(2 * g)
           + 0.000907 * math.sin(2 * g) - 0.002697 * math.cos(3 * g) + 0.00148 * math.sin(3 * g))
    return eot, dec


def solve(rise, sett):
    # The pair may belong to neighbouring UTC days; fold the day length into one day.
    length = (sett - rise) % 86400
    noon = dt.datetime.fromtimestamp(rise + length / 2, dt.timezone.utc)
    eot, dec = sun(noon)
    minutes = noon.hour * 60 + noon.minute + noon.second / 60
    lon = ((720 - minutes - eot) / 4 + 180) % 360 - 180
    h = math.radians(length / 2 / 240)
    z = math.cos(math.radians(90.833))

    def err(lat):
        p = math.radians(lat)
        return abs(math.sin(p) * math.sin(dec) + math.cos(p) * math.cos(dec) * math.cos(h) - z)

    return min((x / 100 for x in range(-7000, 7001)), key=err), lon


def km(a, b):
    (p1, l1), (p2, l2) = [(math.radians(x), math.radians(y)) for x, y in (a, b)]
    c = math.sin(p1) * math.sin(p2) + math.cos(p1) * math.cos(p2) * math.cos(l1 - l2)
    return 6371 * math.acos(min(1, c))


def model_times(lat, lon, date):
    noon = dt.datetime.combine(date, dt.time(12), dt.timezone.utc)
    eot, dec = sun(noon)
    mid = noon.replace(hour=0).timestamp() + (720 - eot - 4 * lon) * 60
    p = math.radians(lat)
    cosh = (math.cos(math.radians(90.833)) - math.sin(p) * math.sin(dec)) / (math.cos(p) * math.cos(dec))
    half = math.degrees(math.acos(cosh)) * 240
    return mid - half, mid + half


for name, lat, lon in PLACES:
    text = report_for(lat, lon)
    found = [re.search(rf'"{k}_epoch_s": (\d+)', text) for k in ("sunrise", "sunset")]
    if not all(found):
        print(name, "no sunrise/sunset in the report")
        continue
    rise, sett = (int(m[1]) for m in found)
    shown = [re.search(rf"^{k} = (\S+)", text, re.M)[1] for k in ("latitude", "longitude")]
    line = [f"{name}: made up {lat},{lon}; report config shows {shown[0]},{shown[1]} "
            f"({km((lat, lon), (float(shown[0]), float(shown[1]))):.0f} km off)"]
    for label, step in (("seconds", 1), ("minutes", 60)):
        guess = solve(round(rise / step) * step, round(sett / step) * step)
        line.append(f"from {label}: {guess[0]:.2f},{guess[1]:.2f} = {km((lat, lon), guess):.0f} km")
    print(" | ".join(line))
    print("   day_curve in report:", "day_curve" in text, "| utc offset/city id:",
          bool(re.search("city_id|utc_offset", text)), "| solar_elevation:", '"solar_elevation"' in text)

print("-- other dates, same solver on modelled times rounded to the minute (worst of the five places, km)")
for date in (dt.date(2027, 1, 15), dt.date(2027, 3, 20), dt.date(2027, 5, 1), dt.date(2027, 6, 21), dt.date(2027, 9, 23)):
    errors = []
    for _, lat, lon in PLACES:
        rise, sett = model_times(lat, lon, date)
        errors.append(km((lat, lon), solve(round(rise / 60) * 60, round(sett / 60) * 60)))
    print(date, " ".join(f"{e:.0f}" for e in errors))
