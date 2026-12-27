//! Book store ("kho sách"): the work of every book, wherever its PDF lies,
//! kept in one place by the PDF's content hash: `<kho>/sach/<hash16>/`.
//! A renamed or moved PDF has the same hash, so it finds its work again.
//!
//! The machine's stores are listed in `<home>/kho.toml` (several are fine;
//! new books go to the default one, existing books are found in any). With no
//! list there is one store, `<home>/kho`. Moving a store = moving its folder
//! (`pdf2pdf kho doi-cho`), everything in it is relative.
//!
//! Old layout (`work/<slug>-<hex6>/`) is taken over book by book when a book
//! is opened (renamed into the store; a copy across drives is left to
//! `pdf2pdf kho chuyen`, so a run elsewhere never loses its folder).

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const LIST_FILE: &str = "kho.toml";
pub const DEFAULT_WORK: &str = "work";
pub const META_FILE: &str = "sach.json";
const HASH_FILE: &str = ".ma-bam.json";
const MOVED_NOTE: &str = "DA-CHUYEN-SANG-KHO.txt";

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default)]
pub struct List {
    /// Name of the store new books go to.
    pub mac_dinh: String,
    pub kho: Vec<Entry>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Entry {
    pub ten: String,
    /// Absolute, or relative to the program's folder.
    pub duong_dan: PathBuf,
}

pub fn list_path() -> PathBuf {
    crate::config::home_dir().join(LIST_FILE)
}

impl List {
    pub fn load() -> List {
        let mut l: List = std::fs::read_to_string(list_path()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        if l.kho.is_empty() {
            l.kho.push(Entry { ten: "chinh".into(), duong_dan: "kho".into() });
        }
        if !l.kho.iter().any(|e| e.ten == l.mac_dinh) {
            l.mac_dinh = l.kho[0].ten.clone();
        }
        l
    }
    pub fn save(&self) -> Result<()> {
        let text = format!(
            "# Các kho sách của máy này (pdf2pdf kho). Sách mới vào kho mac_dinh; sách đã có được tìm ở mọi kho.\n{}",
            toml::to_string_pretty(self)?
        );
        crate::config::write_atomic(&list_path(), text.as_bytes())
    }
    pub fn path_of(e: &Entry) -> PathBuf {
        if e.duong_dan.is_absolute() {
            e.duong_dan.clone()
        } else {
            crate::config::home_dir().join(&e.duong_dan)
        }
    }
    pub fn default_root(&self) -> PathBuf {
        self.kho.iter().find(|e| e.ten == self.mac_dinh).map(Self::path_of).unwrap_or_else(|| Self::path_of(&self.kho[0]))
    }
    pub fn roots(&self) -> Vec<PathBuf> {
        let d = self.default_root();
        let mut v = vec![d.clone()];
        v.extend(self.kho.iter().map(Self::path_of).filter(|p| *p != d));
        v
    }
}

/// Where the books of a run live: `work` is the `thu_muc` setting. The
/// default ("work") means the machine's stores, with `work/` as old layout;
/// any other folder is a store of its own (tests, trial runs).
#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
    others: Vec<PathBuf>,
    legacy: Option<PathBuf>,
}

pub fn is_default(work: &Path) -> bool {
    if work == Path::new(DEFAULT_WORK) {
        return true;
    }
    std::env::current_dir().is_ok_and(|d| d.join(DEFAULT_WORK) == work)
}

pub fn store_for(work: &Path) -> Store {
    if is_default(work) {
        let mut roots = List::load().roots();
        let root = roots.remove(0);
        Store { root, others: roots, legacy: Some(work.to_path_buf()) }
    } else {
        Store { root: work.to_path_buf(), others: Vec::new(), legacy: Some(work.to_path_buf()) }
    }
}

/// What is known of a book in the store (`sach.json`).
#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Meta {
    pub doc: String,
    /// Last file name it was opened under.
    pub ten: String,
    pub kich_thuoc: u64,
    /// Every path it was opened from (newest last).
    pub duong_dan: Vec<String>,
    pub them_luc: String,
    pub lan_cuoi: String,
}

pub fn read_meta(dir: &Path) -> Option<Meta> {
    serde_json::from_slice(&std::fs::read(dir.join(META_FILE)).ok()?).ok()
}

impl Store {
    pub fn dir_of(&self, doc: &str) -> PathBuf {
        self.root.join("sach").join(doc)
    }
    /// The work of book `doc`, if any store has it.
    pub fn find(&self, doc: &str) -> Option<PathBuf> {
        std::iter::once(&self.root).chain(&self.others).map(|r| r.join("sach").join(doc)).find(|d| d.is_dir())
    }
    /// Old-layout folder of a book (`<work>/<slug>-<hex6>`), if left there.
    pub fn legacy_dir(&self, stem: &str, doc: &str) -> Option<PathBuf> {
        let d = self.legacy.as_ref()?.join(format!("{}-{}", crate::slug(stem), &doc[..6.min(doc.len())]));
        let same = std::fs::read(d.join("nguon.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .map(|v| v["doc"].as_str().is_none_or(|x| x == doc))
            .unwrap_or(true);
        (d.is_dir() && same).then_some(d)
    }
    /// The folder for book `doc` (file `pdf`): found, taken over from the old
    /// layout, or made. Its `sach.json` is brought up to date.
    pub fn open(&self, doc: &str, pdf: &Path, size: u64) -> Result<PathBuf> {
        let stem = pdf.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "sach".into());
        let dir = match self.find(doc) {
            Some(d) => d,
            None => {
                let new = self.dir_of(doc);
                match self.legacy_dir(&stem, doc) {
                    Some(old) => {
                        crate::claude::ensure_dir(&self.root.join("sach"))?;
                        match std::fs::rename(&old, &new) {
                            Ok(()) => {
                                note_moved(&old, &new);
                                new
                            }
                            // In use elsewhere, or another drive: keep using it where it is.
                            Err(_) => old,
                        }
                    }
                    None => new,
                }
            }
        };
        crate::claude::ensure_dir(&dir)?;
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let mut m = read_meta(&dir).unwrap_or_else(|| Meta { them_luc: now.clone(), ..Meta::default() });
        m.doc = doc.to_string();
        m.ten = pdf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        m.kich_thuoc = size;
        let full = std::fs::canonicalize(pdf).unwrap_or_else(|_| pdf.to_path_buf()).to_string_lossy().trim_start_matches(r"\\?\").to_string();
        m.duong_dan.retain(|p| *p != full);
        m.duong_dan.push(full);
        if m.duong_dan.len() > 20 {
            m.duong_dan.remove(0);
        }
        m.lan_cuoi = now;
        let _ = crate::config::write_atomic(&dir.join(META_FILE), &serde_json::to_vec_pretty(&m)?);
        Ok(dir)
    }
    /// Work folder of a PDF without opening it: by its (cached) hash, else
    /// the old layout by name.
    pub fn locate(&self, pdf: &Path, hash: &dyn Fn(&Path) -> Option<String>) -> Option<PathBuf> {
        if let Some(h) = hash(pdf) {
            if let Some(d) = self.find(&h) {
                return Some(d);
            }
        }
        crate::legacy_work_dir(self.legacy.as_ref()?, pdf, hash)
    }
    /// Every book folder of every store.
    #[allow(dead_code)] // used by the project screens (next steps)
    pub fn books(&self) -> Vec<PathBuf> {
        let mut v = Vec::new();
        for r in std::iter::once(&self.root).chain(&self.others) {
            for e in std::fs::read_dir(r.join("sach")).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    v.push(e.path());
                }
            }
        }
        v
    }
}

fn note_moved(old: &Path, new: &Path) {
    if let Some(parent) = old.parent() {
        let p = parent.join(MOVED_NOTE);
        let mut t = std::fs::read_to_string(&p).unwrap_or_else(|_| {
            "Các thư mục sách ở đây đã được chuyển vào kho sách của pdf2pdf (theo mã băm của file PDF).\n\
Dịch tiếp như cũ; chương trình tự tìm. Xem: pdf2pdf kho\n\n"
                .to_string()
        });
        t.push_str(&format!("{} -> {}\n", old.display(), new.display()));
        let _ = std::fs::write(p, t);
    }
}

/// `doc` of an old-layout folder (from its `nguon.json`).
fn doc_of(dir: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("nguon.json")).ok()?).ok()?;
    v["doc"].as_str().filter(|d| d.len() >= 6).map(str::to_string)
}

/// Is this an old-layout book folder (`<slug>-<hex6>` holding `nguon.json`)?
fn is_legacy_book(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    n.len() > 7 && n.as_bytes()[n.len() - 7] == b'-' && n[n.len() - 6..].chars().all(|c| c.is_ascii_hexdigit()) && p.join("nguon.json").is_file()
}

/// Move every old-layout book of `work` into the store. Same drive: rename;
/// else copy, check (every file, same size), then remove the old one.
/// Returns (moved, left with the reason).
pub fn migrate(work: &Path, store: &Store) -> Result<(Vec<String>, Vec<String>)> {
    let (mut moved, mut left) = (Vec::new(), Vec::new());
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(work)
        .with_context(|| format!("đọc {}", work.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && is_legacy_book(p))
        .collect();
    dirs.sort();
    for old in dirs {
        let name = old.file_name().unwrap().to_string_lossy().to_string();
        let Some(doc) = doc_of(&old) else {
            left.push(format!("{name}: không đọc được nguon.json"));
            continue;
        };
        if let Some(have) = store.find(&doc) {
            left.push(format!("{name}: kho đã có sách này ({})", have.display()));
            continue;
        }
        let new = store.dir_of(&doc);
        crate::claude::ensure_dir(&store.root.join("sach"))?;
        if std::fs::rename(&old, &new).is_ok() {
            note_moved(&old, &new);
            moved.push(name);
            continue;
        }
        match copy_checked(&old, &new) {
            Ok(()) => match std::fs::remove_dir_all(&old) {
                Ok(()) => {
                    note_moved(&old, &new);
                    moved.push(name);
                }
                Err(e) => left.push(format!("{name}: đã chép sang kho nhưng chưa xóa được bản cũ ({e}); có thể xóa tay")),
            },
            Err(e) => {
                let _ = std::fs::remove_dir_all(&new);
                left.push(format!("{name}: {e:#} (đang được dùng ở cửa sổ khác?)"));
            }
        }
    }
    Ok((moved, left))
}

/// Copy a folder, then check every file arrived whole.
pub fn copy_checked(from: &Path, to: &Path) -> Result<()> {
    copy_dir(from, to)?;
    let (a, b) = (tally(from)?, tally(to)?);
    if a != b {
        bail!("bản chép không khớp ({} file / {} byte so với {} / {})", b.0, b.1, a.0, a.1);
    }
    Ok(())
}

fn tally(d: &Path) -> Result<(usize, u64)> {
    let (mut n, mut s) = (0, 0);
    for e in std::fs::read_dir(d)?.flatten() {
        let p = e.path();
        if p.is_dir() {
            let (a, b) = tally(&p)?;
            n += a;
            s += b;
        } else {
            n += 1;
            s += e.metadata()?.len();
        }
    }
    Ok((n, s))
}

pub fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (p, q) = (e.path(), to.join(e.file_name()));
        if p.is_dir() {
            copy_dir(&p, &q)?;
        } else {
            std::fs::copy(&p, &q)?;
        }
    }
    Ok(())
}

/// Move the default store to `to` (an empty or new folder) and point the
/// list at it. Same drive: one rename; else copy, check, remove.
pub fn move_store(name: Option<&str>, to: &Path) -> Result<PathBuf> {
    let mut l = List::load();
    let name = name.map(str::to_string).unwrap_or_else(|| l.mac_dinh.clone());
    let i = l.kho.iter().position(|e| e.ten == name).ok_or_else(|| anyhow!("không có kho tên \"{name}\""))?;
    let from = List::path_of(&l.kho[i]);
    let to = if to.is_absolute() { to.to_path_buf() } else { std::env::current_dir()?.join(to) };
    if to.exists() && std::fs::read_dir(&to)?.next().is_some() {
        bail!("{} đã có file; chọn một thư mục trống hoặc chưa có", to.display());
    }
    if from.is_dir() {
        if to.exists() {
            std::fs::remove_dir(&to)?;
        }
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p)?;
        }
        if std::fs::rename(&from, &to).is_err() {
            copy_checked(&from, &to).context("chép kho sang chỗ mới")?;
            std::fs::remove_dir_all(&from).context("xóa kho cũ (bản mới đã chép đủ)")?;
        }
    } else {
        std::fs::create_dir_all(&to)?;
    }
    l.kho[i].duong_dan = to.clone();
    l.save()?;
    Ok(to)
}

/// Add an existing (or new) folder as a store.
pub fn add_store(name: &str, path: &Path, default: bool) -> Result<()> {
    let mut l = List::load();
    if l.kho.iter().any(|e| e.ten == name) {
        bail!("đã có kho tên \"{name}\"");
    }
    let path = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
    std::fs::create_dir_all(path.join("sach"))?;
    l.kho.push(Entry { ten: name.to_string(), duong_dan: path });
    if default {
        l.mac_dinh = name.to_string();
    }
    l.save()
}

pub fn set_default(name: &str) -> Result<()> {
    let mut l = List::load();
    if !l.kho.iter().any(|e| e.ten == name) {
        bail!("không có kho tên \"{name}\"");
    }
    l.mac_dinh = name.to_string();
    l.save()
}

/// File hashes, remembered by path + size + time (`<kho>/.ma-bam.json`):
/// a big book is hashed once, not each time it is looked up.
pub struct Hashes {
    path: PathBuf,
    map: std::sync::Mutex<HashMap<String, String>>,
}

impl Hashes {
    pub fn load(work: &Path) -> Hashes {
        let root = store_for(work).root;
        let path = root.join(HASH_FILE);
        let mut map: HashMap<String, String> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if map.is_empty() {
            // Old place (work/.ma-bam.json).
            map = std::fs::read(work.join(HASH_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        }
        Hashes { path, map: std::sync::Mutex::new(map) }
    }
    pub fn get(&self, p: &Path) -> Option<String> {
        self.cached(p, "", crate::file_hash)
    }
    /// Page count, remembered the same way.
    pub fn pages(&self, p: &Path) -> Option<usize> {
        self.cached(p, "trang|", |p| crate::pdf_pages(p).map(|n| n.to_string()))?.parse().ok()
    }
    fn key(p: &Path, kind: &str) -> Option<String> {
        let m = std::fs::metadata(p).ok()?;
        let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        Some(format!("{kind}{}|{}|{t}", p.display(), m.len()))
    }
    fn cached(&self, p: &Path, kind: &str, make: impl Fn(&Path) -> Option<String>) -> Option<String> {
        let key = Self::key(p, kind)?;
        if let Some(h) = self.map.lock().unwrap().get(&key) {
            return Some(h.clone());
        }
        let h = make(p)?;
        self.map.lock().unwrap().insert(key, h.clone());
        Some(h)
    }
    pub fn save(&self) {
        if let Some(d) = self.path.parent() {
            if std::fs::create_dir_all(d).is_ok() {
                let m = self.map.lock().unwrap();
                let _ = std::fs::write(&self.path, serde_json::to_vec(&*m).unwrap_or_default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_book(work: &Path, name: &str, doc: &str) -> PathBuf {
        let d = work.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("nguon.json"), format!("{{\"doc\":\"{doc}\"}}")).unwrap();
        std::fs::write(d.join("ban-dich.json"), "{}").unwrap();
        d
    }

    #[test]
    fn a_book_is_found_by_hash_and_old_work_is_taken_over() {
        let t = std::env::temp_dir().join(format!("pdf2pdf-kho-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let work = t.join("w");
        let doc = "abcdef0123456789";
        let old = legacy_book(&work, "my-book-abcdef", doc);
        let store = store_for(&work);
        let pdf = t.join("My Book.pdf");
        std::fs::write(&pdf, b"x").unwrap();
        let dir = store.open(doc, &pdf, 1).unwrap();
        assert_eq!(dir, work.join("sach").join(doc));
        assert!(!old.exists() && dir.join("ban-dich.json").is_file());
        assert!(work.join(MOVED_NOTE).is_file());
        // Renamed and moved: same hash, same folder.
        let other = t.join("x").join("renamed.pdf");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, b"x").unwrap();
        assert_eq!(store.open(doc, &other, 1).unwrap(), dir);
        let m = read_meta(&dir).unwrap();
        assert_eq!(m.ten, "renamed.pdf");
        assert_eq!(m.duong_dan.len(), 2);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn migrate_moves_old_books_and_keeps_what_it_cannot() {
        let t = std::env::temp_dir().join(format!("pdf2pdf-kho-m-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let work = t.join("w");
        legacy_book(&work, "a-111111", "1111110000000000");
        legacy_book(&work, "b-222222", "2222220000000000");
        std::fs::create_dir_all(work.join("not-a-book")).unwrap();
        let store = Store { root: t.join("kho"), others: Vec::new(), legacy: Some(work.clone()) };
        std::fs::create_dir_all(store.dir_of("2222220000000000")).unwrap();
        let (moved, left) = migrate(&work, &store).unwrap();
        assert_eq!(moved, vec!["a-111111".to_string()]);
        assert_eq!(left.len(), 1);
        assert!(store.dir_of("1111110000000000").join("nguon.json").is_file());
        assert!(work.join("b-222222").is_dir() && work.join("not-a-book").is_dir());
        // Copy + check (the path a move across drives takes).
        copy_checked(&work.join("b-222222"), &t.join("copy")).unwrap();
        assert_eq!(tally(&t.join("copy")).unwrap(), tally(&work.join("b-222222")).unwrap());
        let _ = std::fs::remove_dir_all(&t);
    }
}
