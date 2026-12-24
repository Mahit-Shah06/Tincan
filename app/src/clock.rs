use jiff::{Timestamp, ToSpan, Zoned, civil::Date, tz::TimeZone};
use std::time::Duration;

fn local(at: u64) -> Option<Zoned> {
    Some(Timestamp::from_millisecond(at.try_into().ok()?).ok()?.to_zoned(TimeZone::system()))
}

pub fn day(at: u64) -> Option<Date> {
    local(at).map(|at| at.date())
}

pub fn time(at: u64) -> String {
    local(at).map_or(String::new(), |at| at.strftime("%H:%M").to_string())
}

pub fn day_name(day: Date) -> String {
    named(day, Zoned::now().date())
}

fn named(day: Date, today: Date) -> String {
    match day {
        _ if day == today => "Today".into(),
        _ if today.checked_sub(1.day()).is_ok_and(|yesterday| day == yesterday) => "Yesterday".into(),
        _ if day.year() == today.year() => day.strftime("%A, %-d %B").to_string(),
        _ => day.strftime("%-d %B %Y").to_string(),
    }
}

pub fn lasted(passed: Duration) -> String {
    let seconds = passed.as_secs();
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn days_and_lengths_are_easy_to_read() {
        let today = date(2027, 1, 1);
        assert_eq!(named(today, today), "Today");
        assert_eq!(named(date(2026, 12, 31), today), "Yesterday");
        assert_eq!(named(date(2026, 12, 24), today), "24 December 2026");
        assert_eq!(named(date(2027, 1, 1), date(2027, 3, 1)), "Friday, 1 January");
        assert_eq!(lasted(Duration::from_secs(65)), "1:05");
        assert_eq!(lasted(Duration::from_secs(3725)), "1:02:05");
    }
}
