//! Trading sessions of the four main centres, each in its own local business hours with its
//! own daylight-saving rules.

use chrono::{Datelike, NaiveDate, TimeZone, Utc, Weekday};

pub const NAMES: [&str; 4] = ["Sydney", "Tokyo", "London", "New York"];

/// Local opening and closing hour of each session.
const HOURS: [(i64, i64); 4] = [(7, 16), (9, 18), (8, 17), (8, 17)];

/// The `n`-th Sunday of a month (1 = first).
fn nth_sunday(year: i32, month: u32, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_default();
    let to_sunday = (7 - first.weekday().num_days_from_sunday()) % 7;
    first + chrono::Duration::days((to_sunday + 7 * (n - 1)) as i64)
}

fn last_sunday(year: i32, month: u32) -> NaiveDate {
    let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) }.unwrap_or_default();
    let mut d = next - chrono::Duration::days(1);
    while d.weekday() != Weekday::Sun {
        d = d - chrono::Duration::days(1);
    }
    d
}

/// Seconds the clocks of centre `k` are ahead of UTC at time `t` (to the day).
pub fn offset(k: usize, t: i64) -> i64 {
    let d = Utc.timestamp_opt(t, 0).single().map(|x| x.date_naive()).unwrap_or_default();
    let y = d.year();
    let hours = match k {
        // southern summer: first Sunday of October to first Sunday of April
        0 => if d >= nth_sunday(y, 10, 1) || d < nth_sunday(y, 4, 1) { 11 } else { 10 },
        1 => 9,
        // last Sunday of March to last Sunday of October
        2 => if d >= last_sunday(y, 3) && d < last_sunday(y, 10) { 1 } else { 0 },
        // second Sunday of March to first Sunday of November
        _ => if d >= nth_sunday(y, 3, 2) && d < nth_sunday(y, 11, 1) { -4 } else { -5 },
    };
    hours * 3600
}

/// When session `k` opens and closes on the day of `t`, as moments (UTC seconds).
pub fn hours_utc(k: usize, t: i64) -> (i64, i64) {
    let off = offset(k, t);
    let day = (t + off).div_euclid(86_400) * 86_400;
    let (open, close) = HOURS[k.min(3)];
    (day + open * 3600 - off, day + close * 3600 - off)
}

/// The local day number of session `k` when `t` falls inside it (Monday to Friday, local time).
pub fn session_day(k: usize, t: i64) -> Option<i64> {
    let local = t + offset(k, t);
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    // 1 January 1970 was a Thursday
    let weekday = (day + 4).rem_euclid(7);
    let (open, close) = HOURS[k.min(3)];
    (weekday != 0 && weekday != 6 && secs >= open * 3600 && secs < close * 3600).then_some(day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().timestamp()
    }

    #[test]
    fn sessions_follow_local_hours_and_summer_time() {
        // Friday 13 November 2026, 14:00 UTC: London (winter, 14:00) and New York (winter, 09:00)
        let t = at(2026, 11, 13, 14, 0);
        let on: Vec<bool> = (0..4).map(|k| session_day(k, t).is_some()).collect();
        assert_eq!(on, vec![false, false, true, true]);
        // Wednesday 1 July 2026, 07:30 UTC: Tokyo 16:30, London in summer time 08:30
        let t = at(2026, 7, 1, 7, 30);
        let on: Vec<bool> = (0..4).map(|k| session_day(k, t).is_some()).collect();
        assert_eq!(on, vec![false, true, true, false]);
        // the same clock time in winter is before the London open
        assert!(session_day(2, at(2026, 1, 7, 7, 30)).is_none());
        // Sydney opens on Monday morning there, which is still Sunday evening in UTC
        assert!(session_day(0, at(2026, 11, 15, 21, 0)).is_some());
        assert!(session_day(3, at(2026, 11, 14, 14, 0)).is_none(), "Saturday");
        assert_eq!((offset(3, at(2026, 3, 9, 12, 0)), offset(3, at(2026, 3, 6, 12, 0))), (-4 * 3600, -5 * 3600));
        assert_eq!((offset(0, at(2026, 1, 10, 0, 0)), offset(0, at(2026, 6, 10, 0, 0))), (11 * 3600, 10 * 3600));
    }
}
