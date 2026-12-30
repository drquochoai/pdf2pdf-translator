//! Projects ("dự án"): a named set of books (Vascular, Thoracic…) taken from
//! any number of folders and files on the machine. A project lives in the
//! store, `<kho>/du-an/<id>/`:
//!
//! - `du-an.toml`   name, note, sources, books taken out, ticked for a run
//! - `cau-hinh.toml` the translation settings (same file as a book folder had)
//! - `da-dich/<group>/X.vi.pdf` the translated books, by source sub-folder
//!
//! The work of each book stays in the store by its hash (`kho`), so a book in
//! two projects, renamed or moved, is translated once.

use crate::tep;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const FILE: &str = "du-an.toml";
const OPEN_FILE: &str = ".dang-mo.txt";

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Meta {
    pub ten: String,
    pub mo_ta: String,
    pub tao_luc: String,
    /// Ticked in tab "Dự án": run with the others ticked (leave the PC on).
    pub chon: bool,
    pub nguon: Vec<Source>,
    /// Books taken out of the project (keys of files inside a source folder).
    pub bo: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default)]
pub struct Source {
    /// A folder (its PDFs and subtitles) or one file (`tep::Fmt`).
    pub duong_dan: PathBuf,
    /// A folder: its sub-folders too.
    pub thu_muc_con: bool,
}

impl Default for Source {
    fn default() -> Self {
        Source { duong_dan: PathBuf::new(), thu_muc_con: true }
    }
}

/// One book of a project. `key` = "<source>/<sub/folders>/<file>.pdf" (a
/// single-file source: the file name); `group` = the key without the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    pub key: String,
    pub path: PathBuf,
    pub group: String,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub dir: PathBuf,
    pub id: String,
    pub meta: Meta,
}

/// Where new projects go: the default store.
pub fn root() -> PathBuf {
    crate::kho::List::load().default_root().join("du-an")
}

fn canon(p: &Path) -> PathBuf {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\").to_string())
}

pub fn is_project(dir: &Path) -> bool {
    dir.join(FILE).is_file()
}

impl Project {
    /// Every project of every store, by name.
    pub fn list() -> Vec<Project> {
        let mut v: Vec<Project> = crate::kho::List::load()
            .roots()
            .into_iter()
            .flat_map(|r| std::fs::read_dir(r.join("du-an")).into_iter().flatten().flatten().map(|e| e.path()))
            .filter(|d| is_project(d))
            .filter_map(|d| Project::open(&d).ok())
            .collect();
        v.sort_by_key(|p| p.meta.ten.to_lowercase());
        v
    }

    pub fn open(dir: &Path) -> Result<Project> {
        let text = std::fs::read_to_string(dir.join(FILE)).with_context(|| format!("đọc {}", dir.join(FILE).display()))?;
        let meta: Meta = toml::from_str(text.trim_start_matches('\u{feff}')).with_context(|| format!("{} viết sai", dir.join(FILE).display()))?;
        let id = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        Ok(Project { dir: dir.to_path_buf(), id, meta })
    }

    /// A new project (id made up here) with the settings of `from` (a
    /// project or book folder) or the template.
    pub fn create(name: &str, from: Option<&Path>) -> Result<Project> {
        let name = name.trim();
        if name.is_empty() {
            bail!("dự án cần một cái tên");
        }
        let seed = format!("{name}|{:?}|{}", std::time::SystemTime::now(), std::process::id());
        let id = format!("da-{}", &blake3::hash(seed.as_bytes()).to_hex()[..6]);
        let dir = root().join(&id);
        std::fs::create_dir_all(dir.join("da-dich"))?;
        let p = Project {
            dir: dir.clone(),
            id,
            meta: Meta { ten: name.to_string(), tao_luc: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(), ..Meta::default() },
        };
        p.save()?;
        let from = from.map(|f| f.join(crate::config::FILE_NAME)).filter(|f| f.is_file());
        crate::config::create(&dir, from.as_deref(), Path::new(crate::kho::DEFAULT_WORK))?;
        Ok(p)
    }

    /// Find by id or name (any case).
    pub fn find(what: &str) -> Option<Project> {
        let w = what.trim().to_lowercase();
        let all = Project::list();
        all.iter().find(|p| p.id.to_lowercase() == w).or_else(|| all.iter().find(|p| p.meta.ten.to_lowercase() == w)).cloned()
    }

    pub fn save(&self) -> Result<()> {
        let text = format!(
            "# Dự án của pdf2pdf (sửa trong màn hình DICH-SACH.bat → tab Dự án). Cài đặt dịch: cau-hinh.toml cạnh file này.\n{}",
            toml::to_string_pretty(&self.meta)?
        );
        crate::config::write_atomic(&self.dir.join(FILE), text.as_bytes())
    }

    pub fn cfg_path(&self) -> PathBuf {
        self.dir.join(crate::config::FILE_NAME)
    }
    pub fn out_root(&self) -> PathBuf {
        self.dir.join("da-dich")
    }
    pub fn out_dir(&self, b: &Book) -> PathBuf {
        let mut d = self.out_root();
        for part in b.group.split('/').filter(|s| !s.is_empty()) {
            d.push(part);
        }
        d
    }

    /// Label of each folder source (its name; the same name twice gets "-2").
    fn labels(&self) -> Vec<String> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        self.meta
            .nguon
            .iter()
            .map(|s| {
                let base = s.duong_dan.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "sach".into());
                let n = seen.entry(base.to_lowercase()).or_insert(0);
                *n += 1;
                if *n == 1 {
                    base
                } else {
                    format!("{base}-{n}")
                }
            })
            .collect()
    }

    /// The books, in source order then by key (taken-out ones left out).
    pub fn books(&self) -> Vec<Book> {
        let out = canon(&self.dir);
        let mut v = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for (s, label) in self.meta.nguon.iter().zip(self.labels()) {
            let p = &s.duong_dan;
            if p.is_file() {
                let key = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if seen.insert(canon(p)) {
                    v.push(Book { key, path: p.clone(), group: String::new() });
                }
                continue;
            }
            let mut found = Vec::new();
            walk(p, p, s.thu_muc_con, &out, &mut found);
            found.sort();
            for rel in found {
                let path = p.join(&rel);
                if !seen.insert(canon(&path)) {
                    continue;
                }
                let rel = rel.to_string_lossy().replace('\\', "/");
                let key = format!("{label}/{rel}");
                let group = key.rsplit_once('/').map(|(g, _)| g.to_string()).unwrap_or_default();
                v.push(Book { key, path, group });
            }
        }
        v.retain(|b| !self.meta.bo.contains(&b.key));
        v
    }

    pub fn book(&self, key: &str) -> Option<Book> {
        self.books().into_iter().find(|b| b.key == key)
    }

    /// A folder or file dropped in / pasted. Returns what happened.
    pub fn add_source(&mut self, path: &Path) -> Result<String> {
        let path = canon(path);
        if !path.exists() {
            bail!("không thấy {}", path.display());
        }
        if path.is_file() && !tep::supported(&path) {
            bail!("{} không phải loại file dịch được ({})", path.display(), tep::NAMES);
        }
        if canon(&self.dir).starts_with(&path) || path.starts_with(canon(&self.dir)) {
            bail!("không thêm được thư mục của chính dự án");
        }
        let before: HashSet<PathBuf> = self.books().iter().map(|b| canon(&b.path)).collect();
        if self.meta.nguon.iter().any(|s| canon(&s.duong_dan) == path) {
            // Already a source: bring back books that were taken out.
            let n = self.meta.bo.len();
            let keys: HashSet<String> = self.all_keys_of(&path);
            self.meta.bo.retain(|k| !keys.contains(k));
            self.save()?;
            return Ok(if n != self.meta.bo.len() { "Đã đưa lại các sách từng bỏ ra.".into() } else { format!("{} đã có trong dự án.", path.display()) });
        }
        if path.is_file() && before.contains(&path) {
            return Ok(format!("{} đã có trong dự án.", path.display()));
        }
        self.meta.nguon.push(Source { duong_dan: path.clone(), thu_muc_con: true });
        self.save()?;
        let after = self.books().iter().filter(|b| !before.contains(&canon(&b.path))).count();
        Ok(if path.is_dir() {
            format!("Đã thêm thư mục {} ({after} sách mới, cả thư mục con). File vẫn ở chỗ cũ.", path.display())
        } else {
            format!("Đã thêm {}. File vẫn ở chỗ cũ.", path.display())
        })
    }

    fn all_keys_of(&self, src: &Path) -> HashSet<String> {
        let mut p = self.clone();
        p.meta.bo.clear();
        p.books().into_iter().filter(|b| canon(&b.path).starts_with(src)).map(|b| b.key).collect()
    }

    /// Take a book out of the project (the file and its work stay).
    pub fn remove_book(&mut self, key: &str) -> Result<()> {
        let b = self.book(key).ok_or_else(|| anyhow!("không có sách \"{key}\" trong dự án"))?;
        let cb = canon(&b.path);
        let before = self.meta.nguon.len();
        self.meta.nguon.retain(|s| canon(&s.duong_dan) != cb);
        if self.meta.nguon.len() == before {
            self.meta.bo.push(key.to_string());
        }
        self.save()
    }

    /// Remove a whole source (folder or file).
    pub fn remove_source(&mut self, i: usize) -> Result<()> {
        if i < self.meta.nguon.len() {
            let src = canon(&self.meta.nguon[i].duong_dan);
            let keys = self.all_keys_of(&src);
            self.meta.nguon.remove(i);
            self.meta.bo.retain(|k| !keys.contains(k));
            self.save()?;
        }
        Ok(())
    }

    /// The project that holds `pdf`, if any.
    pub fn holding(pdf: &Path) -> Option<(Project, Book)> {
        let c = canon(pdf);
        Project::list().into_iter().find_map(|p| p.books().into_iter().find(|b| canon(&b.path) == c).map(|b| (p, b)))
    }

    /// The project of an old book folder (`sach/` with its own
    /// `cau-hinh.toml`): found by its source, else made once from it (its
    /// settings and file choice carried over).
    pub fn for_folder(folder: &Path) -> Result<Project> {
        if is_project(folder) {
            return Project::open(folder);
        }
        let c = canon(folder);
        if let Some(p) = Project::list().into_iter().find(|p| p.meta.nguon.iter().any(|s| canon(&s.duong_dan) == c)) {
            return Ok(p);
        }
        let name = c.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Sách".into());
        let mut p = Project::create(&name, Some(folder))?;
        p.meta.nguon.push(Source { duong_dan: c.clone(), thu_muc_con: false });
        p.save()?;
        // `tep` named files of the folder; now keys.
        let label = p.labels().remove(0);
        let cfg = p.cfg_path();
        if let Ok(text) = std::fs::read_to_string(&cfg) {
            if let Ok(mut doc) = text.trim_start_matches('\u{feff}').parse::<toml_edit::Document>() {
                if let Some(arr) = doc.get_mut("sach").and_then(|s| s.get_mut("tep")).and_then(|t| t.as_array_mut()) {
                    let keys: Vec<String> = arr.iter().filter_map(|v| v.as_str()).map(|n| if n.contains('/') { n.to_string() } else { format!("{label}/{n}") }).collect();
                    arr.clear();
                    for k in keys {
                        arr.push(k);
                    }
                    let _ = crate::config::write_atomic(&cfg, doc.to_string().as_bytes());
                }
            }
        }
        Ok(p)
    }
}

fn walk(base: &Path, d: &Path, deep: bool, skip: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            // Translations and work folders are not books to translate.
            if deep && n != "da-dich" && !n.starts_with('.') && n != "work" && !n.starts_with("work-") && canon(&p) != *skip {
                walk(base, &p, deep, skip, out);
            }
        } else if tep::auto_picked(&p) {
            if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_path_buf());
            }
        }
    }
}

/// The project open in the settings screen last time.
pub fn last_open() -> Option<Project> {
    let id = std::fs::read_to_string(root().join(OPEN_FILE)).ok()?;
    Project::find(id.trim())
}

pub fn remember_open(p: &Project) {
    let _ = std::fs::create_dir_all(root());
    let _ = std::fs::write(root().join(OPEN_FILE), &p.id);
}

const PLAN_FILE: &str = ".chay.txt";

/// The settings screen hands the projects to run (ids, in order) to the
/// next `du-an chay` / `sach` without arguments.
pub fn plan_run(list: &[Project]) -> Result<()> {
    std::fs::create_dir_all(root())?;
    let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
    std::fs::write(root().join(PLAN_FILE), ids.join("\n"))?;
    Ok(())
}

/// The plan left by the settings screen (read once).
pub fn take_plan() -> Vec<Project> {
    let f = root().join(PLAN_FILE);
    let Ok(text) = std::fs::read_to_string(&f) else { return Vec::new() };
    let _ = std::fs::remove_file(&f);
    text.lines().filter_map(|l| Project::find(l.trim())).collect()
}

/// How far a project is (tab "Dự án").
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub books: usize,
    pub done: usize,
    pub part: usize,
    pub new: usize,
    pub pages: usize,
    /// Work done / all of it (`Progress::units`), each file once; books not
    /// read yet count by their pages.
    pub passages: usize,
    pub translated: usize,
    /// Being translated right now (in any window).
    pub running: bool,
    /// Books that are the same file as another one of the project.
    pub same: usize,
    pub last_run: Option<String>,
}

impl Stats {
    /// 100 only when every book is finished.
    pub fn pct(&self) -> u32 {
        if self.books > 0 && self.done == self.books {
            100
        } else {
            ((self.translated * 100 / self.passages.max(1)) as u32).min(99)
        }
    }
}

pub fn stats(p: &Project, hashes: &crate::kho::Hashes) -> Stats {
    let cfg = crate::config::parse(&std::fs::read_to_string(p.cfg_path()).unwrap_or_default()).unwrap_or_default();
    let work = &cfg.sach.thu_muc_lam_viec;
    let mut s = Stats { running: crate::live::running_elsewhere(&p.out_root()).is_some(), ..Default::default() };
    let mut docs = HashSet::new();
    // Books with known passages: (pages, units); pages of the others.
    let (mut known, mut unknown) = ((0, 0), 0);
    for b in p.books() {
        s.books += 1;
        let twin = hashes.get(&b.path).is_some_and(|h| !docs.insert(h));
        s.same += twin as usize;
        let pages = hashes.pages(&b.path).unwrap_or(0);
        s.pages += pages;
        // The same rule as the book list (tab 4).
        let i = crate::ui::pdf_info(&b.path, &p.out_dir(&b), work, &cfg.sach, &|q| hashes.get(q));
        let done = i.state == crate::ui::PdfState::Done;
        match i.state {
            crate::ui::PdfState::Done => s.done += 1,
            crate::ui::PdfState::Part(..) => s.part += 1,
            _ => s.new += 1,
        }
        if twin {
            continue;
        }
        match i.units {
            Some((n, all)) if all > 0 => {
                s.passages += all;
                s.translated += if done { all } else { n.min(all) };
                known = (known.0 + pages.max(1), known.1 + all);
            }
            _ if done => {}
            _ => unknown += pages.max(1),
        }
    }
    // About ten passages a page when no book tells.
    s.passages += if known.0 > 0 { unknown * known.1 / known.0 } else { unknown * 10 };
    s.last_run = std::fs::read(p.out_root().join("thong-ke.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["ket_thuc"].as_str().map(|t| t.chars().take(16).collect::<String>().replace('T', " ")));
    s
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A temp home (tests that touch projects run one at a time).
    pub static HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    pub fn temp_home(tag: &str) -> PathBuf {
        let t = std::env::temp_dir().join(format!("pdf2pdf-duan-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        std::env::set_var("PDF2PDF_HOME", &t);
        t
    }

    #[test]
    fn a_hundred_percent_means_every_book() {
        let s = Stats { books: 2, done: 1, passages: 500, translated: 500, ..Default::default() };
        assert_eq!(s.pct(), 99);
        assert_eq!(Stats { done: 2, ..s }.pct(), 100);
        assert_eq!(Stats::default().pct(), 0);
    }

    #[test]
    fn books_come_from_folders_and_files_anywhere() {
        let _g = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let t = temp_home("books");
        let src = t.join("Mach mau");
        std::fs::create_dir_all(src.join("Tinh mach")).unwrap();
        std::fs::create_dir_all(src.join("da-dich")).unwrap();
        for f in ["a.pdf", "Tinh mach/b.pdf", "da-dich/a.vi.pdf"] {
            std::fs::write(src.join(f), b"%PDF").unwrap();
        }
        let lone = t.join("le.pdf");
        std::fs::write(&lone, b"%PDF").unwrap();
        let mut p = Project::create("Mạch máu", None).unwrap();
        assert!(p.dir.starts_with(t.join("kho").join("du-an")) && p.cfg_path().is_file());
        p.add_source(&src).unwrap();
        p.add_source(&lone).unwrap();
        let keys: Vec<String> = p.books().into_iter().map(|b| b.key).collect();
        assert_eq!(keys, vec!["Mach mau/Tinh mach/b.pdf", "Mach mau/a.pdf", "le.pdf"]);
        let b = p.book("Mach mau/Tinh mach/b.pdf").unwrap();
        assert_eq!(p.out_dir(&b), p.dir.join("da-dich").join("Mach mau").join("Tinh mach"));
        // Taken out, then the folder dropped again: back.
        p.remove_book("Mach mau/a.pdf").unwrap();
        assert_eq!(p.books().len(), 2);
        p.add_source(&src).unwrap();
        assert_eq!(p.books().len(), 3);
        // A lone file taken out = its source removed.
        p.remove_book("le.pdf").unwrap();
        assert_eq!(p.meta.nguon.len(), 1);
        let again = Project::find("mạch máu").unwrap();
        assert_eq!(again.id, p.id);
        assert_eq!(Project::holding(&src.join("a.pdf")).unwrap().0.id, p.id);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn an_old_book_folder_becomes_a_project_once() {
        let _g = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let t = temp_home("old");
        let folder = t.join("sach");
        std::fs::create_dir_all(folder.join("con")).unwrap();
        std::fs::write(folder.join("x.pdf"), b"%PDF").unwrap();
        std::fs::write(folder.join("con").join("y.pdf"), b"%PDF").unwrap();
        crate::config::create(&folder, None, Path::new("work")).unwrap();
        let cfg = folder.join(crate::config::FILE_NAME);
        let text = std::fs::read_to_string(&cfg).unwrap().replace("tep = []", "tep = [\"x.pdf\"]");
        std::fs::write(&cfg, text).unwrap();
        let p = Project::for_folder(&folder).unwrap();
        assert_eq!(p.meta.ten, "sach");
        assert_eq!(p.books().into_iter().map(|b| b.key).collect::<Vec<_>>(), vec!["sach/x.pdf"]);
        let c = crate::config::load(&p.cfg_path()).unwrap();
        assert_eq!(c.sach.tep, vec!["sach/x.pdf".to_string()]);
        assert_eq!(Project::for_folder(&folder).unwrap().id, p.id);
        assert_eq!(Project::list().len(), 1);
        let _ = std::fs::remove_dir_all(&t);
    }
}
