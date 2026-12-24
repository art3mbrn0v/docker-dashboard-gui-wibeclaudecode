//! Sizes, times and ports the way Docker writes them, and shorter for the screen.

use adw::glib;

/// Docker writes "N/A" for what it did not measure.
pub fn known(text: &str) -> &str {
    if text == "N/A" { "—" } else { text }
}

/// Docker's "664kB" or "1.2GB" as bytes, for sorting. Unknown text counts as zero.
pub fn size_in_bytes(text: &str) -> f64 {
    let split = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let factor = match unit.trim() {
        "B" => 1.0,
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return 0.0,
    };
    number.parse::<f64>().map_or(0.0, |n| n * factor)
}

/// Bytes the way Docker writes them: "664kB", "1.2GB".
pub fn readable(bytes: f64) -> String {
    let units = ["B", "kB", "MB", "GB", "TB"];
    let (mut number, mut unit) = (bytes, 0);
    while number >= 1000.0 && unit + 1 < units.len() {
        number /= 1000.0;
        unit += 1;
    }
    let digits = usize::from(number < 100.0 && unit > 0);
    format!("{number:.digits$}{}", units[unit])
}

/// "2026-12-24 20:22:26 +0100 CET" without seconds and time zone.
pub fn short_time(text: &str) -> &str {
    text.get(..16).unwrap_or(text)
}

/// "2026-12-24T19:27:12.94Z" as "2026-12-24 20:27" of this place. Docker writes the year 1
/// for what has not happened yet.
pub fn local_time(text: &str) -> Option<String> {
    let time = glib::DateTime::from_iso8601(text, None).ok()?;
    let time = time.to_local().ok().filter(|time| time.year() > 1)?;
    time.format("%Y-%m-%d %H:%M").ok().map(Into::into)
}

/// Docker lists a port open on all interfaces twice, for IPv4 and IPv6; keep one.
/// TCP is the usual case, so only other protocols are named.
pub fn short_ports(text: &str) -> String {
    let ports: Vec<&str> = text.split(", ").collect();
    ports
        .iter()
        .filter(|port| {
            port.strip_prefix("[::]:")
                .is_none_or(|rest| !ports.contains(&format!("0.0.0.0:{rest}").as_str()))
        })
        .map(|port| port.strip_suffix("/tcp").unwrap_or(port))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_sort_by_value() {
        assert_eq!(size_in_bytes("664kB"), 664_000.0);
        assert!(size_in_bytes("1.2GB") > size_in_bytes("900MB"));
        assert_eq!(size_in_bytes("0B"), 0.0);
        assert_eq!(size_in_bytes("N/A"), 0.0);
    }

    #[test]
    fn duplicate_ipv6_port_is_dropped() {
        assert_eq!(
            short_ports("127.0.0.1:18999->80/tcp, 0.0.0.0:18998->81/tcp, [::]:18998->81/tcp"),
            "127.0.0.1:18999->80, 0.0.0.0:18998->81"
        );
        assert_eq!(short_ports("[::]:53->53/udp"), "[::]:53->53/udp");
        assert_eq!(short_ports(""), "");
    }

    #[test]
    fn time_is_cut_to_minutes() {
        assert_eq!(
            short_time("2026-12-24 20:22:26 +0100 CET"),
            "2026-12-24 20:22"
        );
        assert_eq!(short_time("soon"), "soon");
    }

    #[test]
    fn a_moment_is_shown_in_local_time() {
        let shown = local_time("2026-12-24T19:27:12.944331807Z").unwrap();
        // The day may be another one somewhere, the minutes are the same nearly everywhere.
        assert!(
            shown.starts_with("2026-12-2") && shown.len() == 16,
            "{shown}"
        );
        assert_eq!(local_time("0001-01-01T00:00:00Z"), None);
        assert_eq!(local_time(""), None);
    }

    #[test]
    fn sizes_are_written_like_docker_does() {
        assert_eq!(readable(size_in_bytes("10MiB")), "10.5MB");
        assert_eq!(readable(999.0), "999B");
        assert_eq!(readable(292_700_000.0), "293MB");
    }
}
