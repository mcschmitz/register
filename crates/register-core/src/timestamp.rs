use std::fmt;
use std::time::{Duration, SystemTime};

use jiff::civil::{self, Date};
use jiff::tz::TimeZone;
use object_store::ObjectMeta;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// An instant. Records and values for the window carry it as RFC 3339 in UTC with a `Z`, to the
/// second and then, only when there is a fraction, to 3, 6 or 9 digits: the text earlier
/// releases wrote. Reading accepts any RFC 3339 offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(jiff::Timestamp);

impl Timestamp {
    pub fn now() -> Self {
        Self(jiff::Timestamp::now())
    }

    pub fn from_unix(seconds: i64, nanoseconds: u32) -> Option<Self> {
        let nanoseconds = i32::try_from(nanoseconds).ok()?;
        jiff::Timestamp::new(seconds, nanoseconds).ok().map(Self)
    }

    /// RFC 3339 text with any offset; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        text.parse().ok().map(Self)
    }

    /// The time in an HTTP `Date` header.
    pub(crate) fn parse_http_date(text: &str) -> Option<Self> {
        let parser = jiff::fmt::rfc2822::DateTimeParser::new();
        parser.parse_timestamp(text).ok().map(Self)
    }

    /// `None` for a time too far from today to be a real file time.
    pub fn from_system_time(time: SystemTime) -> Option<Self> {
        jiff::Timestamp::try_from(time).ok().map(Self)
    }

    /// When the storage received the object. Times the storage gives beyond the range of this
    /// type are held at its ends.
    pub(crate) fn stored(object: &ObjectMeta) -> Self {
        let stored = object.last_modified;
        let (seconds, nanoseconds) = (stored.timestamp(), stored.timestamp_subsec_nanos());
        Self::from_unix(seconds, nanoseconds).unwrap_or(match seconds < 0 {
            true => Self(jiff::Timestamp::MIN),
            false => Self(jiff::Timestamp::MAX),
        })
    }

    pub fn unix_millis(self) -> i64 {
        self.0.as_millisecond()
    }

    pub fn checked_add(self, duration: Duration) -> Option<Self> {
        self.0.checked_add(duration).ok().map(Self)
    }

    /// Held at the earliest time there is.
    pub fn saturating_sub(self, duration: Duration) -> Self {
        Self(self.0.checked_sub(duration).unwrap_or(jiff::Timestamp::MIN))
    }

    /// How long after `earlier` this is; `None` when it is before it.
    pub fn since(self, earlier: Self) -> Option<Duration> {
        let elapsed = self.0.as_duration().checked_sub(earlier.0.as_duration())?;
        Duration::try_from(elapsed).ok()
    }

    /// The calendar date on this computer's clock at this instant.
    pub fn local_date(self) -> Date {
        self.date_in(&TimeZone::system())
    }

    pub(crate) fn date_in(self, zone: &TimeZone) -> Date {
        zone.to_datetime(self.0).date()
    }

    pub(crate) fn utc(self) -> civil::DateTime {
        TimeZone::UTC.to_datetime(self.0)
    }

    pub(crate) fn from_utc(time: civil::DateTime) -> Option<Self> {
        TimeZone::UTC.to_timestamp(time).ok().map(Self)
    }

    /// `2026-12-09 19:05`, in UTC.
    pub fn utc_minutes(self) -> String {
        self.utc().strftime("%Y-%m-%d %H:%M").to_string()
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let time = self.utc();
        if !(0..=9999).contains(&time.year()) {
            return write!(f, "{}", self.0);
        }
        write!(
            f,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            time.year(),
            time.month(),
            time.day(),
            time.hour(),
            time.minute(),
            time.second()
        )?;
        match time.subsec_nanosecond() {
            0 => {}
            n if n % 1_000_000 == 0 => write!(f, ".{:03}", n / 1_000_000)?,
            n if n % 1_000 == 0 => write!(f, ".{:06}", n / 1_000)?,
            n => write!(f, ".{n:09}")?,
        }
        f.write_str("Z")
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map(Self).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_earlier_releases_wrote_reads_and_writes_back_unchanged() {
        let written = [
            ("1970-01-01T00:00:00Z", 0, 0),
            ("2026-12-09T19:05:00Z", 1_796_843_100, 0),
            ("2026-12-09T19:05:00.500Z", 1_796_843_100, 500_000_000),
            ("2026-12-09T19:05:00.120Z", 1_796_843_100, 120_000_000),
            ("2026-12-09T19:05:00.000001Z", 1_796_843_100, 1_000),
            ("2026-12-09T19:05:00.123456Z", 1_796_843_100, 123_456_000),
            ("2026-12-09T19:05:00.123456789Z", 1_796_843_100, 123_456_789),
            ("2026-12-09T19:05:00.000000100Z", 1_796_843_100, 100),
        ];
        for (text, seconds, nanoseconds) in written {
            let json = format!("\"{text}\"");
            let read: Timestamp = serde_json::from_str(&json).unwrap();
            assert_eq!(
                Some(read),
                Timestamp::from_unix(seconds, nanoseconds),
                "{text}"
            );
            assert_eq!(serde_json::to_string(&read).unwrap(), json);
        }
    }

    #[test]
    fn other_offsets_are_read_and_written_as_utc() {
        let read: Timestamp = serde_json::from_str("\"2026-12-10T02:35:00-07:30\"").unwrap();
        assert_eq!(
            serde_json::to_string(&read).unwrap(),
            "\"2026-12-10T10:05:00Z\""
        );
    }

    #[test]
    fn local_date_follows_the_zone_across_midnight() {
        let late_in_los_angeles = Timestamp::from_unix(1_780_381_800, 0).unwrap();
        assert_eq!(late_in_los_angeles.utc().date().to_string(), "2026-06-02");
        let behind = TimeZone::fixed(jiff::tz::offset(-7));
        assert_eq!(
            late_in_los_angeles.date_in(&behind).to_string(),
            "2026-06-01"
        );

        let early_in_auckland = Timestamp::from_unix(1_780_317_000, 0).unwrap();
        assert_eq!(early_in_auckland.utc().date().to_string(), "2026-06-01");
        let ahead = TimeZone::fixed(jiff::tz::offset(12));
        assert_eq!(early_in_auckland.date_in(&ahead).to_string(), "2026-06-02");
    }

    #[test]
    fn minutes_are_cut_off_not_rounded() {
        let almost = Timestamp::from_unix(1_780_360_259, 999_999_999).unwrap();
        assert_eq!(almost.utc_minutes(), "2026-06-02 00:30");
    }
}
