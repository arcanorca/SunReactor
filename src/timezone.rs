use std::path::Path;
use tz::timezone::TransitionRule;
use tz::{LocalTimeType, TimeZone};

include!(concat!(env!("OUT_DIR"), "/iana_zone_coords.rs"));

/// Maps a Windows time zone key name (`TimeZoneKeyName` in
/// `HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation`) to its primary
/// CLDR `territory="001"` IANA time zone name.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
#[allow(clippy::too_many_lines)]
pub(crate) fn windows_zone_to_iana(windows_name: &str) -> Option<&'static str> {
    let key = windows_name.trim().trim_end_matches('\0');
    match key {
        "Dateline Standard Time" => Some("Etc/GMT+12"),
        "UTC-11" => Some("Etc/GMT+11"),
        "Aleutian Standard Time" => Some("America/Adak"),
        "Hawaiian Standard Time" => Some("Pacific/Honolulu"),
        "Marquesas Standard Time" => Some("Pacific/Marquesas"),
        "Alaskan Standard Time" => Some("America/Anchorage"),
        "UTC-09" => Some("Etc/GMT+9"),
        "Pacific Standard Time (Mexico)" => Some("America/Tijuana"),
        "UTC-08" => Some("Etc/GMT+8"),
        "Pacific Standard Time" => Some("America/Los_Angeles"),
        "US Mountain Standard Time" => Some("America/Phoenix"),
        "Mountain Standard Time (Mexico)" => Some("America/Mazatlan"),
        "Mountain Standard Time" => Some("America/Denver"),
        "Yukon Standard Time" => Some("America/Whitehorse"),
        "Central America Standard Time" => Some("America/Guatemala"),
        "Central Standard Time" => Some("America/Chicago"),
        "Easter Island Standard Time" => Some("Pacific/Easter"),
        "Central Standard Time (Mexico)" => Some("America/Mexico_City"),
        "Canada Central Standard Time" => Some("America/Regina"),
        "SA Pacific Standard Time" => Some("America/Bogota"),
        "Eastern Standard Time (Mexico)" => Some("America/Cancun"),
        "Eastern Standard Time" => Some("America/New_York"),
        "Haiti Standard Time" => Some("America/Port-au-Prince"),
        "Cuba Standard Time" => Some("America/Havana"),
        "US Eastern Standard Time" => Some("America/Indianapolis"),
        "Turks And Caicos Standard Time" => Some("America/Grand_Turk"),
        "Paraguay Standard Time" => Some("America/Asuncion"),
        "Atlantic Standard Time" => Some("America/Halifax"),
        "Venezuela Standard Time" => Some("America/Caracas"),
        "Central Brazilian Standard Time" => Some("America/Cuiaba"),
        "SA Western Standard Time" => Some("America/La_Paz"),
        "Pacific SA Standard Time" => Some("America/Santiago"),
        "Newfoundland Standard Time" => Some("America/St_Johns"),
        "Tocantins Standard Time" => Some("America/Araguaina"),
        "E. South America Standard Time" => Some("America/Sao_Paulo"),
        "SA Eastern Standard Time" => Some("America/Cayenne"),
        "Argentina Standard Time" => Some("America/Buenos_Aires"),
        "Greenland Standard Time" => Some("America/Godthab"),
        "Montevideo Standard Time" => Some("America/Montevideo"),
        "Magallanes Standard Time" => Some("America/Punta_Arenas"),
        "Saint Pierre Standard Time" => Some("America/Miquelon"),
        "Bahia Standard Time" => Some("America/Bahia"),
        "UTC-02" => Some("Etc/GMT+2"),
        "Azores Standard Time" => Some("Atlantic/Azores"),
        "Cape Verde Standard Time" => Some("Atlantic/Cape_Verde"),
        "UTC" => Some("UTC"),
        "GMT Standard Time" => Some("Europe/London"),
        "Greenwich Standard Time" => Some("Atlantic/Reykjavik"),
        "Sao Tome Standard Time" => Some("Africa/Sao_Tome"),
        "Morocco Standard Time" => Some("Africa/Casablanca"),
        "W. Europe Standard Time" => Some("Europe/Berlin"),
        "Central Europe Standard Time" => Some("Europe/Budapest"),
        "Romance Standard Time" => Some("Europe/Paris"),
        "Central European Standard Time" => Some("Europe/Warsaw"),
        "W. Central Africa Standard Time" => Some("Africa/Lagos"),
        "Jordan Standard Time" => Some("Asia/Amman"),
        "GTB Standard Time" => Some("Europe/Bucharest"),
        "Middle East Standard Time" => Some("Asia/Beirut"),
        "Egypt Standard Time" => Some("Africa/Cairo"),
        "E. Europe Standard Time" => Some("Europe/Chisinau"),
        "Syria Standard Time" => Some("Asia/Damascus"),
        "West Bank Standard Time" => Some("Asia/Hebron"),
        "South Africa Standard Time" => Some("Africa/Johannesburg"),
        "FLE Standard Time" => Some("Europe/Kiev"),
        "Israel Standard Time" => Some("Asia/Jerusalem"),
        "South Sudan Standard Time" => Some("Africa/Juba"),
        "Kaliningrad Standard Time" => Some("Europe/Kaliningrad"),
        "Sudan Standard Time" => Some("Africa/Khartoum"),
        "Libya Standard Time" => Some("Africa/Tripoli"),
        "Namibia Standard Time" => Some("Africa/Windhoek"),
        "Arabic Standard Time" => Some("Asia/Baghdad"),
        "Turkey Standard Time" => Some("Europe/Istanbul"),
        "Arab Standard Time" => Some("Asia/Riyadh"),
        "Belarus Standard Time" => Some("Europe/Minsk"),
        "Russian Standard Time" => Some("Europe/Moscow"),
        "E. Africa Standard Time" => Some("Africa/Nairobi"),
        "Iran Standard Time" => Some("Asia/Tehran"),
        "Arabian Standard Time" => Some("Asia/Dubai"),
        "Astrakhan Standard Time" => Some("Europe/Astrakhan"),
        "Azerbaijan Standard Time" => Some("Asia/Baku"),
        "Russia Time Zone 3" => Some("Europe/Samara"),
        "Mauritius Standard Time" => Some("Indian/Mauritius"),
        "Saratov Standard Time" => Some("Europe/Saratov"),
        "Georgian Standard Time" => Some("Asia/Tbilisi"),
        "Volgograd Standard Time" => Some("Europe/Volgograd"),
        "Caucasus Standard Time" => Some("Asia/Yerevan"),
        "Afghanistan Standard Time" => Some("Asia/Kabul"),
        "West Asia Standard Time" => Some("Asia/Tashkent"),
        "Ekaterinburg Standard Time" => Some("Asia/Yekaterinburg"),
        "Pakistan Standard Time" => Some("Asia/Karachi"),
        "Qyzylorda Standard Time" => Some("Asia/Qyzylorda"),
        "India Standard Time" => Some("Asia/Kolkata"),
        "Sri Lanka Standard Time" => Some("Asia/Colombo"),
        "Nepal Standard Time" => Some("Asia/Kathmandu"),
        "Central Asia Standard Time" => Some("Asia/Bishkek"),
        "Bangladesh Standard Time" => Some("Asia/Dhaka"),
        "Omsk Standard Time" => Some("Asia/Omsk"),
        "Myanmar Standard Time" => Some("Asia/Yangon"),
        "SE Asia Standard Time" => Some("Asia/Bangkok"),
        "Altai Standard Time" => Some("Asia/Barnaul"),
        "W. Mongolia Standard Time" => Some("Asia/Hovd"),
        "North Asia Standard Time" => Some("Asia/Krasnoyarsk"),
        "N. Central Asia Standard Time" => Some("Asia/Novosibirsk"),
        "Tomsk Standard Time" => Some("Asia/Tomsk"),
        "China Standard Time" => Some("Asia/Shanghai"),
        "North Asia East Standard Time" => Some("Asia/Irkutsk"),
        "Singapore Standard Time" => Some("Asia/Singapore"),
        "W. Australia Standard Time" => Some("Australia/Perth"),
        "Taipei Standard Time" => Some("Asia/Taipei"),
        "Ulaanbaatar Standard Time" => Some("Asia/Ulaanbaatar"),
        "Aus Central W. Standard Time" => Some("Australia/Eucla"),
        "Transbaikal Standard Time" => Some("Asia/Chita"),
        "Tokyo Standard Time" => Some("Asia/Tokyo"),
        "North Korea Standard Time" => Some("Asia/Pyongyang"),
        "Korea Standard Time" => Some("Asia/Seoul"),
        "Yakutsk Standard Time" => Some("Asia/Yakutsk"),
        "Cen. Australia Standard Time" => Some("Australia/Adelaide"),
        "AUS Central Standard Time" => Some("Australia/Darwin"),
        "E. Australia Standard Time" => Some("Australia/Brisbane"),
        "AUS Eastern Standard Time" => Some("Australia/Sydney"),
        "West Pacific Standard Time" => Some("Pacific/Port_Moresby"),
        "Tasmania Standard Time" => Some("Australia/Hobart"),
        "Vladivostok Standard Time" => Some("Asia/Vladivostok"),
        "Lord Howe Standard Time" => Some("Australia/Lord_Howe"),
        "Bougainville Standard Time" => Some("Pacific/Bougainville"),
        "Russia Time Zone 10" => Some("Asia/Srednekolymsk"),
        "Magadan Standard Time" => Some("Asia/Magadan"),
        "Norfolk Standard Time" => Some("Pacific/Norfolk"),
        "Sakhalin Standard Time" => Some("Asia/Sakhalin"),
        "Central Pacific Standard Time" => Some("Pacific/Guadalcanal"),
        "Russia Time Zone 11" => Some("Asia/Kamchatka"),
        "New Zealand Standard Time" => Some("Pacific/Auckland"),
        "UTC+12" => Some("Etc/GMT-12"),
        "Fiji Standard Time" => Some("Pacific/Fiji"),
        "Chatham Islands Standard Time" => Some("Pacific/Chatham"),
        "UTC+13" => Some("Etc/GMT-13"),
        "Tonga Standard Time" => Some("Pacific/Tongatapu"),
        "Samoa Standard Time" => Some("Pacific/Apia"),
        "Line Islands Standard Time" => Some("Pacific/Kiritimati"),
        _ => None,
    }
}

/// Legacy IANA aliases produced by CLDR that `cities.json` lists under their
/// modern name.
fn canonical_coord_zone(zone: &str) -> &str {
    match zone {
        "Europe/Kiev" => "Europe/Kyiv",
        "Asia/Calcutta" => "Asia/Kolkata",
        "America/Godthab" => "America/Nuuk",
        "Asia/Saigon" => "Asia/Ho_Chi_Minh",
        "America/Indianapolis" => "America/Indiana/Indianapolis",
        "America/Buenos_Aires" => "America/Argentina/Buenos_Aires",
        other => other,
    }
}

fn embedded_zone_coordinates(zone: &str) -> Option<(f64, f64)> {
    let key = canonical_coord_zone(zone);
    IANA_ZONE_COORDS
        .binary_search_by(|(name, _, _)| (*name).cmp(key))
        .ok()
        .map(|idx| (IANA_ZONE_COORDS[idx].1, IANA_ZONE_COORDS[idx].2))
}

#[cfg(target_os = "windows")]
pub(crate) fn windows_system_timezone_name() -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
    };

    fn read_value(hkey: HKEY, name: &str) -> Option<String> {
        let wide_val: Vec<u16> = OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut bytes: u32 = 0;
        let mut kind: u32 = 0;
        // SAFETY: valid open HKLM key and NUL-terminated UTF-16 value name.
        if unsafe {
            RegQueryValueExW(
                hkey,
                wide_val.as_ptr(),
                null_mut(),
                &raw mut kind,
                null_mut(),
                &raw mut bytes,
            )
        } != ERROR_SUCCESS
            || bytes == 0
        {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        if unsafe {
            RegQueryValueExW(
                hkey,
                wide_val.as_ptr(),
                null_mut(),
                &raw mut kind,
                buf.as_mut_ptr().cast(),
                &raw mut bytes,
            )
        } != ERROR_SUCCESS
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let value = String::from_utf16_lossy(&buf[..len]).trim().to_owned();
        (!value.is_empty()).then_some(value)
    }

    let wide_key: Vec<u16> = OsStr::new(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey: HKEY = null_mut();
    // SAFETY: NUL-terminated UTF-16 key name and valid stack out-pointer.
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide_key.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &raw mut hkey,
        )
    } != ERROR_SUCCESS
    {
        return None;
    }
    let raw = read_value(hkey, "TimeZoneKeyName").or_else(|| read_value(hkey, "StandardName"));
    unsafe {
        RegCloseKey(hkey);
    }
    let name = raw?;
    if let Some(iana) = windows_zone_to_iana(&name) {
        return Some(iana.to_owned());
    }
    from_embedded_iana(&name).map(|_| name)
}

pub(crate) fn resolve_timezone(timezone_name: &str) -> Option<TimeZone> {
    let timezone_name = timezone_name.trim();

    from_system_zoneinfo(timezone_name)
        .or_else(|| from_embedded_iana(timezone_name))
        .or_else(|| from_numeric_offset(timezone_name))
        // `from_posix_tz` reads files itself for anything that is not a rule.
        .or_else(|| {
            is_zone_path(timezone_name)
                .then(|| TimeZone::from_posix_tz(timezone_name).ok())
                .flatten()
        })
        .filter(has_clock_offsets)
}

/// Parses bare ISO-style fixed UTC offsets such as `+03`, `-05:30`, or `+0530`
/// (some systems report an offset without an IANA zone name).
fn from_numeric_offset(name: &str) -> Option<TimeZone> {
    let (sign, rest) = match name.as_bytes().first()? {
        b'+' => (1_i32, &name[1..]),
        b'-' => (-1_i32, &name[1..]),
        _ => return None,
    };
    let (hours_s, mins_s) = if let Some((h, m)) = rest.split_once(':') {
        (h, m)
    } else if rest.len() == 2 {
        (rest, "0")
    } else if rest.len() == 4 {
        rest.split_at(2)
    } else {
        return None;
    };
    if !hours_s.bytes().all(|b| b.is_ascii_digit())
        || !mins_s.bytes().all(|b| b.is_ascii_digit())
        || hours_s.len() > 2
        || mins_s.len() > 2
    {
        return None;
    }
    let hours: i32 = hours_s.parse().ok()?;
    let mins: i32 = mins_s.parse().ok()?;
    if hours >= 24 || mins >= 60 {
        return None;
    }
    let offset = sign * (hours * 3600 + mins * 60);
    let local = LocalTimeType::new(offset, false, Some(name.as_bytes())).ok()?;
    TimeZone::new(Vec::new(), vec![local], Vec::new(), None).ok()
}

/// A name that stays inside the zoneinfo directory.
fn is_zone_path(name: &str) -> bool {
    !name.starts_with(['/', ':']) && !name.split('/').any(|part| part == "..")
}

/// A POSIX rule may name offsets of a day or more, which no calendar holds.
fn has_clock_offsets(zone: &TimeZone) -> bool {
    let zone = zone.as_ref();
    let usable = |kind: &LocalTimeType| kind.ut_offset().unsigned_abs() < 86_400;
    zone.local_time_types().iter().all(usable)
        && match zone.extra_rule() {
            Some(TransitionRule::Fixed(kind)) => usable(kind),
            Some(TransitionRule::Alternate(both)) => usable(both.std()) && usable(both.dst()),
            None => true,
        }
}

fn from_system_zoneinfo(timezone_name: &str) -> Option<TimeZone> {
    if !is_zone_path(timezone_name) {
        return None;
    }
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
#[cfg_attr(target_os = "windows", allow(dead_code))]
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
    ["zone1970.tab", "zone.tab"]
        .iter()
        .find_map(|table| {
            let text = std::fs::read_to_string(zoneinfo.join(table)).ok()?;
            text.lines()
                .filter(|line| !line.starts_with('#'))
                .find_map(|line| {
                    let mut fields = line.split('\t');
                    let (_, coordinates, name) = (fields.next()?, fields.next()?, fields.next()?);
                    (name == zone).then(|| parse_iso6709(coordinates))?
                })
        })
        .or_else(|| embedded_zone_coordinates(zone))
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

    #[test]
    fn names_that_read_other_files_or_break_the_calendar_are_refused() {
        for name in [
            "/dev/zero",
            "/etc/passwd",
            "../../../etc/localtime",
            ":/dev/zero",
            "AAA24",
            "AAA-24",
            "AAA3BBB-24,M3.5.0,M10.5.0",
        ] {
            assert!(super::resolve_timezone(name).is_none(), "{name}");
        }
        for name in [
            "UTC",
            "America/Argentina/Ushuaia",
            "<+14>-14",
            "<+03>-3",
            "+03",
            "CET-1CEST,M3.5.0,M10.5.0/3",
        ] {
            assert!(super::resolve_timezone(name).is_some(), "{name}");
        }
    }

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

    #[test]
    fn windows_zone_names_map_to_iana_and_embedded_coordinates() {
        let missing = std::path::Path::new("/nonexistent/zoneinfo");
        for (win, expected_iana) in [
            ("Turkey Standard Time", "Europe/Istanbul"),
            ("W. Europe Standard Time", "Europe/Berlin"),
            ("Eastern Standard Time", "America/New_York"),
            ("Tokyo Standard Time", "Asia/Tokyo"),
        ] {
            let iana = super::windows_zone_to_iana(win).expect(win);
            assert_eq!(iana, expected_iana);
            assert!(
                super::resolve_timezone(iana).is_some(),
                "{iana} must resolve"
            );
            let coords = super::zone_coordinates(missing, iana).expect(iana);
            assert!(coords.0.is_finite() && coords.1.is_finite());
        }
        assert_eq!(super::windows_zone_to_iana("UTC"), Some("UTC"));
        assert_eq!(super::zone_coordinates(missing, "UTC"), None);
    }
}
