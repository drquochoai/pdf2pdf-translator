//! The machine: CPU threads, memory, CPU load, and the gate that keeps every
//! AI process we start within a share (default 90 %) of the whole machine,
//! background load included.
//! The AI runs remotely; locally each call is one CLI process (Claude Code /
//! Gemini CLI are Node programs, a few hundred MB each), so memory is what
//! really runs out first. The gate checks the live numbers before each start.

use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Mem {
    pub total_mb: u64,
    pub avail_mb: u64,
}

/// While alive, Windows does not go to sleep on idle (the screen may still
/// turn off). A long run that slept stopped every AI at wake-up.
pub struct KeepAwake;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

#[cfg(windows)]
const ES_CONTINUOUS: u32 = 0x8000_0000;
#[cfg(windows)]
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

impl KeepAwake {
    pub fn new() -> Self {
        #[cfg(windows)]
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        KeepAwake
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// What the PC does once a run has ended (`[may] khi_xong`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AfterRun {
    Nothing,
    Sleep,
    Hibernate,
    Shutdown,
}

impl AfterRun {
    pub const ALL: [AfterRun; 4] = [AfterRun::Nothing, AfterRun::Sleep, AfterRun::Hibernate, AfterRun::Shutdown];
    pub fn key(self) -> &'static str {
        match self {
            AfterRun::Nothing => "khong",
            AfterRun::Sleep => "ngu",
            AfterRun::Hibernate => "ngu_dong",
            AfterRun::Shutdown => "tat",
        }
    }
    pub fn from_key(k: &str) -> Option<AfterRun> {
        AfterRun::ALL.into_iter().find(|a| a.key() == k.trim())
    }
    pub fn label(self) -> &'static str {
        match self {
            AfterRun::Nothing => "không làm gì",
            AfterRun::Sleep => "ngủ (sleep)",
            AfterRun::Hibernate => "ngủ đông",
            AfterRun::Shutdown => "tắt máy",
        }
    }
    pub fn next(self) -> AfterRun {
        let i = AfterRun::ALL.iter().position(|a| *a == self).unwrap_or(0);
        AfterRun::ALL[(i + 1) % AfterRun::ALL.len()]
    }
}

/// Set (or in tests): `power_down` only tells what it would do.
pub const NO_POWER_ENV: &str = "PDF2PDF_KHONG_TAT";

/// Sleep, hibernate or shut down now, without asking other programs.
/// Returns what was done.
pub fn power_down(a: AfterRun) -> anyhow::Result<String> {
    if a == AfterRun::Nothing {
        return Ok(String::new());
    }
    if cfg!(test) || std::env::var_os(NO_POWER_ENV).is_some() {
        return Ok(format!("(thử: máy sẽ {})", a.label()));
    }
    power::down(a)
}

#[cfg(windows)]
mod power {
    use super::AfterRun;
    use anyhow::{bail, Result};

    #[link(name = "powrprof")]
    extern "system" {
        fn SetSuspendState(hibernate: u8, force: u8, no_wake_events: u8) -> u8;
        fn IsPwrSuspendAllowed() -> u8;
        fn IsPwrHibernateAllowed() -> u8;
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlAdjustPrivilege(privilege: u32, enable: u8, thread: u8, was: *mut u8) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(wnd: isize, msg: u32, w: usize, l: isize) -> i32;
    }
    const SE_SHUTDOWN: u32 = 19;

    fn suspend(hibernate: bool) -> Result<()> {
        let mut was = 0u8;
        // SAFETY: plain calls; the privilege is needed by SetSuspendState.
        let ok = unsafe {
            RtlAdjustPrivilege(SE_SHUTDOWN, 1, 0, &mut was);
            SetSuspendState(hibernate as u8, 1, 0)
        };
        if ok == 0 {
            bail!("Windows từ chối: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn down(a: AfterRun) -> Result<String> {
        match a {
            AfterRun::Nothing => {}
            AfterRun::Shutdown => {
                let out = std::process::Command::new("shutdown").args(["/s", "/f", "/t", "5"]).output()?;
                if !out.status.success() {
                    bail!("lệnh shutdown lỗi (mã {:?})", out.status.code());
                }
            }
            AfterRun::Hibernate => {
                // SAFETY: no arguments.
                if unsafe { IsPwrHibernateAllowed() } == 0 {
                    bail!("máy này đang tắt chế độ ngủ đông (bật: mở PowerShell quyền quản trị, gõ powercfg /hibernate on)");
                }
                suspend(true)?;
            }
            AfterRun::Sleep => {
                // SAFETY: no arguments.
                if unsafe { IsPwrSuspendAllowed() } != 0 {
                    suspend(false)?;
                } else {
                    // Modern Standby (S0) only: such a PC goes to sleep when its
                    // screen turns off. HWND_BROADCAST, WM_SYSCOMMAND, SC_MONITORPOWER, off.
                    // SAFETY: a posted message, nothing shared.
                    if unsafe { PostMessageW(0xffff, 0x0112, 0xF170, 2) } == 0 {
                        bail!("không tắt được màn hình: {}", std::io::Error::last_os_error());
                    }
                }
            }
        }
        Ok(format!("Đã ra lệnh: {}.", a.label()))
    }
}

#[cfg(not(windows))]
mod power {
    use super::AfterRun;
    pub fn down(a: AfterRun) -> anyhow::Result<String> {
        let args: &[&str] = match a {
            AfterRun::Shutdown => &["poweroff"],
            AfterRun::Hibernate => &["hibernate"],
            _ => &["suspend"],
        };
        let ok = std::process::Command::new("systemctl").args(args).status()?.success();
        anyhow::ensure!(ok, "systemctl {} lỗi", args[0]);
        Ok(format!("Đã ra lệnh: {}.", a.label()))
    }
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

#[cfg(windows)]
mod os {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page: u64,
        avail_page: u64,
        total_virt: u64,
        avail_virt: u64,
        avail_ext: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(p: *mut MemoryStatusEx) -> i32;
        fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    }

    pub fn memory() -> Option<super::Mem> {
        let mut m = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32,
            load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page: 0,
            avail_page: 0,
            total_virt: 0,
            avail_virt: 0,
            avail_ext: 0,
        };
        // SAFETY: plain out-parameter struct with its length set.
        if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
            return None;
        }
        Some(super::Mem { total_mb: m.total_phys >> 20, avail_mb: m.avail_phys >> 20 })
    }

    /// (idle, total) CPU time since boot, all cores.
    pub fn cpu_times() -> Option<(u64, u64)> {
        let (mut i, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default());
        // SAFETY: three out-parameters.
        if unsafe { GetSystemTimes(&mut i, &mut k, &mut u) } == 0 {
            return None;
        }
        let v = |t: &FileTime| (t.hi as u64) << 32 | t.lo as u64;
        // Kernel time includes idle time.
        Some((v(&i), v(&k) + v(&u)))
    }
}

/// Draw and read on this program's own console window even when its standard
/// handles are pipes. The settings screen opened from a run (`C`) inherits
/// the run's stdout, a pipe (`… | Out-Host` in dich-sach.ps1): the screen went
/// into that pipe and the new window stayed blank.
#[cfg(windows)]
pub fn own_console() {
    use std::io::IsTerminal;
    use std::os::windows::io::IntoRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
    }
    let open = |name: &str| std::fs::OpenOptions::new().read(true).write(true).open(name).ok();
    let put = |which: i32, name: &str| {
        if let Some(f) = open(name) {
            // SAFETY: a valid console handle, never closed (kept by the process).
            unsafe { SetStdHandle(which as u32, f.into_raw_handle().cast()) };
        }
    };
    if !std::io::stdin().is_terminal() {
        put(-10, "CONIN$");
    }
    if !std::io::stdout().is_terminal() {
        put(-11, "CONOUT$");
    }
    if !std::io::stderr().is_terminal() {
        put(-12, "CONOUT$");
    }
}
#[cfg(not(windows))]
pub fn own_console() {}

#[cfg(not(windows))]
mod os {
    pub fn memory() -> Option<super::Mem> {
        let s = std::fs::read_to_string("/proc/meminfo").ok()?;
        let get = |k: &str| {
            s.lines()
                .find(|l| l.starts_with(k))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        };
        Some(super::Mem { total_mb: get("MemTotal:")? >> 10, avail_mb: get("MemAvailable:")? >> 10 })
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        let s = std::fs::read_to_string("/proc/stat").ok()?;
        let v: Vec<u64> = s.lines().next()?.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
        let idle = v.get(3)? + v.get(4).unwrap_or(&0);
        Some((idle, v.iter().sum()))
    }
}

pub use os::memory;

/// CPU busy % (all cores) measured over `ms` milliseconds.
pub fn cpu_busy(ms: u64) -> Option<f32> {
    let a = os::cpu_times()?;
    std::thread::sleep(Duration::from_millis(ms));
    let b = os::cpu_times()?;
    Some(busy_between(a, b))
}

fn busy_between((i0, t0): (u64, u64), (i1, t1): (u64, u64)) -> f32 {
    let dt = t1.saturating_sub(t0).max(1);
    (100.0 * (1.0 - i1.saturating_sub(i0) as f32 / dt as f32)).clamp(0.0, 100.0)
}

/// What is left for us when the whole machine (background + us) may use at
/// most `pct` %: (CPU % of all cores, RAM MB). Background already at 30 %
/// with a 90 % limit leaves 60 %.
pub fn headroom(pct: u32, cpu_now: f32) -> (f32, Option<u64>) {
    let cpu = (pct as f32 - cpu_now).max(0.0);
    let ram = memory().map(|m| (m.total_mb * pct as u64 / 100).saturating_sub(m.total_mb - m.avail_mb));
    (cpu, ram)
}

/// Every AI process passes through here before it starts. The limit is on
/// the whole machine: what already runs in the background counts, so with
/// `pct` = 90 and a background of 30 % we add at most 60 %.
pub struct Gate {
    pub pct: u32,
    pub max_procs: usize,
    /// Minimum time between two starts.
    pub gap: Duration,
    st: Mutex<GateState>,
}

struct GateState {
    procs: usize,
    last_start: Option<Instant>,
    /// Processes started in the last seconds (time, MB): their memory and CPU
    /// are not yet visible in the live figures.
    pending: Vec<(Instant, u64)>,
    cpu_prev: Option<(u64, u64)>,
    cpu_at: Instant,
    /// Conservative CPU busy %: the higher of the last two samples, so one
    /// quiet moment never opens the gate wide.
    cpu_busy: f32,
    cpu_last: f32,
    /// Background load measured when the gate was made (before any AI).
    base_cpu: f32,
}

/// Held while one AI process runs.
pub struct Permit<'a>(&'a Gate);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if let Ok(mut s) = self.0.st.lock() {
            s.procs = s.procs.saturating_sub(1);
        }
    }
}

/// Default minimum time between two starts: lets the memory figure catch up,
/// and a service never sees a burst of requests in the same instant.
pub const START_GAP: Duration = Duration::from_millis(400);

/// A fresh process is counted this long before the live figures are trusted.
const PENDING_FOR: Duration = Duration::from_secs(8);
/// How often the CPU figure is re-sampled.
const CPU_EVERY: Duration = Duration::from_millis(500);

impl Gate {
    pub fn new(pct: u32) -> Self {
        let pct = pct.clamp(10, 95);
        // Background load now, before we start anything.
        let a = os::cpu_times();
        std::thread::sleep(Duration::from_millis(300));
        let b = os::cpu_times();
        let base_cpu = match (a, b) {
            (Some(a), Some(b)) => busy_between(a, b),
            _ => 0.0,
        };
        // Cap by the CPU share (each CLI process keeps about one thread busy
        // while it starts and streams).
        // The background of this instant is not subtracted: a build running when
        // the run started used to hold it down for hours. `try_start` looks
        // at the live figures before every start anyway.
        let max_procs = ((cores() as f32 * pct as f32 / 100.0) as usize).max(1);
        Gate {
            pct,
            max_procs,
            gap: START_GAP,
            st: Mutex::new(GateState {
                procs: 0,
                last_start: None,
                pending: Vec::new(),
                cpu_prev: b,
                cpu_at: Instant::now(),
                cpu_busy: base_cpu,
                cpu_last: base_cpu,
                base_cpu,
            }),
        }
    }

    #[cfg(test)]
    pub fn running(&self) -> usize {
        self.st.lock().map(|s| s.procs).unwrap_or(0)
    }

    /// A permit if one more process of about `est_mb` keeps the whole machine
    /// (background + our processes) within `pct` of CPU and memory; at least
    /// one always runs (never a deadlock).
    pub fn try_start(&self, est_mb: u64) -> Option<Permit<'_>> {
        let mut s = self.st.lock().ok()?;
        let now = Instant::now();
        if s.procs >= self.max_procs || s.last_start.is_some_and(|t| now - t < self.gap) {
            return None;
        }
        if s.procs > 0 {
            s.pending.retain(|(t, _)| now - *t < PENDING_FOR);
            let pending_mb: u64 = s.pending.iter().map(|p| p.1).sum();
            if let Some(m) = memory() {
                let used = m.total_mb.saturating_sub(m.avail_mb);
                if used + pending_mb + est_mb > m.total_mb * self.pct as u64 / 100 {
                    return None;
                }
            }
            if now - s.cpu_at >= CPU_EVERY {
                if let (Some(b), Some(a)) = (os::cpu_times(), s.cpu_prev) {
                    let v = busy_between(a, b);
                    s.cpu_busy = v.max(s.cpu_last);
                    s.cpu_last = v;
                    s.cpu_prev = Some(b);
                }
                s.cpu_at = now;
            }
            // Recent starts (and this one) are not in the sample yet: count
            // about one thread each.
            let per = 100.0 / cores() as f32;
            let coming = per * (s.pending.len() + 1) as f32;
            if s.cpu_busy + coming > self.pct as f32 {
                return None;
            }
        }
        s.procs += 1;
        s.last_start = Some(now);
        s.pending.push((now, est_mb));
        Some(Permit(self))
    }

    /// Room for another book besides the ones running (reading and building a
    /// PDF: a CPU thread or more, up to about 2 GB). Takes 300 ms.
    pub fn room(&self) -> bool {
        const BOOK_MB: u64 = 2000;
        let (cpu, ram) = headroom(self.pct, cpu_busy(300).unwrap_or(0.0));
        cpu >= (200.0 / cores() as f32).min(25.0) && ram.is_none_or(|mb| mb >= BOOK_MB)
    }

    /// One line for the user: background load and the share left for us.
    pub fn describe(&self) -> String {
        let base = self.st.lock().map(|s| s.base_cpu).unwrap_or(0.0);
        let (cpu_free, ram_free) = headroom(self.pct, base);
        let mem = match memory() {
            Some(m) => format!(
                "RAM {:.1} GB, nền đang dùng {:.1} GB",
                m.total_mb as f64 / 1024.0,
                (m.total_mb - m.avail_mb) as f64 / 1024.0
            ),
            None => "RAM: không đọc được".into(),
        };
        let ram_free = ram_free.map(|r| format!(", RAM {:.1} GB", r as f64 / 1024.0)).unwrap_or_default();
        format!(
            "Máy: {} luồng CPU (nền đang dùng {base:.0}%), {mem}. Cả máy tối đa {}% → phần cho dịch: \
             CPU {cpu_free:.0}%{ram_free}; tối đa {} tiến trình AI cùng lúc.",
            cores(),
            self.pct,
            self.max_procs
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_figures_are_read() {
        assert!(cores() >= 1);
        if let Some(m) = memory() {
            assert!(m.total_mb > 0 && m.avail_mb <= m.total_mb);
        }
    }

    #[test]
    fn gate_always_lets_one_through_and_counts() {
        let g = Gate::new(90);
        let p = g.try_start(u64::MAX / 4).expect("first start always allowed");
        assert_eq!(g.running(), 1);
        // Second start right away: inside the start gap.
        assert!(g.try_start(1).is_none());
        drop(p);
        assert_eq!(g.running(), 0);
    }

    #[test]
    fn headroom_subtracts_the_background() {
        assert_eq!(headroom(90, 30.0).0, 60.0);
        assert_eq!(headroom(50, 70.0).0, 0.0);
        assert_eq!(busy_between((0, 0), (25, 100)), 75.0);
    }
}
