use std::path::Path;
use tz::TimeZone;

pub(crate) fn resolve_timezone(timezone_name: &str) -> Option<TimeZone> {
    let timezone_name = timezone_name.trim();

    from_system_zoneinfo(timezone_name)
        .or_else(|| from_embedded_iana(timezone_name))
        .or_else(|| TimeZone::from_posix_tz(timezone_name).ok())
}

fn from_system_zoneinfo(timezone_name: &str) -> Option<TimeZone> {
    let path = Path::new("/usr/share/zoneinfo").join(timezone_name);
    std::fs::read(path)
        .ok()
        .and_then(|data| TimeZone::from_tz_data(&data).ok())
}

fn from_embedded_iana(timezone_name: &str) -> Option<TimeZone> {
    tzdb::raw_tz_by_name(timezone_name).and_then(|data| TimeZone::from_tz_data(data).ok())
}

/// The IANA name of the system timezone: the `/etc/localtime` link target, or
/// `/etc/timezone` where it is a plain copy.
pub(crate) fn system_timezone_name(localtime: &Path, timezone_file: &Path) -> Option<String> {
    let linked = std::fs::read_link(localtime).ok().and_then(|target| {
        let target = target.to_str()?;
        let (_, name) = target.split_once("zoneinfo/")?;
        Some(
            name.trim_start_matches("posix/")
                .trim_start_matches("right/")
                .to_owned(),
        )
    });
    linked
        .or_else(|| {
            let name = std::fs::read_to_string(timezone_file).ok()?;
            Some(name.trim().to_owned())
        })
        .filter(|name| !name.is_empty())
}

/// The coordinates the tz database lists for a zone's principal place, from
/// `zone1970.tab` (or the older `zone.tab`). No network involved.
pub(crate) fn zone_coordinates(zoneinfo: &Path, zone: &str) -> Option<(f64, f64)> {
    ["zone1970.tab", "zone.tab"].iter().find_map(|table| {
        let text = std::fs::read_to_string(zoneinfo.join(table)).ok()?;
        text.lines()
            .filter(|line| !line.starts_with('#'))
            .find_map(|line| {
                let mut fields = line.split('\t');
                let (_, coordinates, name) = (fields.next()?, fields.next()?, fields.next()?);
                (name == zone).then(|| parse_iso6709(coordinates))?
            })
    })
}

/// `+DDMM+DDDMM` or `+DDMMSS+DDDMMSS` to decimal degrees.
fn parse_iso6709(value: &str) -> Option<(f64, f64)> {
    let split = value.get(1..)?.find(['+', '-'])? + 1;
    let angle = |text: &str, degree_digits: usize| {
        let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
        let digits = text.get(1..)?;
        let part = |range: std::ops::Range<usize>| digits.get(range)?.parse::<f64>().ok();
        let degrees = part(0..degree_digits)?;
        let minutes = part(degree_digits..degree_digits + 2)?;
        let seconds = part(degree_digits + 2..degree_digits + 4).unwrap_or(0.0);
        Some(sign * (degrees + minutes / 60.0 + seconds / 3600.0))
    };
    Some((angle(&value[..split], 2)?, angle(&value[split..], 3)?))
}

#[cfg(test)]
mod tests {
    use super::from_embedded_iana;
    #[cfg(unix)]
    use super::{system_timezone_name, zone_coordinates};

    #[cfg(unix)]
    #[test]
    fn coordinates_come_from_the_linked_zone() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("zone1970.tab"),
            "# comment\nTR\t+4101+02858\tEurope/Istanbul\nUS\t+404251-0740023\tAmerica/New_York\teast\n",
        )
        .expect("table");
        let localtime = dir.path().join("localtime");
        std::os::unix::fs::symlink("../usr/share/zoneinfo/Europe/Istanbul", &localtime)
            .expect("link");

        let zone = system_timezone_name(&localtime, &dir.path().join("none")).expect("zone");
        assert_eq!(zone, "Europe/Istanbul");
        let (latitude, longitude) = zone_coordinates(dir.path(), &zone).expect("coordinates");
        assert!((latitude - 41.0167).abs() < 0.001 && (longitude - 28.9667).abs() < 0.001);
        let (latitude, longitude) =
            zone_coordinates(dir.path(), "America/New_York").expect("seconds form");
        assert!((latitude - 40.714).abs() < 0.001 && (longitude + 74.006).abs() < 0.001);
        assert_eq!(zone_coordinates(dir.path(), "UTC"), None);
    }

    #[test]
    fn embedded_database_resolves_iana_zone_without_os_zoneinfo() {
        let timezone = from_embedded_iana("Europe/Istanbul")
            .expect("embedded timezone database should contain Europe/Istanbul");
        let local_time = timezone
            .find_local_time_type(1_700_000_000)
            .expect("timezone should resolve the test timestamp");

        assert_eq!(local_time.ut_offset(), 10_800);
    }
}
