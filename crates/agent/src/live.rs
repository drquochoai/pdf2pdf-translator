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
//! - Several books may be open at once (the next one is translated while this
//!   one is built): each has its own `Ctx` (progress, skip, AI totals), known
//!   to its threads through `enter` / `ctx`.
//! - The settings files are watched: a change made in the settings screen
//!   (another window, `C` on the run screen) reaches the running lanes in
//!   seconds (`Pool::apply`); book settings and the book list are read again
//!   before each book.

use crate::config::{self, Config};
use crate::pool::{LaneRow, Pool, Totals};
use crate::sys::AfterRun;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::crossterm::{cursor, execute, queue, style, terminal};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Gauge, Paragraph, Row, Table};
use ratatui::{Frame, Terminal};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};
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
    /// The translated PDF, once built (a click on the book opens it).
    pub pdf: Option<PathBuf>,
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
    /// Books being worked on, the one started first at the front.
    running: Vec<Arc<Ctx>>,
    logs: VecDeque<(String, String)>,
    /// Every message of the run, printed again after the screen closes.
    all_logs: Vec<String>,
    skipped: HashSet<String>,
    pool: Option<Arc<Pool>>,
    /// What the run waits for between two rounds (banner).
    note: Option<String>,
    /// The settings of each project as last read by its watcher.
    cfgs: HashMap<PathBuf, Config>,
}

/// One book being worked on.
#[derive(Default)]
pub struct Ctx {
    pub name: String,
    /// Started earlier = smaller = served first by the AIs.
    pub seq: u64,
    cfg_path: PathBuf,
    /// Asked to be left on the run screen.
    skip: AtomicBool,
    /// Its text is read: from here on it only needs AI calls and the build.
    read: AtomicBool,
    phase: Mutex<Phase>,
    totals: Mutex<Totals>,
}

impl Ctx {
    pub fn new(name: &str, cfg_path: &Path) -> Arc<Ctx> {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        Arc::new(Ctx { name: name.to_string(), seq: SEQ.fetch_add(1, Relaxed), cfg_path: cfg_path.to_path_buf(), ..Default::default() })
    }
    pub fn leaving(&self) -> bool {
        self.skip.load(Relaxed)
    }
    pub fn is_read(&self) -> bool {
        self.read.load(Relaxed)
    }
    pub fn set_read(&self) {
        self.read.store(true, Relaxed);
    }
    pub fn add(&self, t: &Totals) {
        self.totals.lock().unwrap_or_else(|e| e.into_inner()).add(t);
    }
    /// What the AIs did for this book.
    pub fn totals(&self) -> Totals {
        *self.totals.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn phase(&self) -> std::sync::MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Work outside a run of books (`dich`, tests).
static NO_BOOK: LazyLock<Arc<Ctx>> = LazyLock::new(Default::default);
thread_local! {
    static CTX: RefCell<Arc<Ctx>> = RefCell::new(NO_BOOK.clone());
}

/// The book this thread works for.
pub fn ctx() -> Arc<Ctx> {
    CTX.with(|c| c.borrow().clone())
}
/// This thread works for `c` from now on.
pub fn enter(c: Arc<Ctx>) {
    CTX.with(|x| *x.borrow_mut() = c);
}

static ST: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
static PAUSE: AtomicBool = AtomicBool::new(false);
static DRAIN: AtomicBool = AtomicBool::new(false);
static SCREEN: AtomicBool = AtomicBool::new(false);
/// A plain progress line is on screen (not ended by a new line).
static LINE: AtomicBool = AtomicBool::new(false);
static CTRL_C: AtomicU8 = AtomicU8::new(0);
/// What the PC does after the run (index in `AfterRun::ALL`): the settings of
/// the first project, or key Z.
static AFTER: AtomicU8 = AtomicU8::new(0);

pub fn after() -> AfterRun {
    AfterRun::ALL[AFTER.load(Relaxed) as usize % AfterRun::ALL.len()]
}
pub fn set_after(a: AfterRun) {
    AFTER.store(AfterRun::ALL.iter().position(|x| *x == a).unwrap_or(0) as u8, Relaxed);
}
/// Shown in the banner while the run waits before another round.
pub fn set_note(n: Option<String>) {
    st().note = n;
}
/// These books run again: back to "waiting".
pub fn wait_again(names: &[String]) {
    for b in st().books.iter_mut().filter(|b| names.contains(&b.name)) {
        b.state = BookState::Wait;
        b.note.clear();
    }
}

fn st() -> std::sync::MutexGuard<'static, State> {
    ST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Print a message of the run (see `say!`).
pub fn say(msg: &str) {
    // Several books open: say which one (messages of an AI begin with "[").
    let book = ctx();
    let start = msg.trim_start_matches('\n');
    let tagged;
    let msg = if !book.name.is_empty() && !start.is_empty() && !start.starts_with(['[', '>']) && st().running.len() > 1 {
        let short = Path::new(&book.name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        tagged = format!("{}{} · {start}", &msg[..msg.len() - start.len()], crate::ui::clip(&short, 24));
        &tagged
    } else {
        msg
    };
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
    DRAIN.load(Relaxed) || leaving_book()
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
/// This thread's book is being left (asked on the run screen).
pub fn leaving_book() -> bool {
    CTX.with(|c| c.borrow().leaving())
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
        rows.push(BookRow { name: n.clone(), state, note: String::new(), pdf: None });
    }
    // In list order, the ones no longer listed (done earlier) first.
    rows.sort_by_key(|b| names.iter().position(|n| n == &b.name).map(|i| i + 1).unwrap_or(0));
    s.books = rows;
}

pub fn skipped(name: &str) -> bool {
    st().skipped.contains(name)
}

/// A book starts; its threads `enter` what this returns.
pub fn begin_book(name: &str, cfg_path: &Path) -> Arc<Ctx> {
    let c = Ctx::new(name, cfg_path);
    let mut s = st();
    s.running.push(c.clone());
    if let Some(b) = s.books.iter_mut().find(|b| b.name == name) {
        b.state = BookState::Run;
    }
    c
}

/// Where the translated PDF of a book is (called before `end_book`).
pub fn set_pdf(name: &str, pdf: &Path) {
    if let Some(b) = st().books.iter_mut().find(|b| b.name == name) {
        b.pdf = Some(pdf.to_path_buf());
    }
}

pub fn end_book(name: &str, state: BookState, note: &str) {
    let mut s = st();
    s.running.retain(|c| c.name != name);
    if let Some(b) = s.books.iter_mut().find(|b| b.name == name) {
        b.state = state;
        b.note = note.to_string();
    }
}

/// Book settings read again by the watcher (book-level switches such as
/// "read scans" follow the settings screen within a book).
pub fn latest_cfg() -> Option<Config> {
    let c = ctx();
    newest_cfg(&c.cfg_path)
}
/// The same for the project of settings file `path`.
pub fn newest_cfg(path: &Path) -> Option<Config> {
    st().cfgs.get(path).cloned()
}

// ---------- progress ----------

pub fn hms(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A step with a count starts (`what` "Đã dịch (đoạn)", out of `total`).
pub fn phase(what: &str, total: usize) {
    *ctx().phase() = Phase { what: what.to_string(), done: 0, total, t0: Some(Instant::now()), drawn: None };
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
    let c = ctx();
    c.phase().done = done;
    if SCREEN.load(Relaxed) {
        return;
    }
    // One line only: it belongs to the book started first.
    if st().running.first().is_some_and(|f| f.seq != c.seq) {
        return;
    }
    let tty = std::io::stderr().is_terminal();
    let every = if tty { Duration::from_secs(1) } else { Duration::from_secs(60) };
    {
        let mut p = c.phase();
        if p.drawn.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        p.drawn = Some(Instant::now());
    }
    let pool = st().pool.clone();
    let status = pool.map(|p| p.status()).unwrap_or_default();
    let text = phase_text(&c.phase(), &status);
    draw_line(&text, tty);
}

/// The step is over: its last line stays.
pub fn phase_end(done: usize) {
    let c = ctx();
    c.phase().done = done;
    if SCREEN.load(Relaxed) {
        return;
    }
    let pool = st().pool.clone();
    let status = pool.map(|p| p.status()).unwrap_or_default();
    let text = phase_text(&c.phase(), &status);
    if st().running.len() > 1 {
        return say(&text);
    }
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
                            st().cfgs.insert(cfg_path.clone(), cfg);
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
    // Before raw mode ends: it puts back the console mode it found.
    let _ = execute!(e, event::DisableMouseCapture);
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
        let _ = execute!(std::io::stderr(), event::EnableMouseCapture);
        SCREEN.store(true, Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let folder = folder.to_path_buf();
        let th = std::thread::spawn(move || {
            let backend = ratatui::backend::CrosstermBackend::new(std::io::stderr());
            let Ok(mut term) = Terminal::new(backend) else { return };
            let mut ui = RunUi { sel: 0, t0: Instant::now(), folder, list: Rect::default(), first: 0 };
            while !stop2.load(Relaxed) {
                let _ = term.draw(|f| ui.draw(f));
                // Everything waiting, then one redraw: a moving mouse sends many events.
                let mut wait = Duration::from_millis(250);
                while !stop2.load(Relaxed) && event::poll(wait).unwrap_or(false) {
                    wait = Duration::ZERO;
                    match event::read() {
                        Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => ui.key(k.code, k.modifiers),
                        Ok(Event::Mouse(m)) => ui.mouse(m),
                        Ok(_) => {}
                        Err(_) => break,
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
            // Also in a file: the PC may be shut down next.
            let _ = std::fs::write(config::home_dir().join(RUN_LOG), logs.join("\r\n"));
            eprintln!("--- Nhật ký lần chạy ---");
            for l in logs.iter().skip(logs.len().saturating_sub(200)) {
                eprintln!("{l}");
            }
        }
    }
}

/// Messages of the last run, next to the program.
const RUN_LOG: &str = "nhat-ky-lan-chay.txt";

struct RunUi {
    sel: usize,
    t0: Instant,
    folder: PathBuf,
    /// Where the book list was last drawn, and its first row.
    list: Rect,
    first: usize,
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
            KeyCode::Char('z' | 'Z') => {
                set_after(after().next());
                say(&format!("Khi chạy xong: {} (bấm Z để đổi; chỉ cho lần chạy này).", after().label()));
            }
            KeyCode::Enter | KeyCode::Char('o' | 'O') => {
                self.open_book();
            }
            KeyCode::Up => self.sel = self.sel.saturating_sub(1),
            KeyCode::Down => self.sel = (self.sel + 1).min(n_books.saturating_sub(1)),
            KeyCode::PageUp => self.sel = self.sel.saturating_sub(10),
            KeyCode::PageDown => self.sel = (self.sel + 10).min(n_books.saturating_sub(1)),
            KeyCode::Home => self.sel = 0,
            KeyCode::End => self.sel = n_books.saturating_sub(1),
            _ => {}
        }
    }

    /// The book drawn at this place of the screen.
    fn book_at(&self, x: u16, y: u16) -> Option<usize> {
        let i = self.first + y.checked_sub(self.list.y)? as usize;
        (self.list.contains(Position::new(x, y)) && i < st().books.len()).then_some(i)
    }

    /// A click selects a book, and opens it when it is translated.
    fn mouse(&mut self, m: MouseEvent) {
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(i) = self.book_at(m.column, m.row) else { return };
                self.sel = i;
                if self.sel_pdf().is_some() {
                    self.open_book();
                }
            }
            MouseEventKind::ScrollUp => self.key(KeyCode::Up, KeyModifiers::NONE),
            MouseEventKind::ScrollDown => self.key(KeyCode::Down, KeyModifiers::NONE),
            _ => {}
        }
    }

    fn sel_pdf(&self) -> Option<PathBuf> {
        st().books.get(self.sel).and_then(|b| b.pdf.clone())
    }

    /// Open the selected book in the PDF reader; what came of it.
    fn open_book(&self) -> String {
        let Some(name) = st().books.get(self.sel).map(|b| b.name.clone()) else { return String::new() };
        let msg = match self.sel_pdf() {
            Some(p) if !p.is_file() => format!("Không thấy file {} (đã xóa hoặc dời chỗ?).", p.display()),
            Some(p) => match crate::ui::open_path(&p, false) {
                Ok(()) => format!("Đã mở {}", p.display()),
                Err(e) => format!("Không mở được sách: {e:#}"),
            },
            None => format!("{name} chưa dịch xong, chưa có file để mở."),
        };
        say(&msg);
        msg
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
            BookState::Run => {
                let Some(c) = s.running.iter().find(|c| c.name == b.name).cloned() else { return };
                if c.skip.fetch_xor(true, Relaxed) {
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
        let n_run = s.running.len().max(1);
        let book_h = (n_run as u16 * 2 + 2).min((area.height / 3).max(4));
        let lane_h = (rows.len() as u16 + 3).min(area.height / 3).max(4);
        let [head, banner, book, lanes, bottom, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(book_h),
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
        } else if let Some(c) = s.running.iter().find(|c| c.leaving()) {
            (format!(" ĐANG BỎ {} — chờ lượt của sách này về rồi sang sách sau · X = hủy", c.name), Color::Yellow)
        } else if PAUSE.load(Relaxed) {
            if running > 0 {
                (format!(" TẠM DỪNG — {running} lượt đang chạy sẽ về và được lưu, không gửi lượt mới · P = chạy tiếp"), Color::Yellow)
            } else {
                (" TẠM DỪNG — không còn lượt nào đang chạy (an toàn để đóng) · P = chạy tiếp".to_string(), Color::LightYellow)
            }
        } else if let Some(n) = &s.note {
            (format!(" {n} · S = dừng luôn"), Color::Yellow)
        } else if rows.iter().any(|r| r.on) {
            (format!(" ĐANG CHẠY · {running} lượt AI đang chạy"), Color::Green)
        } else {
            (" MỌI TÀI KHOẢN AI ĐANG TẮT — bấm C, bật một tài khoản để dịch tiếp".to_string(), Color::Yellow)
        };
        let text = if after() == AfterRun::Nothing || DRAIN.load(Relaxed) { text } else { format!("{text} · XONG THÌ: {}", after().label().to_uppercase()) };
        f.render_widget(Paragraph::new(text).style(Style::new().fg(Color::Black).bg(bg).add_modifier(Modifier::BOLD)), banner);

        // Books being worked on and their step.
        let n = s.books.len();
        let btitle = if s.running.len() > 1 { format!(" {} sách đang làm / {n} ", s.running.len()) } else { " Sách ".to_string() };
        let blk = Block::bordered().title(btitle).border_style(Style::new().fg(Color::Cyan));
        let inner = blk.inner(book);
        f.render_widget(blk, book);
        let rows2 = Layout::vertical(vec![Constraint::Length(1); n_run * 2]).split(inner);
        if s.running.is_empty() {
            f.render_widget(Paragraph::new("(đang chuẩn bị…)"), rows2[0]);
        }
        for (k, c) in s.running.iter().enumerate() {
            let (l1, l2) = (rows2[k * 2], rows2[k * 2 + 1]);
            let pos = s.books.iter().position(|b| b.name == c.name).map(|i| format!("{}/{n} ", i + 1)).unwrap_or_default();
            let name = format!("{pos}{}", c.name);
            f.render_widget(Paragraph::new(Span::styled(crate::ui::clip(&name, l1.width as usize), Style::new().add_modifier(Modifier::BOLD))), l1);
            let p = c.phase();
            if p.t0.is_none() {
                continue;
            }
            let ratio = if p.total > 0 { (p.done.min(p.total) as f64 / p.total as f64).clamp(0.0, 1.0) } else { 0.0 };
            f.render_widget(
                Gauge::default()
                    .gauge_style(Style::new().fg(Color::Green).bg(Color::DarkGray))
                    .ratio(ratio)
                    .label(Span::styled(crate::ui::clip(&phase_text(&p, ""), l2.width as usize), Style::new().fg(Color::White).add_modifier(Modifier::BOLD))),
                l2,
            );
        }

        // Lanes.
        let head_row = Row::new(["AI", "Trạng thái", "Đang chạy", "Gọi", "Được", "Lỗi", "TB/lần", "Còn", "Vào mới", "Cache", "Ra", "Ghi chú"])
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
                    Cell::from(r.left.map(|p| format!("{p:.0}%")).unwrap_or_else(|| "–".into())),
                    Cell::from(short_num(r.tok_new)),
                    Cell::from(short_num(r.tok_cache)),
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
            Constraint::Length(5),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Min(10),
        ];
        f.render_widget(
            Table::new(body, widths).header(head_row).block(Block::bordered().title(" Tài khoản AI · \"Còn\" = hạn mức gói còn lại, còn nhiều thì được giao nhiều ").border_style(Style::new().fg(Color::Cyan))),
            lanes,
        );

        // Books | log.
        let [left, right] = Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).areas(bottom);
        let done = s.books.iter().filter(|b| b.state == BookState::Done).count();
        let blk = Block::bordered().title(format!(" Danh sách {done}/{n} xong · bấm sách ✓ để đọc ")).border_style(Style::new().fg(Color::Cyan));
        let inner = blk.inner(left);
        f.render_widget(blk, left);
        let h = inner.height as usize;
        self.sel = self.sel.min(n.saturating_sub(1));
        let first = self.sel.saturating_sub(h.saturating_sub(1)).min(n.saturating_sub(h));
        (self.list, self.first) = (inner, first);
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
                        match s.running.iter().find(|c| c.name == b.name).map(|c| c.phase()).filter(|p| p.total > 0) {
                            Some(p) => format!("{}%", p.done.min(p.total) * 100 / p.total),
                            None => "đang".into(),
                        },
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
            ("↑↓ Enter", "mở sách"),
            ("X", "bỏ / lấy lại sách"),
            ("C", "mở cài đặt"),
            ("Z", if after() == AfterRun::Nothing { "xong: ngủ / tắt máy" } else { "đổi việc khi xong" }),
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
        enter(begin_book("A.pdf", Path::new("")));
        phase("Trang scan", 600);
        ctx().phase().done = 409;
        let b = begin_book("C.pdf", Path::new(""));
        *b.phase() = Phase { what: "Đã dịch (đoạn)".into(), done: 1, total: 4, t0: Some(Instant::now()), drawn: None };
        let mut ui = RunUi { sel: 5, t0: Instant::now(), folder: "sach".into(), list: Rect::default(), first: 0 };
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
                assert!(text.contains("Đã dịch (đoạn) 1/4 (25%)"), "{text}");
                assert!(text.contains("ĐANG CHẠY") || text.contains("TẮT"));
            }
        }
        assert!(ui.sel < 3);
        for want in [AfterRun::Sleep, AfterRun::Hibernate, AfterRun::Shutdown, AfterRun::Nothing] {
            ui.key(KeyCode::Char('z'), KeyModifiers::NONE);
            assert_eq!(after(), want);
            let mut t = Terminal::new(TestBackend::new(140, 40)).unwrap();
            t.draw(|f| ui.draw(f)).unwrap();
            let text: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            assert_eq!(text.contains(&format!("XONG THÌ: {}", want.label().to_uppercase())), want != AfterRun::Nothing);
        }
        set_pdf("A.pdf", Path::new("khong-co/A.vi.pdf"));
        end_book("A.pdf", BookState::Done, "");
        assert_eq!(st().running.len(), 1);
        end_book("C.pdf", BookState::Done, "");

        // A click lands on the book drawn there, also when the list is scrolled.
        for h in [40, 14] {
            ui.sel = 2;
            let mut t = Terminal::new(TestBackend::new(120, h)).unwrap();
            t.draw(|f| ui.draw(f)).unwrap();
            let l = ui.list;
            for k in 0..l.height.min(3) {
                let i = ui.book_at(l.x, l.y + k).unwrap();
                let row: String = (l.x..l.x + l.width).map(|x| t.backend().buffer()[(x, l.y + k)].symbol().to_string()).collect();
                assert!(row.contains(&st().books[i].name), "{row}");
            }
            assert!(ui.book_at(l.x + l.width, l.y).is_none() && ui.book_at(l.x, l.y - 1).is_none());
        }
        // Translated: opened (here the file is gone, so only said). Not yet: selected.
        let click = |ui: &mut RunUi, i: usize| {
            let (column, row) = (ui.list.x + 3, ui.list.y + (i - ui.first) as u16);
            ui.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE });
        };
        let mut t = Terminal::new(TestBackend::new(120, 40)).unwrap();
        t.draw(|f| ui.draw(f)).unwrap();
        click(&mut ui, 0);
        assert_eq!(ui.sel, 0);
        assert!(ui.sel_pdf().is_some() && ui.open_book().contains("Không thấy file"));
        click(&mut ui, 1);
        assert_eq!(ui.sel, 1);
        assert!(ui.open_book().contains("chưa dịch xong"));
    }
}
