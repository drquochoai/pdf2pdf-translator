//! After a round of a run: which books go again by themselves, when, and when
//! to give up. Also the countdown before the PC sleeps / shuts down.
//!
//! By kind of trouble:
//! - no AI left because of network / overload / repeated errors: wait longer
//!   and longer (5 … 30 min) and wake the accounts up again;
//! - passages or scanned pages still missing while the AIs work: at once, but
//!   only while a round still adds something (`IDLE_BOOK`);
//! - a book that ended with an error: again once; the same error twice is
//!   for the user (damaged file, password…), so is a file that is gone;
//! - not logged in, plan used up with "wait for the limit" off: the user's.

use crate::pool::Health;
use crate::sys::{self, AfterRun};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A book of the last round that is not finished.
pub struct Unfinished {
    pub name: String,
    /// The error it ended with, if any.
    pub error: Option<String>,
    pub file_gone: bool,
    /// Only scanned pages are missing.
    pub only_scans: bool,
}

pub struct Plan {
    pub wait: Duration,
    pub why: String,
    /// The books to run again (those never reached run anyway).
    pub books: Vec<String>,
}

/// Rounds that added nothing before giving up: while the AIs answer, and
/// while none of them can be reached (about 5 hours).
const IDLE_BOOK: u32 = 2;
const IDLE_OUT: u32 = 12;

#[derive(Default)]
pub struct Again {
    idle: u32,
    errors: HashMap<String, String>,
}

impl Again {
    /// `gained`: passages, scanned pages and books finished in the last round;
    /// `waiting`: books not reached. `Err` = why nothing goes again.
    pub fn plan(&mut self, left: &[Unfinished], waiting: usize, gained: usize, h: &Health) -> Result<Plan, String> {
        self.idle = if gained > 0 { 0 } else { self.idle + 1 };
        let out = h.on > 0 && h.off == h.on;
        let mut why_not = String::new();
        let mut books = Vec::new();
        for b in left {
            let no = if b.file_gone {
                Some("không thấy file gốc")
            } else if let Some(e) = &b.error {
                let same = self.errors.insert(b.name.clone(), e.clone()).as_ref() == Some(e);
                same.then_some("lỗi cũ lặp lại, cần bạn xem")
            } else if b.only_scans && h.scan == 0 {
                Some("không tài khoản nào đang bật đọc trang scan")
            } else {
                None
            };
            match no {
                Some(n) => why_not = format!("{}: {n}", b.name),
                None => books.push(b.name.clone()),
            }
        }
        if books.is_empty() && waiting == 0 {
            return Err(why_not);
        }
        if out && h.revivable == 0 {
            return Err(h.reason.clone());
        }
        if self.idle > if out { IDLE_OUT } else { IDLE_BOOK } {
            return Err(if out { "AI vẫn lỗi sau nhiều giờ thử lại".into() } else { "AI trả lời nhiều lần vẫn không đạt".into() });
        }
        let (wait, why) = if out {
            let m = [5, 10, 20, 30][(self.idle.saturating_sub(1) as usize).min(3)];
            (Duration::from_secs(m * 60), format!("mọi AI đang lỗi ({})", h.reason))
        } else {
            (Duration::from_secs(if self.idle == 0 { 5 } else { 30 }), "còn phần chưa dịch được".to_string())
        };
        Ok(Plan { wait, why, books })
    }
}

/// Sleep / hibernate / shut down after a countdown any key stops.
pub fn after_run(a: AfterRun, awake: sys::KeepAwake) {
    use ratatui::crossterm::{event, terminal};
    use std::io::IsTerminal;
    if a == AfterRun::Nothing {
        return;
    }
    let secs: u64 = std::env::var("PDF2PDF_DEM_NGUOC").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    crate::say!("\nĐã lưu hết. Máy sẽ {} sau {secs} giây — bấm phím bất kỳ để HỦY.", a.label().to_uppercase());
    let keys = std::io::stdin().is_terminal() && terminal::enable_raw_mode().is_ok();
    // Keys typed before the question do not count.
    while keys && event::poll(Duration::ZERO).unwrap_or(false) {
        let _ = event::read();
    }
    let (t0, mut stopped) = (Instant::now(), false);
    while !stopped && t0.elapsed().as_secs() < secs {
        eprint!("\r  {:>3} giây … ", secs - t0.elapsed().as_secs());
        if !keys {
            std::thread::sleep(Duration::from_secs(1));
        } else if event::poll(Duration::from_millis(500)).unwrap_or(false) {
            stopped = matches!(event::read(), Ok(event::Event::Key(k)) if k.kind == event::KeyEventKind::Press);
        }
    }
    if keys {
        let _ = terminal::disable_raw_mode();
    }
    eprintln!();
    if stopped {
        crate::say!("Đã hủy — máy vẫn bật.");
        return;
    }
    drop(awake);
    match sys::power_down(a) {
        Ok(m) => crate::say!("{m}"),
        Err(e) => crate::say!("Không {} được: {e:#}", a.label()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(name: &str, error: Option<&str>) -> Unfinished {
        Unfinished { name: name.into(), error: error.map(Into::into), file_gone: false, only_scans: false }
    }
    fn health(on: usize, off: usize, revivable: usize) -> Health {
        Health { on, off, revivable, scan: on, reason: "x".into() }
    }

    #[test]
    fn missing_passages_go_again_while_it_helps() {
        let (mut a, h) = (Again::default(), health(2, 0, 0));
        for _ in 0..20 {
            assert_eq!(a.plan(&[book("a", None)], 0, 5, &h).unwrap().books, ["a"]);
        }
        assert!(a.plan(&[book("a", None)], 0, 0, &h).is_ok());
        assert!(a.plan(&[book("a", None)], 0, 0, &h).is_ok());
        assert!(a.plan(&[book("a", None)], 0, 0, &h).is_err());
        // Nothing left at all.
        assert!(Again::default().plan(&[], 0, 1, &h).is_err());
    }

    #[test]
    fn an_outage_waits_longer_and_a_login_does_not_wait() {
        let (mut a, out) = (Again::default(), health(2, 2, 1));
        let waits: Vec<u64> = (0..5).map(|_| a.plan(&[], 3, 0, &out).unwrap().wait.as_secs() / 60).collect();
        assert_eq!(waits, [5, 10, 20, 30, 30]);
        assert!(Again::default().plan(&[book("a", None)], 0, 9, &health(1, 1, 0)).is_err());
    }

    #[test]
    fn the_same_error_twice_is_for_the_user() {
        let (mut a, h) = (Again::default(), health(1, 0, 0));
        assert!(a.plan(&[book("a", Some("file đang mở"))], 0, 1, &h).is_ok());
        assert!(a.plan(&[book("a", Some("file đang mở"))], 0, 1, &h).is_err());
        let gone = Unfinished { file_gone: true, ..book("b", None) };
        assert!(a.plan(&[gone], 0, 1, &h).is_err());
        let scans = Unfinished { only_scans: true, ..book("c", None) };
        assert!(a.plan(&[scans], 0, 1, &Health { scan: 0, ..health(1, 0, 0) }).is_err());
    }
}
