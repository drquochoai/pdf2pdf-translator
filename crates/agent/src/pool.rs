//! Several AIs translating one book at the same time. Each AI (a "lane":
//! Claude, Codex, Gemini, an API, any program) runs its own workers; all of
//! them take jobs from one shared queue, so a fast lane simply takes more.
//! Each lane keeps its own limits (parallel calls, calls a minute, tokens a
//! minute, calls a day — remembered across runs) and its own state: a lane
//! that is rate limited rests a little, one at its plan limit rests or stops,
//! one that keeps failing stops; the others carry on. Nothing stops until
//! every lane is out. Every process start also passes the machine gate
//! (`sys::Gate`: CPU / memory share).

use crate::claude::{self, Agent, CallError};
use crate::config::{self, AiCfg, Config};
use crate::sys::Gate;
use anyhow::{bail, Result};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Lane {
    pub name: String,
    pub agent: Agent,
    pub slots: usize,
    pub rpm: u32,
    pub tpm: u64,
    pub per_day: u64,
    /// Largest batch (characters) this lane takes; 0 = any.
    pub max_chars: usize,
    pub backup: bool,
    pub scan: bool,
    /// Rest after a plan limit; zero = off for the run.
    pub rest: Duration,
    pub est_mb: u64,
    st: Mutex<LaneState>,
}

#[derive(Default)]
struct LaneState {
    starts: VecDeque<Instant>,
    tokens: VecDeque<(Instant, u64)>,
    paused_until: Option<Instant>,
    off: Option<String>,
    rests: u32,
    busy_rests: u32,
    fail_streak: u32,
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
    s.fail_streak += 1;
    if s.fail_streak < 4 {
        return;
    }
    s.fail_streak = 0;
    s.fail_rests += 1;
    if s.fail_rests > FAIL_RESTS {
        s.off = Some(format!("lỗi liên tiếp: {msg}"));
        eprintln!("\n[{name}] vẫn lỗi sau {FAIL_RESTS} lần nghỉ — ngừng AI này. Lỗi cuối: {}", short(msg));
    } else {
        let d = Duration::from_secs(60 << (s.fail_rests - 1));
        s.paused_until = Some(now + d);
        eprintln!("\n[{name}] lỗi 4 lần liên tiếp — nghỉ {} giây rồi thử lại. Lỗi cuối: {}", d.as_secs(), short(msg));
    }
}

enum Ready {
    Go,
    Wait,
    Never,
}

impl Lane {
    /// Tokens a call used (for `token_moi_phut`) and totals.
    pub fn used_reply(&self, r: &claude::Reply) {
        self.used(r.input_tokens + r.cache_read + r.cache_write, r.output_tokens);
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
        s.off.is_none() && s.paused_until.is_none_or(|t| t <= Instant::now())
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
        if self.per_day > 0 && used_today >= self.per_day {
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
        let mut s = self.st.lock().unwrap();
        let now = Instant::now();
        if limit {
            s.rests += 1;
            if self.rest.is_zero() || s.rests > 3 {
                s.off = Some(format!("hết hạn mức: {msg}"));
                eprintln!("\n[{}] hết hạn mức — nghỉ tới hết lần chạy này; các AI khác làm tiếp.", self.name);
            } else {
                let d = self.rest * (1 << (s.rests - 1));
                s.paused_until = Some(now + d);
                eprintln!("\n[{}] hết hạn mức — nghỉ {} giây rồi thử lại.", self.name, d.as_secs());
            }
        } else {
            // Rate limited / overloaded: short pauses, growing; off after many.
            s.busy_rests += 1;
            if s.busy_rests > 6 {
                s.off = Some(format!("quá tải liên tục: {msg}"));
                eprintln!("\n[{}] quá tải liên tục — tạm ngừng AI này.", self.name);
            } else {
                let d = Duration::from_secs((20u64 << (s.busy_rests - 1)).min(300));
                // Another worker of this lane may already have set a longer pause.
                if s.paused_until.is_none_or(|t| t < now + d) {
                    s.paused_until = Some(now + d);
                    eprintln!("\n[{}] dịch vụ báo quá tải / gọi nhanh quá — nghỉ {} giây.", self.name, d.as_secs());
                }
            }
        }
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

pub struct Pool {
    pub lanes: Vec<Lane>,
    pub gate: Gate,
    stagger: Duration,
    daily: Mutex<Daily>,
    active: AtomicUsize,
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
    ag.cmd = a.lenh.clone();
    if let Some(var) = config::account_var(&a.loai).filter(|_| !a.tai_khoan.trim().is_empty()) {
        let dir = PathBuf::from(a.tai_khoan.trim());
        if !dir.is_dir() {
            anyhow::bail!(
                "thư mục tài khoản {} chưa có — đăng nhập trước: {}",
                dir.display(),
                config::login_hint(&a.loai, &dir)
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
        for a in cfg.ai.iter().filter(|a| a.bat) {
            let cwd = work.join(".ai-trong").join(slug(&a.ten));
            claude::ensure_dir(&cwd)?;
            let cwd = std::fs::canonicalize(&cwd)?;
            match make_agent(a, cfg, cwd) {
                Ok(agent) => {
                    let slots = if a.song_song == 0 { a.auto_cap().min(gate.max_procs) } else { a.song_song };
                    lanes.push(Lane {
                        name: a.ten.clone(),
                        agent,
                        slots: slots.max(1),
                        rpm: a.moi_phut,
                        tpm: a.token_moi_phut,
                        per_day: a.moi_ngay,
                        max_chars: a.lo_toi_da,
                        backup: a.du_phong,
                        scan: a.reads_scans(),
                        rest: Duration::from_secs(a.rest_secs()),
                        est_mb: a.est_mb(),
                        st: Default::default(),
                    });
                }
                Err(e) => warn.push(format!("[{}] bỏ qua: {e:#}", a.ten)),
            }
        }
        if lanes.is_empty() {
            bail!("không AI nào chạy được:\n  {}", warn.join("\n  "));
        }
        let daily = Daily::load(work.join("han-muc-ngay.json"));
        Ok((
            Pool {
                lanes,
                gate,
                stagger: Duration::from_millis(cfg.may.gian_cach_khoi_dong_ms),
                daily: Mutex::new(daily),
                active: AtomicUsize::new(0),
            },
            warn,
        ))
    }

    /// Parallel calls the pool can make at most (for the batch size).
    pub fn width(&self, images: bool) -> usize {
        let main: usize = self.lanes.iter().filter(|l| !l.backup && (!images || l.scan)).map(|l| l.slots).sum();
        main.max(1).min(self.gate.max_procs)
    }

    /// One line for the screen: calls running per lane, lanes resting or off.
    /// "claude 6 · codex 4 · gemini nghỉ".
    pub fn status(&self) -> String {
        let now = Instant::now();
        self.lanes
            .iter()
            .map(|l| {
                let s = l.st.lock().unwrap();
                if s.off.is_some() {
                    format!("{} ngừng", l.name)
                } else if s.paused_until.is_some_and(|t| t > now) {
                    format!("{} nghỉ", l.name)
                } else {
                    format!("{} {}", l.name, s.active)
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn describe(&self) -> String {
        let mut s = String::new();
        for l in &self.lanes {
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
            if l.backup {
                lim.push("dự phòng".into());
            }
            let lim = if lim.is_empty() { String::new() } else { format!(" · {}", lim.join(" · ")) };
            s.push_str(&format!("  AI {:<12} {} × {} song song{lim}\n", l.name, l.agent.label(), l.slots));
        }
        s
    }

    /// Run every job. `images`: only lanes that read scans take part.
    /// `true` = every job done; `false` = every lane is out (jobs left).
    pub fn run<J: Send>(&self, jobs: Vec<J>, images: bool, work: &(dyn Fn(&Lane, J) -> Step<J> + Sync)) -> bool {
        let queue = Mutex::new(jobs.into_iter().collect::<VecDeque<J>>());
        let inflight = AtomicUsize::new(0);
        let lanes: Vec<&Lane> = self.lanes.iter().filter(|l| !images || l.scan).collect();
        if lanes.is_empty() {
            eprintln!("Không AI nào bật doc_scan = true: bỏ qua phần này.");
            return queue.lock().unwrap().is_empty();
        }
        let all_out = || lanes.iter().all(|l| l.st.lock().unwrap().off.is_some());
        let main_usable = || lanes.iter().any(|l| !l.backup && l.usable());
        std::thread::scope(|sc| {
            // Slots open one by one, taking turns between lanes (claude 1,
            // codex 1, claude 2, codex 2…): opening every slot of the first
            // lane first kept the others idle until the queue was drained.
            let order = slot_order(&lanes.iter().map(|l| l.slots).collect::<Vec<_>>());
            for (k, &li) in order.iter().enumerate() {
                let lane = lanes[li];
                {
                    let delay = self.stagger * k as u32;
                    let (queue, inflight) = (&queue, &inflight);
                    let (all_out, main_usable) = (&all_out, &main_usable);
                    sc.spawn(move || {
                        // Ramp up: one more call every `stagger`, not a burst.
                        let t_end = Instant::now() + delay;
                        while Instant::now() < t_end {
                            if queue.lock().unwrap().is_empty() && inflight.load(Relaxed) == 0 {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(200));
                        }
                        loop {
                            if queue.lock().unwrap().is_empty() && inflight.load(Relaxed) == 0 {
                                return;
                            }
                            if all_out() {
                                return;
                            }
                            let nap = || std::thread::sleep(Duration::from_millis(300));
                            if lane.backup && main_usable() {
                                nap();
                                continue;
                            }
                            let used = self.daily.lock().unwrap().get(&lane.name);
                            match lane.ready(used) {
                                Ready::Never => return,
                                Ready::Wait => {
                                    nap();
                                    continue;
                                }
                                Ready::Go => {}
                            }
                            let Some(_permit) = self.gate.try_start(lane.est_mb) else {
                                nap();
                                continue;
                            };
                            let Some(job) = queue.lock().unwrap().pop_front() else {
                                drop(_permit);
                                nap();
                                continue;
                            };
                            inflight.fetch_add(1, Relaxed);
                            self.active.fetch_add(1, Relaxed);
                            {
                                let mut s = lane.st.lock().unwrap();
                                s.starts.push_back(Instant::now());
                                s.active += 1;
                                s.calls += 1;
                            }
                            self.daily.lock().unwrap().add(&lane.name);
                            let t0 = Instant::now();
                            let step = work(lane, job);
                            drop(_permit);
                            let mut wait_after = Duration::ZERO;
                            {
                                let mut s = lane.st.lock().unwrap();
                                s.active -= 1;
                                s.ms += t0.elapsed().as_millis();
                                match &step {
                                    Step::Ok(_) => {
                                        s.ok += 1;
                                        s.fail_streak = 0;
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
                                Step::Ok(back) => queue.lock().unwrap().extend(back),
                                Step::Fail(back, _) => queue.lock().unwrap().extend(back),
                                Step::Busy(j, m) => {
                                    queue.lock().unwrap().push_front(j);
                                    lane.rest_after(false, &m);
                                }
                                Step::Limit(j, m) => {
                                    queue.lock().unwrap().push_front(j);
                                    lane.rest_after(true, &m);
                                }
                            }
                            self.active.fetch_sub(1, Relaxed);
                            inflight.fetch_sub(1, Relaxed);
                            std::thread::sleep(wait_after);
                        }
                    });
                }
            }
        });
        let left = queue.lock().unwrap().is_empty();
        left
    }

    /// Per-lane totals (for the log and the screen).
    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for l in &self.lanes {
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
        self.lanes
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
        for l in &self.lanes {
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
            backup,
            scan: true,
            rest: Duration::ZERO,
            est_mb: 1,
            st: Default::default(),
        }
    }

    fn pool(lanes: Vec<Lane>) -> Pool {
        let mut gate = Gate::new(90);
        gate.max_procs = 16;
        gate.gap = Duration::ZERO;
        Pool {
            lanes,
            gate,
            stagger: Duration::ZERO,
            daily: Mutex::new(Daily { path: std::env::temp_dir().join("pdf2pdf-test-daily.json"), date: String::new(), counts: Default::default() }),
            active: AtomicUsize::new(0),
        }
    }

    #[test]
    fn jobs_are_shared_and_a_limited_lane_hands_over() {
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
    fn all_lanes_out_stops_with_jobs_left() {
        let p = pool(vec![lane("a", 1, false), lane("b", 1, true)]);
        let ok = p.run((0..5).collect(), false, &|_: &Lane, j: u32| Step::Limit(j, "limit".into()));
        assert!(!ok);
    }

    #[test]
    fn retries_and_splits_come_back() {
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
