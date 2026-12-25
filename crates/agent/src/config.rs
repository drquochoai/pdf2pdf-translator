//! `cau-hinh.toml`: everything about one project (one folder of books) in a
//! file a user edits in Notepad. Every key has a default, unknown keys are an
//! error (a typo must not be silently ignored), errors carry the line number.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The commented template (also written for a new project).
pub const TEMPLATE: &str = include_str!("../../../cau-hinh.mau.toml");
pub const FILE_NAME: &str = "cau-hinh.toml";
/// Remembers the last project's config, to copy it into a new one.
pub const LAST_FILE: &str = "du-an-truoc.txt";
/// API keys by name, one `NAME=value` a line (never committed).
pub const KEYS_FILE: &str = "khoa-api.env";

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub sach: Sach,
    pub may: May,
    pub dich: Dich,
    pub ai: Vec<AiCfg>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Sach {
    pub tep: Vec<String>,
    pub trang: String,
    /// With `trang` set: the PDF holds only those pages (true) or the whole
    /// book with the others left as they are (false).
    pub chi_xuat_trang_chon: bool,
    pub ngon_ngu: String,
    pub chu_trong_hinh: bool,
    pub doc_trang_scan: bool,
    pub viet_gon: bool,
    /// AI looks at a few sample pages to check the book profile (headings, columns).
    pub ai_xem_mau: bool,
    pub so_trang_mau: usize,
    pub song_ngu: bool,
    pub tu_dien: Vec<PathBuf>,
    pub thu_muc_lam_viec: PathBuf,
}

impl Default for Sach {
    fn default() -> Self {
        Sach {
            tep: Vec::new(),
            trang: String::new(),
            chi_xuat_trang_chon: true,
            ngon_ngu: "vi".into(),
            chu_trong_hinh: false,
            doc_trang_scan: true,
            viet_gon: true,
            ai_xem_mau: true,
            so_trang_mau: 4,
            song_ngu: false,
            tu_dien: Vec::new(),
            thu_muc_lam_viec: "work".into(),
        }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct May {
    pub phan_tram: u32,
    pub gian_cach_khoi_dong_ms: u64,
}

impl Default for May {
    fn default() -> Self {
        May { phan_tram: 80, gian_cach_khoi_dong_ms: 1500 }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Dich {
    pub lo: usize,
    pub lo_tu_dong: bool,
    pub gioi_han_giay: u64,
    pub suy_nghi: bool,
    pub khuon_json: bool,
    pub dung_api_key: bool,
}

impl Default for Dich {
    fn default() -> Self {
        Dich { lo: 9000, lo_tu_dong: true, gioi_han_giay: 600, suy_nghi: false, khuon_json: false, dung_api_key: false }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct AiCfg {
    pub ten: String,
    pub loai: String,
    pub bat: bool,
    pub model: Option<String>,
    pub song_song: usize,
    pub moi_phut: u32,
    pub token_moi_phut: u64,
    pub moi_ngay: u64,
    pub lo_toi_da: usize,
    pub du_phong: bool,
    pub doc_scan: Option<bool>,
    pub nghi_giay: Option<u64>,
    pub chuong_trinh: String,
    pub dia_chi: String,
    pub khoa: String,
    pub json: bool,
    pub lenh: Vec<String>,
    /// Folder of a separate login (another subscription account): Claude →
    /// `CLAUDE_CONFIG_DIR`, Codex → `CODEX_HOME`, Gemini → `GEMINI_CLI_HOME`.
    pub tai_khoan: String,
}

impl Default for AiCfg {
    fn default() -> Self {
        AiCfg {
            ten: String::new(),
            loai: "claude".into(),
            bat: true,
            model: None,
            song_song: 0,
            moi_phut: 0,
            token_moi_phut: 0,
            moi_ngay: 0,
            lo_toi_da: 0,
            du_phong: false,
            doc_scan: None,
            nghi_giay: None,
            chuong_trinh: String::new(),
            dia_chi: String::new(),
            khoa: String::new(),
            json: true,
            lenh: Vec::new(),
            tai_khoan: String::new(),
        }
    }
}

pub const KINDS: [&str; 5] = ["claude", "codex", "gemini", "api", "lenh"];

impl AiCfg {
    /// Safe ceiling of parallel calls when `song_song = 0`.
    pub fn auto_cap(&self) -> usize {
        match self.loai.as_str() {
            "claude" => 6,
            "codex" => 4,
            "gemini" => 3,
            "api" => 1,
            _ => 2,
        }
    }
    pub fn reads_scans(&self) -> bool {
        self.doc_scan.unwrap_or(matches!(self.loai.as_str(), "claude" | "codex" | "gemini"))
    }
    /// Seconds of rest after a plan limit (0 = off for this run). API
    /// services mostly limit per minute: they rest a minute by default.
    pub fn rest_secs(&self) -> u64 {
        self.nghi_giay.unwrap_or(if self.loai == "api" { 60 } else { 0 })
    }
    /// Local memory one call takes (the CLI process), MB.
    pub fn est_mb(&self) -> u64 {
        match self.loai.as_str() {
            "claude" => 350,
            "gemini" => 300,
            "codex" => 150,
            "api" => 20,
            _ => 300,
        }
    }
}

/// Parse and check a config text. Missing `[[ai]]` = Claude alone.
pub fn parse(text: &str) -> Result<Config> {
    let text = text.trim_start_matches('\u{feff}');
    let mut c: Config = toml::from_str(text).map_err(|e| anyhow!("file cài đặt viết sai: {e}"))?;
    if c.ai.is_empty() {
        c.ai.push(AiCfg { ten: "claude".into(), ..Default::default() });
    }
    for a in &mut c.ai {
        if a.ten.trim().is_empty() {
            a.ten = a.loai.clone();
        }
    }
    validate(&c)?;
    Ok(c)
}

pub fn load(path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path).with_context(|| format!("đọc {}", path.display()))?;
    parse(&text).with_context(|| format!("trong {}", path.display()))
}

fn validate(c: &Config) -> Result<()> {
    if !(10..=95).contains(&c.may.phan_tram) {
        bail!("[may] phan_tram = {} — phải từ 10 đến 95", c.may.phan_tram);
    }
    if c.dich.lo < 500 {
        bail!("[dich] lo = {} — quá nhỏ (nên 3000–12000)", c.dich.lo);
    }
    let mut names = HashSet::new();
    for a in &c.ai {
        if !names.insert(a.ten.as_str()) {
            bail!("hai khối [[ai]] cùng tên \"{}\" — đổi một tên", a.ten);
        }
        if !KINDS.contains(&a.loai.as_str()) {
            bail!("[[ai]] \"{}\": loai = \"{}\" — chỉ được {}", a.ten, a.loai, KINDS.join(", "));
        }
        if a.loai == "api" && (a.dia_chi.trim().is_empty() || a.model.as_deref().unwrap_or("").is_empty()) {
            bail!("[[ai]] \"{}\" loại api: cần dia_chi và model", a.ten);
        }
        if a.loai == "lenh" && a.lenh.is_empty() {
            bail!("[[ai]] \"{}\" loại lenh: cần lenh = [\"chương trình\", \"tham số\"...]", a.ten);
        }
    }
    if !c.ai.iter().any(|a| a.bat) {
        bail!("không có AI nào bật (bat = true)");
    }
    Ok(())
}

/// The key named `name`: environment first, then `khoa-api.env`.
pub fn api_key(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return None;
    }
    if let Ok(v) = std::env::var(name) {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    let text = std::fs::read_to_string(KEYS_FILE).ok()?;
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim().trim_matches('"').to_string())
        .filter(|v| !v.is_empty())
}

/// Short Vietnamese summary for the menu.
pub fn summary(c: &Config) -> String {
    let files = if c.sach.tep.is_empty() { "mọi PDF".to_string() } else { c.sach.tep.join(", ") };
    let pages = if c.sach.trang.is_empty() {
        "cả cuốn".to_string()
    } else if c.sach.chi_xuat_trang_chon {
        format!("{} (PDF chỉ gồm các trang này)", c.sach.trang)
    } else {
        format!("{} (PDF cả cuốn)", c.sach.trang)
    };
    let mut s = format!(
        "  Sách: {files} · trang: {pages} · ngôn ngữ: {} · dùng tối đa {}% máy\n  AI:",
        c.sach.ngon_ngu, c.may.phan_tram
    );
    for a in &c.ai {
        let model = a.model.as_deref().filter(|m| !m.is_empty()).unwrap_or("mặc định");
        if a.bat {
            let n = if a.song_song == 0 { "tự động".to_string() } else { a.song_song.to_string() };
            let role = if a.du_phong { ", dự phòng" } else { "" };
            s.push_str(&format!("\n    [BẬT] {} ({}, {model}, song song: {n}{role})", a.ten, a.loai));
        } else {
            s.push_str(&format!("\n    [tắt] {}", a.ten));
        }
    }
    s
}

/// Create `<folder>/cau-hinh.toml` from `from` (a config file, a folder
/// holding one, or "truoc" = the last project) or the template.
pub fn create(folder: &Path, from: Option<&Path>, work: &Path) -> Result<PathBuf> {
    let target = folder.join(FILE_NAME);
    let text = match from {
        None => TEMPLATE.to_string(),
        Some(p) => {
            let p = if p.as_os_str() == "truoc" {
                last_project(work).ok_or_else(|| anyhow!("chưa có dự án trước"))?
            } else if p.is_dir() {
                p.join(FILE_NAME)
            } else {
                p.to_path_buf()
            };
            let t = std::fs::read_to_string(&p).with_context(|| format!("đọc {}", p.display()))?;
            parse(&t).with_context(|| format!("file nguồn {} viết sai", p.display()))?;
            t
        }
    };
    std::fs::create_dir_all(folder)?;
    std::fs::write(&target, text)?;
    Ok(target)
}

pub fn last_project(work: &Path) -> Option<PathBuf> {
    let p = PathBuf::from(std::fs::read_to_string(work.join(LAST_FILE)).ok()?.trim());
    p.is_file().then_some(p)
}

pub fn remember(work: &Path, cfg: &Path) {
    let _ = std::fs::create_dir_all(work);
    if let Ok(abs) = std::fs::canonicalize(cfg) {
        let _ = std::fs::write(work.join(LAST_FILE), abs.display().to_string().trim_start_matches(r"\\?\"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_with_defaults() {
        let c = parse(TEMPLATE).unwrap();
        assert_eq!(c.may.phan_tram, 80);
        assert!(c.ai.iter().any(|a| a.ten == "claude" && a.bat));
        assert!(c.ai.iter().any(|a| a.loai == "api"));
    }

    #[test]
    fn empty_file_is_claude_at_80_percent() {
        let c = parse("").unwrap();
        assert_eq!(c.may.phan_tram, 80);
        assert_eq!(c.ai.len(), 1);
        assert_eq!(c.ai[0].loai, "claude");
    }

    #[test]
    fn typos_are_reported_with_the_line() {
        let e = format!("{:#}", parse("[may]\nphan_tran = 70\n").unwrap_err());
        assert!(e.contains("phan_tran") && e.contains("line 2"), "{e}");
        assert!(parse("[[ai]]\nloai = \"gpt\"\n").is_err());
        assert!(parse("[may]\nphan_tram = 100\n").is_err());
        assert!(parse("[[ai]]\nten=\"a\"\n[[ai]]\nten=\"a\"\n").is_err());
        assert!(parse("[[ai]]\nloai = \"api\"\n").is_err());
    }

    #[test]
    fn bom_from_notepad_is_accepted() {
        assert!(parse("\u{feff}[may]\nphan_tram = 60\n").is_ok());
    }
}

/// Environment variable that points a CLI at another login folder.
pub fn account_var(kind: &str) -> Option<&'static str> {
    match kind {
        "claude" => Some("CLAUDE_CONFIG_DIR"),
        "codex" => Some("CODEX_HOME"),
        "gemini" => Some("GEMINI_CLI_HOME"),
        _ => None,
    }
}

/// How to log in once into a separate account folder (Windows cmd).
pub fn login_hint(kind: &str, dir: &std::path::Path) -> String {
    let d = dir.display();
    match kind {
        "claude" => format!("mkdir \"{d}\" && set CLAUDE_CONFIG_DIR={d} && claude  (rồi gõ /login)"),
        "codex" => format!("mkdir \"{d}\" && set CODEX_HOME={d} && codex login"),
        "gemini" => format!("mkdir \"{d}\" && set GEMINI_CLI_HOME={d} && gemini  (rồi đăng nhập)"),
        _ => String::new(),
    }
}
