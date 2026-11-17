//! Economic calendar: the week's events from ForexFactory's public weekly export, asked for
//! at most once an hour and kept on disk in between. The feed has forecasts and previous
//! values, not the actual ones.

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime};

const URL: &str = "https://nfs.faireconomy.media/ff_calendar_thisweek.json";
const FRESH: Duration = Duration::from_secs(3600);
const RETRY: Duration = Duration::from_secs(600);

pub const IMPACTS: [&str; 4] = ["Holiday", "Low", "Medium", "High"];

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Unix seconds, UTC.
    pub t: i64,
    /// Currency the event belongs to, or "All".
    pub cur: String,
    /// Index into `IMPACTS`.
    pub impact: u8,
    pub title: String,
    pub forecast: String,
    pub previous: String,
}

impl Event {
    pub fn matches(&self, currencies: &[&str]) -> bool {
        self.cur.eq_ignore_ascii_case("all") || currencies.iter().any(|c| c.eq_ignore_ascii_case(&self.cur))
    }
}

/// Reads the feed: a JSON list of {title, country, date, impact, forecast, previous}, the date
/// in ISO form with its own offset.
pub fn parse(json: &str) -> Result<Vec<Event>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {}", e))?;
    let list = v.as_array().ok_or("the calendar feed is not a list")?;
    let text = |x: &serde_json::Value| x.as_str().unwrap_or("").trim().to_string();
    let mut out: Vec<Event> = list
        .iter()
        .filter_map(|e| {
            let t = chrono::DateTime::parse_from_rfc3339(e["date"].as_str()?).ok()?.timestamp();
            let impact = match text(&e["impact"]).to_lowercase().as_str() {
                "high" => 3,
                "medium" => 2,
                "low" => 1,
                _ => 0,
            };
            let title = text(&e["title"]);
            (!title.is_empty()).then(|| Event { t, cur: text(&e["country"]).to_uppercase(), impact, title, forecast: text(&e["forecast"]), previous: text(&e["previous"]) })
        })
        .collect();
    out.sort_by_key(|e| e.t);
    Ok(out)
}

const KNOWN: [&str; 9] = ["USD", "EUR", "GBP", "JPY", "AUD", "NZD", "CAD", "CHF", "CNY"];

/// The currencies whose news move an instrument: both sides of a currency pair, the dollar
/// for metals, crypto and the US indices, the home currency for other indices.
pub fn currencies(cfd: &str) -> Vec<&'static str> {
    let s = cfd.to_uppercase();
    let known = |x: &str| KNOWN.iter().find(|k| **k == x).copied();
    if s.len() == 6 && s.is_char_boundary(3) {
        match (known(&s[..3]), known(&s[3..])) {
            (Some(a), Some(b)) => return vec![a, b],
            // gold, silver, bitcoin against a currency
            (None, Some(b)) => return vec![b],
            _ => {}
        }
    }
    if s.starts_with("GER") || s.starts_with("DE") || s.starts_with("EU") || s.starts_with("FRA") {
        vec!["EUR"]
    } else if s.starts_with("UK") {
        vec!["GBP"]
    } else if s.starts_with("JP") {
        vec!["JPY"]
    } else if s.starts_with("AUS") {
        vec!["AUD"]
    } else {
        vec!["USD"]
    }
}

fn cache_file() -> std::path::PathBuf {
    crate::feeds::app_dir().join("cache").join("calendar").join("ff_thisweek.json")
}

/// The feed's text: from the disk while it is under an hour old, otherwise from the network
/// (and the old copy when the network fails). The flag says the copy is an old one.
fn load() -> Result<(String, bool), String> {
    let path = cache_file();
    let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
    if age.map(|a| a < FRESH).unwrap_or(false) {
        if let Ok(s) = std::fs::read_to_string(&path) {
            return Ok((s, false));
        }
    }
    let got = crate::feeds::agent().and_then(|a| match a.get(URL).set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)").call() {
        Ok(r) => r.into_string().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(429, _)) => Err("the calendar feed asks to wait (too many requests)".into()),
        Err(ureq::Error::Status(code, _)) => Err(format!("calendar feed: HTTP {}", code)),
        Err(e) => Err(e.to_string()),
    });
    match got {
        Ok(s) if parse(&s).is_ok() => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, &s);
            Ok((s, false))
        }
        other => match std::fs::read_to_string(&path) {
            Ok(s) => Ok((s, true)),
            Err(_) => Err(other.err().unwrap_or_else(|| "the calendar feed sent something unexpected".into())),
        },
    }
}

#[derive(Default)]
pub struct Calendar {
    pub events: Vec<Event>,
    pub err: Option<String>,
    /// The list on screen is an older copy (the feed did not answer).
    pub stale: bool,
    pub loaded: Option<Instant>,
    asked: Option<Instant>,
    rx: Option<Receiver<Result<(String, bool), String>>>,
}

impl Calendar {
    pub fn loading(&self) -> bool {
        self.rx.is_some()
    }

    /// Starts a load when one is due and takes in a finished one. True when the list changed.
    pub fn tick(&mut self, wanted: bool) -> bool {
        if let Some(rx) = &self.rx {
            return match rx.try_recv() {
                Ok(res) => {
                    self.rx = None;
                    match res.and_then(|(s, stale)| parse(&s).map(|e| (e, stale))) {
                        Ok((events, stale)) => {
                            self.events = events;
                            self.stale = stale;
                            self.err = None;
                            self.loaded = Some(Instant::now());
                        }
                        Err(e) => self.err = Some(e),
                    }
                    true
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                    false
                }
                Err(_) => false,
            };
        }
        let due = match (self.loaded, self.asked) {
            (Some(l), _) if self.err.is_none() && !self.stale => l.elapsed() > FRESH,
            (_, Some(a)) => a.elapsed() > RETRY,
            _ => true,
        };
        if wanted && due {
            let (tx, rx) = std::sync::mpsc::channel();
            self.rx = Some(rx);
            self.asked = Some(Instant::now());
            std::thread::spawn(move || {
                let _ = tx.send(load());
            });
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_is_read_and_events_go_to_the_right_instruments() {
        let json = r#"[
            {"title":"CPI m/m","country":"USD","date":"2026-11-10T08:30:00-05:00","impact":"High","forecast":"0.3%","previous":"0.2%"},
            {"title":"Bank Holiday","country":"JPY","date":"2026-11-09T00:00:00-05:00","impact":"Holiday","forecast":"","previous":""},
            {"title":"ECB President Speaks","country":"EUR","date":"2026-11-11T09:00:00-05:00","impact":"Medium","forecast":"","previous":""},
            {"title":"OPEC Meetings","country":"All","date":"2026-11-12T03:00:00-05:00","impact":"Low","forecast":"","previous":""},
            {"title":"","country":"USD","date":"2026-11-12T03:00:00-05:00","impact":"Low"},
            {"title":"Broken","country":"USD","date":"soon","impact":"Low"}
        ]"#;
        let ev = parse(json).unwrap();
        assert_eq!(ev.len(), 4);
        // in time order; 08:30 at -05:00 is 13:30 UTC
        assert_eq!(ev[0].title, "Bank Holiday");
        let cpi = ev.iter().find(|e| e.title == "CPI m/m").unwrap();
        assert_eq!((cpi.t, cpi.impact, cpi.forecast.as_str()), (chrono::DateTime::parse_from_rfc3339("2026-11-10T13:30:00Z").unwrap().timestamp(), 3, "0.3%"));
        let names = |cfd: &str| -> Vec<&str> { ev.iter().filter(|e| e.matches(&currencies(cfd))).map(|e| e.title.as_str()).collect() };
        assert_eq!(names("XAUUSD"), vec!["CPI m/m", "OPEC Meetings"]);
        assert_eq!(names("EURUSD"), vec!["CPI m/m", "ECB President Speaks", "OPEC Meetings"]);
        assert_eq!(names("USDJPY"), vec!["Bank Holiday", "CPI m/m", "OPEC Meetings"]);
        assert_eq!(names("EURGBP"), vec!["ECB President Speaks", "OPEC Meetings"]);
        assert_eq!(currencies("NAS100"), vec!["USD"]);
        assert_eq!(currencies("BTCUSD"), vec!["USD"]);
        assert_eq!(currencies("GER40"), vec!["EUR"]);
        assert!(parse("{}").is_err());
    }
}
