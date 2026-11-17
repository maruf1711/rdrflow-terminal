//! Command-line probe for the Rithmic R|Protocol client.
//!
//!   rithmic_probe systems [url]
//!   rithmic_probe bars <url> <system> <user> <password> <exchange> <symbol-or-root> [period_secs]
//!   rithmic_probe bars <url> <exchange> <symbol-or-root> [period_secs]
//!       (credentials from RITHMIC_SYSTEM / RITHMIC_USER / RITHMIC_PASSWORD)
//!
//! The password is never printed.

#[path = "../pb.rs"]
mod pb;
#[path = "../rithmic.rs"]
mod rithmic;

use rithmic::{RBar, RithmicClient, RithmicConfig, RithmicEvent};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_URL: &str = "wss://rituz00100.rithmic.com:443";

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!("  rithmic_probe systems [url]                       (default {DEFAULT_URL})");
    eprintln!("  rithmic_probe bars <url> <system> <user> <password> <exchange> <symbol-or-root> [period_secs]");
    eprintln!("  rithmic_probe bars <url> <exchange> <symbol-or-root> [period_secs]");
    eprintln!("  rithmic_probe search <url> <exchange|*> <text>");
    eprintln!("  rithmic_probe scan <url> [EXCHANGE:SYMBOL ...]   (default: ES, NQ, YM, CL, GC)");
    eprintln!("      with RITHMIC_SYSTEM / RITHMIC_USER / RITHMIC_PASSWORD set in the environment");
    std::process::exit(2);
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn fmt_time(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| t.to_string())
}

fn print_bar(b: &RBar) {
    println!(
        "  {}  O {:<10} H {:<10} L {:<10} C {:<10} vol {:<8} bid {:<8} ask {:<8} trades {}",
        fmt_time(b.t), b.o, b.h, b.l, b.c, b.volume, b.bid_volume, b.ask_volume, b.trades
    );
}

/// A product root ("GC", "ES") has no contract month; a contract ("GCZ6", "ESZ6") ends in a digit.
fn looks_like_root(symbol: &str) -> bool {
    !symbol.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false)
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("systems") => systems(args.get(1).map(String::as_str).unwrap_or(DEFAULT_URL)),
        Some("bars") => bars(&args[1..]),
        Some("search") => search(&args[1..]),
        Some("scan") => scan(&args[1..]),
        _ => usage(),
    }
}

fn systems(url: &str) {
    println!("Requesting system list from {url} …");
    match RithmicClient::list_systems(url) {
        Ok(list) => {
            println!("{} system(s):", list.len());
            for s in list {
                println!("  {s}");
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

/// Connects and waits until both plants are logged in (exits on failure).
fn login(url: String, system: String, user: String, password: String) -> RithmicClient {
    println!("Connecting to {url} (system \"{system}\", user \"{user}\") …");
    let client = RithmicClient::connect(RithmicConfig {
        url,
        system,
        user,
        password,
        app_name: "rdrflow terminal probe".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    });

    // 1. wait for both plants
    let mut logged_in = 0;
    let mut failed = false;
    let deadline = Instant::now() + Duration::from_secs(45);
    while logged_in < 2 && Instant::now() < deadline {
        match client.rx.recv_timeout(Duration::from_millis(250)) {
            Ok(RithmicEvent::Status(s)) => println!("[status] {s}"),
            Ok(RithmicEvent::LoggedIn { plant, fcm_id, ib_id, heartbeat_secs }) => {
                println!("[login]  {plant} plant: fcm_id={fcm_id} ib_id={ib_id} heartbeat={heartbeat_secs}s");
                logged_in += 1;
            }
            Ok(RithmicEvent::Error(e)) => {
                println!("[ERROR]  {e}");
                failed = true;
            }
            Ok(RithmicEvent::Closed) => {
                println!("[closed]");
                std::process::exit(1);
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => std::process::exit(1),
        }
    }
    if logged_in < 2 {
        if !failed {
            println!("[ERROR]  timed out waiting for login");
        }
        finish(&client, 1);
    }
    client
}

/// `search <url> <exchange> <text>`: lists every instrument whose symbol contains the text.
fn search(a: &[String]) {
    if a.len() < 3 {
        usage()
    }
    let (Some(system), Some(user), Some(password)) = (env("RITHMIC_SYSTEM"), env("RITHMIC_USER"), env("RITHMIC_PASSWORD")) else {
        eprintln!("error: RITHMIC_SYSTEM, RITHMIC_USER and RITHMIC_PASSWORD must all be set");
        usage()
    };
    let client = login(a[0].clone(), system, user, password);
    let exchange = if a[1] == "*" { "" } else { a[1].as_str() };
    println!("Searching symbols containing \"{}\" on {} …", a[2], if exchange.is_empty() { "all exchanges" } else { exchange });
    client.search(&a[2], exchange);
    match wait_for(&client, 30, |e| match e {
        RithmicEvent::Symbols { rows, .. } => Some(rows.clone()),
        _ => None,
    }) {
        Some(rows) => {
            println!("{} instrument(s):", rows.len());
            for r in rows {
                println!("  {:<14} {:<8} {:<10} {:<8} {:<10} {}", r.symbol, r.exchange, r.kind, r.product, r.expiry, r.name);
            }
            finish(&client, 0)
        }
        None => finish(&client, 1),
    }
}

/// `scan <url> [EXCHANGE:SYMBOL ...]`: for each product asks the front month, then history
/// (1-minute bars for 2 days and daily bars for 30 days) by the bare root and by the contract.
fn scan(a: &[String]) {
    if a.is_empty() {
        usage()
    }
    let (Some(system), Some(user), Some(password)) = (env("RITHMIC_SYSTEM"), env("RITHMIC_USER"), env("RITHMIC_PASSWORD")) else {
        eprintln!("error: RITHMIC_SYSTEM, RITHMIC_USER and RITHMIC_PASSWORD must all be set");
        usage()
    };
    let defaults = ["CME:ES", "CME:NQ", "CBOT:YM", "NYMEX:CL", "COMEX:GC"];
    let list: Vec<(String, String)> = if a.len() > 1 { a[1..].to_vec() } else { defaults.iter().map(|s| s.to_string()).collect() }
        .iter()
        .filter_map(|s| s.split_once(':').map(|(e, y)| (e.to_string(), y.to_string())))
        .collect();
    let client = login(a[0].clone(), system, user, password);
    let now = now_unix();
    let mut req = 100u64;
    let mut summary: Vec<String> = Vec::new();
    for (exchange, root) in &list {
        println!("--- {root}@{exchange}");
        client.front_month(root, exchange);
        let front = wait_for(&client, 20, |e| match e {
            RithmicEvent::FrontMonth { symbol, .. } => Some(symbol.clone()),
            _ => None,
        });
        let mut symbols = vec![root.clone()];
        match &front {
            Some(f) => {
                println!("[front]  {root} -> {f}");
                symbols.push(f.clone());
            }
            None => println!("[front]  none"),
        }
        for sym in &symbols {
            for (label, period, days) in [("1m/2d", 60i64, 2i64), ("1d/30d", 86_400, 30)] {
                req += 1;
                let id = req;
                client.time_bars(id, sym, exchange, period, now - days * 86_400, now);
                let got = wait_for(&client, 60, |e| match e {
                    RithmicEvent::TimeBars { req, bars, .. } if *req == id => Some(bars.clone()),
                    _ => None,
                });
                let line = match got {
                    Some(bars) => match bars.last() {
                        Some(b) => format!("{sym}@{exchange} {label}: {} bars, last {} close {}", bars.len(), fmt_time(b.t), b.c),
                        None => format!("{sym}@{exchange} {label}: 0 bars"),
                    },
                    None => format!("{sym}@{exchange} {label}: failed (see the error above)"),
                };
                println!("{line}");
                summary.push(line);
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
    println!("=== summary");
    for l in &summary {
        println!("  {l}");
    }
    finish(&client, 0)
}

fn bars(a: &[String]) {
    let (url, system, user, password, exchange, symbol, period) = if a.len() >= 6 {
        (a[0].clone(), a[1].clone(), a[2].clone(), a[3].clone(), a[4].clone(), a[5].clone(), a.get(6))
    } else if a.len() >= 3 {
        match (env("RITHMIC_SYSTEM"), env("RITHMIC_USER"), env("RITHMIC_PASSWORD")) {
            (Some(s), Some(u), Some(p)) => (a[0].clone(), s, u, p, a[1].clone(), a[2].clone(), a.get(3)),
            _ => {
                eprintln!("error: RITHMIC_SYSTEM, RITHMIC_USER and RITHMIC_PASSWORD must all be set for the short form");
                usage()
            }
        }
    } else {
        usage()
    };
    let period_secs: i64 = period.and_then(|p| p.parse().ok()).filter(|p| *p > 0).unwrap_or(60);

    let client = login(url, system, user, password);

    // 2. resolve the front month for a product root
    let (mut symbol, mut exchange) = (symbol, exchange);
    if looks_like_root(&symbol) {
        println!("Resolving front month for {symbol}@{exchange} …");
        client.front_month(&symbol, &exchange);
        match wait_for(&client, 20, |e| match e {
            RithmicEvent::FrontMonth { root, exchange, symbol } => Some((root.clone(), exchange.clone(), symbol.clone())),
            _ => None,
        }) {
            Some((root, ex, sym)) => {
                println!("[front]  {root} -> {sym}@{ex}");
                symbol = sym;
                exchange = ex;
            }
            // Rithmic support: history can be asked by the continuous symbol, i.e. the bare root.
            None => println!("[front]  no front month — asking for {symbol}@{exchange} as a continuous symbol"),
        }
    }

    // 3. last two days of bars
    let to = now_unix();
    let from = to - 2 * 86_400;
    println!("Requesting {period_secs}s bars for {symbol}@{exchange}, {} .. {} …", fmt_time(from), fmt_time(to));
    client.time_bars(1, &symbol, &exchange, period_secs, from, to);
    match wait_for(&client, 90, |e| match e {
        RithmicEvent::TimeBars { req: 1, bars, .. } => Some(bars.clone()),
        _ => None,
    }) {
        Some(bars) => {
            println!("[bars]   {} bar(s)", bars.len());
            let n = bars.len();
            for b in bars.iter().take(3) {
                print_bar(b);
            }
            if n > 6 {
                println!("  …");
            }
            for b in bars.iter().skip(n.saturating_sub(3).max(3.min(n))) {
                print_bar(b);
            }
            if let Some(last) = bars.last() {
                println!("  last bar opens {}s before the request end", to - last.t);
            }
        }
        None => finish(&client, 1),
    }

    // 4. ten seconds of live data
    println!("Subscribing to {symbol}@{exchange} for 10 s …");
    client.subscribe(&symbol, &exchange);
    client.subscribe_bars(&symbol, &exchange, period_secs);
    let (mut trades, mut quotes, mut live_bars) = (0u32, 0u32, 0u32);
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        match client.rx.recv_timeout(Duration::from_millis(200)) {
            Ok(RithmicEvent::Trade { trade, .. }) => {
                trades += 1;
                if trades <= 40 {
                    let side = match trade.buy_aggressor {
                        Some(true) => "BUY ",
                        Some(false) => "SELL",
                        None => "?   ",
                    };
                    println!(
                        "[trade]  {}.{:06} {side} {} x {}",
                        fmt_time(trade.t_ns.div_euclid(1_000_000_000)),
                        trade.t_ns.rem_euclid(1_000_000_000) / 1_000,
                        trade.price,
                        trade.size
                    );
                }
            }
            Ok(RithmicEvent::Bbo { bid, bid_size, ask, ask_size, .. }) => {
                quotes += 1;
                if quotes <= 40 {
                    println!("[bbo]    {bid_size} @ {bid}  |  {ask} @ {ask_size}");
                }
            }
            Ok(RithmicEvent::LiveBar { period_secs, bar, .. }) => {
                live_bars += 1;
                print!("[bar]  ");
                print_bar(&bar);
                // ~0 when RBar::t really is the bar open; about +/- one period if the
                // marker convention (rithmic::TIME_BAR_MARKER_IS_CLOSE) is wrong.
                println!("         live-bar lag: now - (open + period) = {}s", now_unix() - (bar.t + period_secs));
            }
            Ok(RithmicEvent::Status(s)) => println!("[status] {s}"),
            Ok(RithmicEvent::Error(e)) => println!("[ERROR]  {e}"),
            Ok(RithmicEvent::Closed) => {
                println!("[closed]");
                std::process::exit(1);
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => std::process::exit(1),
        }
    }
    println!("Received {trades} trade(s), {quotes} BBO update(s), {live_bars} live bar(s).");
    client.unsubscribe(&symbol, &exchange);
    client.unsubscribe_bars(&symbol, &exchange, period_secs);
    finish(&client, 0);
}

/// Pumps events until `pick` returns a value. Returns None on Error/Closed/timeout.
fn wait_for<T>(client: &RithmicClient, secs: u64, pick: impl Fn(&RithmicEvent) -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        match client.rx.recv_timeout(Duration::from_millis(250)) {
            Ok(e) => {
                if let Some(v) = pick(&e) {
                    return Some(v);
                }
                match e {
                    RithmicEvent::Status(s) => println!("[status] {s}"),
                    RithmicEvent::Error(e) => {
                        println!("[ERROR]  {e}");
                        return None;
                    }
                    RithmicEvent::Closed => {
                        println!("[closed]");
                        return None;
                    }
                    _ => {}
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return None,
        }
    }
    println!("[ERROR]  timed out");
    None
}

/// Disconnects, waits for Closed (printing whatever else arrives) and exits.
fn finish(client: &RithmicClient, code: i32) -> ! {
    client.disconnect();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        match client.rx.recv_timeout(Duration::from_millis(250)) {
            Ok(RithmicEvent::Status(s)) => println!("[status] {s}"),
            Ok(RithmicEvent::Error(e)) => println!("[ERROR]  {e}"),
            Ok(RithmicEvent::Closed) => {
                println!("[closed]");
                break;
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    std::process::exit(code);
}
