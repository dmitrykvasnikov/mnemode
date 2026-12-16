use jiff::{Span, Timestamp, civil::Date, tz::TimeZone};
use std::ops::RangeInclusive;

pub(super) enum Window {
    Calendar(RangeInclusive<Date>, TimeZone),
    Rolling(RangeInclusive<Timestamp>),
}

impl Window {
    pub fn parse(value: &str, now: Timestamp, zone: &TimeZone) -> Result<Self, &'static str> {
        if let Some(unit) = value
            .chars()
            .last()
            .filter(|ch| matches!(ch, 'd' | 'w' | 'h'))
        {
            let count = value[..value.len() - 1]
                .parse::<i64>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or("use a positive duration such as 30d, 2w or 12h")?;
            let span = match unit {
                'd' => Span::new().try_days(count),
                'w' => Span::new().try_weeks(count),
                _ => Span::new().try_hours(count),
            }
            .map_err(|_| "duration is too large; use a shorter window")?;
            let start = now
                .to_zoned(zone.clone())
                .checked_sub(span)
                .map_err(|_| "duration is too large; use a shorter window")?
                .timestamp();
            return Ok(Self::Rolling(start..=now));
        }
        Ok(Self::Calendar(calendar_range(value)?, zone.clone()))
    }

    pub fn contains(&self, value: &str) -> bool {
        value.parse::<Timestamp>().is_ok_and(|stamp| match self {
            Self::Calendar(range, zone) => range.contains(&stamp.to_zoned(zone.clone()).date()),
            Self::Rolling(range) => range.contains(&stamp),
        })
    }
}

pub(super) fn calendar_range(value: &str) -> Result<RangeInclusive<Date>, &'static str> {
    let (first, last) = value.split_once("..").unwrap_or((value, value));
    let first = calendar_date(first, false)?;
    let last = calendar_date(last, true)?;
    if last < first {
        return Err("put the earlier date first in the inclusive range");
    }
    Ok(first..=last)
}

fn calendar_date(value: &str, end: bool) -> Result<Date, &'static str> {
    let error =
        "use a valid calendar date (YYYY-MM-DD) or year (YYYY), optionally joined with '..'";
    if value.len() == 4 && value.bytes().all(|byte| byte.is_ascii_digit()) {
        let year = value.parse().map_err(|_| error)?;
        return if end {
            Date::new(year, 12, 31)
        } else {
            Date::new(year, 1, 1)
        }
        .map_err(|_| error);
    }
    if value.len() != 10
        || !value.bytes().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
    {
        return Err(error);
    }
    value.parse().map_err(|_| error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_windows_use_one_clock_and_local_calendar_days() {
        for (now, zone, duration, stamp, expected) in [
            (
                "2026-12-16T12:00:00Z",
                "UTC",
                "30d",
                "2026-11-16T12:00:00Z",
                true,
            ),
            (
                "2026-12-16T12:00:00Z",
                "UTC",
                "30d",
                "2026-11-16T11:59:59Z",
                false,
            ),
            (
                "2026-12-16T12:00:00Z",
                "UTC",
                "30d",
                "2026-12-16T12:00:01Z",
                false,
            ),
            (
                "2024-03-10T16:00:00Z",
                "America/New_York",
                "1d",
                "2024-03-09T17:00:00Z",
                true,
            ),
            (
                "2024-03-10T16:00:00Z",
                "America/New_York",
                "1d",
                "2024-03-09T16:59:59Z",
                false,
            ),
            (
                "2024-03-10T16:00:00Z",
                "America/New_York",
                "24h",
                "2024-03-09T16:00:00Z",
                true,
            ),
            (
                "2024-03-10T16:00:00Z",
                "America/New_York",
                "1w",
                "2024-03-03T17:00:00Z",
                true,
            ),
        ] {
            let time = now.parse().unwrap();
            let zone = TimeZone::get(zone).unwrap();
            let window = Window::parse(duration, time, &zone).unwrap();
            assert_eq!(
                window.contains(stamp),
                expected,
                "{now} - {duration}, {stamp}"
            );
        }
    }
}
