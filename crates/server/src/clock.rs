//! Time and time zones (jiff). One place for the conversions the server
//! needs, so handlers never touch calendar arithmetic themselves.
//!
//! Database timestamps (`timestamptz`) are read and bound through
//! `jiff_sqlx::Timestamp` (sqlx has no jiff feature); `Ts` and `ts` keep
//! that wrapper at the query edge.

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

pub use jiff_sqlx::Timestamp as Ts;
use jiff_sqlx::ToSqlx;

/// The time zone database is compiled in (`tzdb-bundle-always`), so zone
/// names never depend on the host or the image.
pub type Tz = TimeZone;

/// A jiff timestamp as a database value.
pub fn ts(t: Timestamp) -> Ts {
    t.to_sqlx()
}

/// `days` whole days from now (24-hour days: expiries are durations).
pub fn days_from_now(days: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_hours(days * 24)
}

/// A zone by IANA name, or None when the database has no such zone.
pub fn zone(name: &str) -> Option<Tz> {
    jiff::tz::db().get(name).ok()
}

/// A stored zone name, falling back to UTC (the column is checked on save).
pub fn zone_or_utc(name: &str) -> Tz {
    zone(name).unwrap_or(TimeZone::UTC)
}

/// The zone's IANA name, as people chose it.
pub fn zone_name(tz: &Tz) -> &str {
    tz.iana_name().unwrap_or("UTC")
}

/// Every zone name, sorted, for the settings picker.
pub fn zone_names() -> Vec<String> {
    let mut names: Vec<String> = jiff::tz::db().available().map(|n| n.to_string()).collect();
    names.sort();
    names
}

/// `t` in `tz` with a strftime pattern.
pub fn format(t: Timestamp, tz: &Tz, pattern: &str) -> String {
    t.to_zoned_datetime(tz.clone()).strftime(pattern).to_string()
}

/// A day as people read it: "14 Dec 2026".
pub fn day(t: Timestamp, tz: &Tz) -> String {
    format(t, tz, "%-d %b %Y")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_and_days() {
        let ams = zone("Europe/Amsterdam").unwrap();
        assert_eq!(zone_name(&ams), "Europe/Amsterdam");
        assert!(zone("Mars/Olympus").is_none());
        assert_eq!(zone_name(&zone_or_utc("Mars/Olympus")), "UTC");
        let t: Timestamp = "2026-12-14T23:30:00Z".parse().unwrap();
        assert_eq!(day(t, &ams), "15 Dec 2026", "the reader's zone decides the day");
        assert!(zone_names().iter().any(|n| n == "Asia/Tokyo"));
    }
}
