//! Alerts sent to a Telegram chat through the person's own bot.
//!
//! The bot token is typed into the app, kept in memory, and written to disk only by the
//! encrypted logins store when "Remember" is ticked. It is never put into messages or errors.

use std::sync::mpsc::{channel, Receiver, Sender};

/// What a finished request reports back to the window.
pub enum Note {
    Sent,
    TestSent,
    Failed(String),
    Chat(String),
}

pub struct Telegram {
    pub token: String,
    pub chat: String,
    /// Send fired alerts to the chat.
    pub on: bool,
    pub remember: bool,
    pub busy: bool,
    tx: Sender<Note>,
    rx: Receiver<Note>,
}

/// A bot token looks like `123456:letters-digits_`; anything else is not sent anywhere.
pub fn valid_token(t: &str) -> bool {
    let mut it = t.splitn(2, ':');
    match (it.next(), it.next()) {
        (Some(a), Some(b)) => !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.len() >= 20 && b.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        _ => false,
    }
}

/// A chat is a number (negative for groups) or `@channelname`.
pub fn valid_chat(c: &str) -> bool {
    let body = c.strip_prefix('-').unwrap_or(c);
    (!body.is_empty() && body.chars().all(|x| x.is_ascii_digit())) || (c.len() > 1 && c.starts_with('@') && c[1..].chars().all(|x| x.is_ascii_alphanumeric() || x == '_'))
}

fn hide(text: String, token: &str) -> String {
    if token.is_empty() {
        text
    } else {
        text.replace(token, "***")
    }
}

fn call(token: &str, method: &str, form: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    if !valid_token(token) {
        return Err("The bot token does not look right (it is the line BotFather gives, like 123456:ABC…)".into());
    }
    let agent = crate::feeds::agent()?;
    let url = format!("https://api.telegram.org/bot{}/{}", token, method);
    let text = match agent.post(&url).send_form(form) {
        Ok(r) => r.into_string().map_err(|e| hide(e.to_string(), token))?,
        Err(ureq::Error::Status(code, r)) => {
            let body: serde_json::Value = serde_json::from_str(&r.into_string().unwrap_or_default()).unwrap_or(serde_json::Value::Null);
            return Err(format!("Telegram answered {}: {}", code, body["description"].as_str().unwrap_or("no details")));
        }
        Err(e) => return Err(hide(e.to_string(), token)),
    };
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn send(token: &str, chat: &str, text: &str) -> Result<(), String> {
    if !valid_chat(chat) {
        return Err("The chat id must be a number (or @channel)".into());
    }
    call(token, "sendMessage", &[("chat_id", chat), ("text", text)]).map(|_| ())
}

/// The chat of the newest message written to the bot.
fn find_chat(token: &str) -> Result<String, String> {
    let v = call(token, "getUpdates", &[("limit", "20")])?;
    v["result"]
        .as_array()
        .and_then(|a| a.iter().rev().find_map(|u| u["message"]["chat"]["id"].as_i64()))
        .map(|id| id.to_string())
        .ok_or_else(|| "No message found: write anything to your bot in Telegram, then press again".to_string())
}

impl Telegram {
    pub fn new(chat: String, on: bool, remember: bool) -> Telegram {
        let (tx, rx) = channel();
        Telegram { token: String::new(), chat, on, remember, busy: false, tx, rx }
    }

    pub fn ready(&self) -> bool {
        valid_token(self.token.trim()) && valid_chat(self.chat.trim())
    }

    fn spawn(&mut self, job: impl FnOnce(String, String) -> Note + Send + 'static) {
        let (token, chat, tx) = (self.token.trim().to_string(), self.chat.trim().to_string(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job(token, chat));
        });
    }

    /// A fired alert: sent only when switched on and filled in.
    pub fn notify(&mut self, text: String) {
        if self.on && self.ready() {
            self.spawn(move |t, c| match send(&t, &c, &text) {
                Ok(_) => Note::Sent,
                Err(e) => Note::Failed(e),
            });
        }
    }

    pub fn test(&mut self) {
        self.busy = true;
        self.spawn(|t, c| match send(&t, &c, "rdrflow terminal: test message. Alerts will arrive here.") {
            Ok(_) => Note::TestSent,
            Err(e) => Note::Failed(e),
        });
    }

    pub fn find(&mut self) {
        self.busy = true;
        self.spawn(|t, _| match find_chat(&t) {
            Ok(id) => Note::Chat(id),
            Err(e) => Note::Failed(e),
        });
    }

    pub fn poll(&mut self) -> Vec<Note> {
        let notes: Vec<Note> = self.rx.try_iter().collect();
        if notes.iter().any(|n| !matches!(n, Note::Sent)) {
            self.busy = false;
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_and_chat_are_checked_and_the_token_never_leaks() {
        let token = "123456789:AAEexampleExampleExample_example-123";
        assert!(valid_token(token));
        for bad in ["", "abc", "123456789:", "123:short", "12a:AAEexampleExampleExample_example", "123456789:AAEexample/../../ExampleExample"] {
            assert!(!valid_token(bad), "{}", bad);
        }
        for good in ["123456", "-1001234567890", "@my_channel"] {
            assert!(valid_chat(good), "{}", good);
        }
        for bad in ["", "-", "@", "12 34", "me"] {
            assert!(!valid_chat(bad), "{}", bad);
        }
        let err = hide(format!("https://api.telegram.org/bot{}/sendMessage: timed out", token), token);
        assert!(!err.contains(token) && err.contains("***"));
        // nothing leaves the computer while the fields are not filled in properly
        assert!(call("not a token", "sendMessage", &[]).is_err());
        let mut t = Telegram::new("123".into(), true, false);
        assert!(!t.ready());
        t.notify("x".into());
        assert!(t.poll().is_empty());
    }
}
