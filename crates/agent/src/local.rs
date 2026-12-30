//! AI on this PC (llama.cpp's `llama-server`, …): an `api` account with
//! `khoi_dong` gets its server started when it does not answer, in a window
//! of its own (the first run downloads the model there), and the run waits
//! until it answers.

use crate::claude;
use crate::config::AiCfg;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Port of an address like `http://127.0.0.1:8080/v1` (80 when none).
pub fn port_of(url: &str) -> u16 {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split('/').next().unwrap_or("");
    host.rsplit_once(':').and_then(|(_, p)| p.parse().ok()).unwrap_or(80)
}

fn curl_of(a: &AiCfg) -> Option<PathBuf> {
    let given = (!a.chuong_trinh.trim().is_empty()).then(|| PathBuf::from(a.chuong_trinh.trim()));
    claude::find_exe(claude::Ai::Api, given.as_deref()).ok()
}

/// The server answers `GET <url>/models` with 200 (llama-server says 503 while loading).
pub fn is_up(curl: &Path, url: &str) -> bool {
    let mut cmd = Command::new(curl);
    cmd.args(["-s", "-o", if cfg!(windows) { "NUL" } else { "/dev/null" }, "-w", "%{http_code}", "--max-time", "3"])
        .arg(format!("{}/models", url.trim_end_matches('/')))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    hide_window(&mut cmd);
    cmd.output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "200")
}

/// A program by name: as given, on PATH, or where winget links it.
pub fn find_prog(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(name);
    if p.components().count() > 1 {
        return p.is_file().then_some(p);
    }
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft").join("WinGet").join("Links"));
    }
    let file = if cfg!(windows) && p.extension().is_none() { format!("{name}.exe") } else { name.to_string() };
    dirs.into_iter().map(|d| d.join(&file)).find(|f| f.is_file())
}

/// The start command of `a`: `{model}`, `{cong}` filled in; a model that is
/// a .gguf file on disk is loaded with `-m` instead of downloaded with `-hf`.
pub fn start_args(a: &AiCfg) -> Vec<String> {
    let model = a.model.clone().unwrap_or_default();
    let port = port_of(&a.dia_chi).to_string();
    let local_file = Path::new(&model).is_file();
    let mut out: Vec<String> = Vec::new();
    for x in &a.khoi_dong {
        let v = x.replace("{model}", &model).replace("{cong}", &port);
        if v == "-hf" && local_file {
            out.push("-m".into());
        } else {
            out.push(v);
        }
    }
    out
}

/// Start the server of `a` when it is down, and wait until it answers.
pub fn ensure(a: &AiCfg) -> Result<()> {
    if a.khoi_dong.is_empty() {
        return Ok(());
    }
    let curl = curl_of(a).context("không tìm thấy curl")?;
    if is_up(&curl, &a.dia_chi) {
        return Ok(());
    }
    let args = start_args(a);
    let exe = find_prog(&args[0]).with_context(|| {
        format!(
            "chưa cài {} — mở DICH-SACH.bat, tab 5 Mở nhanh → \"Cài / cập nhật công cụ AI\" → llama.cpp (hoặc: winget install llama.cpp)",
            args[0]
        )
    })?;
    let failed = std::env::temp_dir().join(format!("pdf2pdf-may-chu-{}.loi", port_of(&a.dia_chi)));
    let _ = std::fs::remove_file(&failed);
    crate::say!("[{}] Đang mở {} trên máy (cửa sổ riêng; lần đầu tải model, có thể mất vài phút đến vài chục phút)…", a.ten, args[0]);
    let mut child = spawn_window(&exe, &args[1..], &failed).with_context(|| format!("mở {}", exe.display()))?;
    let t0 = Instant::now();
    let mut said = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(3));
        if is_up(&curl, &a.dia_chi) {
            crate::say!("[{}] Máy chủ AI trên máy đã sẵn sàng ({} giây).", a.ten, t0.elapsed().as_secs());
            return Ok(());
        }
        let exited = matches!(child.try_wait(), Ok(Some(_)));
        if failed.exists() || exited {
            let _ = std::fs::remove_file(&failed);
            bail!("{} dừng giữa chừng — xem lỗi trong cửa sổ của nó (thiếu RAM? sai tên model \"{}\"?)", args[0], a.model.as_deref().unwrap_or(""));
        }
        if t0.elapsed() > Duration::from_secs(3 * 3600) {
            bail!("{} chưa trả lời sau 3 giờ — bỏ qua tài khoản này", args[0]);
        }
        if said.elapsed() > Duration::from_secs(30) {
            crate::say!("[{}] … vẫn đang khởi động / tải model ({} phút).", a.ten, t0.elapsed().as_secs() / 60);
            said = Instant::now();
        }
    }
}

/// The server in a console window of its own (Windows): it stays open on an
/// error so the user can read it, and `failed` is written then.
fn spawn_window(exe: &Path, args: &[String], failed: &Path) -> Result<std::process::Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let q = |s: &str| format!("\"{}\"", s.replace('"', ""));
        let line: Vec<String> = std::iter::once(q(&exe.display().to_string())).chain(args.iter().map(|a| q(a))).collect();
        let mut cmd = Command::new("cmd.exe");
        cmd.raw_arg(format!("/c \"title AI tren may - dung dong cua so nay khi dang dich & {} || (echo loi> {} & pause)\"", line.join(" "), q(&failed.display().to_string())));
        cmd.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
        Ok(cmd.spawn()?)
    }
    #[cfg(not(windows))]
    {
        let _ = failed;
        Ok(Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?)
    }
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = cmd;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_command_is_filled_in() {
        assert_eq!(port_of("http://127.0.0.1:8080/v1"), 8080);
        assert_eq!(port_of("http://localhost/v1"), 80);
        let a = AiCfg {
            loai: "api".into(),
            dia_chi: "http://127.0.0.1:8099/v1".into(),
            model: Some("ggml-org/gemma-3-4b-it-GGUF".into()),
            khoi_dong: ["llama-server", "-hf", "{model}", "--port", "{cong}"].map(String::from).to_vec(),
            ..Default::default()
        };
        assert_eq!(start_args(&a), ["llama-server", "-hf", "ggml-org/gemma-3-4b-it-GGUF", "--port", "8099"]);
        // A .gguf on disk is loaded, not downloaded.
        let f = std::env::temp_dir().join(format!("pdf2pdf-local-{}.gguf", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        let b = AiCfg { model: Some(f.display().to_string()), ..a };
        assert_eq!(start_args(&b)[1], "-m");
        let _ = std::fs::remove_file(&f);
    }
}
