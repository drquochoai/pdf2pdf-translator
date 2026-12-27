//! A run as it goes (`sach`): the run screen, the progress line, and what
//! can be changed while AI calls are out.
//!
//! - Messages go through `say!`: on the run screen they land in its log
//!   panel; on a plain console they clear the progress line first, so the
//!   line is redrawn in place instead of one new line a second.
//! - Stop without waste: `pause` holds new calls, `drain` (Ctrl+C once) ends
//!   the run, `skip` leaves the current book. In every case the calls
//!   already out come back and are saved first (`pool::run` checks `halt` /
//!   `paused` before taking a job, never in the middle of one).
//! - The settings files are watched: a change made in the settings screen
//!   (another window, `C` on the run screen) reaches the running lanes in
//!   seconds (`Pool::apply`); book settings and the book list are read again
//!   before each book.

use crate::config::{self, Config};
use crate::pool::{LaneRow, Pool};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::{cursor, execute, queue, style, terminal};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Gauge, Paragraph, Row, Table};
use ratatui::{Frame, Terminal};
use std::collections::{HashSet, VecDeque};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// `eprintln!` for anything said during a run (see the module notes).
#[macro_export]
macro_rules! say {
    () => {
        $crate::live::say("")
    };
    ($($t:tt)*) => {
        $crate::live::say(&format!($($t)*))
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BookState {
    Wait,
    Run,
    Done,
    Left,
    Error,
    Skip,
}

#[derive(Clone, Debug)]
pub struct BookRow {
    pub name: String,
    pub state: BookState,
    pub note: String,
}

#[derive(Default)]
struct Phase {
    what: String,
    done: usize,
    total: usize,
    t0: Option<Instant>,
    /// Last time the plain progress line was drawn.
    drawn: Option<Instant>,
}

#[derive(Default)]
struct State {
    books: Vec<BookRow>,
    current: Option<String>,
    phase: Phase,
    logs: VecDeque<(String, String)>,
    /// Every message of the run, printed again after the screen closes.
    all_logs: Vec<String>,
    skipped: HashSet<String>,
    pool: Option<Arc<Pool>>,
    /// The book settings as last read by the watcher (`None` outside `sach`).
    cfg: Option<Config>,
}

static ST: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
static PAUSE: AtomicBool = AtomicBool::new(false);
static DRAIN: AtomicBool = AtomicBool::new(false);
static SKIP_NOW: AtomicBool = AtomicBool::new(false);
static SCREEN: AtomicBool = AtomicBool::new(false);
/// A plain progress line is on screen (not ended by a new line).
static LINE: AtomicBool = AtomicBool::new(false);
static CTRL_C: AtomicU8 = AtomicU8::new(0);

fn st() -> std::sync::MutexGuard<'static, State> {
    ST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Print a message of the run (see `say!`).
pub fn say(msg: &str) {
    if SCREEN.load(Relaxed) {
        let now = chrono::Local::now().format("%H:%M:%S").to_string();
        let mut s = st();
        for l in msg.trim_matches('\n').lines() {
            s.all_logs.push(format!("{now} {l}"));
            s.logs.push_back((now.clone(), l.to_string()));
        }
        while s.logs.len() > 300 {
            s.logs.pop_front();
        }
        return;
    }
    let mut e = std::io::stderr();
    if LINE.swap(false, Relaxed) {
        let _ = queue!(e, cursor::MoveToColumn(0), terminal::Clear(terminal::ClearType::CurrentLine));
        let _ = writeln!(e, "{}", msg.trim_start_matches('\n'));
    } else {
        let _ = writeln!(e, "{msg}");
    }
    let _ = e.flush();
}

// ---------- control ----------

/// Take no new AI call now (stop or leave the book; calls out still come back).
pub fn halt() -> bool {
    DRAIN.load(Relaxed) || SKIP_NOW.load(Relaxed)
}
#[cfg(test)]
pub fn set_drain(on: bool) {
    DRAIN.store(on, Relaxed);
}
pub fn paused() -> bool {
    PAUSE.load(Relaxed)
}
pub fn draining() -> bool {
    DRAIN.load(Relaxed)
}
/// The current book is being left (asked on the run screen).
pub fn leaving_book() -> bool {
    SKIP_NOW.load(Relaxed)
}

pub fn set_pool(p: Arc<Pool>) {
    st().pool = Some(p);
}

/// The book list as it is now; books already met keep their state.
pub fn set_books(names: &[String]) {
    let mut s = st();
    let skipped = s.skipped.clone();
    let mut rows: Vec<BookRow> = s.books.iter().filter(|b| b.state != BookState::Wait && b.state != BookState::Skip).cloned().collect();
    for n in names {
        if rows.iter().any(|b| &b.name == n) {
            continue;
        }
        let state = if skipped.contains(n) { BookState::Skip } else { BookState::Wait };
        rows.push(BookRow { name: n.clone(), state, note: String::new() });
    }
    // In list order, the ones no longer listed (done earlier) first.
    rows.sort_by_key(|b| names.iter().position(|n| n == &b.name).map(|i| i + 1).unwrap_or(0));
    s.books = rows;
}

pub fn skipped(name: &str) -> bool {
    st().skipped.contains(name)
}

pub fn begin_book(name: &str) {
    SKIP_NOW.store(false, Relaxed);
    let mut s = st();
    s.current = Some(name.to_string());
    s.phase = Phase::default();
    if let Some(b) = s.books.iter_mut().find(|b| b.name == name) {
        b.state = BookState::Run;
    }
}

pub fn end_book(name: &str, state: BookState, note: &str) {
    SKIP_NOW.store(false, Relaxed);
    let mut s = st();
    s.current = None;
    if let Some(b) = s.books.iter_mut().find(|b| b.name == name) {
        b.state = state;
        b.note = note.to_string();
    }
}

/// Book settings read again by the watcher (book-level switches such as
/// "read scans" follow the settings screen within a book).
pub fn latest_cfg() -> Option<Config> {
    st().cfg.clone()
}

/// Forget the settings read by the last watcher (a new project starts).
pub fn set_cfg(c: Option<Config>) {
    st().cfg = c;
}

// ---------- progress ----------

pub fn hms(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A step with a count starts (`what` "Đã dịch (đoạn)", out of `total`).
pub fn phase(what: &str, total: usize) {
    st().phase = Phase { what: what.to_string(), done: 0, total, t0: Some(Instant::now()), drawn: None };
}

fn phase_text(p: &Phase, status: &str) -> String {
    let d = p.done.min(p.total);
    let secs = p.t0.map(|t| t.elapsed().as_secs()).unwrap_or(0);
    let eta = if d > 0 && d < p.total { format!(" · còn ~{}", hms(secs * (p.total - d) as u64 / d as u64)) } else { String::new() };
    let run = if status.is_empty() { String::new() } else { format!(" · đang chạy: {status}") };
    format!("{} {d}/{} ({}%){run} · {}{eta}", p.what, p.total, d * 100 / p.total.max(1), hms(secs))
}

/// How far the current step is. Plain console: the line is redrawn in place
/// every second (cut to the window width, so it never wraps onto a new line);
/// output to a file: one line a minute.
pub fn tick(done: usize) {
    let mut s = st();
    s.phase.done = done;
    if SCREEN.load(Relaxed) {
        return;
    }
    let tty = std::io::stderr().is_terminal();
    let every = if tty { Duration::from_secs(1) } else { Duration::from_secs(60) };
    if s.phase.drawn.is_some_and(|t| t.elapsed() < every) {
        return;
    }
    s.phase.drawn = Some(Instant::now());
    let pool = s.pool.clone();
    drop(s);
    let status = pool.map(|p| p.status()).unwrap_or_default();
    let text = phase_text(&st().phase, &status);
    draw_line(&text, tty);
}

/// The step is over: its last line stays.
pub fn phase_end(done: usize) {
    let mut s = st();
    s.phase.done = done;
    if SCREEN.load(Relaxed) {
        return;
    }
    let pool = s.pool.clone();
    drop(s);
    let status = pool.map(|p| p.status()).unwrap_or_default();
    let text = phase_text(&st().phase, &status);
    let tty = std::io::stderr().is_terminal();
    draw_line(&text, tty);
    if tty {
        LINE.store(false, Relaxed);
        eprintln!();
    }
}

fn draw_line(text: &str, tty: bool) {
    let mut e = std::io::stderr();
    if !tty {
        let _ = writeln!(e, "{text}");
        return;
    }
    let w = terminal::size().map(|s| s.0 as usize).unwrap_or(100).max(20);
    let _ = queue!(
        e,
        cursor::MoveToColumn(0),
        style::Print(crate::ui::clip(text, w - 1)),
        terminal::Clear(terminal::ClearType::UntilNewLine)
    );
    let _ = e.flush();
    LINE.store(true, Relaxed);
}

// ---------- settings watcher and run lock ----------

/// Reads the settings files again when they change and passes them to the
/// running lanes; keeps `<folder>/da-dich/.dang-chay.json` fresh (one run
/// per folder). Stops when dropped.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    th: Option<std::thread::JoinHandle<()>>,
    lock: PathBuf,
}

const LOCK_FILE: &str = ".dang-chay.json";

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Another run of this folder is alive (its lock was renewed lately).
pub fn running_elsewhere(out_dir: &Path) -> Option<u32> {
    let p = out_dir.join(LOCK_FILE);
    let fresh = mtime(&p).and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(20));
    if !fresh {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
    let pid = v["pid"].as_u64()? as u32;
    (pid != std::process::id()).then_some(pid)
}

impl Watcher {
    pub fn start(cfg_path: PathBuf, out_dir: &Path) -> Watcher {
        let stop = Arc::new(AtomicBool::new(false));
        let lock = out_dir.join(LOCK_FILE);
        let (stop2, lock2) = (stop.clone(), lock.clone());
        let th = std::thread::spawn(move || {
            let reg = config::registry_path();
            let stamp = || (mtime(&cfg_path), mtime(&reg));
            let mut seen = stamp();
            let mut k = 0u32;
            while !stop2.load(Relaxed) {
                if k.is_multiple_of(25) {
                    let v = serde_json::json!({"pid": std::process::id(), "luc": chrono::Local::now().to_rfc3339()});
                    let _ = std::fs::write(&lock2, v.to_string());
                }
                if k.is_multiple_of(10) && stamp() != seen {
                    // A file half written by the settings screen: try again next time.
                    std::thread::sleep(Duration::from_millis(300));
                    match config::load(&cfg_path) {
                        Ok(cfg) => {
                            seen = stamp();
                            let pool = st().pool.clone();
                            if let Some(p) = pool {
                                for m in p.apply(&cfg) {
                                    say(&format!("Cài đặt mới: {m}"));
                                }
                                let new = p.missing(&cfg);
                                if !new.is_empty() {
                                    say(&format!("Cài đặt mới: tài khoản {} sẽ vào làm từ sách sau.", new.join(", ")));
                                }
                            }
                            st().cfg = Some(cfg);
                        }
                        Err(e) => say(&format!("Cài đặt mới chưa đọc được (giữ cài đặt cũ): {e:#}")),
                    }
                }
                k += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        Watcher { stop, th: Some(th), lock }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.th.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(&self.lock);
    }
}

// ---------- the run screen ----------

/// The full-window run screen (on stderr: stdout may be piped). `None` when
/// stderr is not a console or `PDF2PDF_MAN_HINH=0`; the plain progress line
/// is used then.
pub struct Screen {
    stop: Arc<AtomicBool>,
    th: Option<std::thread::JoinHandle<()>>,
}

fn restore() {
    let mut e = std::io::stderr();
    let _ = terminal::disable_raw_mode();
    let _ = execute!(e, terminal::LeaveAlternateScreen, cursor::Show);
}

impl Screen {
    pub fn start(folder: &Path) -> Option<Screen> {
        if !std::io::stderr().is_terminal() || std::env::var("PDF2PDF_MAN_HINH").is_ok_and(|v| v == "0") {
            return None;
        }
        // Raw mode: Ctrl+C comes as a key, so it reaches neither this program
        // nor the AI programs as a signal — nothing is cut off mid-call.
        terminal::enable_raw_mode().ok()?;
        if execute!(std::io::stderr(), terminal::EnterAlternateScreen, cursor::Hide).is_err() {
            let _ = terminal::disable_raw_mode();
            return None;
        }
        SCREEN.store(true, Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let folder = folder.to_path_buf();
        let th = std::thread::spawn(move || {
            let backend = ratatui::backend::CrosstermBackend::new(std::io::stderr());
            let Ok(mut term) = Terminal::new(backend) else { return };
            let mut ui = RunUi { sel: 0, t0: Instant::now(), folder };
            while !stop2.load(Relaxed) {
                let _ = term.draw(|f| ui.draw(f));
                if event::poll(Duration::from_millis(250)).unwrap_or(false) {
                    if let Ok(Event::Key(k)) = event::read() {
                        if k.kind != KeyEventKind::Release {
                            ui.key(k.code, k.modifiers);
                        }
                    }
                }
            }
        });
        Some(Screen { stop, th: Some(th) })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.th.take() {
            let _ = t.join();
        }
        SCREEN.store(false, Relaxed);
        restore();
        // What was said during the run, for the record on the console.
        let logs = std::mem::take(&mut st().all_logs);
        if !logs.is_empty() {
            eprintln!("--- Nhật ký lần chạy ---");
            for l in logs.iter().skip(logs.len().saturating_sub(200)) {
                eprintln!("{l}");
            }
        }
    }
}

struct RunUi {
    sel: usize,
    t0: Instant,
    folder: PathBuf,
}

/// 1234567 → "1,2tr"; 12345 → "12k".
fn short_num(n: u64) -> String {
    match n {
        0..=9_999 => n.to_string(),
        10_000..=999_999 => format!("{}k", n / 1000),
        1_000_000..=999_999_999 => format!("{:.1}tr", n as f64 / 1e6).replace('.', ","),
        _ => format!("{:.2}tỷ", n as f64 / 1e9).replace('.', ","),
    }
}

impl RunUi {
    fn key(&mut self, code: KeyCode, m: KeyModifiers) {
        let n_books = st().books.len();
        match code {
            KeyCode::Char('c') if m.contains(KeyModifiers::CONTROL) => self.quit_key(),
            KeyCode::Char('q') | KeyCode::Esc => self.quit_key(),
            KeyCode::Char('p' | 'P') | KeyCode::Char(' ') => {
                let now = !PAUSE.fetch_xor(true, Relaxed);
                say(if now {
                    "TẠM DỪNG: không gửi lượt mới; lượt đang chạy vẫn chờ về và được lưu. Bấm P để chạy tiếp."
                } else {
                    "Chạy tiếp."
                });
            }
            KeyCode::Char('s' | 'S') => {
                let now = !DRAIN.fetch_xor(true, Relaxed);
                CTRL_C.store(0, Relaxed);
                say(if now {
                    "DỪNG ÊM: chờ các lượt đang chạy về (được lưu), rồi kết thúc. Bấm S lần nữa để hủy."
                } else {
                    "Hủy dừng êm — chạy tiếp."
                });
            }
            KeyCode::Char('x' | 'X') | KeyCode::Delete => self.toggle_skip(),
            KeyCode::Char('c' | 'C') => self.open_settings(),
            KeyCode::Up => self.sel = self.sel.saturating_sub(1),
            KeyCode::Down => self.sel = (self.sel + 1).min(n_books.saturating_sub(1)),
            KeyCode::PageUp => self.sel = self.sel.saturating_sub(10),
            KeyCode::PageDown => self.sel = (self.sel + 10).min(n_books.saturating_sub(1)),
            KeyCode::Home => self.sel = 0,
            KeyCode::End => self.sel = n_books.saturating_sub(1),
            _ => {}
        }
    }

    /// Ctrl+C / Q: first = stop gently, second = quit now.
    fn quit_key(&mut self) {
        if CTRL_C.fetch_add(1, Relaxed) == 0 {
            DRAIN.store(true, Relaxed);
            say("DỪNG ÊM: chờ các lượt đang chạy về (được lưu), rồi kết thúc. Bấm Ctrl+C / Q lần nữa = thoát NGAY (mất các lượt đang chạy); S = hủy dừng.");
        } else {
            restore();
            eprintln!("Thoát ngay theo lệnh. Mọi bản dịch đã nhận đều đã lưu; chạy lại để dịch tiếp.");
            std::process::exit(130);
        }
    }

    fn toggle_skip(&mut self) {
        let mut s = st();
        let cur = s.current.clone();
        let Some(b) = s.books.get(self.sel).cloned() else { return };
        let msg = match b.state {
            BookState::Wait => {
                s.skipped.insert(b.name.clone());
                s.books[self.sel].state = BookState::Skip;
                format!("Bỏ sách {} trong lần chạy này (bấm X lần nữa để lấy lại).", b.name)
            }
            BookState::Skip => {
                s.skipped.remove(&b.name);
                s.books[self.sel].state = BookState::Wait;
                format!("Lấy lại sách {} vào hàng chờ.", b.name)
            }
            BookState::Run if cur.as_deref() == Some(b.name.as_str()) => {
                if SKIP_NOW.fetch_xor(true, Relaxed) {
                    s.skipped.remove(&b.name);
                    format!("Hủy bỏ sách {} — dịch tiếp.", b.name)
                } else {
                    s.skipped.insert(b.name.clone());
                    format!("Bỏ sách {}: chờ các lượt đang chạy về (được lưu) rồi sang sách sau. Lần chạy sau dịch tiếp chỗ dở.", b.name)
                }
            }
            _ => return,
        };
        drop(s);
        say(&msg);
    }

    /// The settings screen in a window of its own; changes reach this run.
    fn open_settings(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("giao-dien").arg(&self.folder).env("PDF2PDF_DANG_CHAY", "1");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
        }
        match cmd.spawn() {
            Ok(_) => say("Đã mở màn hình cài đặt ở cửa sổ mới: sửa gì cũng áp dụng vào lần chạy này sau vài giây (tài khoản mới: từ sách sau)."),
            Err(e) => say(&format!("Không mở được màn hình cài đặt: {e}")),
        }
    }

    fn draw(&mut self, f: &mut Frame) {
        // Lanes first, without holding the state: a lane says things while
        // holding its own lock.
        let pool = st().pool.clone();
        let rows: Vec<LaneRow> = pool.map(|p| p.rows()).unwrap_or_default();
        let s = st();
        let running: usize = rows.iter().map(|r| r.active).sum();
        let area = f.area();
        let lane_h = (rows.len() as u16 + 3).min(area.height / 3).max(4);
        let [head, banner, book, lanes, bottom, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(4),
            Constraint::Length(lane_h),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .areas(area);

        // Header.
        let title = format!(" PDF2PDF · đang dịch · {} ", self.folder.display());
        let right = format!(" {} · chạy {} ", chrono::Local::now().format("%H:%M"), hms(self.t0.elapsed().as_secs()));
        let pad = (head.width as usize).saturating_sub(crate::ui::clip(&title, head.width as usize).chars().count() + right.chars().count());
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(crate::ui::clip(&title, head.width as usize), Style::new().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::styled(" ".repeat(pad), Style::new().bg(Color::Cyan)),
                Span::styled(right, Style::new().fg(Color::Black).bg(Color::Cyan)),
            ])),
            head,
        );

        // What the run is doing.
        let (text, bg) = if DRAIN.load(Relaxed) {
            (
                if running > 0 {
                    format!(" ĐANG DỪNG ÊM — chờ {running} lượt đang chạy về (được lưu) rồi kết thúc · S = hủy · Ctrl+C lần nữa = thoát ngay")
                } else {
                    " ĐANG DỪNG ÊM — không còn lượt nào đang chạy, đang kết thúc…".to_string()
                },
                Color::Yellow,
            )
        } else if SKIP_NOW.load(Relaxed) {
            (format!(" ĐANG BỎ SÁCH NÀY — chờ {running} lượt về rồi sang sách sau · X = hủy"), Color::Yellow)
        } else if PAUSE.load(Relaxed) {
            if running > 0 {
                (format!(" TẠM DỪNG — {running} lượt đang chạy sẽ về và được lưu, không gửi lượt mới · P = chạy tiếp"), Color::Yellow)
            } else {
                (" TẠM DỪNG — không còn lượt nào đang chạy (an toàn để đóng) · P = chạy tiếp".to_string(), Color::LightYellow)
            }
        } else if rows.iter().any(|r| r.on) {
            (format!(" ĐANG CHẠY · {running} lượt AI đang chạy"), Color::Green)
        } else {
            (" MỌI TÀI KHOẢN AI ĐANG TẮT — bấm C, bật một tài khoản để dịch tiếp".to_string(), Color::Yellow)
        };
        f.render_widget(Paragraph::new(text).style(Style::new().fg(Color::Black).bg(bg).add_modifier(Modifier::BOLD)), banner);

        // Current book and step.
        let n = s.books.len();
        let pos = s.current.as_ref().and_then(|c| s.books.iter().position(|b| &b.name == c));
        let btitle = match (&s.current, pos) {
            (Some(_), Some(i)) => format!(" Sách {}/{n} ", i + 1),
            _ => " Sách ".to_string(),
        };
        let blk = Block::bordered().title(btitle).border_style(Style::new().fg(Color::Cyan));
        let inner = blk.inner(book);
        f.render_widget(blk, book);
        let [l1, l2] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(inner);
        let name = s.current.clone().unwrap_or_else(|| "(đang chuẩn bị…)".into());
        f.render_widget(Paragraph::new(Span::styled(crate::ui::clip(&name, l1.width as usize), Style::new().add_modifier(Modifier::BOLD))), l1);
        if s.phase.t0.is_some() {
            let p = &s.phase;
            let ratio = if p.total > 0 { (p.done.min(p.total) as f64 / p.total as f64).clamp(0.0, 1.0) } else { 0.0 };
            f.render_widget(
                Gauge::default()
                    .gauge_style(Style::new().fg(Color::Green).bg(Color::DarkGray))
                    .ratio(ratio)
                    .label(Span::styled(crate::ui::clip(&phase_text(p, ""), l2.width as usize), Style::new().fg(Color::White).add_modifier(Modifier::BOLD))),
                l2,
            );
        }

        // Lanes.
        let head_row = Row::new(["AI", "Trạng thái", "Đang chạy", "Gọi", "Được", "Lỗi", "TB/lần", "Token vào", "Token ra", "Ghi chú"])
            .style(Style::new().add_modifier(Modifier::BOLD).fg(Color::Cyan));
        let body: Vec<Row> = rows
            .iter()
            .map(|r| {
                let col = match (r.on, r.level) {
                    (false, _) => Color::DarkGray,
                    (_, 0) => Color::Green,
                    (_, 1) => Color::Yellow,
                    _ => Color::Red,
                };
                let mut note = vec![r.label.clone()];
                if r.scan {
                    note.push("đọc scan".into());
                }
                if r.backup {
                    note.push("dự phòng".into());
                }
                Row::new(vec![
                    Cell::from(r.name.clone()),
                    Cell::from(Span::styled(r.state.clone(), Style::new().fg(col))),
                    Cell::from(format!("{}/{}", r.active, r.cap)),
                    Cell::from(r.calls.to_string()),
                    Cell::from(r.ok.to_string()),
                    Cell::from(Span::styled(r.fails.to_string(), Style::new().fg(if r.fails > 0 { Color::Red } else { Color::Reset }))),
                    Cell::from(if r.calls > 0 { format!("{:.0} s", r.avg_s) } else { "–".into() }),
                    Cell::from(short_num(r.tok_in)),
                    Cell::from(short_num(r.tok_out)),
                    Cell::from(note.join(" · ")),
                ])
                .style(if r.on { Style::new() } else { Style::new().fg(Color::DarkGray) })
            })
            .collect();
        let widths = [
            Constraint::Length(rows.iter().map(|r| r.name.chars().count()).max().unwrap_or(4).clamp(4, 24) as u16),
            Constraint::Length(22),
            Constraint::Length(9),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(5),
            Constraint::Length(7),
            Constraint::Length(9),
            Constraint::Length(8),
            Constraint::Min(10),
        ];
        f.render_widget(
            Table::new(body, widths).header(head_row).block(Block::bordered().title(" Tài khoản AI ").border_style(Style::new().fg(Color::Cyan))),
            lanes,
        );

        // Books | log.
        let [left, right] = Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).areas(bottom);
        let done = s.books.iter().filter(|b| b.state == BookState::Done).count();
        let blk = Block::bordered().title(format!(" Danh sách {done}/{n} xong · ↑↓ chọn · X bỏ / lấy lại ")).border_style(Style::new().fg(Color::Cyan));
        let inner = blk.inner(left);
        f.render_widget(blk, left);
        let h = inner.height as usize;
        self.sel = self.sel.min(n.saturating_sub(1));
        let first = self.sel.saturating_sub(h.saturating_sub(1)).min(n.saturating_sub(h));
        let w = inner.width as usize;
        let lines: Vec<Line> = s
            .books
            .iter()
            .enumerate()
            .skip(first)
            .take(h)
            .map(|(i, b)| {
                let (mark, tag, col) = match b.state {
                    BookState::Wait => ("·", "chờ".to_string(), Color::Gray),
                    BookState::Run => (
                        "▶",
                        if s.phase.total > 0 { format!("{}%", s.phase.done.min(s.phase.total) * 100 / s.phase.total) } else { "đang".into() },
                        Color::Cyan,
                    ),
                    BookState::Done => ("✓", "xong".into(), Color::Green),
                    BookState::Left => ("…", if b.note.is_empty() { "chưa xong".into() } else { b.note.clone() }, Color::Yellow),
                    BookState::Error => ("✗", "lỗi".into(), Color::Red),
                    BookState::Skip => ("–", "bỏ".into(), Color::DarkGray),
                };
                let tag = format!(" {tag}");
                let name_w = w.saturating_sub(2 + tag.chars().count());
                let mut st = Style::new().fg(col);
                if i == self.sel {
                    st = st.add_modifier(Modifier::REVERSED);
                }
                let name = crate::ui::clip(&b.name, name_w);
                let gap = name_w.saturating_sub(crate::ui::clip(&name, name_w).chars().count());
                Line::from(Span::styled(format!("{mark} {name}{}{tag}", " ".repeat(gap)), st))
            })
            .collect();
        f.render_widget(Paragraph::new(lines), inner);

        let blk = Block::bordered().title(" Nhật ký ").border_style(Style::new().fg(Color::Cyan));
        let inner = blk.inner(right);
        f.render_widget(blk, right);
        let h = inner.height as usize;
        let w = inner.width as usize;
        let lines: Vec<Line> = s
            .logs
            .iter()
            .skip(s.logs.len().saturating_sub(h))
            .map(|(t, m)| {
                let col = if m.contains("lỗi") || m.contains("Lỗi") || m.contains("ngừng") {
                    Color::Red
                } else if m.contains("hết hạn mức") || m.contains("nghỉ") || m.contains("quá tải") {
                    Color::Yellow
                } else if m.starts_with("Cài đặt mới") {
                    Color::Cyan
                } else {
                    Color::Reset
                };
                Line::from(vec![
                    Span::styled(format!("{t} "), Style::new().fg(Color::DarkGray)),
                    Span::styled(crate::ui::clip(m, w.saturating_sub(9)), Style::new().fg(col)),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lines), inner);

        // Keys.
        let keys = [
            ("P", if PAUSE.load(Relaxed) { "chạy tiếp" } else { "tạm dừng" }),
            ("S", if DRAIN.load(Relaxed) { "hủy dừng" } else { "dừng êm" }),
            ("X", "bỏ / lấy lại sách"),
            ("C", "mở cài đặt"),
            ("Ctrl+C", "dừng êm · 2 lần = thoát ngay"),
        ];
        let mut spans = Vec::new();
        for (k, v) in keys {
            spans.push(Span::styled(format!(" {k} "), Style::new().fg(Color::Black).bg(Color::Gray).add_modifier(Modifier::BOLD)));
            spans.push(Span::raw(format!(" {v}  ")));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), foot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn run_screen_draws_at_any_size() {
        set_books(&["A.pdf".into(), "B rất dài tên sách y khoa.pdf".into(), "C.pdf".into()]);
        begin_book("A.pdf");
        phase("Trang scan", 600);
        st().phase.done = 409;
        let mut ui = RunUi { sel: 5, t0: Instant::now(), folder: "sach".into() };
        for (w, h) in [(120, 40), (60, 14), (20, 6)] {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| ui.draw(f)).unwrap();
            let text: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            if w == 120 {
                if std::env::var("XEM_MAN_HINH").is_ok() {
                    let b = t.backend().buffer();
                    for y in 0..h {
                        let row: String = (0..w).map(|x| b[(x, y)].symbol().to_string()).collect();
                        eprintln!("{row}");
                    }
                }
                assert!(text.contains("Trang scan 409/600 (68%)"), "{text}");
                assert!(text.contains("ĐANG CHẠY") || text.contains("TẮT"));
            }
        }
        assert!(ui.sel < 3);
        end_book("A.pdf", BookState::Done, "");
    }
}
