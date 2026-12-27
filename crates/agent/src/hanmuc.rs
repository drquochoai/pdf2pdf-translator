//! Plan limits ("hạn mức") of subscription accounts: when they come back.
//!
//! A lane at its limit is paused until the limit resets, then it carries on
//! (a PC left on overnight finishes the book). The reset time comes from, in
//! this order:
//! - Claude: the usage endpoint behind `/usage` (5-hour and weekly windows),
//!   read with the account's own login (`.credentials.json`), the token sent
//!   through curl's stdin, never logged;
//! - Codex: the `rate_limits` the CLI wrote in its latest session log;
//! - the error message itself ("…|1735000000", "try again in 2 hours 13
//!   minutes", "resets 3am", "retry in 41s");
//! - none of these: the caller probes again later.

use crate::claude;
use crate::config::{self, AiCfg};
use chrono::{DateTime, Duration as Cd, Local, NaiveTime, TimeZone};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// One usage window of an account.
#[derive(Debug, Clone)]
pub struct Window {
    /// "5 giờ", "tuần", "tuần (Opus)"…
    pub name: String,
    pub percent: f64,
    pub resets: Option<DateTime<Local>>,
}

/// Where a lane's limits can be read.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub kind: String,
    pub login: Option<PathBuf>,
    /// The CLI itself (Codex is asked through it).
    pub exe: Option<PathBuf>,
}

impl Source {
    pub fn of(a: &AiCfg) -> Source {
        let given = (!a.chuong_trinh.trim().is_empty()).then(|| PathBuf::from(a.chuong_trinh.trim()));
        let exe = (a.loai == "codex").then(|| claude::find_exe(claude::Ai::Codex, given.as_deref()).ok()).flatten();
        Source { kind: a.loai.clone(), login: config::login_folder(a), exe }
    }
}

/// Windows of this account, if the service tells (Claude, Codex).
pub fn windows(src: &Source) -> Option<(Vec<Window>, String)> {
    let dir = src.login.as_deref()?;
    match src.kind.as_str() {
        "claude" => claude_usage(dir).map(|w| (w, "Claude /usage".to_string())),
        "codex" => src
            .exe
            .as_deref()
            .and_then(|exe| codex_live(exe, dir))
            .map(|w| (w, "Codex".to_string()))
            .or_else(|| codex_usage(dir)),
        _ => None,
    }
}

/// How much of the plan is left (%), the tightest window. Windows of another
/// model family (`model` = the lane's) do not count; one already reset is full.
pub fn left(windows: &[Window], model: &str) -> Option<f64> {
    let (now, model) = (Local::now(), model.to_lowercase());
    windows
        .iter()
        .filter(|w| {
            let n = w.name.to_lowercase();
            ["opus", "sonnet", "haiku", "fable"].iter().all(|m| !n.contains(m) || model.contains(m))
        })
        .map(|w| if w.resets.is_some_and(|t| t <= now) { 100.0 } else { (100.0 - w.percent).clamp(0.0, 100.0) })
        .min_by(f64::total_cmp)
}

/// Codex tells its limits through `codex app-server` (what its own `/status`
/// shows; no AI call, no token used). Our calls leave no session log
/// (`--ephemeral`), so the logs below only know older sessions.
fn codex_live(exe: &Path, home: &Path) -> Option<Vec<Window>> {
    use std::io::{BufRead, Write};
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.arg("app-server").env("CODEX_HOME", home).current_dir(std::env::temp_dir());
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&l) {
                if tx.send(v).is_err() {
                    break;
                }
            }
        }
    });
    let mut talk = || -> Option<Value> {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let hello = serde_json::json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "pdf2pdf", "version": env!("CARGO_PKG_VERSION")}}});
        writeln!(stdin, "{hello}").ok()?;
        loop {
            let v = rx.recv_timeout(end.checked_duration_since(std::time::Instant::now())?).ok()?;
            match v["id"].as_u64() {
                Some(1) => {
                    writeln!(stdin, "{}", serde_json::json!({"method": "initialized"})).ok()?;
                    writeln!(stdin, "{}", serde_json::json!({"id": 2, "method": "account/rateLimits/read"})).ok()?;
                }
                Some(2) => return Some(v["result"]["rateLimits"].clone()),
                _ => {}
            }
        }
    };
    let v = talk();
    let _ = child.kill();
    let _ = child.wait();
    Some(codex_windows(&v?)).filter(|w| !w.is_empty())
}

/// When the lane can work again after `msg` (a plan-limit error), and why.
pub fn reset_time(src: &Source, msg: &str) -> Option<(DateTime<Local>, String)> {
    let now = Local::now();
    if let Some((w, from)) = windows(src) {
        // Every exhausted window must have reset: the latest of them.
        let full: Vec<&Window> = w.iter().filter(|w| w.percent >= 99.0 && w.resets.is_some_and(|t| t > now)).collect();
        if let Some(last) = full.iter().max_by_key(|w| w.resets) {
            let names: Vec<&str> = full.iter().map(|w| w.name.as_str()).collect();
            return Some((last.resets.unwrap(), format!("hết hạn mức {} (theo {from})", names.join(" + "))));
        }
    }
    parse_reset(msg, now).map(|t| (t, "theo thông báo lỗi".to_string()))
}

fn rfc3339(v: &Value) -> Option<DateTime<Local>> {
    match v {
        Value::String(s) => DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Local)),
        Value::Number(n) => n.as_i64().and_then(|e| Local.timestamp_opt(e, 0).single()),
        _ => None,
    }
}

fn claude_usage(dir: &Path) -> Option<Vec<Window>> {
    let cred: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".credentials.json")).ok()?).ok()?;
    let token = cred["claudeAiOauth"]["accessToken"].as_str()?.to_string();
    let v = curl_get("https://api.anthropic.com/api/oauth/usage", &[("Authorization", &format!("Bearer {token}")), ("anthropic-beta", "oauth-2025-04-20")])?;
    Some(claude_windows(&v))
}

pub(crate) fn claude_windows(v: &Value) -> Vec<Window> {
    let names = [("five_hour", "5 giờ"), ("seven_day", "tuần"), ("seven_day_opus", "tuần (Opus)"), ("seven_day_sonnet", "tuần (Sonnet)")];
    let mut out = Vec::new();
    for (k, name) in names {
        if let Some(p) = v[k]["utilization"].as_f64() {
            out.push(Window { name: name.into(), percent: p, resets: rfc3339(&v[k]["resets_at"]) });
        }
    }
    // Newer replies also list every limit; take the ones not seen above.
    for l in v["limits"].as_array().into_iter().flatten() {
        let (Some(p), Some(kind)) = (l["percent"].as_f64(), l["kind"].as_str()) else { continue };
        let resets = rfc3339(&l["resets_at"]);
        if !out.iter().any(|w| w.resets == resets && (w.percent - p).abs() < 1.0) {
            out.push(Window { name: kind.replace('_', " "), percent: p, resets });
        }
    }
    out
}

/// GET with headers given on stdin (a token never shows in the process list).
fn curl_get(url: &str, headers: &[(&str, &str)]) -> Option<Value> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("curl");
    cmd.args(["-s", "-m", "15", "-H", "@-", url]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    {
        let mut stdin = child.stdin.take()?;
        for (k, v) in headers {
            writeln!(stdin, "{k}: {v}").ok()?;
        }
    }
    let out = child.wait_with_output().ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    (v.get("error").is_none()).then_some(v)
}

/// The latest `rate_limits` Codex wrote in its session logs (sessions/Y/M/D/*.jsonl).
fn codex_usage(home: &Path) -> Option<(Vec<Window>, String)> {
    let newest = |d: &Path| -> Option<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).ok()?.flatten().map(|e| e.path()).collect();
        v.sort();
        v.pop()
    };
    let mut dir = home.join("sessions");
    for _ in 0..3 {
        dir = newest(&dir)?;
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect();
    files.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    let file = files.pop()?;
    let when: DateTime<Local> = std::fs::metadata(&file).and_then(|m| m.modified()).ok()?.into();
    let text = std::fs::read_to_string(&file).ok()?;
    let at = text.rfind("\"rate_limits\":{")?;
    let mut de = serde_json::Deserializer::from_str(&text[at + "\"rate_limits\":".len()..]).into_iter::<Value>();
    let v = de.next()?.ok()?;
    Some((codex_windows(&v), format!("phiên Codex gần nhất lúc {}", when.format("%d/%m %H:%M"))))
}

pub(crate) fn codex_windows(v: &Value) -> Vec<Window> {
    let mut out = Vec::new();
    for k in ["primary", "secondary"] {
        let w = &v[k];
        let Some(p) = w["used_percent"].as_f64().or_else(|| w["usedPercent"].as_f64()) else { continue };
        let mins = w["window_minutes"].as_u64().or_else(|| w["windowDurationMins"].as_u64()).unwrap_or(0);
        let name = match mins {
            0 => k.to_string(),
            300 => "5 giờ".into(),
            10080 => "tuần".into(),
            m if m % 1440 == 0 => format!("{} ngày", m / 1440),
            m => format!("{} giờ", m / 60),
        };
        let resets = rfc3339(&w["resets_at"]).or_else(|| rfc3339(&w["resetsAt"])).or_else(|| w["resets_in_seconds"].as_i64().map(|s| Local::now() + Cd::seconds(s)));
        out.push(Window { name, percent: p, resets });
    }
    out
}

/// The reset time a limit message gives, if any.
pub fn parse_reset(msg: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let m = msg.to_lowercase();
    // Claude: "Claude AI usage limit reached|1735000000".
    for part in m.split('|').skip(1) {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.len() == 10 {
            if let Some(t) = Local.timestamp_opt(digits.parse().ok()?, 0).single().filter(|t| *t > now) {
                return Some(t);
            }
        }
    }
    for mark in ["try again in", "retry in", "retry after", "reset after", "resets in", "reset in", "available in", "again in"] {
        for (i, _) in m.match_indices(mark) {
            if let Some(d) = parse_duration(&m[i + mark.len()..]) {
                return Some(now + d);
            }
        }
    }
    for mark in ["resets at", "reset at", "try again at", "resets", "reset"] {
        for (i, _) in m.match_indices(mark) {
            if let Some(t) = parse_clock(&m[i + mark.len()..], now) {
                return Some(t);
            }
        }
    }
    None
}

/// "4 days 2 hours 10 minutes", "2h 13m", "1h2m3s", "41.2s", "5 minutes".
fn parse_duration(s: &str) -> Option<Cd> {
    let mut total = 0f64;
    let mut rest = s.trim_start();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        rest = rest.strip_prefix("and ").unwrap_or(rest);
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if n.is_empty() {
            break;
        }
        let Ok(x) = n.trim_end_matches('.').parse::<f64>() else { break };
        rest = rest[n.len()..].trim_start();
        let unit: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        let secs = match unit.as_str() {
            "d" | "day" | "days" => 86400.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "ms" => 0.001,
            _ => break,
        };
        total += x * secs;
        rest = &rest[unit.len()..];
    }
    (total >= 1.0).then(|| Cd::seconds(total.ceil() as i64))
}

/// "3am", " at 3:20 pm", "15:00" → its next time on this machine's clock.
fn parse_clock(s: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || c == ':' || c == '·');
    let s = s.strip_prefix("at ").unwrap_or(s);
    let h: String = s.chars().take_while(char::is_ascii_digit).collect();
    if h.is_empty() || h.len() > 2 {
        return None;
    }
    let mut rest = &s[h.len()..];
    let mut min = 0u32;
    let mut colon = false;
    if let Some(r) = rest.strip_prefix(':') {
        let mm: String = r.chars().take_while(char::is_ascii_digit).collect();
        if mm.len() != 2 {
            return None;
        }
        min = mm.parse().ok()?;
        rest = &r[2..];
        colon = true;
    }
    let rest = rest.trim_start();
    let mut hour: u32 = h.parse().ok()?;
    if rest.starts_with("am") || rest.starts_with("a.m") {
        hour %= 12;
    } else if rest.starts_with("pm") || rest.starts_with("p.m") {
        hour = hour % 12 + 12;
    } else if !colon {
        return None;
    }
    let t = NaiveTime::from_hms_opt(hour, min, 0)?;
    let mut day = now.date_naive();
    for _ in 0..2 {
        if let Some(at) = Local.from_local_datetime(&day.and_time(t)).earliest().filter(|at| *at > now) {
            return Some(at);
        }
        day = day.succ_opt()?;
    }
    None
}

/// "còn 4 giờ 12 phút" / "còn 35 phút".
pub fn left_vi(t: DateTime<Local>) -> String {
    if t <= Local::now() {
        return "đã hồi".into();
    }
    let m = (t - Local::now()).num_minutes().max(0);
    let (d, h, mi) = (m / 1440, m / 60 % 24, m % 60);
    match (d, h) {
        (0, 0) => format!("còn {mi} phút"),
        (0, _) => format!("còn {h} giờ {mi:02} phút"),
        _ => format!("còn {d} ngày {h} giờ"),
    }
}

/// "00:21" today / "00:21 27/12" another day.
pub fn when_vi(t: DateTime<Local>) -> String {
    if t.date_naive() == Local::now().date_naive() {
        t.format("%H:%M").to_string()
    } else {
        t.format("%H:%M %d/%m").to_string()
    }
}

/// `pdf2pdf han-muc`: every subscription account and its windows.
pub fn print_report(accounts: &[AiCfg]) {
    for a in accounts {
        let on = if a.bat { "BẬT" } else { "tắt" };
        print!("[{on}] {} ({}): ", a.ten, a.loai);
        if !matches!(a.loai.as_str(), "claude" | "codex") {
            println!("dịch vụ không cho biết hạn mức — hết thì máy thử lại định kỳ.");
            continue;
        }
        match windows(&Source::of(a)) {
            Some((w, from)) if !w.is_empty() => {
                println!("(theo {from})");
                for x in w {
                    let r = x.resets.map(|t| format!(" · hồi lúc {} ({})", when_vi(t), left_vi(t))).unwrap_or_default();
                    let full = if x.percent >= 99.0 { "  ← HẾT" } else { "" };
                    println!("    {:<14} đã dùng {:>3.0}%{r}{full}", x.name, x.percent);
                }
            }
            _ => println!("chưa đọc được (chưa đăng nhập, hoặc chưa có phiên nào)."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.from_local_datetime(&chrono::NaiveDate::from_ymd_opt(2026, 12, 26).unwrap().and_hms_opt(h, m, 0).unwrap()).unwrap()
    }

    #[test]
    fn reset_times_from_messages() {
        let now = at(22, 0);
        assert_eq!(parse_reset("Claude AI usage limit reached|1798330199", now).unwrap().timestamp(), 1798330199);
        let t = parse_reset("You've hit your usage limit. Upgrade to Pro or try again in 2 hours 13 minutes.", now).unwrap();
        assert_eq!(t, now + Cd::minutes(133));
        assert_eq!(parse_reset("try again in 4 days 2 hours", now).unwrap(), now + Cd::hours(98));
        assert_eq!(parse_reset("Please retry in 41.2s.", now).unwrap(), now + Cd::seconds(42));
        assert_eq!(parse_reset("quota will reset after 1h2m3s", now).unwrap(), now + Cd::seconds(3723));
        // Clock times: the next one (tomorrow when already past).
        assert_eq!(parse_reset("You've hit your limit · resets 3am (Asia/Saigon)", now).unwrap(), at(3, 0) + Cd::days(1));
        assert_eq!(parse_reset("5-hour limit reached ∙ resets 11:30pm", now).unwrap(), at(23, 30));
        assert_eq!(parse_reset("limit, resets at 23:05", now).unwrap(), at(23, 5));
        assert!(parse_reset("usage limit reached", now).is_none());
        assert!(parse_reset("resets 5 hours", now).is_none());
    }

    #[test]
    fn usage_replies() {
        let v: Value = serde_json::from_str(r#"{"five_hour":{"utilization":100.0,"resets_at":"2030-01-01T17:20:00+00:00"},
            "seven_day":{"utilization":14.0,"resets_at":"2030-01-05T07:00:00+00:00"},"seven_day_opus":null,
            "limits":[{"kind":"session","percent":100,"resets_at":"2030-01-01T17:20:00+00:00"},{"kind":"weekly_all","percent":14,"resets_at":"2030-01-05T07:00:00+00:00"}]}"#).unwrap();
        let w = claude_windows(&v);
        assert_eq!(w.len(), 2, "{w:?}");
        assert_eq!(w[0].name, "5 giờ");
        assert!(w[0].percent >= 99.0 && w[0].resets.is_some());
        let v: Value = serde_json::from_str(r#"{"primary":{"used_percent":100.0,"window_minutes":300,"resets_at":1797961026},"secondary":{"used_percent":35.0,"window_minutes":10080,"resets_at":1798330199}}"#).unwrap();
        let w = codex_windows(&v);
        assert_eq!((w[0].name.as_str(), w[1].name.as_str()), ("5 giờ", "tuần"));
        assert_eq!(w[1].resets.unwrap().timestamp(), 1798330199);
        // The app-server's spelling.
        let v: Value = serde_json::from_str(r#"{"primary":{"usedPercent":3,"windowDurationMins":300,"resetsAt":4102444800},"secondary":{"usedPercent":60,"windowDurationMins":10080,"resetsAt":4102444800}}"#).unwrap();
        assert_eq!(left(&codex_windows(&v), "codex"), Some(40.0));
    }

    #[test]
    fn what_is_left_is_the_tightest_window_that_counts() {
        let w = |name: &str, percent: f64, mins: i64| Window { name: name.into(), percent, resets: Some(Local::now() + Cd::minutes(mins)) };
        let all = [w("5 giờ", 20.0, 60), w("tuần", 70.0, 900), w("tuần (Opus)", 100.0, 900)];
        assert_eq!(left(&all, "claude-haiku-5-5"), Some(30.0));
        assert_eq!(left(&all, "claude-opus-5-6"), Some(0.0));
        assert_eq!(left(&[w("5 giờ", 90.0, -5)], "m"), Some(100.0));
        assert_eq!(left(&[], "m"), None);
    }
}
