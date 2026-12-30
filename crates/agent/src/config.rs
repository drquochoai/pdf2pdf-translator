//! `cau-hinh.toml`: the settings of one project (one folder of books). Every
//! key has a default, unknown keys are an error (a typo must not be silently
//! ignored), errors carry the line number.
//!
//! The AI accounts ("lanes") are shared by every project of the machine: they
//! live in `tai-khoan.toml` next to the program (see [`Registry`]). A book file
//! only says which of them it uses (`[sach] tai_khoan`, empty = those turned on).
//! Old book files with their own `[[ai]]` blocks are moved into it on load.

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
/// The machine's AI accounts, shared by every project (never committed).
pub const REGISTRY_FILE: &str = "tai-khoan.toml";
/// Login folders of extra subscription accounts (never committed).
pub const LOGIN_DIR: &str = "dang-nhap";

/// The program's folder: where `pdf2pdf.exe` sits next to DICH-SACH.bat (a
/// release), or the source tree above `target/release` (built here).
pub fn home_dir() -> PathBuf {
    if let Ok(v) = std::env::var("PDF2PDF_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v.trim());
        }
    }
    let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    if let Some(dir) = &exe {
        for d in dir.ancestors().take(4) {
            if d.join("DICH-SACH.bat").is_file() {
                return d.to_path_buf();
            }
        }
    }
    exe.unwrap_or_else(|| PathBuf::from("."))
}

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
    /// Genre id (see `theloai.rs`) and the owner's notes for the AI.
    pub the_loai: String,
    pub ghi_chu: String,
    pub chu_trong_hinh: bool,
    pub doc_trang_scan: bool,
    pub viet_gon: bool,
    /// AI looks at a few sample pages to check the book profile (headings, columns).
    pub ai_xem_mau: bool,
    pub so_trang_mau: usize,
    pub song_ngu: bool,
    /// Only PDFs of at most this many pages / MB (0 = no limit).
    pub toi_da_trang: usize,
    pub toi_da_mb: u64,
    pub tu_dien: Vec<PathBuf>,
    pub thu_muc_lam_viec: PathBuf,
    /// Names of the shared accounts this book uses; empty = those turned on.
    pub tai_khoan: Vec<String>,
}

impl Default for Sach {
    fn default() -> Self {
        Sach {
            tep: Vec::new(),
            trang: String::new(),
            chi_xuat_trang_chon: true,
            ngon_ngu: "vi".into(),
            the_loai: crate::theloai::DEFAULT.into(),
            ghi_chu: String::new(),
            chu_trong_hinh: false,
            doc_trang_scan: true,
            viet_gon: true,
            ai_xem_mau: true,
            so_trang_mau: 10,
            song_ngu: false,
            toi_da_trang: 0,
            toi_da_mb: 0,
            tu_dien: Vec::new(),
            thu_muc_lam_viec: "work".into(),
            tai_khoan: Vec::new(),
        }
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct May {
    pub phan_tram: u32,
    pub gian_cach_khoi_dong_ms: u64,
    /// Books open at the same time at most: the next one starts when the AIs
    /// would sit idle (the current one is being built). 1 = one after the other.
    pub sach_cung_luc: usize,
    /// What the PC does once a run has ended: `sys::AfterRun` (khong, ngu, ngu_dong, tat).
    pub khi_xong: String,
}

impl Default for May {
    fn default() -> Self {
        May { phan_tram: 90, gian_cach_khoi_dong_ms: 1500, sach_cung_luc: 3, khi_xong: "khong".into() }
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
    /// At a plan limit, wait until it resets and carry on (left on overnight).
    pub cho_han_muc: bool,
    /// Reset time unknown: try again every so many minutes.
    pub kiem_lai_phut: u64,
    /// Books that did not finish are run again by themselves (`again.rs`).
    pub tu_chay_lai: bool,
}

impl Default for Dich {
    fn default() -> Self {
        Dich {
            lo: 8000,
            lo_tu_dong: true,
            gioi_han_giay: 600,
            suy_nghi: false,
            khuon_json: false,
            dung_api_key: false,
            cho_han_muc: true,
            kiem_lai_phut: 30,
            tu_chay_lai: true,
        }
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
    /// `api` on this PC (llama.cpp…): program + arguments that start the
    /// server when it does not answer (`{model}`, `{cong}` = port).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub khoi_dong: Vec<String>,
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
            khoi_dong: Vec::new(),
        }
    }
}

/// llama.cpp models `llama-server -hf` downloads by itself (the first run).
pub const LLAMA_MODELS: [&str; 3] = ["ggml-org/gemma-3-4b-it-GGUF", "ggml-org/gemma-3-12b-it-GGUF", "ggml-org/gemma-3-27b-it-GGUF"];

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

/// Parse and check a book file. Its `[[ai]]` blocks (old files) are kept
/// as read; `load` moves them into the shared registry.
pub fn parse(text: &str) -> Result<Config> {
    let text = text.trim_start_matches('\u{feff}');
    let mut c: Config = toml::from_str(text).map_err(|e| anyhow!("file cài đặt viết sai: {e}"))?;
    name_lanes(&mut c.ai);
    validate(&c)?;
    validate_ai(&c.ai, false)?;
    Ok(c)
}

fn name_lanes(ai: &mut [AiCfg]) {
    for a in ai {
        if a.ten.trim().is_empty() {
            a.ten = a.loai.clone();
        }
    }
}

/// A book file with the shared accounts filled in (`ai`). Old `[[ai]]`
/// blocks of the file are moved into `tai-khoan.toml` first (the file keeps
/// them as comments).
pub fn load(path: &Path) -> Result<Config> {
    load_with(path, &registry_path())
}

pub fn load_with(path: &Path, reg_path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path).with_context(|| format!("đọc {}", path.display()))?;
    let mut c = parse(&text).with_context(|| format!("trong {}", path.display()))?;
    let (mut reg, existed) = Registry::load(reg_path)?;
    if !c.ai.is_empty() {
        if !existed {
            reg.ai.clear();
        }
        let n = reg.import(&c.ai);
        reg.save(reg_path)?;
        write_atomic(path, comment_out_ai(&text).as_bytes())?;
        crate::say!(
            "Đã chuyển {} khối [[ai]] của {} sang bảng tài khoản dùng chung {} ({n} tài khoản mới).",
            c.ai.len(),
            path.display(),
            reg_path.display()
        );
        c.ai.clear();
    } else if !existed {
        reg.save(reg_path)?;
    }
    for n in &c.sach.tai_khoan {
        if !reg.ai.iter().any(|a| &a.ten == n) {
            crate::say!("Chú ý: sách dùng tài khoản \"{n}\" nhưng bảng tài khoản không có tên này (bỏ qua).");
        }
    }
    c.ai = reg.select(&c.sach.tai_khoan);
    validate_ai(&c.ai, true).with_context(|| format!("tài khoản AI ({})", reg_path.display()))?;
    Ok(c)
}

fn validate(c: &Config) -> Result<()> {
    if !(10..=95).contains(&c.may.phan_tram) {
        bail!("[may] phan_tram = {} — phải từ 10 đến 95", c.may.phan_tram);
    }
    if crate::sys::AfterRun::from_key(&c.may.khi_xong).is_none() {
        bail!("[may] khi_xong = \"{}\" — chỉ được: khong, ngu, ngu_dong, tat", c.may.khi_xong);
    }
    if c.dich.lo < 500 {
        bail!("[dich] lo = {} — quá nhỏ (nên 3000–12000)", c.dich.lo);
    }
    let n = c.sach.ghi_chu.chars().count();
    if n > crate::theloai::MAX_NOTES {
        bail!("[sach] ghi_chu dài {n} ký tự — tối đa {} (tên riêng nhiều thì đưa vào từ điển .tsv)", crate::theloai::MAX_NOTES);
    }
    Ok(())
}

pub fn validate_ai(ai: &[AiCfg], need_on: bool) -> Result<()> {
    let mut names = HashSet::new();
    for a in ai {
        if !names.insert(a.ten.as_str()) {
            bail!("hai tài khoản cùng tên \"{}\" — đổi một tên", a.ten);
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
    if need_on && !ai.iter().any(|a| a.bat) {
        bail!("không có AI nào bật — mở DICH-SACH.bat, tab Tài khoản AI, bật ít nhất một tài khoản");
    }
    Ok(())
}

pub fn registry_path() -> PathBuf {
    home_dir().join(REGISTRY_FILE)
}

/// The machine's AI accounts (`tai-khoan.toml`), written by the settings
/// screen: a plain list of `[[ai]]` blocks.
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Registry {
    pub ai: Vec<AiCfg>,
}

const REGISTRY_HEADER: &str = "# Tài khoản AI dùng chung cho MỌI thư mục sách trên máy này.\n\
# Sửa bằng DICH-SACH.bat (tab Tài khoản AI), không cần sửa tay.\n\
# Không bao giờ ghi khóa API vào đây (khóa ở khoa-api.env hoặc biến môi trường).\n\n";

impl Registry {
    /// First run: Claude (default login) on, Codex and Gemini off.
    pub fn starter() -> Registry {
        let lane = |kind: &str, on: bool, model: Option<&str>| AiCfg {
            ten: kind.into(),
            loai: kind.into(),
            bat: on,
            model: model.map(Into::into),
            ..Default::default()
        };
        Registry { ai: vec![lane("claude", true, Some("haiku")), lane("codex", false, None), lane("gemini", false, None)] }
    }

    pub fn parse(text: &str) -> Result<Registry> {
        let mut r: Registry =
            toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| anyhow!("file tài khoản viết sai: {e}"))?;
        name_lanes(&mut r.ai);
        validate_ai(&r.ai, false)?;
        Ok(r)
    }

    /// The registry and whether the file existed (missing = starter list).
    pub fn load(path: &Path) -> Result<(Registry, bool)> {
        match std::fs::read_to_string(path) {
            Ok(t) => Ok((Registry::parse(&t).with_context(|| format!("trong {}", path.display()))?, true)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Registry::starter(), false)),
            Err(e) => Err(e).with_context(|| format!("đọc {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        validate_ai(&self.ai, false)?;
        let body = toml::to_string(self).map_err(|e| anyhow!("ghi tài khoản: {e}"))?;
        write_atomic(path, format!("{REGISTRY_HEADER}{body}").as_bytes())
    }

    /// Add the lanes not already there (same login / service = same account);
    /// a taken name gets a number. Returns how many were added.
    pub fn import(&mut self, lanes: &[AiCfg]) -> usize {
        let mut added = 0;
        for a in lanes {
            if self.ai.iter().any(|b| identity(b) == identity(a)) {
                continue;
            }
            let mut a = a.clone();
            a.ten = self.free_name(&a.ten);
            self.ai.push(a);
            added += 1;
        }
        added
    }

    /// `base`, or `base-2`, `base-3`… whichever is free.
    pub fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.ai.iter().any(|a| a.ten == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base}-{i}")).find(|n| !taken(n)).unwrap()
    }

    /// The lanes of one book: `only` empty = as turned on in the registry;
    /// else exactly the named ones.
    pub fn select(&self, only: &[String]) -> Vec<AiCfg> {
        if only.is_empty() {
            return self.ai.clone();
        }
        self.ai
            .iter()
            .cloned()
            .map(|mut a| {
                a.bat = only.contains(&a.ten);
                a
            })
            .collect()
    }
}

/// What makes two lanes the same account.
fn identity(a: &AiCfg) -> String {
    let norm = |s: &str| s.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    match a.loai.as_str() {
        "api" => format!("api|{}|{}|{}", norm(&a.dia_chi), a.khoa.trim(), a.model.as_deref().unwrap_or("")),
        "lenh" => format!("lenh|{}", a.lenh.join(" ")),
        k => format!("{k}|{}", norm(&a.tai_khoan)),
    }
}

/// The book file with every `[[ai]]` block turned into comments.
pub fn comment_out_ai(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    let mut noted = false;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with('[') {
            inside = t.starts_with("[[ai]]");
            if inside && !noted {
                out.push_str("# (Các khối [[ai]] dưới đây đã được chuyển sang tai-khoan.toml — bảng tài khoản dùng chung.)\n");
                noted = true;
            }
        }
        if inside && !t.is_empty() && !t.starts_with('#') {
            out.push_str("# ");
        }
        out.push_str(line);
    }
    out
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).with_context(|| format!("ghi {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("ghi {}", path.display()))
}

/// A login folder as written (`dang-nhap\claude-2` is under the program).
pub fn resolve_dir(dir: &str) -> PathBuf {
    let p = PathBuf::from(dir.trim());
    if p.is_relative() {
        home_dir().join(p)
    } else {
        p
    }
}

fn user_home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// The folder the CLI keeps its login in.
pub fn login_folder(a: &AiCfg) -> Option<PathBuf> {
    let own = (!a.tai_khoan.trim().is_empty()).then(|| resolve_dir(&a.tai_khoan));
    match a.loai.as_str() {
        "claude" => Some(own.unwrap_or_else(|| user_home().join(".claude"))),
        "codex" => Some(own.unwrap_or_else(|| user_home().join(".codex"))),
        "gemini" => Some(own.unwrap_or_else(user_home).join(".gemini")),
        _ => None,
    }
}

/// Which account a CLI login belongs to (its id, never shown): two entries
/// with the same id share one plan limit.
pub fn account_id(a: &AiCfg) -> Option<String> {
    let dir = login_folder(a)?;
    let read = |p: PathBuf| serde_json::from_slice::<serde_json::Value>(&std::fs::read(p).ok()?).ok();
    let id = match a.loai.as_str() {
        "claude" => {
            let f = if a.tai_khoan.trim().is_empty() { user_home().join(".claude.json") } else { dir.join(".claude.json") };
            read(f)?["oauthAccount"]["accountUuid"].as_str()?.to_string()
        }
        "codex" => read(dir.join("auth.json"))?["tokens"]["account_id"].as_str()?.to_string(),
        _ => return None,
    };
    Some(format!("{}|{id}", a.loai))
}

/// Logged in (CLI) / has its key (API), from the files only; `None` = cannot tell.
pub fn logged_in(a: &AiCfg) -> Option<bool> {
    match a.loai.as_str() {
        "claude" => {
            let dir = login_folder(a)?;
            let json = if a.tai_khoan.trim().is_empty() { user_home().join(".claude.json") } else { dir.join(".claude.json") };
            let oauth = std::fs::read_to_string(json).is_ok_and(|t| t.contains("\"oauthAccount\""));
            Some(oauth || dir.join(".credentials.json").is_file())
        }
        "codex" => Some(login_folder(a)?.join("auth.json").is_file()),
        "gemini" => Some(login_folder(a)?.join("oauth_creds.json").is_file()),
        "api" => Some(a.khoa.trim().is_empty() || api_key(a.khoa.trim()).is_some()),
        _ => None,
    }
}

/// Models to pick from for one kind of lane ("" = the program's default).
/// Codex: the list the CLI itself cached for this login.
pub fn model_choices(a: &AiCfg) -> Vec<String> {
    let fixed: &[&str] = match a.loai.as_str() {
        "claude" => &["haiku", "sonnet", "opus", "claude-haiku-5-5", "claude-sonnet-5-6", "claude-opus-5-6", "claude-fable-5-2"],
        "gemini" => &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.5-flash-lite"],
        "api" if a.khoi_dong.first().is_some_and(|p| p.contains("llama")) => &LLAMA_MODELS,
        _ => &[],
    };
    let mut v: Vec<String> = Vec::new();
    if a.loai != "api" && a.loai != "lenh" {
        v.push(String::new());
    }
    v.extend(fixed.iter().map(|s| s.to_string()));
    if a.loai == "codex" {
        v.extend(codex_models(&login_folder(a).unwrap_or_default()));
        if v.len() == 1 {
            v.extend(["gpt-5", "gpt-5-codex", "gpt-5-mini"].map(String::from));
        }
    }
    if let Some(m) = a.model.as_deref().filter(|m| !m.is_empty()) {
        if !v.iter().any(|x| x == m) {
            v.push(m.to_string());
        }
    }
    v
}

fn codex_models(dir: &Path) -> Vec<String> {
    let read = |p: PathBuf| -> Option<Vec<String>> {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
        Some(
            v["models"]
                .as_array()?
                .iter()
                .filter(|m| m["visibility"].as_str() != Some("hide"))
                .filter_map(|m| m["slug"].as_str().map(String::from))
                .collect(),
        )
    };
    read(dir.join("models_cache.json")).or_else(|| read(user_home().join(".codex/models_cache.json"))).unwrap_or_default()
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
    let text = std::fs::read_to_string(home_dir().join(KEYS_FILE)).or_else(|_| std::fs::read_to_string(KEYS_FILE)).ok()?;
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
        "  Sách: {files} · trang: {pages} · ngôn ngữ: {} · thể loại: {}{} · dùng tối đa {}% máy\n  AI:",
        c.sach.ngon_ngu,
        c.sach.the_loai,
        if c.sach.ghi_chu.trim().is_empty() { "" } else { " (có ghi chú riêng)" },
        c.may.phan_tram
    );
    if !c.sach.tai_khoan.is_empty() {
        s.push_str(" (riêng sách này)");
    }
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
            comment_out_ai(&t)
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
        assert_eq!(c.may.phan_tram, 90);
        assert!(c.ai.is_empty() && c.sach.tai_khoan.is_empty());
        assert!(c.sach.the_loai == "y-khoa" && c.sach.ghi_chu.is_empty());
    }

    #[test]
    fn empty_file_is_claude_at_90_percent() {
        let c = parse("").unwrap();
        assert_eq!(c.may.phan_tram, 90);
        let r = Registry::starter();
        assert!(r.ai.iter().filter(|a| a.bat).all(|a| a.loai == "claude"));
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pdf2pdf-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn old_ai_blocks_move_to_the_shared_registry() {
        let d = tmp("move");
        let book = d.join(FILE_NAME);
        let reg = d.join(REGISTRY_FILE);
        let old = "[may]\nphan_tram = 70 # ghi chú\n\n[[ai]]\nten = \"claude\"\nmodel = \"sonnet\"\n\n# Codex\n[[ai]]\nten = \"codex\"\nloai = \"codex\"\nbat = false\ntai_khoan = 'D:/tk/codex2/'\n";
        std::fs::write(&book, old).unwrap();
        let c = load_with(&book, &reg).unwrap();
        assert_eq!(c.may.phan_tram, 70);
        assert_eq!(c.ai.len(), 2);
        assert_eq!(c.ai[0].model.as_deref(), Some("sonnet"));
        let left = std::fs::read_to_string(&book).unwrap();
        assert!(left.contains("phan_tram = 70 # ghi chú") && left.contains("# [[ai]]") && !left.contains("\n[[ai]]"));
        // A second book with the same accounts (another spelling of the folder) adds nothing.
        let book2 = d.join("b2.toml");
        std::fs::write(&book2, "[[ai]]\nten = \"codex-moi\"\nloai = \"codex\"\ntai_khoan = 'd:\\tk\\codex2'\n[[ai]]\nten = \"claude\"\nloai = \"claude\"\ntai_khoan = 'D:/tk/c3'\n").unwrap();
        let c2 = load_with(&book2, &reg).unwrap();
        let names: Vec<_> = c2.ai.iter().map(|a| a.ten.as_str()).collect();
        assert_eq!(names, ["claude", "codex", "claude-2"]);
        // Per book: only the named accounts, whatever the shared switch says.
        std::fs::write(&book2, "[sach]\ntai_khoan = [\"codex\"]\n").unwrap();
        let c3 = load_with(&book2, &reg).unwrap();
        assert_eq!(c3.ai.iter().filter(|a| a.bat).map(|a| a.ten.as_str()).collect::<Vec<_>>(), ["codex"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn registry_round_trips_and_needs_one_lane_on() {
        let d = tmp("reg");
        let reg = d.join(REGISTRY_FILE);
        let mut r = Registry::starter();
        r.ai[0].bat = false;
        r.save(&reg).unwrap();
        let (back, existed) = Registry::load(&reg).unwrap();
        assert!(existed && back.ai.len() == 3 && !back.ai[0].bat);
        let book = d.join(FILE_NAME);
        std::fs::write(&book, "").unwrap();
        assert!(load_with(&book, &reg).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn typos_are_reported_with_the_line() {
        let e = format!("{:#}", parse("[may]\nphan_tran = 70\n").unwrap_err());
        assert!(e.contains("phan_tran") && e.contains("line 2"), "{e}");
        assert!(parse("[[ai]]\nloai = \"gpt\"\n").is_err());
        assert!(parse("[may]\nphan_tram = 100\n").is_err());
        assert!(parse("[[ai]]\nten=\"a\"\n[[ai]]\nten=\"a\"\n").is_err());
        assert!(Registry::parse("[[ai]]\nten=\"a\"\n[[ai]]\nten=\"a\"\n").is_err());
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
