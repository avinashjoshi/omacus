use chrono::{FixedOffset, MappedLocalTime, NaiveDateTime};

#[cfg(target_os = "ios")]
use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone, Utc};

#[cfg(target_os = "ios")]
#[derive(Clone, Copy)]
pub(super) struct Local;

#[cfg(target_os = "ios")]
impl Local {
    pub(super) fn now() -> DateTime<Self> {
        Utc::now().with_timezone(&Self)
    }

    fn offset(seconds: i64) -> FixedOffset {
        use objc2_foundation::{NSDate, NSTimeZone};

        objc2::rc::autoreleasepool(|_| {
            let date = NSDate::dateWithTimeIntervalSince1970(seconds as f64);
            let offset = NSTimeZone::localTimeZone().secondsFromGMTForDate(&date);
            FixedOffset::east_opt(offset as i32).expect("iOS time zone offset within one day")
        })
    }
}

#[cfg(target_os = "ios")]
impl TimeZone for Local {
    type Offset = FixedOffset;

    fn from_offset(_: &FixedOffset) -> Self {
        Self
    }

    fn offset_from_utc_date(&self, utc: &NaiveDate) -> FixedOffset {
        self.offset_from_utc_datetime(&utc.and_time(NaiveTime::MIN))
    }

    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
        Self::offset(utc.and_utc().timestamp())
    }

    fn offset_from_local_date(&self, local: &NaiveDate) -> MappedLocalTime<FixedOffset> {
        self.offset_from_local_datetime(&local.and_time(NaiveTime::MIN))
    }

    fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> MappedLocalTime<FixedOffset> {
        wall_offsets(*local, Self::offset)
    }
}

fn wall_offsets(
    local: NaiveDateTime,
    offset: impl Fn(i64) -> FixedOffset,
) -> MappedLocalTime<FixedOffset> {
    let wall = local.and_utc().timestamp();
    let before = offset(wall - 86_400);
    let after = offset(wall + 86_400);
    if before == after {
        return MappedLocalTime::Single(before);
    }
    let valid =
        |candidate: FixedOffset| offset(wall - i64::from(candidate.local_minus_utc())) == candidate;
    match (valid(before), valid(after)) {
        (true, true) => MappedLocalTime::Ambiguous(before, after),
        (true, false) => MappedLocalTime::Single(before),
        (false, true) => MappedLocalTime::Single(after),
        (false, false) => MappedLocalTime::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Offset, TimeZone};
    use chrono_tz::Tz;

    #[test]
    fn local_wall_time_across_clock_changes() {
        for (zone, wall, hours, minutes) in [
            ("America/New_York", "2024-03-10T01:59:00", -5, 0),
            ("America/New_York", "2024-03-10T03:00:00", -4, 0),
            ("America/New_York", "2024-11-03T01:30:00", -5, 0),
            ("Australia/Lord_Howe", "2024-04-07T01:45:00", 10, 30),
            ("Asia/Kathmandu", "2024-07-15T17:45:00", 5, 45),
        ] {
            let offsets = resolve(zone, wall);
            assert_eq!(
                offsets.latest(),
                FixedOffset::east_opt(hours * 3600 + minutes * 60),
                "{zone} {wall}"
            );
        }
        assert_eq!(
            resolve("America/New_York", "2024-11-03T01:30:00").earliest(),
            FixedOffset::west_opt(4 * 3600)
        );
        assert_eq!(
            resolve("America/New_York", "2024-03-10T02:30:00"),
            MappedLocalTime::None
        );
        assert_eq!(
            resolve("Australia/Lord_Howe", "2024-10-06T02:15:00"),
            MappedLocalTime::None
        );
    }

    fn resolve(zone: &str, wall: &str) -> MappedLocalTime<FixedOffset> {
        let zone: Tz = zone.parse().unwrap();
        wall_offsets(wall.parse().unwrap(), |seconds| {
            let utc = DateTime::from_timestamp_secs(seconds).unwrap();
            zone.offset_from_utc_datetime(&utc.naive_utc()).fix()
        })
    }
}
