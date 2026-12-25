//! The machine: CPU threads, memory, CPU load, and the gate that keeps every
//! AI process we start within a share (default 80 %) of what the machine has.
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

/// Every AI process passes through here before it starts.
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
    /// Memory of processes started in the last seconds: not yet visible in
    /// the free-memory figure.
    pending: Vec<(Instant, u64)>,
    cpu_prev: Option<(u64, u64)>,
    cpu_at: Instant,
    cpu_busy: f32,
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

impl Gate {
    pub fn new(pct: u32) -> Self {
        let pct = pct.clamp(10, 95);
        let max_procs = (cores() * pct as usize / 100).max(1);
        Gate {
            pct,
            max_procs,
            gap: START_GAP,
            st: Mutex::new(GateState {
                procs: 0,
                last_start: None,
                pending: Vec::new(),
                cpu_prev: os::cpu_times(),
                cpu_at: Instant::now(),
                cpu_busy: 0.0,
            }),
        }
    }

    #[cfg(test)]
    pub fn running(&self) -> usize {
        self.st.lock().map(|s| s.procs).unwrap_or(0)
    }

    /// A permit if one more process of about `est_mb` keeps CPU and memory
    /// within the share; at least one always runs (never a deadlock).
    pub fn try_start(&self, est_mb: u64) -> Option<Permit<'_>> {
        let mut s = self.st.lock().ok()?;
        let now = Instant::now();
        if s.procs >= self.max_procs || s.last_start.is_some_and(|t| now - t < self.gap) {
            return None;
        }
        if s.procs > 0 {
            s.pending.retain(|(t, _)| now - *t < Duration::from_secs(6));
            let pending: u64 = s.pending.iter().map(|p| p.1).sum();
            if let Some(m) = memory() {
                let used = m.total_mb.saturating_sub(m.avail_mb);
                if used + pending + est_mb > m.total_mb * self.pct as u64 / 100 {
                    return None;
                }
            }
            if now - s.cpu_at > Duration::from_secs(1) {
                if let (Some((i1, t1)), Some((i0, t0))) = (os::cpu_times(), s.cpu_prev) {
                    let dt = t1.saturating_sub(t0).max(1);
                    s.cpu_busy = 100.0 * (1.0 - i1.saturating_sub(i0) as f32 / dt as f32);
                    s.cpu_prev = Some((i1, t1));
                }
                s.cpu_at = now;
            }
            if s.cpu_busy > self.pct as f32 {
                return None;
            }
        }
        s.procs += 1;
        s.last_start = Some(now);
        s.pending.push((now, est_mb));
        Some(Permit(self))
    }

    /// One line for the user.
    pub fn describe(&self) -> String {
        let mem = match memory() {
            Some(m) => format!(
                "RAM {:.1} GB (đang trống {:.1} GB) → dùng tối đa {:.1} GB",
                m.total_mb as f64 / 1024.0,
                m.avail_mb as f64 / 1024.0,
                m.total_mb as f64 * self.pct as f64 / 100.0 / 1024.0
            ),
            None => "RAM: không đọc được".into(),
        };
        format!(
            "Máy: {} luồng CPU, {mem}. Giới hạn {}% → tối đa {} tiến trình AI cùng lúc.",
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
        let g = Gate::new(80);
        let p = g.try_start(u64::MAX / 4).expect("first start always allowed");
        assert_eq!(g.running(), 1);
        // Second start right away: inside the start gap.
        assert!(g.try_start(1).is_none());
        drop(p);
        assert_eq!(g.running(), 0);
    }
}
