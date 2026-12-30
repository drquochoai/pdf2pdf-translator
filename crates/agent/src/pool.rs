//! Several AIs translating one book at the same time. Each AI (a "lane":
//! Claude, Codex, Gemini, an API, any program) runs its own workers; all of
//! them take jobs from one shared queue, so a fast lane simply takes more.
//! Each lane keeps its own limits (parallel calls, calls a minute, tokens a
//! minute, calls a day — remembered across runs) and its own state: a lane
//! that is rate limited rests a little, one at its plan limit rests or stops,
//! one that keeps failing stops; the others carry on. Nothing stops until
//! every lane is out. Every process start also passes the machine gate
//! (`sys::Gate`: CPU / memory share).
//!
//! Several books may run at once (`run` from several threads): they share the
//! lanes, their parallel calls are counted together, and the book started
//! first is served first; the next one takes what it leaves idle (`hungry`).
//! Accounts with more of their plan left work more (`weigh`): the automatic
//! parallel calls follow what is left, and a call goes to the fuller one first.

use crate::claude::{self, Agent, CallError};
use crate::hanmuc;
use crate::config::{self, AiCfg, Config};
use crate::sys::Gate;
use anyhow::{bail, Result};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

pub struct Lane {
    pub name: String,
    pub agent: Agent,
    /// Parallel calls at the start (the threads opened); `cap` may change live.
    pub slots: usize,
    pub rpm: u32,
    pub tpm: u64,
    pub per_day: u64,
    /// Largest batch (characters) this lane takes; 0 = any.
    pub max_chars: usize,
    /// Settings that follow the settings files while a run goes on
    /// (`Pool::apply`): on, reads scans, backup, parallel calls.
    on: AtomicBool,
    scan: AtomicBool,
    backup: AtomicBool,
    cap: AtomicUsize,
    /// `song_song = 0`: `cap` is a default, scaled by `scale` (‰) = what is
    /// left of this account's plan against the others.
    auto: AtomicBool,
    scale: AtomicU32,
    /// Plan left, in ‰ (`UNKNOWN` = the service does not tell); shared with
    /// the thread that asks for it.
    left: Arc<AtomicU32>,
    /// `left` split between the lanes of one login; 0 = unknown.
    weight: AtomicU32,
    /// Id of the login: two lanes with the same one share a plan. Never shown.
    account: Option<String>,
    /// Rest after a plan limit; zero = off for the run (unless `wait`).
    pub rest: Duration,
    /// At a plan limit: wait until it resets (or probe every `probe`), never off.
    pub wait: bool,
    pub probe: Duration,
    /// Where the reset time of this account can be read.
    pub limits: hanmuc::Source,
    pub est_mb: u64,
    st: Mutex<LaneState>,
}

const UNKNOWN: u32 = u32::MAX;
/// How often the plan limits are read again.
const POLL_EVERY: Duration = Duration::from_secs(300);
/// How often (300 ms each) a call is left to a fuller account before this
/// lane takes it anyway: jobs never wait long.
const YIELDS: u32 = 3;

/// One of the parallel calls of a lane, over all books.
struct Claim<'a>(&'a Lane);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.0.st.lock().unwrap().active -= 1;
    }
}

#[derive(Default)]
struct LaneState {
    starts: VecDeque<Instant>,
    tokens: VecDeque<(Instant, u64)>,
    paused_until: Option<Instant>,
    /// Waiting for a plan limit to reset: wall clock (survives the PC sleeping).
    limit_until: Option<chrono::DateTime<chrono::Local>>,
    off: Option<String>,
    rests: u32,
    busy_rests: u32,
    fail_streak: u32,
    odd_streak: u32,
    /// When the streak last grew: failures of calls started before it belong
    /// to the same incident (e.g. the PC slept and every running call timed out).
    last_fail: Option<Instant>,
    /// Pauses taken for repeated errors; off for the run after `FAIL_RESTS`.
    fail_rests: u32,
    active: usize,
    calls: u64,
    ok: u64,
    fails: u64,
    ms: u128,
    tok_in: u64,
    tok_out: u64,
    fresh_in: u64,
    cache_read: u64,
    cache_write: u64,
    usd: f64,
}

/// The accounts at the end of a round (`again::Again`).
#[derive(Clone, Default, Debug)]
pub struct Health {
    /// Turned on; of these: out for the run; out for a reason that may pass.
    pub on: usize,
    pub off: usize,
    pub revivable: usize,
    /// Turned on and reading scanned pages.
    pub scan: usize,
    /// Why the (last) account is out.
    pub reason: String,
}

/// Sums over every lane since the pool started (a book's share = after − before).
#[derive(Clone, Copy, Default, Debug)]
pub struct Totals {
    pub calls: u64,
    pub ok: u64,
    pub fails: u64,
    pub fresh_in: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub out: u64,
    pub usd: f64,
}

impl Totals {
    pub fn minus(&self, b: &Totals) -> Totals {
        Totals {
            calls: self.calls - b.calls,
            ok: self.ok - b.ok,
            fails: self.fails - b.fails,
            fresh_in: self.fresh_in - b.fresh_in,
            cache_read: self.cache_read - b.cache_read,
            cache_write: self.cache_write - b.cache_write,
            out: self.out - b.out,
            usd: self.usd - b.usd,
        }
    }
    pub fn add(&mut self, b: &Totals) {
        self.calls += b.calls;
        self.ok += b.ok;
        self.fails += b.fails;
        self.fresh_in += b.fresh_in;
        self.cache_read += b.cache_read;
        self.cache_write += b.cache_write;
        self.out += b.out;
        self.usd += b.usd;
    }
    pub fn tokens_in(&self) -> u64 {
        self.fresh_in + self.cache_read + self.cache_write
    }
}

/// Pauses for repeated errors before a lane is off for the run (60 s, 2, 4, 8,
/// 16 min: about half an hour of trying).
const FAIL_RESTS: u32 = 5;

/// Unusable answers in a row that do not count against an account: every try of
/// two passages (`main::MAX_TRIES` with the extra rounds; small files go in a
/// bundle first, then alone).
const ODD_FREE: u32 = 40;

/// Count a failed call. Calls that were already running when the last failure
/// was counted are the same incident (one network drop or sleep times out
/// every running call at once) and do not grow the streak. Four in a row →
/// pause the lane and retry; off for the run only after `FAIL_RESTS` pauses.
fn lane_failed(name: &str, s: &mut LaneState, started: Instant, msg: &str) {
    if s.last_fail.is_some_and(|t| started < t) {
        return;
    }
    let now = Instant::now();
    s.last_fail = Some(now);
    // One refused passage must not rest an account that works for the others;
    // an account that answers nothing else still ends up resting.
    if s.ok > 0 && msg.starts_with(claude::UNREADABLE) && !msg.trim_end().ends_with(':') {
        s.odd_streak += 1;
        if s.odd_streak <= ODD_FREE {
            return;
        }
    }
    s.fail_streak += 1;
    if s.fail_streak < 4 {
        return;
    }
    s.fail_streak = 0;
    s.fail_rests += 1;
    if s.fail_rests > FAIL_RESTS {
        s.off = Some(format!("lỗi liên tiếp: {msg}"));
        crate::say!("[{name}] vẫn lỗi sau {FAIL_RESTS} lần nghỉ — ngừng AI này. Lỗi cuối: {}", short(msg));
    } else {
        let d = Duration::from_secs(60 << (s.fail_rests - 1));
        s.paused_until = Some(now + d);
        crate::say!("[{name}] lỗi 4 lần liên tiếp — nghỉ {} giây rồi thử lại. Lỗi cuối: {}", d.as_secs(), short(msg));
    }
}

impl LaneState {
    /// Out because of errors / overload, not a login or a used up plan.
    fn may_pass(&self) -> bool {
        self.off.as_ref().is_some_and(|m| (m.starts_with("lỗi liên tiếp") || m.starts_with("quá tải")) && !claude::is_login_problem(m))
    }
    fn wake(&mut self) {
        self.off = None;
        self.paused_until = None;
        self.rests = 0;
        self.busy_rests = 0;
        self.fail_rests = 0;
        self.fail_streak = 0;
        self.odd_streak = 0;
    }
}

enum Ready {
    Go,
    Wait,
    Never,
}

impl Lane {
    pub fn is_on(&self) -> bool {
        self.on.load(Relaxed)
    }
    pub fn reads_scans(&self) -> bool {
        self.scan.load(Relaxed)
    }
    pub fn is_backup(&self) -> bool {
        self.backup.load(Relaxed)
    }
    /// Parallel calls allowed now.
    pub fn cap(&self) -> usize {
        let n = self.cap.load(Relaxed).max(1);
        if self.auto.load(Relaxed) {
            ((n as f64 * self.scale.load(Relaxed) as f64 / 1000.0).round() as usize).max(1)
        } else {
            n
        }
    }
    fn plan_left(&self) -> Option<f64> {
        Some(self.left.load(Relaxed)).filter(|&v| v != UNKNOWN).map(|v| v as f64 / 10.0)
    }
    fn claim(&self) -> Option<Claim<'_>> {
        let cap = self.cap();
        let mut s = self.st.lock().unwrap();
        if s.active >= cap {
            return None;
        }
        s.active += 1;
        Some(Claim(self))
    }
    /// Calls running for its share, one more included (low = has room).
    fn load(&self) -> Option<f64> {
        let w = self.weight.load(Relaxed);
        (w > 0).then(|| (self.st.lock().unwrap().active + 1) as f64 / w as f64)
    }

    /// Tokens a call used (for `token_moi_phut`) and totals.
    pub fn used_reply(&self, r: &claude::Reply) {
        self.used(r.input_tokens + r.cache_read + r.cache_write, r.output_tokens);
        crate::live::ctx().add(&Totals {
            fresh_in: r.input_tokens,
            cache_read: r.cache_read,
            cache_write: r.cache_write,
            out: r.output_tokens,
            usd: r.cost_usd,
            ..Default::default()
        });
        let mut s = self.st.lock().unwrap();
        s.fresh_in += r.input_tokens;
        s.cache_read += r.cache_read;
        s.cache_write += r.cache_write;
        s.usd += r.cost_usd;
    }

    pub fn used(&self, input: u64, output: u64) {
        let mut s = self.st.lock().unwrap();
        s.tokens.push_back((Instant::now(), input + output));
        s.tok_in += input;
        s.tok_out += output;
    }

    fn usable(&self) -> bool {
        let s = self.st.lock().unwrap();
        self.is_on() && s.off.is_none() && s.paused_until.is_none_or(|t| t <= Instant::now()) && s.limit_until.is_none_or(|t| t <= chrono::Local::now())
    }

    fn ready(&self, used_today: u64) -> Ready {
        let mut s = self.st.lock().unwrap();
        if s.off.is_some() {
            return Ready::Never;
        }
        let now = Instant::now();
        if s.paused_until.is_some_and(|t| t > now) {
            return Ready::Wait;
        }
        s.paused_until = None;
        if s.limit_until.is_some_and(|t| t > chrono::Local::now()) {
            return Ready::Wait;
        }
        s.limit_until = None;
        if self.per_day > 0 && used_today >= self.per_day {
            if self.wait {
                // Counts start again at midnight.
                let midnight = chrono::Local::now().date_naive().succ_opt().and_then(|d| d.and_hms_opt(0, 1, 0));
                if let Some(t) = midnight.and_then(|t| t.and_local_timezone(chrono::Local).earliest()) {
                    crate::say!("[{}] đã đủ {} lần gọi hôm nay — chờ tới {} rồi dịch tiếp.", self.name, self.per_day, hanmuc::when_vi(t));
                    s.limit_until = Some(t);
                    return Ready::Wait;
                }
            }
            s.off = Some(format!("đã đủ {} lần gọi hôm nay (moi_ngay)", self.per_day));
            return Ready::Never;
        }
        let minute = Duration::from_secs(60);
        while s.starts.front().is_some_and(|t| now - *t > minute) {
            s.starts.pop_front();
        }
        while s.tokens.front().is_some_and(|t| now - t.0 > minute) {
            s.tokens.pop_front();
        }
        if self.rpm > 0 && s.starts.len() >= self.rpm as usize {
            return Ready::Wait;
        }
        if self.tpm > 0 && !s.tokens.is_empty() {
            let sum: u64 = s.tokens.iter().map(|t| t.1).sum();
            let avg = sum / s.tokens.len() as u64;
            if sum + avg > self.tpm {
                return Ready::Wait;
            }
        }
        Ready::Go
    }

    fn rest_after(&self, limit: bool, msg: &str) {
        if limit && self.wait && !claude::is_login_problem(msg) {
            return self.wait_for_reset(msg);
        }
        let mut s = self.st.lock().unwrap();
        let now = Instant::now();
        if limit {
            s.rests += 1;
            if self.rest.is_zero() || s.rests > 3 {
                s.off = Some(format!("hết hạn mức: {msg}"));
                crate::say!("[{}] hết hạn mức — nghỉ tới hết lần chạy này; các AI khác làm tiếp.", self.name);
            } else {
                let d = self.rest * (1 << (s.rests - 1));
                s.paused_until = Some(now + d);
                crate::say!("[{}] hết hạn mức — nghỉ {} giây rồi thử lại.", self.name, d.as_secs());
            }
        } else {
            // Rate limited / overloaded: short pauses, growing; off after many.
            s.busy_rests += 1;
            if s.busy_rests > 6 {
                s.off = Some(format!("quá tải liên tục: {msg}"));
                crate::say!("[{}] quá tải liên tục — tạm ngừng AI này.", self.name);
            } else {
                let d = Duration::from_secs((20u64 << (s.busy_rests - 1)).min(300));
                // Another worker of this lane may already have set a longer pause.
                if s.paused_until.is_none_or(|t| t < now + d) {
                    s.paused_until = Some(now + d);
                    crate::say!("[{}] dịch vụ báo quá tải / gọi nhanh quá — nghỉ {} giây.", self.name, d.as_secs());
                }
            }
        }
    }
}

impl Lane {
    /// Plan limit, waiting mode: pause until the limit resets (asked from the
    /// service when it tells), else probe again every `probe`.
    fn wait_for_reset(&self, msg: &str) {
        let now = chrono::Local::now();
        if self.st.lock().unwrap().limit_until.is_some_and(|t| t > now) {
            return; // another call of this lane already found out
        }
        let (until, why) = match hanmuc::reset_time(&self.limits, msg) {
            // A little after the reset, and never more than 8 days.
            Some((t, why)) => ((t + chrono::Duration::seconds(90)).min(now + chrono::Duration::days(8)), why),
            None => (
                now + chrono::Duration::from_std(self.probe).unwrap_or(chrono::Duration::minutes(30)),
                "không biết giờ hồi — thử lại định kỳ".to_string(),
            ),
        };
        let mut s = self.st.lock().unwrap();
        s.limit_until = Some(until);
        s.rests += 1;
        crate::say!(
            "\n[{}] hết hạn mức ({why}) — chờ tới {} ({}), rồi tự dịch tiếp. Cứ để máy chạy.",
            self.name,
            hanmuc::when_vi(until),
            hanmuc::left_vi(until)
        );
    }
}

/// What one job's call came to.
pub enum Step<J> {
    /// The call worked; these (rest of a split batch, keys to retry) go back.
    Ok(Vec<J>),
    /// The call failed; the job goes back if given (lane health counts it).
    Fail(Option<J>, String),
    /// Rate limited / overloaded: the job goes back first, the lane rests a bit.
    Busy(J, String),
    /// Plan limit: the job goes back first, the lane rests or stops.
    Limit(J, String),
}

impl<J> Step<J> {
    /// A call error as a step; `again` = the job to try again on a failure.
    pub fn from_err(e: CallError, job: J, again: Option<J>) -> Step<J> {
        match e {
            CallError::Limit(m) => Step::Limit(job, m),
            CallError::Busy(m) => Step::Busy(job, m),
            CallError::Other(m) => Step::Fail(again, m),
        }
    }
}

/// Calls per lane per day, kept in `work/han-muc-ngay.json`.
struct Daily {
    path: PathBuf,
    date: String,
    counts: BTreeMap<String, u64>,
}

impl Daily {
    fn load(path: PathBuf) -> Self {
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        let v: serde_json::Value = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let counts = if v["ngay"] == date.as_str() {
            serde_json::from_value(v["dem"].clone()).unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        Daily { path, date, counts }
    }
    fn get(&self, name: &str) -> u64 {
        if chrono::Local::now().format("%Y-%m-%d").to_string() != self.date {
            return 0;
        }
        self.counts.get(name).copied().unwrap_or(0)
    }
    fn add(&mut self, name: &str) {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        if today != self.date {
            self.date = today;
            self.counts.clear();
        }
        *self.counts.entry(name.to_string()).or_default() += 1;
        let v = serde_json::json!({"ngay": self.date, "dem": self.counts});
        let _ = std::fs::write(&self.path, v.to_string());
    }
}

/// The jobs of one `run`, their number readable by the other books.
struct Queue<J> {
    q: Mutex<VecDeque<J>>,
    n: Arc<AtomicUsize>,
}

impl<J> Queue<J> {
    fn with<R>(&self, f: impl FnOnce(&mut VecDeque<J>) -> R) -> R {
        let mut q = self.q.lock().unwrap();
        let r = f(&mut q);
        self.n.store(q.len(), Relaxed);
        r
    }
    fn is_empty(&self) -> bool {
        self.q.lock().unwrap().is_empty()
    }
}

/// A `run` going on, as the other books see it.
struct Running {
    id: usize,
    book: Arc<crate::live::Ctx>,
    queued: Arc<AtomicUsize>,
    images: bool,
    lanes: Vec<String>,
}

impl Running {
    /// It has a job waiting that this lane may take.
    fn wants(&self, l: &Lane) -> bool {
        self.queued.load(Relaxed) > 0 && !self.book.leaving() && (!self.images || l.reads_scans()) && self.lanes.contains(&l.name)
    }
}

/// Takes the run off the list, also after a panic.
struct Listed<'a>(&'a Pool, usize);

impl Drop for Listed<'_> {
    fn drop(&mut self) {
        self.0.runs().retain(|r| r.id != self.1);
    }
}

pub struct Pool {
    /// Only grows (`join`); a `run` works with the lanes there when it started.
    lanes: RwLock<Vec<Arc<Lane>>>,
    pub gate: Gate,
    stagger: Duration,
    daily: Mutex<Daily>,
    runs: Mutex<Vec<Running>>,
    next_run: AtomicUsize,
    /// Plan limits last asked for / last weighed.
    polled: Mutex<(Option<Instant>, Option<Instant>)>,
}

/// The lane of an account; `Err` = cannot run here.
fn make_lane(a: &AiCfg, cfg: &Config, work: &Path, max_procs: usize) -> Result<Lane> {
    let cwd = work.join(".ai-trong").join(slug(&a.ten));
    claude::ensure_dir(&cwd)?;
    let cwd = std::fs::canonicalize(&cwd)?;
    // AI on this PC (llama.cpp): start its server first.
    if a.bat {
        crate::local::ensure(a)?;
    }
    let agent = make_agent(a, cfg, cwd)?;
    let slots = lane_cap(a, max_procs);
    Ok(Lane {
        name: a.ten.clone(),
        agent,
        slots,
        rpm: a.moi_phut,
        tpm: a.token_moi_phut,
        per_day: a.moi_ngay,
        max_chars: a.lo_toi_da,
        on: AtomicBool::new(a.bat),
        backup: AtomicBool::new(a.du_phong),
        scan: AtomicBool::new(a.reads_scans()),
        cap: AtomicUsize::new(slots),
        auto: AtomicBool::new(a.song_song == 0),
        scale: AtomicU32::new(1000),
        left: Arc::new(AtomicU32::new(UNKNOWN)),
        weight: AtomicU32::new(0),
        account: config::account_id(a),
        rest: Duration::from_secs(a.rest_secs()),
        wait: cfg.dich.cho_han_muc,
        probe: Duration::from_secs(a.nghi_giay.filter(|&n| n > 0).unwrap_or(cfg.dich.kiem_lai_phut.max(1) * 60)),
        limits: hanmuc::Source::of(a),
        est_mb: a.est_mb(),
        st: Default::default(),
    })
}

/// A lane from its config block; `Err` = cannot run here (not installed, no key).
pub fn make_agent(a: &AiCfg, cfg: &Config, cwd: PathBuf) -> Result<Agent> {
    let ai = claude::Ai::from_name(&a.loai).unwrap();
    let model = a.model.clone().unwrap_or_else(|| ai.default_model().to_string());
    let given = (!a.chuong_trinh.trim().is_empty()).then(|| PathBuf::from(a.chuong_trinh.trim()));
    let exe = match ai {
        claude::Ai::Lenh => PathBuf::from(&a.lenh[0]),
        _ => claude::find_exe(ai, given.as_deref())?,
    };
    let mut ag = Agent::cli(ai, exe, model, Duration::from_secs(cfg.dich.gioi_han_giay), cwd);
    ag.keep_api_key = cfg.dich.dung_api_key;
    ag.think = cfg.dich.suy_nghi;
    ag.schema = cfg.dich.khuon_json;
    ag.home = config::login_folder(a);
    ag.cmd = a.lenh.clone();
    if let Some(var) = config::account_var(&a.loai).filter(|_| !a.tai_khoan.trim().is_empty()) {
        let dir = config::resolve_dir(&a.tai_khoan);
        if !dir.is_dir() {
            anyhow::bail!(
                "thư mục tài khoản {} chưa có — mở DICH-SACH.bat, tab Tài khoản AI, chọn \"{}\" rồi bấm Đăng nhập",
                dir.display(),
                a.ten
            );
        }
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        ag.env.push((var.to_string(), dir.display().to_string().trim_start_matches(r"\\?\").to_string()));
    }
    if ai == claude::Ai::Api {
        ag.url = a.dia_chi.trim().to_string();
        ag.json_mode = a.json;
        if !a.khoa.trim().is_empty() {
            ag.key = config::api_key(a.khoa.trim()).ok_or_else(|| {
                anyhow::anyhow!(
                    "không có khóa {}: đặt biến môi trường {0} hoặc thêm dòng `{0}=...` vào file {}",
                    a.khoa.trim(),
                    config::KEYS_FILE
                )
            })?;
        }
    }
    Ok(ag)
}

/// Parallel calls of an account (`song_song = 0` = a safe default).
fn lane_cap(a: &AiCfg, max_procs: usize) -> usize {
    (if a.song_song == 0 { a.auto_cap().min(max_procs) } else { a.song_song }).max(1)
}

/// One lane on the run screen.
pub struct LaneRow {
    pub name: String,
    pub label: String,
    pub on: bool,
    pub state: String,
    /// 0 working, 1 waiting / resting / idle, 2 off.
    pub level: u8,
    pub active: usize,
    pub cap: usize,
    pub calls: u64,
    pub ok: u64,
    pub fails: u64,
    pub avg_s: f64,
    /// Read in full (new + written to the cache) / from the cache.
    pub tok_new: u64,
    pub tok_cache: u64,
    pub tok_out: u64,
    /// Plan left (%), when the service tells.
    pub left: Option<f64>,
    pub backup: bool,
    pub scan: bool,
}

/// Lane index of each slot in the order they open: round-robin over lanes.
fn slot_order(slots: &[usize]) -> Vec<usize> {
    let mut out = Vec::new();
    for round in 0..slots.iter().copied().max().unwrap_or(0) {
        out.extend((0..slots.len()).filter(|&i| slots[i] > round));
    }
    out
}

impl Pool {
    /// Every enabled lane that can run on this machine; the others are
    /// reported in the returned warnings. `work` holds the empty folders the
    /// CLIs run in and the daily counts.
    pub fn build(cfg: &Config, work: &Path) -> Result<(Pool, Vec<String>)> {
        let gate = Gate::new(cfg.may.phan_tram);
        let mut lanes = Vec::new();
        let mut warn = Vec::new();
        // Accounts turned off get a lane too (off), so that turning one on in
        // the settings screen while a run goes on lets it join at once.
        for a in &cfg.ai {
            match make_lane(a, cfg, work, gate.max_procs) {
                Ok(l) => lanes.push(l),
                Err(e) if a.bat => warn.push(format!("[{}] bỏ qua: {e:#}", a.ten)),
                Err(_) => {}
            }
        }
        for (i, l) in lanes.iter().enumerate().filter(|(_, l)| l.is_on() && l.account.is_some()) {
            if let Some(o) = lanes[..i].iter().find(|o| o.is_on() && o.account == l.account) {
                warn.push(format!(
                    "[{}] và [{}] đang đăng nhập CÙNG một tài khoản: dùng chung một hạn mức. Muốn thêm hạn mức, mở tab Tài khoản AI và đăng nhập \"{}\" bằng tài khoản khác.",
                    o.name, l.name, l.name
                ));
            }
        }
        if !lanes.iter().any(|l| l.is_on()) {
            bail!("không AI nào chạy được:\n  {}", warn.join("\n  "));
        }
        let daily = Daily::load(work.join("han-muc-ngay.json"));
        let pool = Pool::of(lanes, gate, Duration::from_millis(cfg.may.gian_cach_khoi_dong_ms), daily);
        pool.weigh();
        Ok((pool, warn))
    }

    fn of(lanes: Vec<Lane>, gate: Gate, stagger: Duration, daily: Daily) -> Pool {
        Pool {
            lanes: RwLock::new(lanes.into_iter().map(Arc::new).collect()),
            gate,
            stagger,
            daily: Mutex::new(daily),
            runs: Mutex::new(Vec::new()),
            next_run: AtomicUsize::new(0),
            polled: Mutex::new((None, None)),
        }
    }

    pub fn lanes(&self) -> Vec<Arc<Lane>> {
        self.lanes.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn runs(&self) -> std::sync::MutexGuard<'_, Vec<Running>> {
        self.runs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Open a lane for every account of `cfg` that has none yet (added after
    /// the start). Returns what happened, for the log.
    pub fn join(&self, cfg: &Config, work: &Path) -> Vec<String> {
        let new = self.missing(cfg);
        let mut said = Vec::new();
        for a in cfg.ai.iter().filter(|a| new.contains(&a.ten)) {
            match make_lane(a, cfg, work, self.gate.max_procs) {
                Ok(l) => {
                    self.lanes.write().unwrap_or_else(|e| e.into_inner()).push(Arc::new(l));
                    self.polled.lock().unwrap().0 = None;
                    said.push(format!("Thêm tài khoản {} vào lần chạy.", a.ten));
                }
                Err(e) => said.push(format!("Chưa thêm được tài khoản {}: {e:#}", a.ten)),
            }
        }
        said
    }

    /// Ask the services now and then what is left of each plan (in the
    /// background: no call waits for it), and share the work accordingly.
    fn weigh(&self) {
        let Ok(mut t) = self.polled.try_lock() else { return };
        let lanes = self.lanes();
        if t.0.is_none_or(|t| t.elapsed() >= POLL_EVERY) {
            t.0 = Some(Instant::now());
            // One question per login.
            type Ask = (Option<String>, hanmuc::Source, Vec<(String, Arc<AtomicU32>)>);
            let mut ask: Vec<Ask> = Vec::new();
            for l in lanes.iter().filter(|l| l.is_on() && l.limits.login.is_some()) {
                let to = (l.agent.model.clone(), l.left.clone());
                match ask.iter_mut().find(|a| a.0.is_some() && a.0 == l.account) {
                    Some(a) => a.2.push(to),
                    None => ask.push((l.account.clone(), l.limits.clone(), vec![to])),
                }
            }
            for (_, src, to) in ask {
                std::thread::spawn(move || {
                    // No answer: the last figure stands.
                    let Some((w, _)) = hanmuc::windows(&src) else { return };
                    for (model, left) in to {
                        if let Some(p) = hanmuc::left(&w, &model) {
                            left.store((p * 10.0) as u32, Relaxed);
                        }
                    }
                });
            }
        }
        if t.1.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        t.1 = Some(Instant::now());
        let part: Vec<(&Arc<Lane>, Option<f64>)> = lanes
            .iter()
            .filter(|l| l.is_on() && !l.is_backup())
            .map(|l| {
                let same = lanes.iter().filter(|o| o.is_on() && !o.is_backup() && o.account == l.account).count();
                let share = if l.account.is_some() { same.max(1) } else { 1 };
                (l, l.plan_left().map(|p| p.max(1.0) / share as f64))
            })
            .collect();
        let known: Vec<f64> = part.iter().filter_map(|p| p.1).collect();
        if known.is_empty() {
            return;
        }
        let mean = known.iter().sum::<f64>() / known.len() as f64;
        for (l, w) in part {
            let w = w.unwrap_or(mean);
            l.weight.store(((w * 10.0) as u32).max(1), Relaxed);
            l.scale.store(((w / mean).clamp(0.34, 1.5) * 1000.0) as u32, Relaxed);
        }
    }

    /// Another account with more left for its load could start this call now.
    fn fuller_is_free(&self, me: &Lane, lanes: &[Arc<Lane>], images: bool) -> bool {
        let Some(mine) = me.load() else { return false };
        lanes.iter().any(|l| {
            l.name != me.name
                && l.is_on()
                && (!images || l.reads_scans())
                && l.is_backup() == me.is_backup()
                && l.load().is_some_and(|x| x < mine * 0.999)
                && l.usable()
                && l.st.lock().unwrap().active < l.cap()
                && matches!(l.ready(self.used_today(l)), Ready::Go)
        })
    }

    fn used_today(&self, l: &Lane) -> u64 {
        self.daily.lock().unwrap().get(&l.name)
    }

    /// Every account turned on is out for the run (plan limit, repeated errors).
    pub fn all_out(&self) -> bool {
        self.lanes().iter().filter(|l| l.is_on()).all(|l| l.st.lock().unwrap().off.is_some())
    }

    pub fn health(&self) -> Health {
        let mut h = Health::default();
        for l in self.lanes().iter().filter(|l| l.is_on()) {
            let s = l.st.lock().unwrap();
            h.on += 1;
            h.scan += l.reads_scans() as usize;
            if let Some(m) = &s.off {
                h.off += 1;
                h.revivable += s.may_pass() as usize;
                h.reason = format!("{}: {}", l.name, short(m));
            }
        }
        h
    }

    /// Accounts out because of errors or overload may work again.
    pub fn revive(&self) {
        for l in &self.lanes() {
            let mut s = l.st.lock().unwrap();
            // A new round asks the refused passages again.
            s.odd_streak = 0;
            if s.may_pass() {
                s.wake();
                crate::say!("[{}] thử lại tài khoản này.", l.name);
            }
        }
    }

    /// An account could work right now but no book has a job for it.
    pub fn hungry(&self) -> bool {
        if crate::live::paused() || crate::live::draining() {
            return false;
        }
        self.lanes().iter().any(|l| {
            l.is_on()
                && !l.is_backup()
                && l.usable()
                && l.st.lock().unwrap().active < l.cap()
                && !self.runs().iter().any(|r| r.wants(l))
                && matches!(l.ready(self.used_today(l)), Ready::Go)
        })
    }

    /// Parallel calls the pool can make at most (for the batch size).
    pub fn width(&self, images: bool) -> usize {
        let main: usize = self.lanes().iter().filter(|l| l.is_on() && !l.is_backup() && (!images || l.reads_scans())).map(|l| l.cap()).sum();
        main.max(1).min(self.gate.max_procs)
    }

    /// One line for the screen: calls running per lane, lanes resting or off.
    /// "claude 6 · codex 4 · gemini nghỉ".
    pub fn status(&self) -> String {
        self.rows()
            .iter()
            .filter(|r| r.on)
            .map(|r| if r.level == 0 || r.state == "rảnh" { format!("{} {}", r.name, r.active) } else { format!("{} {}", r.name, r.state) })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Each lane now, for the run screen.
    pub fn rows(&self) -> Vec<LaneRow> {
        let now = Instant::now();
        self.lanes()
            .iter()
            .map(|l| {
                let s = l.st.lock().unwrap();
                let (state, level) = if !l.is_on() {
                    ("tắt".to_string(), 2)
                } else if let Some(m) = &s.off {
                    (format!("ngừng: {}", short(m)), 2)
                } else if let Some(t) = s.limit_until.filter(|t| *t > chrono::Local::now()) {
                    (format!("chờ hạn mức tới {}", hanmuc::when_vi(t)), 1)
                } else if let Some(t) = s.paused_until.filter(|t| *t > now) {
                    (format!("nghỉ {} giây", (t - now).as_secs() + 1), 1)
                } else if s.active > 0 {
                    ("đang dịch".to_string(), 0)
                } else {
                    ("rảnh".to_string(), 1)
                };
                LaneRow {
                    name: l.name.clone(),
                    label: l.agent.label(),
                    on: l.is_on(),
                    state,
                    level,
                    active: s.active,
                    cap: l.cap(),
                    calls: s.calls,
                    ok: s.ok,
                    fails: s.fails,
                    avg_s: if s.calls > 0 { s.ms as f64 / s.calls as f64 / 1000.0 } else { 0.0 },
                    tok_new: s.fresh_in + s.cache_write,
                    tok_cache: s.cache_read,
                    tok_out: s.tok_out,
                    left: l.plan_left(),
                    backup: l.is_backup(),
                    scan: l.reads_scans(),
                }
            })
            .collect()
    }

    /// Follow the settings files while running: turn lanes on / off, scans,
    /// backup, parallel calls. A lane turned on again starts afresh (a lane
    /// stopped for the run by its limit can be sent back to work this way).
    /// Returns what changed, for the log.
    pub fn apply(&self, cfg: &Config) -> Vec<String> {
        let mut said = Vec::new();
        for l in &self.lanes() {
            let a = cfg.ai.iter().find(|a| a.ten == l.name);
            let on = a.is_some_and(|a| a.bat);
            if on != l.is_on() {
                if on {
                    if let Some(a) = a {
                        if let Err(e) = crate::local::ensure(a) {
                            said.push(format!("[{}] chưa bật được: {e:#}", l.name));
                            continue;
                        }
                    }
                    l.st.lock().unwrap().wake();
                }
                l.on.store(on, Relaxed);
                said.push(format!("[{}] {}", l.name, if on { "đã bật — nhận việc ngay" } else { "đã tắt — lượt đang chạy vẫn chờ về" }));
            }
            let Some(a) = a else { continue };
            if a.reads_scans() != l.reads_scans() {
                l.scan.store(a.reads_scans(), Relaxed);
                said.push(format!("[{}] đọc trang scan: {}", l.name, if a.reads_scans() { "có" } else { "không" }));
            }
            if a.du_phong != l.is_backup() {
                l.backup.store(a.du_phong, Relaxed);
                said.push(format!("[{}] dự phòng: {}", l.name, if a.du_phong { "có" } else { "không" }));
            }
            let cap = lane_cap(a, self.gate.max_procs.max(l.slots));
            let auto = a.song_song == 0;
            if cap != l.cap.load(Relaxed) || auto != l.auto.load(Relaxed) {
                l.cap.store(cap, Relaxed);
                l.auto.store(auto, Relaxed);
                said.push(format!("[{}] song song: {cap}", l.name));
            }
        }
        said
    }

    /// Accounts turned on in `cfg` that this pool has no lane for (added
    /// after the run started): they join from the next book.
    pub fn missing(&self, cfg: &Config) -> Vec<String> {
        cfg.ai.iter().filter(|a| a.bat && !self.lanes().iter().any(|l| l.name == a.ten)).map(|a| a.ten.clone()).collect()
    }

    pub fn describe(&self) -> String {
        let mut s = String::new();
        for l in self.lanes().iter().filter(|l| l.is_on()) {
            let mut lim = Vec::new();
            if l.rpm > 0 {
                lim.push(format!("{}/phút", l.rpm));
            }
            if l.tpm > 0 {
                lim.push(format!("{} token/phút", l.tpm));
            }
            if l.per_day > 0 {
                let used = self.daily.lock().unwrap().get(&l.name);
                lim.push(format!("{used}/{} hôm nay", l.per_day));
            }
            if l.is_backup() {
                lim.push("dự phòng".into());
            }
            let lim = if lim.is_empty() { String::new() } else { format!(" · {}", lim.join(" · ")) };
            s.push_str(&format!("  AI {:<12} {} × {} song song{lim}\n", l.name, l.agent.label(), l.cap()));
        }
        s
    }

    /// Run every job. `images`: only lanes that read scans take part.
    /// `true` = every job done; `false` = jobs left (every lane is out, or
    /// the run was told to stop: `live::halt`). Calls already running always
    /// finish and are saved; a pause (`live::paused`) only holds new calls.
    pub fn run<J: Send>(&self, jobs: Vec<J>, images: bool, work: &(dyn Fn(&Lane, J) -> Step<J> + Sync)) -> bool {
        let lanes = self.lanes();
        let book = crate::live::ctx();
        let queue = Queue { n: Arc::new(AtomicUsize::new(jobs.len())), q: Mutex::new(jobs.into_iter().collect::<VecDeque<J>>()) };
        let inflight = AtomicUsize::new(0);
        let fits = |l: &Lane| l.is_on() && (!images || l.reads_scans());
        if images && !lanes.iter().any(|l| fits(l)) {
            crate::live::say("Không AI nào đang bật đọc trang scan (doc_scan): bỏ qua phần này — bật trong tab Tài khoản AI rồi chạy lại.");
            return queue.is_empty();
        }
        let id = self.next_run.fetch_add(1, Relaxed);
        self.runs().push(Running {
            id,
            book: book.clone(),
            queued: queue.n.clone(),
            images,
            lanes: lanes.iter().map(|l| l.name.clone()).collect(),
        });
        let _listed = Listed(self, id);
        self.weigh();
        // Every lane that could work is out for the run. No lane on at all
        // (the user turned them off) is a pause, not the end.
        let all_out = || {
            let mut live = lanes.iter().filter(|l| fits(l)).peekable();
            live.peek().is_some() && live.all(|l| l.st.lock().unwrap().off.is_some())
        };
        let main_usable = || lanes.iter().any(|l| fits(l) && !l.is_backup() && l.usable());
        std::thread::scope(|sc| {
            // Slots open one by one, taking turns between lanes (claude 1,
            // codex 1, claude 2, codex 2…): opening every slot of the first
            // lane first kept the others idle until the queue was drained.
            // Each lane also gets idle threads up to the machine's ceiling,
            // used when its parallel calls are raised (or it is turned on) live.
            let mut order: Vec<(usize, usize, Duration)> = Vec::new();
            let mut opened = vec![0usize; lanes.len()];
            let start: Vec<usize> = lanes.iter().map(|l| if l.is_on() { l.cap() } else { 0 }).collect();
            for (k, &li) in slot_order(&start).iter().enumerate() {
                order.push((li, opened[li], self.stagger * k as u32));
                opened[li] += 1;
            }
            for (li, l) in lanes.iter().enumerate() {
                for slot in opened[li]..self.gate.max_procs.max(l.slots).max(l.cap()) {
                    order.push((li, slot, Duration::ZERO));
                }
            }
            for (li, slot, delay) in order {
                let (lane, lanes, book) = (&*lanes[li], &lanes, book.clone());
                let (queue, inflight) = (&queue, &inflight);
                let (all_out, main_usable, fits) = (&all_out, &main_usable, &fits);
                sc.spawn(move || {
                    crate::live::enter(book.clone());
                    let mut yields = 0;
                    let finished = || queue.is_empty() && inflight.load(Relaxed) == 0;
                    // Ramp up: one more call every `stagger`, not a burst.
                    let t_end = Instant::now() + delay;
                    while Instant::now() < t_end {
                        if finished() || crate::live::halt() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    loop {
                        if finished() || crate::live::halt() || all_out() {
                            return;
                        }
                        let nap = || std::thread::sleep(Duration::from_millis(300));
                        if crate::live::paused() || !fits(lane) || slot >= lane.cap() {
                            nap();
                            continue;
                        }
                        self.weigh();
                        // Nothing to take, or a book started earlier wants this lane.
                        if queue.is_empty() || self.runs().iter().any(|r| r.book.seq < book.seq && r.wants(lane)) {
                            nap();
                            continue;
                        }
                        if lane.is_backup() && main_usable() {
                            nap();
                            continue;
                        }
                        if !matches!(lane.ready(self.used_today(lane)), Ready::Go) {
                            nap();
                            continue;
                        }
                        if yields < YIELDS && self.fuller_is_free(lane, lanes, images) {
                            yields += 1;
                            nap();
                            continue;
                        }
                        let Some(claim) = lane.claim() else {
                            nap();
                            continue;
                        };
                        let Some(_permit) = self.gate.try_start(lane.est_mb) else {
                            drop(claim);
                            nap();
                            continue;
                        };
                        inflight.fetch_add(1, Relaxed);
                        let Some(job) = queue.with(|q| q.pop_front()) else {
                            inflight.fetch_sub(1, Relaxed);
                            drop(_permit);
                            drop(claim);
                            nap();
                            continue;
                        };
                        yields = 0;
                        {
                            let mut s = lane.st.lock().unwrap();
                            s.starts.push_back(Instant::now());
                            s.calls += 1;
                        }
                        self.daily.lock().unwrap().add(&lane.name);
                        let t0 = Instant::now();
                        let step = work(lane, job);
                        drop(_permit);
                        drop(claim);
                        let good = matches!(step, Step::Ok(_)) as u64;
                        book.add(&Totals { calls: 1, ok: good, fails: 1 - good, ..Default::default() });
                        let mut wait_after = Duration::ZERO;
                        {
                            let mut s = lane.st.lock().unwrap();
                            s.ms += t0.elapsed().as_millis();
                            match &step {
                                Step::Ok(_) => {
                                    s.ok += 1;
                                    s.fail_streak = 0;
                                    s.odd_streak = 0;
                                    s.fail_rests = 0;
                                    s.busy_rests = 0;
                                }
                                Step::Fail(_, m) => {
                                    s.fails += 1;
                                    lane_failed(&lane.name, &mut s, t0, m);
                                    wait_after = Duration::from_secs(3 * s.fail_streak.max(1) as u64);
                                }
                                _ => s.fails += 1,
                            }
                        }
                        match step {
                            Step::Ok(back) => queue.with(|q| q.extend(back)),
                            Step::Fail(back, _) => queue.with(|q| q.extend(back)),
                            Step::Busy(j, m) => {
                                queue.with(|q| q.push_front(j));
                                lane.rest_after(false, &m);
                            }
                            Step::Limit(j, m) => {
                                queue.with(|q| q.push_front(j));
                                lane.rest_after(true, &m);
                            }
                        }
                        inflight.fetch_sub(1, Relaxed);
                        std::thread::sleep(wait_after);
                    }
                });
            }
        });
        queue.is_empty()
    }

    /// Per-lane totals (for the log and the screen).
    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for l in &self.lanes() {
            let s = l.st.lock().unwrap();
            t.calls += s.calls;
            t.ok += s.ok;
            t.fails += s.fails;
            t.fresh_in += s.fresh_in;
            t.cache_read += s.cache_read;
            t.cache_write += s.cache_write;
            t.out += s.tok_out;
            t.usd += s.usd;
        }
        t
    }

    pub fn report(&self) -> Vec<serde_json::Value> {
        self.lanes()
            .iter()
            .map(|l| {
                let s = l.st.lock().unwrap();
                serde_json::json!({"ai": l.name, "model": l.agent.label(), "goi": s.calls, "ok": s.ok, "loi": s.fails,
                    "giay_tb": if s.calls > 0 { s.ms as f64 / s.calls as f64 / 1000.0 } else { 0.0 },
                    "in": s.tok_in, "out": s.tok_out, "ngung": s.off})
            })
            .collect()
    }

    pub fn print_report(&self) {
        for l in &self.lanes() {
            let s = l.st.lock().unwrap();
            if s.calls == 0 && s.off.is_none() {
                continue;
            }
            let avg = if s.calls > 0 { s.ms as f64 / s.calls as f64 / 1000.0 } else { 0.0 };
            let off = s.off.as_deref().map(|m| format!(" · ngừng: {}", short(m))).unwrap_or_default();
            eprintln!("  {:<12} {} lần gọi ({} được, {} lỗi), trung bình {avg:.1} s/lần{off}", l.name, s.calls, s.ok, s.fails);
        }
    }
}

fn short(m: &str) -> String {
    m.chars().take(160).collect()
}

fn slug(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    fn lane(name: &str, slots: usize, backup: bool) -> Lane {
        Lane {
            name: name.into(),
            agent: Agent::cli(claude::Ai::Claude, "x".into(), "m".into(), Duration::from_secs(1), ".".into()),
            slots,
            rpm: 0,
            tpm: 0,
            per_day: 0,
            max_chars: 0,
            on: AtomicBool::new(true),
            backup: AtomicBool::new(backup),
            scan: AtomicBool::new(true),
            cap: AtomicUsize::new(slots),
            auto: AtomicBool::new(false),
            scale: AtomicU32::new(1000),
            left: Arc::new(AtomicU32::new(UNKNOWN)),
            weight: AtomicU32::new(0),
            account: None,
            rest: Duration::ZERO,
            wait: false,
            probe: Duration::from_secs(60),
            limits: Default::default(),
            est_mb: 1,
            st: Default::default(),
        }
    }

    fn pool(lanes: Vec<Lane>) -> Pool {
        let mut gate = Gate::new(90);
        gate.max_procs = 16;
        // Not this machine's live load: on a busy CI runner the gate let one
        // call through at a time and some lanes never got a turn.
        gate.pct = 100_000;
        gate.gap = Duration::ZERO;
        let daily = Daily { path: std::env::temp_dir().join("pdf2pdf-test-daily.json"), date: String::new(), counts: Default::default() };
        Pool::of(lanes, gate, Duration::ZERO, daily)
    }

    /// `live` flags are global: runs of these tests one at a time.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn a_gentle_stop_lets_every_running_call_come_back() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let p = pool(vec![lane("a", 3, false)]);
        let (started, finished) = (AtomicU64::new(0), AtomicU64::new(0));
        let ok = p.run((0..30u32).collect(), false, &|_: &Lane, j: u32| {
            started.fetch_add(1, Relaxed);
            if j == 2 {
                crate::live::set_drain(true);
            }
            std::thread::sleep(Duration::from_millis(30));
            finished.fetch_add(1, Relaxed);
            Step::Ok(vec![])
        });
        crate::live::set_drain(false);
        assert!(!ok, "jobs are left");
        let (s, f) = (started.load(Relaxed), finished.load(Relaxed));
        assert_eq!(s, f, "a call that started always finishes");
        assert!((3..30).contains(&s), "{s}");
    }

    #[test]
    fn lanes_follow_the_settings_while_running() {
        let p = pool(vec![lane("a", 2, false)]);
        let mut cfg = Config::default();
        cfg.ai.push(AiCfg { ten: "a".into(), loai: "lenh".into(), bat: false, ..Default::default() });
        p.apply(&cfg);
        assert!(!p.lanes()[0].is_on());
        p.lanes()[0].st.lock().unwrap().off = Some("hết hạn mức".into());
        cfg.ai[0] = AiCfg { ten: "a".into(), loai: "lenh".into(), bat: true, song_song: 5, doc_scan: Some(false), du_phong: true, ..Default::default() };
        cfg.ai.push(AiCfg { ten: "moi".into(), loai: "claude".into(), bat: true, ..Default::default() });
        let said = p.apply(&cfg);
        let l = &p.lanes()[0];
        assert!(l.is_on() && l.cap() == 5 && !l.reads_scans() && l.is_backup(), "{said:?}");
        // Turned on again: back to work even after being out for the run.
        assert!(l.st.lock().unwrap().off.is_none());
        assert_eq!(p.missing(&cfg), vec!["moi".to_string()]);
    }

    #[test]
    fn jobs_are_shared_and_a_limited_lane_hands_over() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let p = pool(vec![lane("a", 2, false), lane("b", 2, false), lane("c", 1, true)]);
        let done = Mutex::new(Vec::new());
        let by_a = AtomicU64::new(0);
        let ok = p.run((0..12).collect(), false, &|l: &Lane, j: u32| {
            if l.name == "a" {
                // Lane a hits its plan limit on its first call.
                by_a.fetch_add(1, Relaxed);
                return Step::Limit(j, "limit".into());
            }
            std::thread::sleep(Duration::from_millis(5));
            done.lock().unwrap().push((l.name.clone(), j));
            Step::Ok(vec![])
        });
        assert!(ok);
        let d = done.into_inner().unwrap();
        let mut js: Vec<u32> = d.iter().map(|x| x.1).collect();
        js.sort();
        assert_eq!(js, (0..12).collect::<Vec<_>>());
        // The backup lane stays idle while b works.
        assert!(d.iter().all(|x| x.0 == "b"));
        assert!(by_a.load(Relaxed) <= 2);
    }

    #[test]
    fn an_account_with_more_left_works_more() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let p = pool(vec![lane("a", 4, false), lane("b", 4, false), lane("fixed", 4, false)]);
        let ls = p.lanes();
        for (l, left) in ls.iter().zip([200, 900, 550]) {
            l.left.store(left, Relaxed);
            l.auto.store(l.name != "fixed", Relaxed);
        }
        p.weigh();
        assert_eq!((ls[0].cap(), ls[1].cap(), ls[2].cap()), (1, 6, 4));
        let by = Mutex::new(BTreeMap::<String, u32>::new());
        let ok = p.run((0..60).collect(), false, &|l: &Lane, _: u32| {
            *by.lock().unwrap().entry(l.name.clone()).or_default() += 1;
            std::thread::sleep(Duration::from_millis(400));
            Step::Ok(vec![])
        });
        let by = by.into_inner().unwrap();
        let n = |k: &str| by.get(k).copied().unwrap_or(0);
        assert!(ok && n("a") > 0 && n("b") > 2 * n("a"), "{by:?}");
        // Two lanes of one login share what is left of it.
        let p = pool(vec![lane("a", 4, false), lane("b", 4, false), lane("c", 4, false)]);
        let ls: Vec<Arc<Lane>> = [("a", "x"), ("b", "x"), ("c", "y")]
            .iter()
            .map(|(n, acc)| {
                let mut l = lane(n, 4, false);
                l.account = Some(acc.to_string());
                l.left.store(800, Relaxed);
                Arc::new(l)
            })
            .collect();
        *p.lanes.write().unwrap() = ls.clone();
        p.weigh();
        let w: Vec<u32> = ls.iter().map(|l| l.weight.load(Relaxed)).collect();
        assert_eq!(w, [400, 400, 800]);
    }

    #[test]
    fn two_books_share_the_lanes_and_the_first_goes_first() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let p = pool(vec![lane("a", 3, false)]);
        assert!(p.hungry(), "no book has a job");
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let order = Mutex::new(Vec::new());
        std::thread::scope(|sc| {
            for (book, wait) in [("A.pdf", 0), ("B.pdf", 100)] {
                let ctx = crate::live::Ctx::new(book, Path::new(""));
                let (p, now, most, order) = (&p, &now, &most, &order);
                sc.spawn(move || {
                    std::thread::sleep(Duration::from_millis(wait));
                    crate::live::enter(ctx.clone());
                    let ok = p.run((0..12u32).collect(), false, &|_: &Lane, _| {
                        most.fetch_max(now.fetch_add(1, Relaxed) + 1, Relaxed);
                        order.lock().unwrap().push(crate::live::ctx().name.clone());
                        std::thread::sleep(Duration::from_millis(60));
                        now.fetch_sub(1, Relaxed);
                        Step::Ok(vec![])
                    });
                    assert!(ok);
                    assert_eq!(ctx.totals().calls, 12, "each book counts its own calls");
                });
            }
        });
        assert!(most.load(Relaxed) <= 3, "the two books share one limit");
        let order = order.into_inner().unwrap();
        let last_a = order.iter().rposition(|b| b == "A.pdf").unwrap();
        assert!(last_a < 14, "{order:?}");
        assert!(p.runs().is_empty() && p.hungry());
    }

    #[test]
    fn a_refused_passage_does_not_rest_the_account() {
        let refused = format!("{}: I cannot help", claude::UNREADABLE);
        let mut s = LaneState { ok: 1, ..Default::default() };
        for _ in 0..ODD_FREE {
            lane_failed("a", &mut s, Instant::now(), &refused);
        }
        assert!(s.paused_until.is_none() && s.fail_streak == 0);
        for _ in 0..4 {
            lane_failed("a", &mut s, Instant::now(), &refused);
        }
        assert!(s.paused_until.is_some(), "answers nothing else: rests");
        // Never a good answer, or an empty one: counted from the start.
        for (ok, m) in [(0, refused.clone()), (1, format!("{}: ", claude::UNREADABLE))] {
            let mut s = LaneState { ok, ..Default::default() };
            for _ in 0..4 {
                lane_failed("a", &mut s, Instant::now(), &m);
            }
            assert!(s.paused_until.is_some());
        }
    }

    #[test]
    fn all_lanes_out_stops_with_jobs_left() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let p = pool(vec![lane("a", 1, false), lane("b", 1, true)]);
        assert!(!p.all_out());
        let ok = p.run((0..5).collect(), false, &|_: &Lane, j: u32| Step::Limit(j, "limit".into()));
        assert!(!ok && p.all_out());
        // A used up plan is not woken up; repeated errors and overload are.
        assert_eq!((p.health().off, p.health().revivable), (2, 0));
        let l = &p.lanes()[0];
        l.st.lock().unwrap().off = Some("lỗi liên tiếp: timeout".into());
        assert_eq!(p.health().revivable, 1);
        p.revive();
        assert!(l.usable() && !p.all_out() && p.health().off == 1);
        l.st.lock().unwrap().off = Some("lỗi liên tiếp: Not logged in".into());
        p.revive();
        assert!(!l.usable());
    }

    #[test]
    fn a_waiting_lane_pauses_instead_of_stopping() {
        let mut l = lane("a", 1, false);
        l.wait = true;
        l.limits = hanmuc::Source { kind: "gemini".into(), login: None, exe: None };
        l.rest_after(true, "quota exceeded, please retry in 2 hours");
        let s = l.st.lock().unwrap();
        assert!(s.off.is_none());
        let t = s.limit_until.unwrap();
        let left = (t - chrono::Local::now()).num_minutes();
        assert!((119..=122).contains(&left), "{left}");
        drop(s);
        assert!(!l.usable());
        // A login problem is not waited for.
        let mut l2 = lane("b", 1, false);
        l2.wait = true;
        l2.rest_after(true, "Not logged in · Please run /login");
        assert!(l2.st.lock().unwrap().limit_until.is_none());
    }

    #[test]
    fn retries_and_splits_come_back() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let p = pool(vec![lane("a", 3, false)]);
        let seen = Mutex::new(Vec::new());
        // Job n > 1 splits into n-1 and 1 until all are ones.
        let ok = p.run(vec![4u32], false, &|_: &Lane, j: u32| {
            seen.lock().unwrap().push(j);
            if j > 1 {
                Step::Ok(vec![j - 1, 1])
            } else {
                Step::Ok(vec![])
            }
        });
        assert!(ok);
        assert_eq!(seen.into_inner().unwrap().iter().filter(|&&j| j == 1).count(), 4);
    }

    #[test]
    fn a_burst_of_failures_is_one_incident_and_only_pauses() {
        let l = lane("a", 10, false);
        let mut s = LaneState::default();
        // Ten running calls time out together (the PC slept): streak 1, lane on.
        let started = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        for _ in 0..10 {
            lane_failed(&l.name, &mut s, started, "quá 600 giây");
        }
        assert_eq!(s.fail_streak, 1);
        assert!(s.off.is_none() && s.paused_until.is_none());
        // Four separate failures in a row: a pause, not off.
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(2));
            lane_failed(&l.name, &mut s, Instant::now(), "x");
        }
        assert!(s.off.is_none());
        assert!(s.paused_until.is_some());
        assert_eq!(s.fail_rests, 1);
        // Off only after FAIL_RESTS pauses.
        for _ in 0..4 * FAIL_RESTS {
            std::thread::sleep(Duration::from_millis(2));
            lane_failed(&l.name, &mut s, Instant::now(), "x");
        }
        assert!(s.off.is_some());
    }

    #[test]
    fn slots_open_taking_turns_between_lanes() {
        assert_eq!(super::slot_order(&[3, 2]), vec![0, 1, 0, 1, 0]);
        assert_eq!(super::slot_order(&[1, 3]), vec![0, 1, 1, 1]);
    }
}
