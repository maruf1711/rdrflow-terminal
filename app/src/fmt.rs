//! Number and time formatting.

pub fn group(int_part: &str) -> String {
    let neg = int_part.starts_with('-');
    let digits: &str = if neg { &int_part[1..] } else { int_part };
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

/// 4031.345 -> "4,031.345"
pub fn price(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    let s = format!("{:.*}", digits, v);
    // no "-0.00"
    let s = if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') { s[1..].to_string() } else { s };
    match s.split_once('.') {
        Some((a, b)) => format!("{}.{}", group(a), b),
        None => group(&s),
    }
}

pub fn signed(v: f64, digits: usize) -> String {
    // a value that rounds to zero is shown without a sign
    if format!("{:.*}", digits, v.abs()).chars().all(|c| c == '0' || c == '.') {
        return price(0.0, digits);
    }
    if v >= 0.0 {
        format!("+{}", price(v, digits))
    } else {
        format!("−{}", price(-v, digits))
    }
}

pub fn pct(v: f64) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    if v >= 0.0 {
        format!("+{:.2}%", v)
    } else {
        format!("−{:.2}%", -v)
    }
}

/// 605730 -> "605.73 K"
/// A traded or resting size: whole contracts as they are, fractions (bitcoin) with decimals.
pub fn size(v: f64) -> String {
    if !v.is_finite() {
        "-".into()
    } else if (v - v.round()).abs() < 1e-9 {
        format!("{:.0}", v)
    } else if v.abs() < 100.0 {
        format!("{:.3}", v)
    } else {
        format!("{:.1}", v)
    }
}

pub fn compact(v: f64) -> String {
    let a = v.abs();
    let (d, s) = if a >= 1e12 {
        (1e12, " T")
    } else if a >= 1e9 {
        (1e9, " B")
    } else if a >= 1e6 {
        (1e6, " M")
    } else if a >= 1e3 {
        (1e3, " K")
    } else {
        (1.0, "")
    };
    if d == 1.0 {
        format!("{:.0}", v)
    } else if (a / d) >= 999.995 && d < 1e12 {
        // 999 996 is "1.00 M", not "1000.00 K"
        compact(v.signum() * d * 1000.0)
    } else {
        format!("{:.2}{}", v / d, s)
    }
}

/// The clock every time on screen is shown in: minutes east of UTC, or `TZ_LOCAL` for the
/// computer's own clock (with its daylight saving). The data itself stays in UTC.
static TZ: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
pub const TZ_LOCAL: i32 = i32::MAX;

pub fn set_tz(v: i32) {
    TZ.store(if v == TZ_LOCAL { v } else { v.clamp(-12 * 60, 14 * 60) }, std::sync::atomic::Ordering::Relaxed);
}

pub fn tz() -> i32 {
    TZ.load(std::sync::atomic::Ordering::Relaxed)
}

/// Seconds the chosen clock is ahead of UTC at the moment `t`.
pub fn tz_offset(t: i64) -> i64 {
    match tz() {
        TZ_LOCAL => {
            use chrono::{Offset, TimeZone};
            chrono::Local.timestamp_opt(t, 0).single().map(|d| d.offset().fix().local_minus_utc() as i64).unwrap_or(0)
        }
        m => m as i64 * 60,
    }
}

/// How the chosen clock is called next to a time: "UTC", "UTC+3", "UTC-3:30", "local".
pub fn tz_label() -> String {
    tz_name(tz())
}

pub fn tz_name(v: i32) -> String {
    match v {
        TZ_LOCAL => "local".into(),
        0 => "UTC".into(),
        m => {
            let (h, rest) = (m.abs() / 60, m.abs() % 60);
            if rest == 0 { format!("UTC{}{}", if m < 0 { "-" } else { "+" }, h) } else { format!("UTC{}{}:{:02}", if m < 0 { "-" } else { "+" }, h, rest) }
        }
    }
}

/// A moment, on the chosen clock.
pub fn dt(t: i64, f: &str) -> String {
    date(t + tz_offset(t), f)
}

/// A calendar day (or a daily bar): never moved by the clock setting.
pub fn date(t: i64, f: &str) -> String {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.format(f).to_string()).unwrap_or_default()
}

/// Decimals needed to print a price that moves in steps of `tick` (0.25 → 2, 0.0000005 → 7).
pub fn tick_digits(tick: f64) -> usize {
    let (mut t, mut d) = (tick.abs(), 0usize);
    while d < 9 && (t - t.round()).abs() > 1e-9 * t.max(1.0) {
        t *= 10.0;
        d += 1;
    }
    d
}

#[cfg(test)]
mod tick_tests {
    #[test]
    fn decimals_follow_the_tick() {
        assert_eq!(super::tick_digits(0.25), 2);
        assert_eq!(super::tick_digits(0.1), 1);
        assert_eq!(super::tick_digits(1.0), 0);
        assert_eq!(super::tick_digits(0.0000005), 7);
        assert_eq!(super::tick_digits(0.0), 0);
    }
}
