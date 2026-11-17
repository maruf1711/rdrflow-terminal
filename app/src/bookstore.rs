//! The order book kept on disk, so that the depth heatmap has a past when the terminal starts.
//! One file per future and UTC day, written by appending; old days are deleted.

use crate::app::BookSnap;
use std::io::Write;
use std::path::PathBuf;

/// Days of order book kept on disk and read back.
pub const KEEP_DAYS: i64 = 5;
/// Most levels of one look kept, nearest the middle first.
pub const MOST_LEVELS: usize = 240;

fn dir() -> PathBuf {
    crate::feeds::app_dir().join("book")
}

fn file(dir: &std::path::Path, symbol: &str, day: i64) -> PathBuf {
    let name: String = symbol.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    dir.join(format!("{}-{}.bin", name, day))
}

/// One look as bytes: time, middle, number of levels, then (ticks from the middle, size) each.
pub fn encode(s: &BookSnap, out: &mut Vec<u8>) {
    let levels: Vec<&(i64, f32)> = s.levels.iter().filter(|l| (l.0 - s.mid).abs() < i32::MAX as i64 && l.1.is_finite()).take(MOST_LEVELS).collect();
    out.extend_from_slice(&s.t.to_le_bytes());
    out.extend_from_slice(&s.mid.to_le_bytes());
    out.extend_from_slice(&(levels.len() as u16).to_le_bytes());
    for l in levels {
        out.extend_from_slice(&((l.0 - s.mid) as i32).to_le_bytes());
        out.extend_from_slice(&l.1.to_le_bytes());
    }
}

/// The looks in a file's bytes. A cut-off last record (the terminal was closed while writing)
/// is left out.
pub fn decode(b: &[u8]) -> Vec<BookSnap> {
    let mut out = Vec::new();
    let mut k = 0;
    while k + 18 <= b.len() {
        let t = i64::from_le_bytes(b[k..k + 8].try_into().unwrap());
        let mid = i64::from_le_bytes(b[k + 8..k + 16].try_into().unwrap());
        let n = u16::from_le_bytes(b[k + 16..k + 18].try_into().unwrap()) as usize;
        k += 18;
        if n > MOST_LEVELS || k + n * 8 > b.len() {
            break;
        }
        let mut levels = Vec::with_capacity(n);
        for j in 0..n {
            let at = k + j * 8;
            let off = i32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as i64;
            let size = f32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap());
            levels.push((mid + off, size));
        }
        k += n * 8;
        out.push(BookSnap { t, mid, levels });
    }
    out
}

fn load_from(dir: &std::path::Path, symbol: &str, now: i64) -> Vec<BookSnap> {
    let today = now.div_euclid(86_400);
    let mut out: Vec<BookSnap> = Vec::new();
    for day in today - KEEP_DAYS + 1..=today {
        if let Ok(b) = std::fs::read(file(dir, symbol, day)) {
            // never back in time: a clock set back must not scramble the picture
            for s in decode(&b) {
                if s.t <= now + 60 && out.last().map(|l| s.t > l.t).unwrap_or(true) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// What was kept of this future's book over the last days, oldest first.
pub fn load(symbol: &str, now: i64) -> Vec<BookSnap> {
    load_from(&dir(), symbol, now)
}

fn append_to(dir: &std::path::Path, symbol: &str, day: i64, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::OpenOptions::new().create(true).append(true).open(file(dir, symbol, day))?.write_all(bytes)
}

/// Adds encoded looks to the day's file.
pub fn append(symbol: &str, day: i64, bytes: &[u8]) -> std::io::Result<()> {
    append_to(&dir(), symbol, day, bytes)
}

/// Deletes the files of days that are no longer read.
pub fn clean(now: i64) {
    let oldest = now.div_euclid(86_400) - KEEP_DAYS;
    let Ok(list) = std::fs::read_dir(dir()) else { return };
    for e in list.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let day = name.strip_suffix(".bin").and_then(|n| n.rsplit('-').next()).and_then(|d| d.parse::<i64>().ok());
        if day.map(|d| d <= oldest).unwrap_or(false) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_book_survives_the_disk() {
        let a = BookSnap { t: 86_400 * 100 + 5, mid: 646_400, levels: vec![(646_399, 1.5), (646_401, 0.25), (646_500, 7.0)] };
        let b = BookSnap { t: 86_400 * 101 + 9, mid: 646_410, levels: vec![(646_409, 2.0)] };
        let (mut one, mut two) = (Vec::new(), Vec::new());
        encode(&a, &mut one);
        encode(&b, &mut two);
        let back = decode(&one);
        assert_eq!((back.len(), back[0].t, back[0].mid, back[0].levels.clone()), (1, a.t, a.mid, a.levels.clone()));
        // a record cut off in the middle is dropped, the ones before it stay
        let mut cut = one.clone();
        cut.extend_from_slice(&two[..two.len() - 3]);
        assert_eq!(decode(&cut).len(), 1);
        // two days on disk come back in order; a day too old is not read
        let dir = std::env::temp_dir().join(format!("rdrflow-book-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        append_to(&dir, "BTC/USDT", 100, &one).unwrap();
        append_to(&dir, "BTC/USDT", 101, &two).unwrap();
        append_to(&dir, "BTC/USDT", 101, &two).unwrap();
        let got = load_from(&dir, "BTC/USDT", 86_400 * 101 + 100);
        assert_eq!(got.iter().map(|s| s.t).collect::<Vec<_>>(), vec![a.t, b.t]);
        assert_eq!(load_from(&dir, "BTC/USDT", 86_400 * (101 + KEEP_DAYS) + 100).len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
