//! Book genres ("thể loại"): what the prompt says about the kind of book —
//! who writes, in which voice, what must stay exact, the house style. The
//! mechanics (keys, one passage in / one out, length, JSON) are the same for
//! all of them and stay in the code, so a genre file cannot break a run.
//!
//! Built in: `y-khoa` (the default) and the files of `crates/agent/the-loai/`.
//! The user's own: `<home>/the-loai/*.toml`, same format (a file with the id
//! of a built-in genre replaces it). A field left out is taken from `tong-quat`.
//!
//! Each genre keeps its translations apart (`dir_in`): changing the genre of
//! a project never prints or overwrites what another genre translated.

use crate::config;
use anyhow::{anyhow, bail, Context, Result};
use odt_base::page;
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const DEFAULT: &str = "y-khoa";
const GENERAL: &str = "tong-quat";
/// Folder of the user's own genres, next to the program.
pub const DIR: &str = "the-loai";
/// The CLIs get the system prompt on the command line (32k on Windows).
pub const MAX_NOTES: usize = 4000;
const MAX_FILE: usize = 12_000;
const EXAMPLES_HEAD: &str = "Examples of the expected style (source → text):\n";

const FILES: [(&str, &str); 9] = [
    ("van-hoc", include_str!("../the-loai/van-hoc.toml")),
    ("thieu-nhi", include_str!("../the-loai/thieu-nhi.toml")),
    ("luat", include_str!("../the-loai/luat.toml")),
    ("kinh-te", include_str!("../the-loai/kinh-te.toml")),
    ("khoa-hoc", include_str!("../the-loai/khoa-hoc.toml")),
    ("cong-nghe", include_str!("../the-loai/cong-nghe.toml")),
    ("xa-hoi", include_str!("../the-loai/xa-hoi.toml")),
    ("ky-nang", include_str!("../the-loai/ky-nang.toml")),
    (GENERAL, include_str!("../the-loai/tong-quat.toml")),
];

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Genre {
    #[serde(skip)]
    pub id: String,
    /// Name and one line about it, shown in the settings screen.
    pub ten: String,
    pub mo_ta: String,
    /// "You are {vai} in <language>. You receive passages of {loai_sach}".
    pub vai: String,
    pub loai_sach: String,
    /// "Write as {giong}".
    pub giong: String,
    /// "Keep the full {giu_y}".
    pub giu_y: String,
    /// "never the {linh_vuc} meaning".
    pub linh_vuc: String,
    /// "Keep EXACTLY: {giu_nguyen}".
    pub giu_nguyen: String,
    /// Standard abbreviations may be used to fit the box (not in a novel).
    pub viet_tat: Option<bool>,
    /// Target language `quy_tac` and `vi_du` are written for ("" = any).
    pub ngon_ngu: String,
    pub quy_tac: String,
    pub vi_du: String,
}

fn medical() -> Genre {
    Genre {
        id: DEFAULT.into(),
        ten: "Y khoa".into(),
        mo_ta: "Sách giáo khoa y, guideline, dược (mặc định)".into(),
        vai: "a senior medical author and editor who writes textbooks".into(),
        loai_sach: "a medical textbook".into(),
        giong: "an experienced {target} medical textbook author: precise, formal academic register, natural {target} \
sentence order, standard medical terminology of {target} universities and clinical guidelines"
            .into(),
        giu_y: "medical meaning: every finding, number, condition, recommendation, caveat and level of certainty".into(),
        linh_vuc: "medical".into(),
        giu_nguyen: "numbers, units, doses, lab values, p-values, drug names (INN), gene names, abbreviations, citation \
markers (superscript numbers glued to a word, [12]), figure/table references, formulas, URLs"
            .into(),
        viet_tat: Some(true),
        ngon_ngu: "vi".into(),
        quy_tac: page::DEFAULT_STYLE_VI.into(),
        vi_du: page::EXAMPLES_VI.trim_start_matches(EXAMPLES_HEAD).into(),
    }
}

fn parse(id: &str, text: &str) -> Result<Genre> {
    if text.chars().count() > MAX_FILE {
        bail!("dài quá {MAX_FILE} ký tự — rút ngắn lại");
    }
    let mut g: Genre = toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| anyhow!("viết sai: {e}"))?;
    g.id = id.to_string();
    if g.ten.trim().is_empty() {
        g.ten = id.to_string();
    }
    if id != GENERAL {
        let d = builtin(GENERAL).expect("built in");
        // Rules for the wrong language would come along with the fallback.
        if g.quy_tac.trim().is_empty() && (g.ngon_ngu.is_empty() || g.ngon_ngu == d.ngon_ngu) {
            g.quy_tac = d.quy_tac;
            g.ngon_ngu = d.ngon_ngu;
        }
        for (v, def) in [
            (&mut g.vai, d.vai),
            (&mut g.loai_sach, d.loai_sach),
            (&mut g.giong, d.giong),
            (&mut g.giu_y, d.giu_y),
            (&mut g.linh_vuc, d.linh_vuc),
            (&mut g.giu_nguyen, d.giu_nguyen),
        ] {
            if v.trim().is_empty() {
                *v = def;
            }
        }
    }
    Ok(g)
}

fn builtin(id: &str) -> Option<Genre> {
    if id == DEFAULT {
        return Some(medical());
    }
    FILES.iter().find(|f| f.0 == id).map(|f| parse(id, f.1).expect("built-in genre"))
}

pub fn user_dir() -> PathBuf {
    config::home_dir().join(DIR)
}

/// "Truyện Harry Potter" → "truyen-harry-potter": the id of a genre.
pub fn id_of(name: &str) -> String {
    const FOLD: [(&str, char); 7] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'),
        ("èéẻẽẹêềếểễệ", 'e'),
        ("ìíỉĩị", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'),
        ("ùúủũụưừứửữự", 'u'),
        ("ỳýỷỹỵ", 'y'),
        ("đ", 'd'),
    ];
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| FOLD.iter().find(|f| f.0.contains(c)).map_or(c, |f| f.1))
        .collect();
    crate::slug(&s)
}

/// The user's own genre files: (id, path).
fn user_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("toml")))
        .filter_map(|p| Some((id_of(&p.file_stem()?.to_string_lossy()), p.clone())))
        .filter(|(id, _)| !id.is_empty())
        .collect();
    v.sort();
    v
}

/// Every genre: (id, name, description). A file with a mistake is listed with
/// the reason, so it does not just vanish from the menu.
pub fn list() -> Vec<(String, String, String)> {
    list_in(&user_dir())
}

fn list_in(dir: &Path) -> Vec<(String, String, String)> {
    let mine = user_files(dir);
    let mut out: Vec<(String, String, String)> = std::iter::once(DEFAULT)
        .chain(FILES.iter().map(|f| f.0))
        .filter(|id| !mine.iter().any(|m| m.0 == *id))
        .filter_map(builtin)
        .map(|g| (g.id, g.ten, g.mo_ta))
        .collect();
    for (id, _) in &mine {
        out.push(match find_in(id, dir) {
            Ok(g) => (g.id, g.ten, if g.mo_ta.is_empty() { "của bạn".into() } else { format!("của bạn · {}", g.mo_ta) }),
            Err(_) => (id.clone(), id.clone(), "FILE VIẾT SAI — sửa trong thư mục the-loai".into()),
        });
    }
    out
}

pub fn find(id: &str) -> Result<Genre> {
    find_in(id, &user_dir())
}

fn find_in(id: &str, dir: &Path) -> Result<Genre> {
    let id = if id.trim().is_empty() { DEFAULT } else { id.trim() };
    if let Some((id, p)) = user_files(dir).into_iter().find(|f| f.0 == id) {
        let t = std::fs::read_to_string(&p).with_context(|| format!("đọc {}", p.display()))?;
        return parse(&id, &t).with_context(|| format!("file thể loại {}", p.display()));
    }
    builtin(id).ok_or_else(|| anyhow!("không có thể loại sách \"{id}\" (xem danh sách: pdf2pdf the-loai)"))
}

/// A new genre file of the user's, copied from `from`. Returns (id, file).
pub fn create(name: &str, from: &str) -> Result<(String, PathBuf)> {
    create_in(name, from, &user_dir())
}

fn create_in(name: &str, from: &str, dir: &Path) -> Result<(String, PathBuf)> {
    let name = name.trim().replace(['\'', '\n', '\r'], " ");
    let id = id_of(&name);
    if id.is_empty() {
        bail!("tên thể loại cần có chữ cái hoặc số");
    }
    if list_in(dir).iter().any(|g| g.0 == id) {
        bail!("đã có thể loại \"{id}\"");
    }
    let g = find_in(from, dir)?;
    std::fs::create_dir_all(dir).with_context(|| format!("tạo {}", dir.display()))?;
    let path = dir.join(format!("{id}.toml"));
    config::write_atomic(&path, to_file(&g, &name).as_bytes())?;
    Ok((id, path))
}

fn to_file(g: &Genre, name: &str) -> String {
    let (vi_tat, q, v) = (g.viet_tat.unwrap_or(true), g.quy_tac.trim(), g.vi_du.trim());
    format!(
        "# Thể loại sách riêng của bạn (chép từ \"{from}\"). Sửa xong thì lưu lại, lần dịch sau sẽ dùng.\n\
# Phần đáng sửa nhất: quy_tac (cách viết) và vi_du (câu mẫu). Chữ đặt giữa ''' và '''.\n\
# Bỏ trống mục nào thì máy dùng mục đó của thể loại \"Tổng quát\".\n\
# Đổi file này KHÔNG dịch lại đoạn đã dịch; chỉ đoạn chưa dịch theo cách viết mới.\n\n\
ten = '{name}'\n\
mo_ta = ''\n\n\
# Cách viết, đánh số từng ý: giọng văn, xưng hô, thuật ngữ, cách viết tên riêng…\n\
quy_tac = '''\n{q}\n'''\n\n\
# Vài câu mẫu: câu gốc → câu dịch bạn muốn. 3–6 câu là đủ.\n\
vi_du = '''\n{v}\n'''\n\n\
# quy_tac và vi_du viết cho ngôn ngữ đích nào (\"\" = mọi ngôn ngữ).\n\
ngon_ngu = '{lang}'\n\n\
# Được dùng chữ viết tắt để câu vừa khung không. Truyện: false.\n\
viet_tat = {vi_tat}\n\n\
# Phần dưới là tiếng Anh cho AI đọc, thường để nguyên. {{target}} = ngôn ngữ đích.\n\
# Vai người dịch · loại sách · giọng viết · điều phải giữ đủ · lĩnh vực · thứ giữ nguyên từng chữ\n\
vai = '''{vai}'''\n\
loai_sach = '''{sach}'''\n\
giong = '''{giong}'''\n\
giu_y = '''{giu_y}'''\n\
linh_vuc = '''{lv}'''\n\
giu_nguyen = '''{giu}'''\n",
        from = g.ten,
        lang = g.ngon_ngu,
        vai = g.vai,
        sach = g.loai_sach,
        giong = g.giong,
        giu_y = g.giu_y,
        lv = g.linh_vuc,
        giu = g.giu_nguyen,
    )
}

/// Where a genre keeps its translations in a book's folder: the folder itself
/// for the default (as before genres existed), a sub-folder for the others.
pub fn dir_in(book_dir: &Path, id: &str) -> PathBuf {
    if id.is_empty() || id == DEFAULT {
        book_dir.to_path_buf()
    } else {
        book_dir.join(format!("the-loai-{id}"))
    }
}

/// Default glossary folder: medical terms must not reach a novel.
pub fn glossary_dir(id: &str) -> PathBuf {
    let root = PathBuf::from("glossary");
    if id.is_empty() || id == DEFAULT { root } else { root.join(id) }
}

/// A genre with the notes of one project: all that shapes the prompts of a book.
#[derive(Clone, Debug)]
pub struct Voice {
    pub g: Genre,
    notes: String,
}

impl Voice {
    pub fn new(id: &str, notes: &str) -> Result<Voice> {
        Ok(Voice { g: find(id)?, notes: notes.trim().replace("\r\n", "\n") })
    }

    fn style(&self, lang: &str) -> Option<&Genre> {
        Some(&self.g).filter(|g| g.ngon_ngu.is_empty() || g.ngon_ngu == lang)
    }

    /// The system prompt: byte-identical on every call of a run, so the CLI's
    /// prompt cache serves it after the first call (docs/HUONG-DAN.md §6).
    pub fn system_prompt(&self, lang: &str) -> String {
        let target = page::language_name(lang);
        let g = &self.g;
        let fill = |s: &str| s.trim().replace("{target}", target);
        let (vai, sach, giong, giu_y, giu, lv) =
            (fill(&g.vai), fill(&g.loai_sach), fill(&g.giong), fill(&g.giu_y), fill(&g.giu_nguyen), fill(&g.linh_vuc));
        let abbr = if g.viet_tat.unwrap_or(true) { " and standard abbreviations" } else { "" };
        let mut s = format!(
            "You are {vai} in {target}. You receive passages of {sach} (one or several consecutive pages), already cut \
out of the pages in reading order. Each passage \
is one line: `[KEY|KIND|N] text` where KEY is its id (page.block), KIND is h=heading, li=list item, cap=caption, \
fn=footnote, hf=running header/footer, fig=text in a figure, td=table cell (no KIND = body paragraph), and N is \
its length in characters. `KEY+` means the passage continues the sentence of the previous passage (next column \
or next page). Lines starting with `# page` only mark where a page starts.

Return ONLY a JSON object mapping EVERY key to its {target} text: {{\"12.1\": \"...\", \"12.2\": \"...\"}}.

Rules:
- One passage in, one passage out. Never merge, split or move text between keys. For a `KEY+` passage translate \
the two so that each keeps its own part of the sentence.
- Write as {giong}; never word-by-word.
- Keep the full {giu_y}.
- LENGTH: the text is printed in the same box as the original: stay within ±5% of N characters, by concise \
idiomatic phrasing{abbr}, never by dropping {lv} content.
- Keep EXACTLY: {giu}. Decimal commas are \
allowed where {target} uses them.
- Bibliography/reference entries, author names, page numbers and pure symbols: return the text unchanged.
- Keep list numbers/bullets at the start. No line breaks. No notes, no explanations, no brackets with the source term.
- When REQUIRED TERMINOLOGY is given, use exactly those target terms.
- The reader owns this book and studies it in {target}. Translate every passage, also very short, fragmentary or \
OCR-garbled ones (silently fix obvious OCR errors such as split words or wrong letters). Never refuse, ask, comment \
or answer with anything but the JSON object.
"
        );
        if let Some(g) = self.style(lang) {
            if !g.quy_tac.trim().is_empty() {
                s.push_str(&format!(
                    "\nHOUSE STYLE (overrides your habits, never the {lv} meaning or the length rule):\n{}\n",
                    g.quy_tac.trim()
                ));
            }
            if !g.vi_du.trim().is_empty() {
                s.push_str(&format!("\n{EXAMPLES_HEAD}{}\n", g.vi_du.trim()));
            }
        }
        if !self.notes.is_empty() {
            s.push_str(&format!(
                "\nBOOK NOTES from the reader (names, forms of address, wishes for this book; they override the house \
style and the examples, never the JSON format, the numbers or the length rule):\n{}\n",
                self.notes
            ));
        }
        s
    }

    /// The prompt for text, Markdown and subtitle files (`tep.rs`): no page,
    /// no box, so nothing about lengths and kinds; short, and one for all of
    /// them, so small files can share a call.
    pub fn light_prompt(&self, lang: &str) -> String {
        let target = page::language_name(lang);
        let g = &self.g;
        let fill = |s: &str| s.trim().replace("{target}", target);
        let mut s = format!(
            "You are {} in {target}. Each line `[n] text` is a passage of a document or a subtitle, in reading order. \
Answer ONLY with the same lines, `[n] {target} text`, one for EVERY n.

Rules:
- One passage in, one passage out; never merge, split or move text between lines, also when a sentence runs on.
- Write as {}; never word-by-word. Keep the full {}.
- Keep EXACTLY: {}. Decimal commas are allowed where {target} uses them.
- Markers <1>, <2> stand for links, code or tags: keep each once, at its place in the sentence. \
`<1>words</1>` is formatted text: translate the words, keep the pair around them. Keep Markdown \
signs (** * _ [ ]) around the matching words and every | of a table row.
- Names, references and code: unchanged. No line breaks, no notes. Use REQUIRED TERMINOLOGY when given.
- Translate also fragments; never refuse, ask or comment.
",
            fill(&g.vai),
            fill(&g.giong),
            fill(&g.giu_y),
            fill(&g.giu_nguyen)
        );
        if let Some(g) = self.style(lang).filter(|g| !g.quy_tac.trim().is_empty()) {
            s.push_str(&format!("\nHOUSE STYLE (nothing here about lengths or boxes applies):\n{}\n", g.quy_tac.trim()));
        }
        if !self.notes.is_empty() {
            s.push_str(&format!("\nNOTES from the reader (override the house style, never the line format or the numbers):\n{}\n", self.notes));
        }
        s
    }

    /// Prompt for a scanned page: the picture is read and translated at once.
    pub fn scan_prompt(&self, lang: &str, kinds: &str) -> String {
        let med = self.g.id == DEFAULT;
        let (book, keep, tone) = if med {
            ("một trang sách y khoa được scan".to_string(), "mọi số liệu, đơn vị, liều, tên thuốc, tên riêng, trích dẫn [1], ký hiệu", "thuật ngữ y khoa chuẩn")
        } else {
            (
                format!("một trang sách được scan (thể loại: {})", self.g.ten),
                "mọi số liệu, đơn vị, tên riêng, trích dẫn [1], ký hiệu",
                "đúng giọng và thuật ngữ của thể loại này",
            )
        };
        let mut s = format!(
            "Bạn nhận ảnh {book}. Đọc MỌI khối chữ trên trang và dịch sang ngôn ngữ \"{lang}\".\n\
Trả về đúng một JSON, không giải thích:\n\
{{\"blocks\":[{{\"bbox\":[x0,y0,x1,y1],\"kind\":\"paragraph\",\"align\":\"justify\",\"bold\":false,\"sans\":false,\"size\":10,\"lines\":3,\"src\":\"chữ gốc\",\"dich\":\"bản dịch\"}}]}}\n\
Quy tắc:\n\
- bbox: khung bao SÁT phần chữ của khối, tính bằng phần nghìn chiều rộng (x) và chiều cao (y) của ảnh, gốc ở góc trên bên trái (0-1000).\n\
- kind: một trong {kinds}.\n\
- align: left, right, center hoặc justify. bold: chữ đậm. sans: true nếu chữ không chân (kiểu Arial/Helvetica), false nếu có chân (kiểu Times). size: cỡ chữ ước tính bằng point (trang thật có kích thước ghi trong yêu cầu). lines: số dòng của khối trong ảnh.\n\
- Một đoạn văn là một khối; dòng cuối của đoạn thuộc đoạn đó. Không gộp hai cột, không gộp tiêu đề với đoạn văn. Mỗi ô bảng là một khối table_cell.\n\
- Chữ nằm trong ảnh chụp hoặc hình vẽ: chỉ đọc nhãn rõ ràng (kind figure_text). Không đọc vết bẩn, số trang lặp, chữ bị cắt.\n\
- Giữ nguyên {keep}.\n\
- Bản dịch tự nhiên, {tone}, dài gần bằng bản gốc."
        );
        // The medical prompt stays as it was.
        if let Some(g) = self.style(lang).filter(|g| !med && !g.quy_tac.trim().is_empty()) {
            s.push_str(&format!("\n\nCách viết:\n{}", g.quy_tac.trim()));
        }
        if !self.notes.is_empty() {
            s.push_str(&format!(
                "\n\nGhi chú của người đọc cho sách này (đứng trên cách viết, không đổi khuôn JSON hay số liệu):\n{}",
                self.notes
            ));
        }
        s
    }

    /// What a "write it shorter" message says must stay, and how to shorten.
    pub fn shorten_rule(&self, target: &str) -> String {
        if self.g.id == DEFAULT {
            format!(
                "same meaning, every number, unit, dose, drug name \
and citation marker ([2], [3, 4]) kept exactly — put back any the current text lost —, by tighter wording and only \
abbreviations standard in {target} medical writing (never abbreviate names or invent abbreviations)"
            )
        } else {
            let how = if self.g.viet_tat.unwrap_or(true) {
                format!("tighter wording and only abbreviations standard in {target} books of this kind (never abbreviate names or invent abbreviations)")
            } else {
                "tighter wording in the same voice (no abbreviations)".to_string()
            };
            format!(
                "same meaning, every number, unit, name and citation marker ([2], [3, 4]) kept exactly — put back any \
the current text lost —, by {how}"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(id: &str, notes: &str) -> Voice {
        Voice { g: builtin(id).unwrap(), notes: notes.into() }
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pdf2pdf-theloai-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Hashes of the prompts of version 3 (before genres). They may only
    /// change together with `PROMPT_VERSION`.
    #[test]
    fn medical_prompt_is_byte_identical_to_the_old_one() {
        let h = |s: String| blake3::hash(s.as_bytes()).to_hex()[..16].to_string();
        let v = voice(DEFAULT, "");
        assert_eq!(h(v.system_prompt("vi")), "434a8a96ec5e3a24");
        assert_eq!(h(v.system_prompt("fr")), "77fa0623e55935c8");
        let kinds = crate::scan::KINDS.join(", ");
        assert_eq!(h(v.scan_prompt("vi", &kinds)), "583134126e4058af");
        assert_eq!(h(v.scan_prompt("fr", &kinds)), "a12309140be4c416");
    }

    #[test]
    fn every_genre_is_complete_and_not_medical() {
        for (id, _) in FILES {
            let v = voice(id, "");
            let g = &v.g;
            for f in [&g.ten, &g.mo_ta, &g.vai, &g.loai_sach, &g.giong, &g.giu_y, &g.linh_vuc, &g.giu_nguyen, &g.quy_tac, &g.vi_du] {
                assert!(!f.trim().is_empty(), "{id}");
            }
            let p = v.system_prompt("vi");
            assert!(!p.contains("medical") && !p.contains("{target}") && !p.contains("bệnh"), "{id}");
            assert!(p.contains("HOUSE STYLE") && p.contains(EXAMPLES_HEAD) && p.len() < 16_000, "{id} {}", p.len());
            // Vietnamese rules do not go into a French book.
            assert!(!v.system_prompt("fr").contains("HOUSE STYLE"), "{id}");
            assert!(!v.scan_prompt("vi", "x").contains("y khoa"), "{id}");
        }
        assert!(!voice("van-hoc", "").system_prompt("vi").contains("standard abbreviations"));
    }

    #[test]
    fn notes_reach_every_prompt() {
        let v = voice("van-hoc", "Tom – Lan: cậu – tớ");
        assert!(v.system_prompt("vi").ends_with("Tom – Lan: cậu – tớ\n"));
        assert!(v.scan_prompt("vi", "x").contains("Tom – Lan"));
        assert!(voice(DEFAULT, "A").system_prompt("vi").contains("BOOK NOTES"));
    }

    #[test]
    fn own_genre_is_copied_edited_and_found() {
        let d = tmp("own");
        let (id, p) = create_in("Truyện kiếm hiệp – Đại Việt", "van-hoc", &d).unwrap();
        assert_eq!(id, "truyen-kiem-hiep-dai-viet");
        let (a, b) = (find_in(&id, &d).unwrap(), builtin("van-hoc").unwrap());
        assert_eq!((a.quy_tac.trim(), a.vi_du.trim(), &a.giong, a.viet_tat), (b.quy_tac.trim(), b.vi_du.trim(), &b.giong, b.viet_tat));
        assert_eq!(a.ten, "Truyện kiếm hiệp – Đại Việt");
        assert!(create_in("truyen kiem hiep dai viet", "luat", &d).is_err());
        // Copying the medical one works too.
        let (m, _) = create_in("Nha khoa", DEFAULT, &d).unwrap();
        assert_eq!(find_in(&m, &d).unwrap().giu_nguyen, medical().giu_nguyen);
        // A short file: the rest comes from the general genre.
        std::fs::write(&p, "ten = \"Kiếm hiệp\"\nquy_tac = \"1. Cổ trang.\"\n").unwrap();
        let g = find_in(&id, &d).unwrap();
        assert!(g.quy_tac.contains("Cổ trang") && g.vai == builtin(GENERAL).unwrap().vai);
        // A mistake is reported with its line, and stays in the list.
        std::fs::write(&p, "ten = \"X\"\nquy_tacc = \"1\"\n").unwrap();
        let e = format!("{:#}", find_in(&id, &d).unwrap_err());
        assert!(e.contains("quy_tacc") && e.contains("line 2"), "{e}");
        assert!(list_in(&d).iter().any(|g| g.0 == id && g.2.contains("VIẾT SAI")));
        assert!(find_in("khong-co", &d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn translations_of_genres_do_not_mix() {
        let b = Path::new("kho");
        assert_eq!(dir_in(b, DEFAULT), b);
        assert_ne!(dir_in(b, "luat"), dir_in(b, "van-hoc"));
        assert_eq!(glossary_dir("luat"), Path::new("glossary").join("luat"));
    }
}
