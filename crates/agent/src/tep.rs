//! Files other than PDF: text, Markdown, subtitles (SRT, VTT). A file is cut
//! into raw pieces (kept byte for byte: timestamps, code, table rules, blank
//! lines) and passages for the AI; links, inline code and tags inside a
//! passage go out as short markers `<1>` and come back from here. Joining
//! without translations gives the original file again, byte for byte.

use crate::word::{Kind, Word};
use anyhow::{bail, Result};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    Pdf,
    Text,
    Md,
    Srt,
    Vtt,
    Docx,
    Pptx,
    Epub,
    Html,
}

/// For messages to the user.
pub const NAMES: &str = "PDF, DOCX, PPTX, EPUB, HTML, SRT, VTT, TXT, MD";
/// Characters a subtitle line holds on screen.
const SUB_LINE: usize = 42;
/// A longer paragraph is sent in several parts, cut between sentences.
const MAX_PART: usize = 2000;
/// Passages per "page" of the saved work (keys are `<page>.<n>`).
pub const PER_PAGE: usize = 50;

impl Fmt {
    pub fn of(p: &Path) -> Option<Fmt> {
        Some(match p.extension()?.to_string_lossy().to_lowercase().as_str() {
            "pdf" => Fmt::Pdf,
            "txt" | "text" => Fmt::Text,
            "md" | "markdown" => Fmt::Md,
            "srt" => Fmt::Srt,
            "docx" => Fmt::Docx,
            "pptx" => Fmt::Pptx,
            "epub" => Fmt::Epub,
            "html" | "htm" | "xhtml" => Fmt::Html,
            "vtt" => Fmt::Vtt,
            _ => return None,
        })
    }
    pub fn is_sub(self) -> bool {
        matches!(self, Fmt::Srt | Fmt::Vtt)
    }
}

/// File groups of the book list: hotkey and label (`group` gives the key of a file).
pub const GROUPS: [(char, &str); 8] = [('p', "PDF"), ('v', "Word"), ('l', "Slide"), ('e', "EPUB"), ('i', "HTML"), ('m', "MD"), ('t', "TXT"), ('s', "Phụ đề")];

pub fn group(p: &Path) -> Option<char> {
    Fmt::of(p).map(|f| match f {
        Fmt::Pdf => 'p',
        Fmt::Docx => 'v',
        Fmt::Pptx => 'l',
        Fmt::Epub => 'e',
        Fmt::Html => 'i',
        Fmt::Md => 'm',
        Fmt::Text => 't',
        Fmt::Srt | Fmt::Vtt => 's',
    })
}

/// A file the program can translate (when the user names it).
pub fn supported(p: &Path) -> bool {
    // "~$x.docx" = Word's own mark of an open file.
    p.is_file() && Fmt::of(p).is_some() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("~$"))
}

/// Taken by itself from a source folder. Text, Markdown and web pages are not: notes and
/// read-me files lie next to books.
pub fn auto_picked(p: &Path) -> bool {
    supported(p) && Fmt::of(p).is_some_and(|f| matches!(f, Fmt::Pdf | Fmt::Docx | Fmt::Pptx | Fmt::Epub) || f.is_sub())
}

/// `X.vi.srt` → `X.vi.DO-DANG.srt`.
pub fn unfinished_name(file: &str) -> String {
    match file.rsplit_once('.') {
        Some((a, b)) => format!("{a}.DO-DANG.{b}"),
        None => format!("{file}.DO-DANG"),
    }
}

// ---------- characters of the file ----------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Old Western Windows files: written back as UTF-8 (they cannot hold Vietnamese).
    Cp1252,
}

const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜',
    '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn decode(b: &[u8]) -> Result<(String, Enc)> {
    if let Some(r) = b.strip_prefix(b"\xEF\xBB\xBF") {
        if let Ok(s) = std::str::from_utf8(r) {
            return Ok((s.to_string(), Enc::Utf8Bom));
        }
    }
    let wide = |r: &[u8], f: fn([u8; 2]) -> u16| -> Result<String> {
        let v: Vec<u16> = r.chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
        match String::from_utf16(&v) {
            Ok(s) if r.len() % 2 == 0 => Ok(s),
            _ => bail!("file chữ UTF-16 bị hỏng"),
        }
    };
    if let Some(r) = b.strip_prefix(b"\xFF\xFE") {
        return Ok((wide(r, u16::from_le_bytes)?, Enc::Utf16Le));
    }
    if let Some(r) = b.strip_prefix(b"\xFE\xFF") {
        return Ok((wide(r, u16::from_be_bytes)?, Enc::Utf16Be));
    }
    if b.contains(&0) {
        bail!("đây không phải file chữ");
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return Ok((s.to_string(), Enc::Utf8));
    }
    // Western text has few accented letters; more = another alphabet's code page.
    if b.iter().filter(|c| **c >= 0x80).count() * 4 > b.len() {
        bail!("không nhận ra bảng mã của file — mở bằng Notepad, Lưu thành… với mã UTF-8 rồi thử lại");
    }
    let s = b.iter().map(|&c| if (0x80..0xA0).contains(&c) { CP1252_HIGH[c as usize - 0x80] } else { c as char }).collect();
    Ok((s, Enc::Cp1252))
}

fn encode(s: &str, e: Enc) -> Vec<u8> {
    let wide = |bom: [u8; 2], f: fn(u16) -> [u8; 2]| bom.into_iter().chain(s.encode_utf16().flat_map(f)).collect::<Vec<u8>>();
    match e {
        Enc::Utf8 => s.as_bytes().to_vec(),
        Enc::Utf8Bom | Enc::Cp1252 => [b"\xEF\xBB\xBF", s.as_bytes()].concat(),
        Enc::Utf16Le => wide([0xFF, 0xFE], u16::to_le_bytes),
        Enc::Utf16Be => wide([0xFE, 0xFF], u16::to_be_bytes),
    }
}

// ---------- the cut file ----------

/// One passage: what goes to the AI and what stays around it.
#[derive(Debug, Clone)]
struct Part {
    pre: String,
    text: String,
    marks: Vec<String>,
    post: String,
    how: How,
}

#[derive(Debug, Clone, PartialEq)]
enum How {
    Line,
    /// Hard-wrapped text: wrapped again at this width.
    Wrap(usize),
    Sub,
    /// A table row: the cells as they stand (with their padding).
    Row(Vec<String>),
}

#[derive(Debug, Clone)]
struct Block {
    orig: String,
    parts: Vec<Part>,
}

#[derive(Debug, Clone)]
enum Piece {
    Raw(String),
    Block(Block),
}

pub struct Doc {
    fmt: Fmt,
    enc: Enc,
    eol: &'static str,
    pieces: Vec<Piece>,
    word: Option<Word>,
    /// Language of the translation (Word's spelling check).
    pub lang: String,
}

/// A passage as the pipeline sees it.
pub struct Passage {
    pub text: String,
    pub kind: &'static str,
}

impl Doc {
    pub fn parse(bytes: &[u8], fmt: Fmt) -> Result<Doc> {
        let zipped = match fmt {
            Fmt::Docx => Some(Kind::Docx),
            Fmt::Pptx => Some(Kind::Pptx),
            Fmt::Epub => Some(Kind::Epub),
            _ => None,
        };
        let (word, enc) = match zipped {
            Some(k) => (Some(Word::open(bytes, k)?), Enc::Utf8),
            None if fmt == Fmt::Html => {
                let (s, enc) = decode(bytes)?;
                (Some(Word::page(&s)), enc)
            }
            None => (None, Enc::Utf8),
        };
        if word.is_some() {
            return Ok(Doc { fmt, enc, eol: "\n", pieces: Vec::new(), word, lang: String::new() });
        }
        let (s, enc) = decode(bytes)?;
        let eol = if s.contains("\r\n") { "\r\n" } else { "\n" };
        let lines: Vec<&str> = s.split_inclusive('\n').collect();
        let mut c = Cutter { fmt, eol, out: Vec::new() };
        match fmt {
            Fmt::Srt | Fmt::Vtt => c.subs(&lines),
            Fmt::Md => c.markdown(&lines),
            _ => c.text(&lines),
        }
        Ok(Doc { fmt, enc, eol, pieces: c.out, word: None, lang: String::new() })
    }

    fn parts(&self) -> impl Iterator<Item = &Part> {
        self.pieces
            .iter()
            .flat_map(|p| match p {
                Piece::Block(b) => b.parts.as_slice(),
                Piece::Raw(_) => &[],
            })
            .filter(|p| has_words(&p.text))
    }

    /// Every passage for the AI, in order.
    pub fn passages(&self) -> Vec<Passage> {
        if let Some(w) = &self.word {
            return w.passages().into_iter().map(|text| Passage { text, kind: "text" }).collect();
        }
        self.parts()
            .map(|p| Passage {
                text: p.text.clone(),
                kind: match p.how {
                    How::Sub => "sub",
                    How::Row(_) => "row",
                    _ => "text",
                },
            })
            .collect()
    }

    /// The whole translated file.
    pub fn write(mut self, original: &[u8], tr: &dyn Fn(usize, &str) -> Option<String>, bilingual: bool) -> Result<Vec<u8>> {
        match self.word.take() {
            Some(w) => Ok(match w.join(tr, bilingual, &self.lang)? {
                Some(b) if self.fmt == Fmt::Html => {
                    let mut s = String::from_utf8(b)?;
                    // Written as UTF-8 from now on: the page must not say otherwise.
                    if self.enc == Enc::Cp1252 {
                        for old in ["windows-1252", "iso-8859-1", "Windows-1252", "ISO-8859-1", "us-ascii"] {
                            s = s.replacen(&format!("charset={old}"), "charset=utf-8", 1).replacen(&format!("charset=\"{old}\""), "charset=\"utf-8\"", 1);
                        }
                    }
                    encode(&s, self.enc)
                }
                Some(b) => b,
                None => original.to_vec(),
            }),
            None => Ok(self.join(tr, bilingual)),
        }
    }

    /// The file again, with `tr(i, text)` = translation of passage `i`
    /// (`None`: it stays as it was). `bilingual`: subtitles keep the original
    /// lines under the translation. Word files are written by `Word::join`.
    pub fn join(&self, tr: &dyn Fn(usize, &str) -> Option<String>, bilingual: bool) -> Vec<u8> {
        let mut out = String::new();
        let mut i = 0;
        for p in &self.pieces {
            let b = match p {
                Piece::Raw(s) => {
                    out.push_str(s);
                    continue;
                }
                Piece::Block(b) => b,
            };
            let ts: Vec<Option<String>> = b
                .parts
                .iter()
                .map(|p| {
                    has_words(&p.text).then(|| {
                        i += 1;
                        tr(i - 1, &p.text)
                    })?
                })
                .collect();
            if ts.iter().all(Option::is_none) {
                out.push_str(&b.orig);
                continue;
            }
            for (p, t) in b.parts.iter().zip(&ts) {
                out.push_str(&p.pre);
                out.push_str(&self.put(p, t.as_deref()));
                out.push_str(&p.post);
            }
            if bilingual && self.fmt.is_sub() {
                out.push_str(self.eol);
                out.push_str(&b.orig);
            }
        }
        encode(&out, self.enc)
    }

    fn put(&self, p: &Part, t: Option<&str>) -> String {
        let one = t.unwrap_or(&p.text).split_whitespace().collect::<Vec<_>>().join(" ");
        let laid = match &p.how {
            How::Line => one,
            How::Wrap(w) => wrap(&one, *w, self.eol),
            How::Sub => wrap_sub(&one, self.eol),
            How::Row(cells) => {
                let mut new = split_cells(&one);
                if new.len() != cells.len() {
                    new = split_cells(&p.text);
                }
                let v: Vec<String> = cells
                    .iter()
                    .zip(new)
                    .map(|(old, n)| {
                        let (a, b) = (old.len() - old.trim_start().len(), old.trim_end().len());
                        if old.trim().is_empty() { old.clone() } else { format!("{}{}{}", &old[..a], n.trim(), &old[b..]) }
                    })
                    .collect();
                v.join("|")
            }
        };
        unmask(&laid, &p.text, &p.marks)
    }
}

/// Anything to translate: a letter outside the markers.
fn has_words(t: &str) -> bool {
    strip_marks(t).chars().any(char::is_alphabetic)
}

/// `<12>` at the start of `s`: (its number, its length).
fn mark_at(s: &str) -> Option<(usize, usize)> {
    let r = s.strip_prefix('<')?;
    let n = r.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && n < 5 && r[n..].starts_with('>')).then(|| (r[..n].parse().unwrap_or(0), n + 2))
}

/// Calls `f` for each marker and each other character.
fn each_mark(s: &str, mut f: impl FnMut(Result<usize, char>, &str)) {
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        let (what, n) = match mark_at(&s[i..]) {
            Some((k, n)) => (Ok(k), n),
            None => (Err(c), c.len_utf8()),
        };
        f(what, &s[i..i + n]);
        i += n;
    }
}

fn strip_marks(s: &str) -> String {
    let mut o = String::new();
    each_mark(s, |m, t| if m.is_err() { o.push_str(t) });
    o
}

fn marks_of(s: &str) -> Vec<usize> {
    let mut v = Vec::new();
    each_mark(s, |m, _| v.extend(m.ok()));
    v.sort_unstable();
    v
}

/// Closing markers `</2>`, each after its own `<2>`.
fn closed(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s.match_indices("</").filter_map(|(i, _)| {
        let n = s[i + 2..].find('>').map(|e| &s[i + 2..i + 2 + e])?;
        (n.bytes().all(|c| c.is_ascii_digit()) && s[..i].contains(&format!("<{n}>"))).then_some(n)
    }).collect();
    v.sort_unstable();
    v
}

/// An answer that lost or made up a marker, or a table row with another
/// number of cells: asked once more.
pub fn broken(kind: &str, src: &str, t: &str) -> Option<&'static str> {
    if marks_of(src) != marks_of(t) || closed(src) != closed(t) {
        Some("sai_dau")
    } else if kind == "row" && split_cells(src).len() != split_cells(t).len() {
        Some("sai_o_bang")
    } else {
        None
    }
}

/// Markers back to what they stand for. One the AI lost is put at the end: a
/// link or a code word is never dropped.
fn unmask(t: &str, src: &str, marks: &[String]) -> String {
    let mut left = marks_of(src);
    let mut o = String::new();
    each_mark(t, |m, s| match m {
        Ok(k) if k >= 1 && k <= marks.len() => {
            if let Some(i) = left.iter().position(|x| *x == k) {
                left.remove(i);
                o.push_str(&marks[k - 1]);
            }
        }
        _ => o.push_str(s),
    });
    for k in left {
        if let Some(m) = marks.get(k.wrapping_sub(1)) {
            if !m.starts_with(['<', '{']) {
                o.push(' ');
            }
            o.push_str(m);
        }
    }
    o
}

fn width(s: &str) -> usize {
    strip_marks(s).chars().count()
}

fn wrap(t: &str, w: usize, eol: &str) -> String {
    let (mut o, mut n) = (String::new(), 0);
    for word in t.split(' ') {
        let k = width(word);
        if n > 0 && n + 1 + k > w {
            o.push_str(eol);
            n = 0;
        } else if n > 0 {
            o.push(' ');
            n += 1;
        }
        o.push_str(word);
        n += k;
    }
    o
}

/// Subtitle text on as few lines as fit, of about the same length, broken
/// after a comma when one is near the middle.
fn wrap_sub(t: &str, eol: &str) -> String {
    let words: Vec<&str> = t.split(' ').collect();
    let all = width(t);
    let n = all.div_ceil(SUB_LINE);
    if n < 2 || words.len() < n {
        return t.to_string();
    }
    let goal = all / n;
    let (mut best, mut cut, mut len) = (usize::MAX, 1, 0);
    for (i, w) in words.iter().enumerate().take(words.len() - 1) {
        len += width(w) + (i > 0) as usize;
        let comma = strip_marks(w).ends_with([',', '.', ';', ':', '?', '!', '…']);
        let cost = len.abs_diff(goal) * 2 + if len > SUB_LINE { 40 } else { 0 } + if comma { 0 } else { 9 };
        if cost < best {
            (best, cut) = (cost, i + 1);
        }
    }
    format!("{}{eol}{}", words[..cut].join(" "), wrap_sub(&words[cut..].join(" "), eol))
}

// ---------- markers ----------

/// Length of a tag at the start of `s` (`<i>`, `</b>`, `<v Bob>`, `<br/>`,
/// `<a href="…">`, `<https://…>`, `<00:01.000>`, `<3>`); "p < 0.05" is not one.
fn tag_len(s: &str, vtt: bool) -> Option<usize> {
    let end = s.find('>')?;
    let r = &s[1..end];
    if r.contains(['<', '\n']) || r.is_empty() {
        return None;
    }
    if r.starts_with("!--") {
        return s.find("-->").map(|e| e + 3);
    }
    let name = r.strip_prefix('/').unwrap_or(r);
    let ok = if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.')
    } else if name.starts_with("http") || name.starts_with("mailto:") {
        !name.contains(' ')
    } else if name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        let k = name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(name.len());
        let rest = &name[k..];
        rest.is_empty() || rest == "/" || rest == " /" || rest.contains('=') || (vtt && rest.starts_with([' ', '.']))
    } else {
        false
    };
    ok.then_some(end + 1)
}

fn url_len(s: &str) -> Option<usize> {
    if !["http://", "https://", "ftp://", "www."].iter().any(|p| s.starts_with(p)) {
        return None;
    }
    let u = &s[..s.find(|c: char| c.is_whitespace() || "<>\"|`”’]".contains(c)).unwrap_or(s.len())];
    // A closing bracket belongs to the address only when it opened there.
    let mut n = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_']).len();
    while u[..n].ends_with(')') && u[..n].matches(')').count() > u[..n].matches('(').count() {
        n = u[..n - 1].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_']).len();
    }
    (n > 6).then_some(n)
}

/// `(…)` or `[…]` at the start of `s`, with the pairs inside it.
fn bracket_len(s: &str) -> Option<usize> {
    let open = s.chars().next()?;
    let close = if open == '(' { ')' } else { ']' };
    let (mut d, mut esc) = (0, false);
    for (i, c) in s.char_indices() {
        if esc {
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == open {
            d += 1;
        } else if c == close {
            d -= 1;
            if d == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// What the AI must not see or change at the start of `s` (`prev` = the
/// character before it).
fn keep_len(s: &str, prev: Option<char>, fmt: Fmt) -> Option<usize> {
    let c = s.chars().next()?;
    if c == '<' {
        return tag_len(s, fmt == Fmt::Vtt).or_else(|| mark_at(s).map(|m| m.1));
    }
    if fmt.is_sub() && s.starts_with("{\\") {
        return s.find('}').map(|e| e + 1);
    }
    if fmt == Fmt::Md {
        match c {
            '`' => {
                let n = s.bytes().take_while(|b| *b == b'`').count();
                let mut i = n;
                while let Some(j) = s[i..].find('`').map(|j| j + i) {
                    let m = s[j..].bytes().take_while(|b| *b == b'`').count();
                    if m == n {
                        return Some(j + m);
                    }
                    i = j + m;
                }
            }
            '!' if s.starts_with("![") => {
                let a = 1 + bracket_len(&s[1..])?;
                return Some(a + s[a..].starts_with(['(', '[']).then(|| bracket_len(&s[a..])).flatten().unwrap_or(0));
            }
            '(' | '[' if prev == Some(']') => return bracket_len(s),
            '[' if s.starts_with("[^") => return bracket_len(s),
            '$' => {
                let two = if s.starts_with("$$") { 2 } else { 1 };
                let body = &s[two..];
                let e = body.find(if two == 2 { "$$" } else { "$" })?;
                let after = body[e + two..].chars().next();
                let fine = two == 2 || !(body.starts_with(' ') || body[..e].ends_with(' ') || after.is_some_and(|c| c.is_ascii_digit()));
                if e > 0 && fine {
                    return Some(two + e + two);
                }
            }
            _ => {}
        }
    }
    if prev.is_none_or(|p| !p.is_alphanumeric()) {
        return url_len(s);
    }
    None
}

fn mask(s: &str, fmt: Fmt) -> (String, Vec<String>) {
    let (mut o, mut marks) = (String::new(), Vec::<String>::new());
    let mut prev = None;
    let mut i = 0;
    let mut joined = false; // the text ends with the last marker
    while let Some(c) = s[i..].chars().next() {
        if fmt == Fmt::Md && c == '\\' {
            let n = 1 + s[i + 1..].chars().next().map_or(0, char::len_utf8);
            o.push_str(&s[i..i + n]);
            (i, prev, joined) = (i + n, None, false);
            continue;
        }
        if let Some(n) = keep_len(&s[i..], prev, fmt) {
            let what = &s[i..i + n];
            if joined {
                marks.last_mut().unwrap().push_str(what);
            } else {
                marks.push(what.to_string());
                o.push_str(&format!("<{}>", marks.len()));
            }
            (i, prev, joined) = (i + n, what.chars().last(), true);
            continue;
        }
        o.push(c);
        (i, prev, joined) = (i + c.len_utf8(), Some(c), false);
    }
    (o, marks)
}

/// Word timings of karaoke captions: they cannot follow a translation.
fn drop_word_times(s: &str) -> String {
    let timed = s.match_indices('<').any(|(i, _)| s[i + 1..].starts_with(|c: char| c.is_ascii_digit()) && tag_len(&s[i..], true).is_some_and(|n| s[i..i + n].contains(':')));
    if !timed {
        return s.to_string();
    }
    let mut o = String::new();
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        if c == '<' {
            if let Some(n) = tag_len(&s[i..], true) {
                let t = &s[i..i + n];
                if t[1..].starts_with(|c: char| c.is_ascii_digit()) || t.starts_with("<c") || t == "</c>" {
                    i += n;
                    continue;
                }
            }
        }
        o.push(c);
        i += c.len_utf8();
    }
    o
}

// ---------- cutting ----------

struct Cutter {
    fmt: Fmt,
    eol: &'static str,
    out: Vec<Piece>,
}

/// A line without its line end, and the line end.
fn body(l: &str) -> (&str, &str) {
    let t = l.trim_end_matches(['\r', '\n']);
    (t, &l[t.len()..])
}

/// List marker with the space around it: "  - ", "3. ", "a) ", "- [x] ", "[^1]: ".
fn marker_len(l: &str, md: bool) -> usize {
    let ind = l.len() - l.trim_start().len();
    let r = &l[ind..];
    let first = r.chars().next().unwrap_or(' ');
    let mut n = if "-*+•–—◦▪·●○".contains(first) && first != ' ' {
        first.len_utf8()
    } else {
        let d = r.bytes().take_while(u8::is_ascii_digit).count();
        let d = if d == 0 && first.is_ascii_alphabetic() && !md { 1 } else { d };
        let close = r[d..].starts_with(')') || (r[d..].starts_with('.') && !first.is_ascii_alphabetic());
        if (1..=3).contains(&d) && close {
            d + 1
        } else if md && r.starts_with("[^") {
            r.find("]:").map_or(0, |e| e + 2)
        } else {
            0
        }
    };
    let gap = r[n..].len() - r[n..].trim_start().len();
    if n == 0 || gap == 0 {
        return ind;
    }
    n += gap;
    if md && ["[ ] ", "[x] ", "[X] "].iter().any(|b| r[n..].starts_with(b)) {
        n += 4;
    }
    ind + n
}

/// Lines of one paragraph broken only to fit a width (then its text is one
/// passage), not lines of their own (verses, addresses, one sentence a line).
fn hard_wrapped(ls: &[&str]) -> bool {
    let len: Vec<usize> = ls.iter().map(|l| l.chars().count()).collect();
    let max = len.iter().copied().max().unwrap_or(0);
    let first = &ls[..ls.len() - 1];
    let ends = first.iter().filter(|l| l.trim_end().ends_with(['.', '!', '?', ':', ';'])).count();
    (45..=120).contains(&max) && len[..first.len()].iter().all(|n| *n * 10 >= max * 6) && ends * 2 <= first.len()
}

impl Cutter {
    fn raw(&mut self, s: &str) {
        if let Some(Piece::Raw(r)) = self.out.last_mut() {
            r.push_str(s);
        } else if !s.is_empty() {
            self.out.push(Piece::Raw(s.to_string()));
        }
    }

    fn block(&mut self, orig: &str, parts: Vec<Part>) {
        if parts.iter().any(|p| has_words(&p.text)) {
            self.out.push(Piece::Block(Block { orig: orig.to_string(), parts }));
        } else {
            self.raw(orig);
        }
    }

    /// A passage of one or more lines (joined) with its raw start `pre`; a
    /// very long one is cut between sentences.
    fn passage(&mut self, orig: &str, pre: &str, text: &str, post: &str, how: How) {
        let (t, marks) = mask(text, self.fmt);
        let mut cuts = Vec::new();
        let (mut from, mut good) = (0, 0);
        for (i, _) in t.match_indices(". ") {
            let head = &t[from..i + 1];
            // Not inside bold, a link or a quoted name.
            if head.matches("**").count() % 2 == 0 && head.matches('[').count() == head.matches(']').count() {
                if i + 1 - from > MAX_PART && good > from {
                    cuts.push(good);
                    from = good;
                }
                good = i + 2;
            }
        }
        if t.len() - from > MAX_PART && good > from && good < t.len() {
            cuts.push(good);
        }
        cuts.push(t.len());
        let sep = if matches!(how, How::Wrap(_)) { self.eol } else { " " };
        let (mut parts, mut a) = (Vec::new(), 0);
        for (k, b) in cuts.iter().copied().enumerate() {
            parts.push(Part {
                pre: if k == 0 { pre.to_string() } else { sep.to_string() },
                text: t[a..b].trim().to_string(),
                marks: marks.clone(),
                post: if b == t.len() { post.to_string() } else { String::new() },
                how: how.clone(),
            });
            a = b;
        }
        self.block(orig, parts);
    }

    /// Lines of running text without a blank line between them.
    fn paragraph(&mut self, ls: &[&str]) {
        let md = self.fmt == Fmt::Md;
        let mut i = 0;
        while i < ls.len() {
            let (l, end) = body(ls[i]);
            let n = marker_len(l, md);
            // The paragraph goes on while the lines carry no marker of their own.
            let mut j = i + 1;
            let hard = |l: &str| md && (body(l).0.ends_with("  ") || body(l).0.ends_with('\\'));
            while j < ls.len() && !hard(ls[j - 1]) {
                let b = body(ls[j]).0;
                if marker_len(b, md) != b.len() - b.trim_start().len() {
                    break;
                }
                j += 1;
            }
            let bodies: Vec<&str> = ls[i..j].iter().map(|l| body(l).0).collect();
            let ind = |l: &str| l.len() - l.trim_start().len();
            // In plain text the lines must also start at the same place.
            let even = md || bodies[1..].iter().all(|b| ind(b) == ind(bodies[1]));
            if j > i + 1 && even && hard_wrapped(&bodies) {
                let last = body(ls[j - 1]);
                let text = std::iter::once(&l[n..]).chain(bodies[1..].iter().copied()).map(str::trim).collect::<Vec<_>>().join(" ");
                let trail = &last.0[last.0.trim_end().len()..];
                let w = bodies.iter().map(|b| b.trim_end().chars().count()).max().unwrap_or(80);
                let orig: String = ls[i..j].concat();
                let orig = &orig[..orig.len() - last.1.len() - trail.len()];
                let plain = ind(l) == 0 && n == 0 && bodies[1..].iter().all(|b| ind(b) == 0);
                self.passage(orig, &l[..n], &text, "", if md || !plain { How::Line } else { How::Wrap(w) });
                self.raw(trail);
                self.raw(last.1);
                i = j;
                continue;
            }
            let hard_end = if md && l.ends_with('\\') { "\\" } else { "" };
            let t = l[n..l.len() - hard_end.len()].trim_end();
            self.raw_or_line(&l[..n], t, &l[n + t.len()..]);
            self.raw(end);
            i += 1;
        }
    }

    fn raw_or_line(&mut self, pre: &str, t: &str, post: &str) {
        self.raw(pre);
        self.passage(t, "", t, "", How::Line);
        self.raw(post);
    }

    fn text(&mut self, ls: &[&str]) {
        for g in ls.chunk_by(|a, b| a.trim().is_empty() == b.trim().is_empty()) {
            if g[0].trim().is_empty() {
                self.raw(&g.concat());
            } else {
                self.paragraph(g);
            }
        }
    }

    // ----- subtitles -----

    fn subs(&mut self, ls: &[&str]) {
        let vtt = self.fmt == Fmt::Vtt;
        let timing = |i: usize| ls.get(i).is_some_and(|l| l.contains("-->"));
        let mut in_cue = false;
        let mut i = 0;
        while i < ls.len() {
            let l = ls[i];
            if l.trim().is_empty() {
                in_cue &= !vtt;
                self.raw(l);
                i += 1;
                continue;
            }
            let number = !vtt && l.trim().trim_start_matches('\u{feff}').bytes().all(|b| b.is_ascii_digit()) && timing(i + 1);
            if timing(i) || number || !in_cue {
                in_cue |= timing(i);
                self.raw(l);
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < ls.len() && !ls[j].trim().is_empty() && !timing(j) && !(timing(j + 1) && ls[j].trim().bytes().all(|b| b.is_ascii_digit())) {
                j += 1;
            }
            self.cue(&ls[i..j]);
            i = j;
        }
    }

    /// The text of one cue; each speaker of a dialogue ("- …") is a passage.
    fn cue(&mut self, ls: &[&str]) {
        let dash = |l: &str| l.trim_start().starts_with(['-', '–', '—']);
        let talk = ls.len() > 1 && ls[1..].iter().any(|l| dash(l));
        let mut parts: Vec<Part> = Vec::new();
        for g in ls.chunk_by(|_, b| !(talk && dash(b))) {
            let one = g.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
            let one = drop_word_times(&one);
            let (mut t, marks) = mask(&one, self.fmt);
            let mut pre = if parts.is_empty() { String::new() } else { self.eol.to_string() };
            let mut post = String::new();
            // Tags and dashes around the words stay here.
            loop {
                let r = t.trim_start().to_string();
                if let Some((k, n)) = mark_at(&r).filter(|(k, _)| *k <= marks.len()) {
                    pre.push_str(&marks[k - 1]);
                    t = r[n..].to_string();
                } else if let Some(x) = r.strip_prefix(['-', '–', '—']).filter(|x| !x.starts_with(['-', '–', '—'])) {
                    let x2 = x.trim_start();
                    pre.push_str(&r[..r.len() - x2.len()]);
                    t = x2.to_string();
                } else {
                    t = r;
                    break;
                }
            }
            while t.trim_end().ends_with('>') {
                let r = t.trim_end();
                let Some(a) = r.rfind('<') else { break };
                let Some((k, _)) = mark_at(&r[a..]).filter(|(k, _)| *k <= marks.len()) else { break };
                post.insert_str(0, &marks[k - 1]);
                t = r[..a].to_string();
            }
            parts.push(Part { pre, text: t.trim().to_string(), marks, post, how: How::Sub });
        }
        let orig = ls.concat();
        let kept = body(ls[ls.len() - 1]).1;
        self.block(&orig[..orig.len() - kept.len()], parts);
        self.raw(kept);
    }

    // ----- Markdown -----

    fn markdown(&mut self, ls: &[&str]) {
        let mut i = 0;
        // Front matter.
        if ls.first().is_some_and(|l| l.trim_end() == "---") {
            if let Some(e) = ls.iter().skip(1).position(|l| matches!(l.trim_end(), "---" | "...")) {
                self.raw(&ls[..e + 2].concat());
                i = e + 2;
            }
        }
        // Inside a list, four spaces are its text, not code.
        let mut list = false;
        while i < ls.len() {
            let l = body(ls[i]).0;
            let t = l.trim_start();
            if t.is_empty() {
                self.raw(ls[i]);
                i += 1;
                continue;
            }
            let quote = quote_len(l);
            let q = l[quote..].trim_start();
            if let Some(end) = raw_until(q) {
                // Fenced code, formulas, comments, scripts: up to the closing line.
                let mut j = i + 1;
                let one_line = !matches!(end, End::Fence(..)) && end.closes(&q[2.min(q.len())..]);
                if !one_line {
                    while j < ls.len() && !end.closes(body(ls[j]).0[quote_len(ls[j]).min(body(ls[j]).0.len())..].trim_start()) {
                        j += 1;
                    }
                    j = (j + 1).min(ls.len());
                }
                self.raw(&ls[i..j].concat());
                i = j;
                continue;
            }
            let ind = l.len() - t.len();
            let marked = marker_len(l, true) > ind;
            let code = (l.starts_with("    ") || l.starts_with('\t')) && !list;
            list = marked || (list && ind > 0);
            // Link definitions.
            if code || (t.starts_with('[') && !t.starts_with("[^") && t.contains("]:")) {
                self.raw(ls[i]);
                i += 1;
                continue;
            }
            // Tables: the rule under the first row tells.
            if l.contains('|') && ls.get(i + 1).is_some_and(|r| is_rule(body(r).0)) {
                while i < ls.len() && ls[i].contains('|') && !ls[i].trim().is_empty() {
                    let (l, end) = body(ls[i]);
                    if is_rule(l) {
                        self.raw(l);
                    } else {
                        self.row(l);
                    }
                    self.raw(end);
                    i += 1;
                }
                continue;
            }
            let hashes = q.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&hashes) && q[hashes..].starts_with([' ', '\t']) {
                let pre = l.len() - q[hashes..].trim_start().len();
                let head = l[pre..].trim_end();
                let head = match head.trim_end_matches('#') {
                    h if h.ends_with(' ') => h.trim_end(),
                    _ => head,
                };
                self.raw_or_line(&l[..pre], head, &l[pre + head.len()..]);
                self.raw(body(ls[i]).1);
                i += 1;
                continue;
            }
            // Running text: up to a blank line or a line with a role of its own.
            let mut j = i + 1;
            while j < ls.len() {
                let n = body(ls[j]).0;
                let u = n[quote_len(n)..].trim_start();
                if u.is_empty() || quote_len(n) != quote || raw_until(u).is_some() || u.starts_with('#') || (!u.contains(char::is_alphanumeric)) || is_table_start(ls, j) {
                    break;
                }
                j += 1;
            }
            if quote > 0 {
                for l in &ls[i..j] {
                    let (b, end) = body(l);
                    let k = quote + marker_len(&b[quote..], true);
                    let hard = if b.ends_with('\\') { 1 } else { 0 };
                    let t = b[k..b.len() - hard].trim_end();
                    self.raw_or_line(&b[..k], t, &b[k + t.len()..]);
                    self.raw(end);
                }
            } else {
                self.paragraph(&ls[i..j]);
            }
            i = j;
        }
    }

    fn row(&mut self, l: &str) {
        let cells = split_cells(l);
        let (mut t, mut marks) = (Vec::new(), Vec::new());
        for c in &cells {
            let (m, k) = mask(c.trim(), self.fmt);
            // Marker numbers run on through the row.
            let mut s = String::new();
            each_mark(&m, |x, y| match x {
                Ok(n) => s.push_str(&format!("<{}>", n + marks.len())),
                Err(_) => s.push_str(y),
            });
            marks.extend(k);
            t.push(s);
        }
        let part = Part { pre: String::new(), text: t.join("|"), marks, post: String::new(), how: How::Row(cells) };
        self.block(l, vec![part]);
    }
}

fn is_table_start(ls: &[&str], i: usize) -> bool {
    ls[i].contains('|') && ls.get(i + 1).is_some_and(|r| is_rule(body(r).0))
}

/// `|---|:--:|`
fn is_rule(l: &str) -> bool {
    l.contains('-') && l.contains('|') && l.chars().all(|c| "|-: \t".contains(c))
}

/// Cells of a table row, split at each `|` that is not escaped or in code.
fn split_cells(l: &str) -> Vec<String> {
    let (mut v, mut cur) = (Vec::new(), String::new());
    let (mut esc, mut code) = (false, false);
    for c in l.chars() {
        if c == '|' && !esc && !code {
            v.push(std::mem::take(&mut cur));
            continue;
        }
        if c == '`' && !esc && l.matches('`').count() % 2 == 0 {
            code = !code;
        }
        esc = c == '\\' && !esc;
        cur.push(c);
    }
    v.push(cur);
    v
}

/// "> > " at the start of a line.
fn quote_len(l: &str) -> usize {
    let mut n = 0;
    loop {
        let r = &l[n..];
        let t = r.trim_start_matches(' ');
        if r.len() - t.len() > 3 || !t.starts_with('>') {
            return n;
        }
        n = l.len() - t.len() + 1;
        if l[n..].starts_with(' ') {
            n += 1;
        }
    }
}

enum End {
    Fence(char, usize),
    Text(&'static str),
}

impl End {
    fn closes(&self, l: &str) -> bool {
        match self {
            End::Fence(c, n) => {
                let k = l.chars().take_while(|x| x == c).count();
                k >= *n && l[k..].trim().is_empty()
            }
            End::Text(t) => l.to_lowercase().contains(t),
        }
    }
}

/// A line that opens a stretch kept as it is, and what closes it.
fn raw_until(t: &str) -> Option<End> {
    for c in ['`', '~'] {
        let n = t.chars().take_while(|x| *x == c).count();
        if n >= 3 && (c == '~' || !t[n..].contains('`')) {
            return Some(End::Fence(c, n));
        }
    }
    let low = t.to_lowercase();
    [("$$", "$$"), ("<!--", "-->"), ("<script", "</script"), ("<style", "</style"), ("<pre", "</pre")]
        .iter()
        .find(|(a, _)| low.starts_with(a))
        .map(|(_, b)| End::Text(b))
}

/// First key of each text, for passages that occur more than once.
pub fn twins(items: impl Iterator<Item = (String, String)>) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    for (key, hash) in items {
        m.entry(hash).or_default().push(key);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const MD: &str = "---\ntitle: Do not touch\n---\n# Stents and *flow* #\n\nSee the [guide](https://a.b/c_(d) \"T\") and run `npm i --save x` now, or visit https://x.org/p?q=1.\nSecond line.  \nThird line\n\n- [ ] First **bold** item\n  1. Nested item[^1]\n\n    more of the list text\n\n> Quoted words\n> go on\n\n| Drug | Dose |\n|------|:----:|\n| Aspirin | 81 mg |\n| `a|b` | 12 |\n\n```rust\nlet x = \"keep me\";\n```\n\n    indented code\n\n![alt](img.png)\n<div align=\"center\">Hello <b>you</b></div>\n<!-- a\ncomment -->\n$$\nx = y\n$$\n[ref]: https://x.y\n[^1]: Footnote text\nTitle\n=====\n";
    const SRT: &str = "1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello there,\r\nmy friend.</i>\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n- Yes.\r\n- 42?\r\n\r\n3\r\n00:00:05,000 --> 00:00:06,000\r\n{\\an8}♪ 12 ♪\r\n";
    const VTT: &str = "WEBVTT - My title\nKind: captions\n\nSTYLE\n::cue { color: red }\n\nNOTE a note\n\nintro\n00:01.000 --> 00:02.000 align:start\n<v Bob>Come <b>in</b>\n\n00:03.000 --> 00:04.000\nso<00:03.200><c> we</c><00:03.500><c> go</c>\n";
    const TXT: &str = "A TITLE\n\nThis paragraph was wrapped by hand at some width by\nits author so its lines belong together and form one\nlong sentence.\n\n  - item one\n  2) item two\n\n---- 12 ----\nRoses are red\nViolets are blue\n";

    fn texts(s: &str, f: Fmt) -> Vec<String> {
        Doc::parse(s.as_bytes(), f).unwrap().passages().into_iter().map(|p| p.text).collect()
    }
    fn tr(s: &str, f: Fmt, bi: bool, g: impl Fn(&str) -> Option<String>) -> String {
        String::from_utf8(Doc::parse(s.as_bytes(), f).unwrap().join(&|_, t| g(t), bi)).unwrap()
    }

    #[test]
    fn untranslated_files_come_back_byte_for_byte() {
        let all = [(MD, Fmt::Md), (SRT, Fmt::Srt), (VTT, Fmt::Vtt), (TXT, Fmt::Text), ("", Fmt::Text), ("\n\n", Fmt::Md), ("no end", Fmt::Srt)];
        for (s, _) in all {
            // Every reader on every sample, with both line ends.
            for f in [Fmt::Md, Fmt::Srt, Fmt::Vtt, Fmt::Text] {
                for s in [s.to_string(), s.replace("\r\n", "\n"), s.replace("\r\n", "\n").replace('\n', "\r\n")] {
                    assert_eq!(tr(&s, f, true, |_| None), s, "{f:?}");
                }
            }
        }
        for e in [Enc::Utf8Bom, Enc::Utf16Le, Enc::Utf16Be] {
            let b = encode(SRT, e);
            assert_eq!(Doc::parse(&b, Fmt::Srt).unwrap().join(&|_, _| None, false), b);
        }
        assert_eq!(decode(b"caf\xe9 \x96 it is a long line").unwrap(), ("café – it is a long line".into(), Enc::Cp1252));
        assert!(decode(b"PK\x03\x04\0\0").is_err() && decode(&[0xc8, 0xe4, 0xc1, 0x20]).is_err());
    }

    #[test]
    fn markdown_sends_only_words() {
        let t = texts(MD, Fmt::Md);
        assert_eq!(
            t,
            [
                "Stents and *flow*",
                "See the [guide]<1> and run <2> now, or visit <3>.",
                "Second line.",
                "Third line",
                "First **bold** item",
                "Nested item<1>",
                "more of the list text",
                "Quoted words",
                "go on",
                "|Drug|Dose|",
                "|Aspirin|81 mg|",
                "<1>Hello <2>you<3>",
                "Footnote text",
                "Title",
            ]
        );
        let up = tr(MD, Fmt::Md, false, |t| Some(t.to_uppercase()));
        for keep in [
            "title: Do not touch",
            "# STENTS AND *FLOW* #\n",
            "[GUIDE](https://a.b/c_(d) \"T\") AND RUN `npm i --save x` NOW, OR VISIT https://x.org/p?q=1.\nSECOND LINE.  \n",
            "- [ ] FIRST **BOLD** ITEM\n  1. NESTED ITEM[^1]\n",
            "> QUOTED WORDS\n> GO ON\n",
            "| DRUG | DOSE |\n|------|:----:|\n| ASPIRIN | 81 MG |\n| `a|b` | 12 |\n",
            "let x = \"keep me\";",
            "    indented code",
            "<div align=\"center\">HELLO <b>YOU</b></div>",
            "[^1]: FOOTNOTE TEXT\nTITLE\n=====\n",
        ] {
            assert!(up.contains(keep), "{keep}\n---\n{up}");
        }
    }

    #[test]
    fn subtitles_keep_times_and_wrap() {
        assert_eq!(texts(SRT, Fmt::Srt), ["Hello there, my friend.", "Yes."]);
        assert_eq!(texts(VTT, Fmt::Vtt), ["Come <2>in", "so we go"]);
        let long = "Xin chào bạn thân mến của tôi, hôm nay trời đẹp quá nhỉ";
        let out = tr(SRT, Fmt::Srt, false, |t| Some(if t == "Yes." { "Vâng.".into() } else { long.into() }));
        assert!(out.contains("02,500\r\n<i>Xin chào bạn thân mến của tôi,\r\nhôm nay trời đẹp quá nhỉ</i>\r\n\r\n2\r\n"), "{out}");
        assert!(out.contains("- Vâng.\r\n- 42?\r\n\r\n3\r\n"), "{out}");
        assert!(out.ends_with("{\\an8}♪ 12 ♪\r\n"));
        let bi = tr(SRT, Fmt::Srt, true, |t| (t != "Yes.").then(|| "Chào bạn.".into()));
        assert!(bi.contains("<i>Chào bạn.</i>\r\n<i>Hello there,\r\nmy friend.</i>\r\n\r\n2"), "{bi}");
        let v = tr(VTT, Fmt::Vtt, false, |t| Some(t.to_uppercase()));
        assert!(v.contains("intro\n00:01.000 --> 00:02.000 align:start\n<v Bob>COME <b>IN</b>\n") && v.ends_with("SO WE GO\n"), "{v}");
    }

    #[test]
    fn plain_text_paragraphs_and_lines() {
        assert_eq!(
            texts(TXT, Fmt::Text),
            [
                "A TITLE",
                "This paragraph was wrapped by hand at some width by its author so its lines belong together and form one long sentence.",
                "item one",
                "item two",
                "Roses are red",
                "Violets are blue",
            ]
        );
        let up = tr(TXT, Fmt::Text, false, |t| Some(t.to_uppercase()));
        assert!(up.contains("WIDTH BY\nITS AUTHOR") && up.contains("  - ITEM ONE\n  2) ITEM TWO\n\n---- 12 ----\nROSES ARE RED\n"), "{up}");
        // A very long line goes out in parts and comes back whole.
        let long = "This is a sentence of the long paragraph. ".repeat(200);
        let t = texts(&long, Fmt::Text);
        assert!(t.len() > 3 && t.iter().all(|p| p.len() <= MAX_PART + 60), "{}", t.len());
        assert_eq!(tr(&long, Fmt::Text, false, |t| Some(t.into())), long);
        assert_eq!(texts("p < 0.05 and x > 3 hold", Fmt::Text), ["p < 0.05 and x > 3 hold"]);
    }

    #[test]
    fn lost_markers_are_noticed_and_never_lose_a_link() {
        assert_eq!(broken("text", "See <1> x", "Xem x"), Some("sai_dau"));
        assert_eq!(broken("text", "See <1> x", "<1> xem"), None);
        assert_eq!(broken("row", "|a|b|", "|a b|"), Some("sai_o_bang"));
        assert_eq!(tr("See `code here` now", Fmt::Md, false, |_| Some("Xem ngay".into())), "Xem ngay `code here`");
        // A row that lost a cell stays in the source language.
        let s = "| a | b |\n|---|---|\n| cat | dog |\n";
        assert_eq!(tr(s, Fmt::Md, false, |t| Some(t.replace("|dog", " chó"))), s);
        assert_eq!(unfinished_name("X.vi.srt"), "X.vi.DO-DANG.srt");
    }
}
