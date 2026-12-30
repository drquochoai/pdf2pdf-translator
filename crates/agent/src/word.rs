//! Word files (.docx), slides (.pptx) and, in `web.rs`, EPUB and HTML: a zip of XML parts. Only the paragraphs of the text,
//! notes, headers and footers change; every other part (pictures, styles,
//! charts…) is copied as it is. A paragraph goes to the AI as one passage:
//! runs that look alike are one text, words in another format or in a link are
//! `<1>words</1>`, things that are not text (a note mark, a formula, a tab
//! inside the sentence) are `<2>`.

use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};

#[path = "web.rs"]
mod web;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Docx,
    Pptx,
    Epub,
    Html,
}

// ---------- zip ----------

pub struct Entry {
    name: String,
    method: u16,
    /// Time, date, external attributes: copied.
    time: [u8; 4],
    attrs: [u8; 4],
    utf8: bool,
    crc: u32,
    size: u32,
    data: Vec<u8>,
}

/// No part of a real document is larger; a damaged or hostile file may claim so.
const MAX_PART: u64 = 512 << 20;

fn u16_at(b: &[u8], i: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(b.get(i..i + 2).context("file bị hỏng (zip)")?.try_into()?) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(i..i + 4).context("file bị hỏng (zip)")?.try_into()?))
}

fn unzip(b: &[u8]) -> Result<Vec<Entry>> {
    if b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        bail!("file có mật khẩu hoặc là .doc / .ppt cũ — mở bằng Word / PowerPoint, bỏ mật khẩu, lưu lại thành .docx / .pptx");
    }
    let low = b.len().saturating_sub(22 + 0xFFFF);
    let end = (low..b.len().saturating_sub(21)).rev().find(|&i| b[i..].starts_with(b"PK\x05\x06")).ok_or_else(|| anyhow!("file bị hỏng (không phải zip)"))?;
    let mut at = u32_at(b, end + 16)? as usize;
    let mut out = Vec::new();
    for _ in 0..u16_at(b, end + 10)? {
        if !b.get(at..).is_some_and(|r| r.starts_with(b"PK\x01\x02")) {
            bail!("file bị hỏng (mục lục zip)");
        }
        let (flags, csize, n) = (u16_at(b, at + 8)?, u32_at(b, at + 20)? as usize, u16_at(b, at + 28)?);
        if flags & 1 != 0 {
            bail!("file có mật khẩu — bỏ mật khẩu rồi thử lại");
        }
        let local = u32_at(b, at + 42)? as usize;
        let from = local + 30 + u16_at(b, local + 26)? + u16_at(b, local + 28)?;
        let cut = |a: usize, n: usize| b.get(a..a + n).context("file bị hỏng (zip)");
        out.push(Entry {
            name: String::from_utf8_lossy(cut(at + 46, n)?).to_string(),
            method: u16_at(b, at + 10)? as u16,
            time: cut(at + 12, 4)?.try_into()?,
            attrs: cut(at + 38, 4)?.try_into()?,
            utf8: flags & 0x800 != 0,
            crc: u32_at(b, at + 16)?,
            size: u32_at(b, at + 24)?,
            data: cut(from, csize)?.to_vec(),
        });
        at += 46 + n + u16_at(b, at + 30)? + u16_at(b, at + 32)?;
    }
    Ok(out)
}

impl Entry {
    fn text(&self) -> Result<String> {
        let mut v = Vec::new();
        match self.method {
            0 => v.extend_from_slice(&self.data),
            8 => {
                flate2::read::DeflateDecoder::new(&self.data[..]).take(MAX_PART).read_to_end(&mut v).with_context(|| format!("giải nén {}", self.name))?;
            }
            m => bail!("{}: kiểu nén {m} không đọc được", self.name),
        }
        String::from_utf8(v).map_err(|_| anyhow!("{}: không phải UTF-8", self.name))
    }

    fn set(&mut self, s: &str) -> Result<()> {
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(s.as_bytes())?;
        self.data = e.finish()?;
        let mut c = flate2::Crc::new();
        c.update(s.as_bytes());
        (self.method, self.crc, self.size) = (8, c.sum(), s.len() as u32);
        Ok(())
    }
}

fn zip(es: &[Entry]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for e in es {
        let at = out.len() as u32;
        let mut h = vec![20, 0, 0, if e.utf8 { 8 } else { 0 }];
        h.extend(e.method.to_le_bytes());
        h.extend(e.time);
        for n in [e.crc, e.data.len() as u32, e.size] {
            h.extend(n.to_le_bytes());
        }
        h.extend((e.name.len() as u16).to_le_bytes());
        h.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&h);
        out.extend(e.name.as_bytes());
        out.extend(&e.data);
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&h);
        dir.extend([0; 6]); // comment, disk, internal attributes
        dir.extend(e.attrs);
        dir.extend(at.to_le_bytes());
        dir.extend(e.name.as_bytes());
    }
    let at = out.len() as u32;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((es.len() as u16).to_le_bytes());
    out.extend((es.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

// ---------- XML, kept as written ----------

#[derive(Clone, Debug)]
enum Node {
    Raw(String),
    El(El),
}

#[derive(Clone, Debug)]
struct El {
    name: String,
    /// `<w:p …>` / `<w:tab/>`, and `</w:p>` (empty for the second kind).
    open: String,
    kids: Vec<Node>,
    close: String,
}

fn parse(s: &str) -> Result<Vec<Node>> {
    let bad = || anyhow!("file bị hỏng (XML)");
    let mut stack: Vec<El> = vec![El { name: String::new(), open: String::new(), kids: Vec::new(), close: String::new() }];
    let mut i = 0;
    while i < s.len() {
        let r = &s[i..];
        let raw = if !r.starts_with('<') {
            r.find('<').unwrap_or(r.len())
        } else if r.starts_with("<!--") {
            r.find("-->").ok_or_else(bad)? + 3
        } else if r.starts_with("<![CDATA[") {
            r.find("]]>").ok_or_else(bad)? + 3
        } else if r.starts_with("<?") || r.starts_with("<!") {
            r.find('>').ok_or_else(bad)? + 1
        } else {
            0
        };
        if raw > 0 {
            stack.last_mut().unwrap().kids.push(Node::Raw(r[..raw].to_string()));
            i += raw;
            continue;
        }
        // The end of the tag: a '>' outside quotes.
        let mut quote = 0u8;
        let n = r
            .bytes()
            .position(|c| {
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = c;
                }
                quote == 0 && c == b'>'
            })
            .ok_or_else(bad)?
            + 1;
        let tag = &r[..n];
        i += n;
        if tag.starts_with("</") {
            let mut e = stack.pop().unwrap();
            if stack.is_empty() || tag[2..n - 1].trim_end() != e.name {
                return Err(bad());
            }
            e.close = tag.to_string();
            stack.last_mut().unwrap().kids.push(Node::El(e));
            continue;
        }
        let name = tag[1..].split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().unwrap_or("").to_string();
        let e = El { name, open: tag.to_string(), kids: Vec::new(), close: String::new() };
        if tag.ends_with("/>") {
            stack.last_mut().unwrap().kids.push(Node::El(e));
        } else {
            stack.push(e);
        }
    }
    if stack.len() != 1 {
        return Err(bad());
    }
    Ok(stack.pop().unwrap().kids)
}

fn write_nodes(ns: &[Node], o: &mut String) {
    for n in ns {
        match n {
            Node::Raw(s) => o.push_str(s),
            Node::El(e) => write_el(e, o),
        }
    }
}

fn write_el(e: &El, o: &mut String) {
    o.push_str(&e.open);
    write_nodes(&e.kids, o);
    o.push_str(&e.close);
}

impl El {
    fn raw(&self) -> String {
        let mut o = String::new();
        write_el(self, &mut o);
        o
    }

    fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|n| if let Node::El(e) = n { Some(e) } else { None })
    }

    fn child(&self, name: &str) -> Option<&El> {
        self.els().find(|e| e.name == name)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        let a = self.open.find(&format!(" {name}="))? + name.len() + 2;
        let q = self.open[a..].chars().next()?;
        self.open[a + 1..].split(q).next()
    }

    /// The text between the tags, entities resolved.
    fn text(&self) -> String {
        let mut o = String::new();
        for n in &self.kids {
            if let Node::Raw(s) = n {
                match s.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")) {
                    Some(c) => o.push_str(c),
                    None => o.push_str(&unescape(s)),
                }
            }
        }
        o
    }
}

fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut r = s;
    while let Some(a) = r.find('&') {
        o.push_str(&r[..a]);
        r = &r[a..];
        let known = r.find(';').and_then(|e| {
            let c = match &r[1..e] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                x => {
                    let d = x.strip_prefix('#')?;
                    char::from_u32(d.strip_prefix('x').map_or_else(|| d.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?)?
                }
            };
            Some((c, e + 1))
        });
        let (c, n) = known.unwrap_or(('&', 1));
        o.push(c);
        r = &r[n..];
    }
    o.push_str(r);
    o
}

fn escape(s: &str) -> String {
    let clean: String = s.chars().filter(|c| *c >= ' ' || *c == '\t').collect();
    clean.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// ---------- a paragraph ----------

#[derive(Clone, Debug)]
enum What {
    /// Text with the format (`w:rPr` as written) and what counts of it.
    Text { rpr: String, sig: String, text: String },
    Atom(String),
    Begin(String),
    Instr(String, String),
    Sep(String),
    End(String),
}

#[derive(Clone, Debug)]
struct Item {
    what: What,
    /// The link (or content control) it stands in: index into `Para::wraps`.
    link: Option<usize>,
}

struct Wrap {
    open: String,
    close: String,
    /// Has an id of its own: written once.
    once: bool,
}

#[derive(Default)]
struct Para {
    ppr: Option<El>,
    front: String,
    back: String,
    items: Vec<Item>,
    wraps: Vec<Wrap>,
}

/// Stands for the language of the text in a slide's format until it is written.
const LANG: &str = " lang=\"\u{2}\"";

/// The format of a slide's run; what a reader sees of it.
fn slide_format(r: &El) -> (String, String) {
    let Some(p) = r.child("a:rPr") else { return (format!("<a:rPr{LANG}/>"), String::new()) };
    let mut attrs = String::new();
    let mut o = p.open["<a:rPr".len()..].trim_end_matches('>').trim_end_matches('/').trim();
    while let Some((name, q, rest)) = o.split_once('=').and_then(|(n, v)| Some((n.trim(), v.trim_start().chars().next()?, &v.trim_start()[1..]))) {
        let Some(end) = rest.find(q) else { break };
        if !matches!(name, "lang" | "altLang" | "dirty" | "err" | "smtClean" | "noProof" | "kumimoji") {
            attrs.push_str(&format!(" {name}={q}{}{q}", &rest[..end]));
        }
        o = rest[end + 1..].trim_start();
    }
    let kids: String = p.els().map(El::raw).collect();
    let seen: String = p.els().filter(|e| !matches!(e.name.as_str(), "a:latin" | "a:ea" | "a:cs" | "a:effectLst")).map(El::raw).collect();
    let seen = format!("{}{seen}", attrs.replace(" baseline=\"0\"", "").replace(" b=\"0\"", "").replace(" i=\"0\"", ""));
    let all = if kids.is_empty() { format!("<a:rPr{LANG}{attrs}/>") } else { format!("<a:rPr{LANG}{attrs}>{kids}</a:rPr>") };
    (all, seen)
}

/// Raised or lowered letters.
fn raised(sig: &str) -> bool {
    ["w:vertAlign", " baseline=", "<sup", "<sub"].iter().any(|k| sig.contains(k))
}

fn run(rpr: &str, inner: &str) -> String {
    format!("<w:r>{rpr}{inner}</w:r>")
}

/// The format of a run without what only the original language needs, and the
/// part of it a reader sees.
fn format_of(r: &El) -> (String, String) {
    let Some(p) = r.child("w:rPr") else { return Default::default() };
    let (mut all, mut sig) = (String::new(), String::new());
    for e in p.els() {
        if matches!(e.name.as_str(), "w:lang" | "w:noProof" | "w:rPrChange" | "w:ins" | "w:del") {
            continue;
        }
        let raw = e.raw();
        all.push_str(&raw);
        let seen = matches!(
            e.name.as_str(),
            "w:rStyle" | "w:b" | "w:i" | "w:u" | "w:strike" | "w:vertAlign" | "w:highlight" | "w:caps" | "w:smallCaps" | "w:sz" | "w:shd" | "w:vanish"
        ) || (e.name == "w:color" && e.attr("w:val") != Some("auto"));
        if seen {
            sig.push_str(&raw);
        }
    }
    (if all.is_empty() { String::new() } else { format!("<w:rPr>{all}</w:rPr>") }, sig)
}

/// Letters of a symbol font are pictures, not text.
fn symbol_font(rpr: &str) -> bool {
    rpr.contains("Wingdings") || rpr.contains("Webdings") || rpr.contains("\"Symbol\"")
}

fn letters(s: &str) -> bool {
    s.chars().any(char::is_alphabetic)
}

/// One web or mail address and nothing else.
fn address(s: &str) -> bool {
    let t = s.trim();
    !t.contains(char::is_whitespace) && (t.contains("://") || t.starts_with("www.") || (t.contains('@') && t.contains('.')))
}

impl Para {
    fn of(p: &El) -> Para {
        let mut a = Para::default();
        a.collect(&p.kids, None);
        a.fields();
        a.tidy();
        a
    }

    fn slide(p: &El) -> Para {
        let mut a = Para::default();
        for e in p.els() {
            match e.name.as_str() {
                "a:pPr" => a.ppr = Some(e.clone()),
                "a:endParaRPr" => a.back.push_str(&e.raw()),
                "a:r" => {
                    let (rpr, sig) = slide_format(e);
                    let text = e.child("a:t").map(El::text).unwrap_or_default();
                    if symbol_font(&rpr) {
                        a.push(What::Atom(text_run(&rpr, &text)), None);
                    } else if !text.is_empty() {
                        a.push(What::Text { rpr, sig, text: text.replace(['\n', '\r'], " ") }, None);
                    }
                }
                _ => a.push(What::Atom(e.raw()), None),
            }
        }
        a.tidy();
        a
    }

    fn push(&mut self, what: What, link: Option<usize>) {
        self.items.push(Item { what, link });
    }

    fn collect(&mut self, kids: &[Node], link: Option<usize>) {
        for n in kids {
            let Node::El(e) = n else { continue };
            match e.name.as_str() {
                "w:pPr" => self.ppr = Some(e.clone()),
                "w:r" => self.run(e, link),
                "w:hyperlink" => {
                    self.wraps.push(Wrap { open: e.open.clone(), close: e.close.clone(), once: false });
                    self.collect(&e.kids, Some(self.wraps.len() - 1));
                }
                "w:sdt" => {
                    let Some(c) = e.child("w:sdtContent").filter(|_| link.is_none()) else {
                        self.push(What::Atom(e.raw()), link);
                        continue;
                    };
                    let head: String = e.els().take_while(|x| x.name != "w:sdtContent").map(El::raw).collect();
                    self.wraps.push(Wrap { open: format!("{}{head}{}", e.open, c.open), close: format!("{}{}", c.close, e.close), once: true });
                    self.collect(&c.kids, Some(self.wraps.len() - 1));
                }
                // The translated copy has the changes accepted.
                "w:ins" | "w:moveTo" | "w:smartTag" | "w:customXml" | "w:bdo" | "w:dir" => self.collect(&e.kids, link),
                "w:del" | "w:moveFrom" | "w:proofErr" | "w:smartTagPr" | "w:customXmlPr" => {}
                "w:moveFromRangeStart" | "w:moveFromRangeEnd" | "w:moveToRangeStart" | "w:moveToRangeEnd" => {}
                "w:bookmarkStart" | "w:commentRangeStart" | "w:permStart" => self.front.push_str(&e.raw()),
                "w:bookmarkEnd" | "w:commentRangeEnd" | "w:permEnd" => self.back.push_str(&e.raw()),
                _ => self.push(What::Atom(e.raw()), link),
            }
        }
    }

    fn run(&mut self, r: &El, link: Option<usize>) {
        let (rpr, sig) = format_of(r);
        for e in r.els() {
            let raw = || run(&rpr, &e.raw());
            let text = match e.name.as_str() {
                "w:rPr" | "w:lastRenderedPageBreak" | "w:softHyphen" | "w:delText" | "w:delInstrText" => continue,
                "w:t" => {
                    let t = e.text();
                    if e.attr("xml:space") == Some("preserve") { t } else { t.trim().to_string() }
                }
                "w:noBreakHyphen" => "\u{2011}".to_string(),
                "w:commentReference" => {
                    self.back.push_str(&raw());
                    continue;
                }
                "w:instrText" => {
                    self.push(What::Instr(raw(), e.text()), link);
                    continue;
                }
                "w:fldChar" => {
                    let w = match e.attr("w:fldCharType") {
                        Some("begin") => What::Begin(raw()),
                        Some("separate") => What::Sep(raw()),
                        _ => What::End(raw()),
                    };
                    self.push(w, link);
                    continue;
                }
                _ => {
                    self.push(What::Atom(raw()), link);
                    continue;
                }
            };
            if symbol_font(&rpr) {
                self.push(What::Atom(text_run(&rpr, &text)), link);
            } else if !text.is_empty() {
                self.push(What::Text { rpr: rpr.clone(), sig: sig.clone(), text: text.replace('\n', " ") }, link);
            }
        }
    }

    /// Fields: a link is a wrapper, any other (page number, citation, cross
    /// reference) is one thing; parts of a field that goes on in other
    /// paragraphs (a table of contents) stay at the edge.
    fn fields(&mut self) {
        let (mut open, mut whole) = (Vec::<(usize, Option<usize>)>::new(), Vec::<(usize, Option<usize>, usize)>::new());
        for (i, it) in self.items.iter().enumerate() {
            match it.what {
                What::Begin(_) => open.push((i, None)),
                What::Sep(_) => {
                    if let Some(o) = open.last_mut() {
                        o.1 = Some(i);
                    }
                }
                What::End(_) => {
                    if let Some((a, s)) = open.pop() {
                        whole.retain(|w| w.0 < a);
                        whole.push((a, s, i));
                    }
                }
                _ => {}
            }
        }
        let items = std::mem::take(&mut self.items);
        self.place(&items, 0, items.len(), &whole);
    }

    fn place(&mut self, items: &[Item], from: usize, to: usize, whole: &[(usize, Option<usize>, usize)]) {
        let mut i = from;
        while i < to {
            let it = &items[i];
            if let Some(&(a, sep, end)) = whole.iter().find(|w| w.0 == i) {
                let code: String = items[a..sep.unwrap_or(end)].iter().filter_map(|x| if let What::Instr(_, t) = &x.what { Some(t.as_str()) } else { None }).collect();
                let link = code.trim_start().starts_with("HYPERLINK") && it.link.is_none();
                match sep {
                    Some(s) if link => {
                        let raws = |r: &[Item]| r.iter().map(Item::raw).collect::<String>();
                        self.wraps.push(Wrap { open: raws(&items[a..=s]), close: items[end].raw(), once: false });
                        let k = self.wraps.len() - 1;
                        let mut inner: Vec<Item> = items[s + 1..end].to_vec();
                        inner.iter_mut().for_each(|x| x.link = Some(k));
                        // Fields inside the link (the page number of a contents line).
                        let mut sub = Para { items: inner, ..Default::default() };
                        sub.fields();
                        self.front.push_str(&sub.front);
                        self.back.push_str(&sub.back);
                        self.items.append(&mut sub.items);
                    }
                    _ => {
                        let raw = items[a..=end].iter().map(Item::raw).collect();
                        self.push(What::Atom(raw), it.link);
                    }
                }
                i = end + 1;
                continue;
            }
            match &it.what {
                What::Text { .. } | What::Atom(_) => self.items.push(it.clone()),
                _ if self.items.iter().any(|x| matches!(x.what, What::Text { .. })) => self.back.push_str(&it.raw()),
                _ => self.front.push_str(&it.raw()),
            }
            i += 1;
        }
    }

    /// Runs that look alike become one; small raised numbers become one thing.
    fn tidy(&mut self) {
        let chars: usize = self.items.iter().map(|i| if let What::Text { text, .. } = &i.what { text.chars().count() } else { 0 }).sum();
        for few in [false, true] {
            let mut out: Vec<Item> = Vec::new();
            for it in &self.items {
                let mut it = it.clone();
                if let What::Text { sig, text, rpr } = &mut it.what {
                    if few {
                        *sig = ["<w:b/>", "<w:i/>", "superscript", "subscript", " b=\"1\"", " i=\"1\"", " baseline=", "hlinkClick", "<b", "<strong", "<i", "<em", "<sup", "<sub", " href"].iter().filter(|k| sig.contains(**k)).copied().collect();
                    }
                    if raised(sig) && !letters(text) && !text.trim().is_empty() {
                        it.what = What::Atom(text_run(rpr, text));
                    } else if let Some(Item { what: What::Text { sig: s0, text: t0, .. }, link }) = out.last_mut() {
                        if *link == it.link && (s0 == sig || text.trim().is_empty()) {
                            t0.push_str(text);
                            continue;
                        }
                    }
                }
                out.push(it);
            }
            let groups = out.iter().filter(|i| matches!(i.what, What::Text { .. })).count();
            let fine = groups <= 4 + chars / 40;
            if fine || few {
                self.items = out;
                return;
            }
        }
    }

    /// What the AI gets: the message text, the items it covers and the number
    /// of the marker of each (0 = plain text).
    fn passage(&self) -> Option<Passage> {
        let text = |i: &Item| if let What::Text { text, .. } = &i.what { Some(text.clone()) } else { None };
        let (mut a, mut b) = (0, self.items.len());
        // Numbers, tabs and pictures before and after the words stay here.
        let first = self.items.iter().position(|i| text(i).is_some_and(|t| letters(&t)))?;
        let last = self.items.iter().rposition(|i| text(i).is_some_and(|t| letters(&t)))?;
        if let Some(k) = self.items[..first].iter().rposition(|i| text(i).is_none()) {
            a = k + 1;
        }
        if let Some(k) = self.items[last..].iter().position(|i| text(i).is_none()) {
            // A note mark in "word¹." is inside; a page number after a tab is not.
            let rest = &self.items[last + k..];
            if !rest.iter().any(|i| text(i).is_some_and(|t| !t.trim().is_empty())) || rest.iter().any(|i| i.is_tab()) {
                b = last + k;
            }
        }
        let items = &self.items[a..b];
        // The plain format is the one most characters have.
        let mut sum: Vec<((&str, Option<usize>), usize)> = Vec::new();
        for i in items {
            if let What::Text { sig, text, .. } = &i.what {
                let k = (sig.as_str(), i.link);
                match sum.iter_mut().find(|x| x.0 == k) {
                    Some(x) => x.1 += text.chars().count(),
                    None => sum.push((k, text.chars().count())),
                }
            }
        }
        let base = sum.iter().rev().max_by_key(|x| x.1)?.0;
        let base_at = a + items.iter().position(|i| matches!(&i.what, What::Text { sig, .. } if (sig.as_str(), i.link) == base))?;
        let (mut msg, mut marks) = (String::new(), Vec::new());
        for (k, i) in items.iter().enumerate() {
            let one = match &i.what {
                What::Text { sig, text, .. } => {
                    let text = hide_marks(text);
                    if (sig.as_str(), i.link) == base || text.trim().is_empty() {
                        msg.push_str(&text);
                        continue;
                    }
                    let t = text.trim();
                    let n = marks.len() + 1;
                    let lead = &text[..text.len() - text.trim_start().len()];
                    let trail = &text[text.trim_end().len()..];
                    let one = if address(t) { format!("<{n}>") } else { format!("<{n}>{t}</{n}>") };
                    format!("{lead}{one}{trail}")
                }
                _ => format!("<{}>", marks.len() + 1),
            };
            msg.push_str(&one);
            marks.push(a + k);
        }
        let text = msg.split_whitespace().collect::<Vec<_>>().join(" ");
        if address(&text) || !letters(&text) {
            return None;
        }
        Some(Passage { text, from: a, to: b, base: base_at, marks })
    }

    /// The paragraph with `t` in place of the passage. `copy`: a second
    /// paragraph under the original one, without what must exist once.
    fn build(&self, p: &El, ps: &Passage, t: &str, copy: bool) -> El {
        let mut out: Vec<(Option<usize>, String)> = Vec::new();
        let keep = |raw: &str| !copy || !["footnoteRe", "endnoteRe", "w:drawing", "w:pict", "w:object", "AlternateContent", "<w:sdt", "<img", "<svg", "<object", "<video", "<audio", "<iframe", " id=", "w:type=\"page\"", "w:type=\"column\""].iter().any(|k| raw.contains(k));
        let add = |out: &mut Vec<(Option<usize>, String)>, i: &Item| {
            let raw = i.raw();
            if keep(&raw) {
                out.push((i.link, raw));
            }
        };
        self.items[..ps.from].iter().for_each(|i| add(&mut out, i));
        let put = |out: &mut Vec<(Option<usize>, String)>, at: usize, text: &mut String| {
            if let (What::Text { rpr, .. }, false) = (&self.items[at].what, text.is_empty()) {
                out.push((self.items[at].link, text_run(rpr, text)));
            }
            text.clear();
        };
        // The spaces around the passage (after a note number) are not sent.
        let edge = |k: usize| if let What::Text { text, .. } = &self.items[k].what { text.as_str() } else { "" };
        let (l, r) = (edge(ps.from), edge(ps.to - 1));
        let t = format!("{}{}{}", &l[..l.len() - l.trim_start().len()], t.trim(), &r[r.trim_end().len()..]);
        let mut left: Vec<usize> = (0..ps.marks.len()).collect();
        let (mut cur, mut buf, mut i) = (ps.base, String::new(), 0);
        while let Some(c) = t[i..].chars().next() {
            if let Some((n, close, len)) = marker(&t[i..]) {
                i += len;
                put(&mut out, cur, &mut buf);
                cur = ps.base;
                let Some(&at) = ps.marks.get(n.wrapping_sub(1)) else { continue };
                let single = self.single(at);
                if close {
                    continue;
                }
                if let Some(k) = left.iter().position(|x| *x == n - 1) {
                    left.remove(k);
                    if single {
                        add(&mut out, &self.items[at]);
                    }
                }
                if !single {
                    cur = at;
                }
                continue;
            }
            buf.push(c);
            i += c.len_utf8();
        }
        put(&mut out, cur, &mut buf);
        // A note mark or a link address the AI lost is never dropped.
        for k in left {
            let it = &self.items[ps.marks[k]];
            if self.single(ps.marks[k]) && !it.is_tab() {
                add(&mut out, it);
            }
        }
        self.items[ps.to..].iter().for_each(|i| add(&mut out, i));

        let mut s = String::new();
        let mut used = vec![false; self.wraps.len()];
        for g in out.chunk_by(|a, b| a.0 == b.0) {
            let wrap = g[0].0.map(|k| (k, &self.wraps[k])).filter(|(k, w)| !(w.once && (copy || used[*k])));
            if let Some((k, w)) = wrap {
                used[k] = true;
                s.push_str(&w.open);
            }
            g.iter().for_each(|x| s.push_str(&x.1));
            if let Some((_, w)) = wrap {
                s.push_str(&w.close);
            }
        }
        let ppr = self.ppr.as_ref().map(|e| if copy { without(e, &["w:numPr", "w:pageBreakBefore"]) } else { e.raw() }).unwrap_or_default();
        let (front, back) = if copy { ("", "") } else { (self.front.as_str(), self.back.as_str()) };
        // Two paragraphs with one id: Word calls the file damaged.
        let open = if copy && p.name == "w:p" { "<w:p>".to_string() } else { p.open.clone() };
        El { name: p.name.clone(), open, kids: vec![Node::Raw(format!("{ppr}{front}{s}{back}"))], close: p.close.clone() }
    }

    /// The marker stands alone (`<1>`), not around words.
    fn single(&self, at: usize) -> bool {
        match &self.items[at].what {
            What::Text { text, .. } => address(text.trim()),
            _ => true,
        }
    }
}

struct Passage {
    text: String,
    from: usize,
    to: usize,
    base: usize,
    marks: Vec<usize>,
}

impl Item {
    fn raw(&self) -> String {
        match &self.what {
            What::Text { rpr, text, .. } => text_run(rpr, text),
            What::Atom(s) | What::Begin(s) | What::Sep(s) | What::End(s) | What::Instr(s, _) => s.clone(),
        }
    }

    fn is_tab(&self) -> bool {
        matches!(&self.what, What::Atom(s) if s.contains("<w:tab/>") || s.contains("<w:ptab "))
    }
}

fn text_run(rpr: &str, text: &str) -> String {
    if let Some(s) = web::wrapped(rpr, &escape(text)) {
        return s;
    }
    if rpr.starts_with("<a:rPr") {
        return format!("<a:r>{rpr}<a:t>{}</a:t></a:r>", escape(text));
    }
    run(rpr, &format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(text)))
}

/// `<3>` / `</3>` at the start of `s`: number, closing, length.
fn marker(s: &str) -> Option<(usize, bool, usize)> {
    let r = s.strip_prefix('<')?;
    let (r, close) = r.strip_prefix('/').map_or((r, false), |x| (x, true));
    let n = r.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0 && n < 5 && r[n..].starts_with('>')).then(|| (r[..n].parse().unwrap_or(0), close, n + 2 + close as usize))
}

/// Text that looks like a marker of ours by itself.
fn hide_marks(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for (i, c) in t.char_indices() {
        o.push(if c == '<' && marker(&t[i..]).is_some() { '‹' } else { c });
    }
    o
}

fn without(e: &El, names: &[&str]) -> String {
    let mut e = e.clone();
    e.kids.retain(|n| !matches!(n, Node::El(x) if names.contains(&x.name.as_str())));
    e.raw()
}

// ---------- the document ----------

pub struct Word {
    kind: Kind,
    entries: Vec<Entry>,
    /// The parts with text: their entry and tree.
    parts: Vec<(usize, Vec<Node>)>,
}

type Tr<'a> = &'a mut dyn FnMut(&str) -> Option<String>;

/// Every paragraph in reading order (one inside a text box after the one that
/// holds the box); `tr` gives its translation or `None`.
fn walk(nodes: &[Node], tr: Tr, bilingual: bool) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len());
    for n in nodes {
        let Node::El(e) = n else {
            out.push(n.clone());
            continue;
        };
        let para = |e: &El| if e.name == "a:p" { Para::slide(e) } else { Para::of(e) };
        let new = if e.name == "w:p" || e.name == "a:p" { para(e).passage().and_then(|p| tr(&p.text)) } else { None };
        let was = e;
        let mut e = El { name: e.name.clone(), open: e.open.clone(), kids: walk(&e.kids, tr, bilingual), close: e.close.clone() };
        if let Some(t) = new {
            // Again, now with the text boxes inside translated.
            let a = para(&e);
            if let Some(p) = a.passage() {
                // A table of contents is not doubled.
                let both = bilingual && !a.ppr.as_ref().is_some_and(|x| x.raw().contains("<w:pStyle w:val=\"TOC"));
                let made = a.build(&e, &p, &t, both);
                if both {
                    // The end of a section belongs to the last of the two.
                    for k in &mut e.kids {
                        if let Node::El(x) = k {
                            if x.name == "w:pPr" {
                                x.kids.retain(|n| !matches!(n, Node::El(s) if s.name == "w:sectPr"));
                            }
                        }
                    }
                    out.push(Node::El(e));
                }
                e = made;
            }
        }
        if e.name == "p:txBody" {
            shrink(was, &mut e);
        }
        out.push(Node::El(e));
    }
    out
}

/// A slide's box does not grow with its text: smaller letters when the
/// translation is much longer (PowerPoint sets the exact size on editing).
fn shrink(was: &El, e: &mut El) {
    fn chars(e: &El) -> usize {
        // As written: a translated paragraph is no longer a tree.
        e.raw().split("<a:t>").skip(1).map(|t| t.split("</a:t>").next().unwrap_or("").chars().count()).sum()
    }
    let (a, b) = (chars(was), chars(e));
    if a < 40 || b * 100 < a * 120 {
        return;
    }
    let Some(Node::El(body)) = e.kids.iter_mut().find(|n| matches!(n, Node::El(x) if x.name == "a:bodyPr")) else { return };
    if body.child("a:spAutoFit").is_some() || body.attr("vert").is_some_and(|v| v != "horz") {
        return;
    }
    let old: f32 = body.child("a:normAutofit").and_then(|f| f.attr("fontScale")).and_then(|v| v.parse().ok()).unwrap_or(100_000.0);
    let scale = (old * (a as f32 / b as f32).sqrt()).clamp(old * 0.7, old) as u32;
    let fit = format!("<a:normAutofit fontScale=\"{scale}\" lnSpcReduction=\"10000\"/>");
    let is_fit = |n: &Node| matches!(n, Node::El(x) if matches!(x.name.as_str(), "a:normAutofit" | "a:noAutofit"));
    // The order of the parts is fixed: warp, fit, then the rest.
    let at = body.kids.iter().position(is_fit).or_else(|| body.kids.iter().position(|n| matches!(n, Node::El(x) if x.name == "a:prstTxWarp")).map(|i| i + 1)).unwrap_or(0);
    body.kids.retain(|n| !is_fit(n));
    body.kids.insert(at.min(body.kids.len()), Node::Raw(fit));
    if body.close.is_empty() {
        body.open = format!("{}>", body.open.trim_end_matches('>').trim_end_matches('/').trim_end());
        body.close = "</a:bodyPr>".into();
    }
}

/// Language tag for Word's spelling check, and whether it is an East Asian one.
fn locale(lang: &str) -> Option<(&'static str, bool)> {
    Some(match lang {
        "vi" => ("vi-VN", false),
        "en" => ("en-US", false),
        "fr" => ("fr-FR", false),
        "de" => ("de-DE", false),
        "es" => ("es-ES", false),
        "ru" => ("ru-RU", false),
        "zh" => ("zh-CN", true),
        "ja" => ("ja-JP", true),
        "ko" => ("ko-KR", true),
        _ => return None,
    })
}

fn set_language(styles: &str, lang: &str) -> String {
    let Some((tag, asian)) = locale(lang) else { return styles.to_string() };
    let attr = if asian { "w:eastAsia=\"" } else { "w:val=\"" };
    let mut o = String::with_capacity(styles.len());
    let mut r = styles;
    while let Some(a) = r.find("<w:lang ") {
        let e = r[a..].find('>').map_or(r.len(), |e| a + e);
        let t = &r[a..e];
        o.push_str(&r[..a]);
        match t.find(attr).map(|x| x + attr.len()).and_then(|v| Some((v, v + t[v..].find('"')?))) {
            Some((v, w)) => o.push_str(&format!("{}{tag}{}", &t[..v], &t[w..])),
            None => o.push_str(t),
        }
        r = &r[e..];
    }
    o + r
}

impl Word {
    pub fn open(b: &[u8], kind: Kind) -> Result<Word> {
        let entries = unzip(b)?;
        if kind == Kind::Epub {
            let parts = web::epub_parts(&entries)?.into_iter().map(|i| Ok((i, web::parse_page(&entries[i].text()?)))).collect::<Result<_>>()?;
            return Ok(Word { kind, entries, parts });
        }
        // Folder and name of the parts with text, in reading order.
        let (names, what): (&[&str], &str) = match kind {
            Kind::Pptx => (&["ppt/slides/slide", "ppt/diagrams/data", "ppt/diagrams/drawing", "ppt/charts/chart", "ppt/notesSlides/notesSlide"], "PowerPoint (.pptx)"),
            _ => (&["word/document", "word/footnotes", "word/endnotes", "word/header", "word/footer"], "Word (.docx)"),
        };
        let mut at: Vec<(usize, usize, usize)> = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            let Some(n) = e.name.strip_suffix(".xml") else { continue };
            let stem = n.trim_end_matches(|c: char| c.is_ascii_digit());
            let rank = names.iter().position(|k| stem == *k);
            // Slide 10 after slide 9.
            let num = if kind == Kind::Pptx { n[stem.len()..].parse().unwrap_or(0) } else { i };
            at.extend(rank.map(|r| (r, num, i)));
        }
        at.sort_unstable();
        if at.first().is_none_or(|x| x.0 != 0) {
            bail!("không phải file {what}");
        }
        let parts = at.into_iter().map(|(_, _, i)| Ok((i, parse(&entries[i].text()?)?))).collect::<Result<_>>()?;
        Ok(Word { kind, entries, parts })
    }

    /// One HTML page; `join` gives its text (UTF-8).
    pub fn page(s: &str) -> Word {
        Word { kind: Kind::Html, entries: Vec::new(), parts: vec![(0, web::parse_page(s))] }
    }

    fn walk(&self, nodes: &[Node], tr: Tr, bilingual: bool) -> Vec<Node> {
        match self.kind {
            Kind::Docx => walk(nodes, tr, bilingual),
            // A slide has no room for both languages.
            Kind::Pptx => walk(nodes, tr, false),
            Kind::Epub | Kind::Html => web::walk_page(nodes, tr, bilingual),
        }
    }

    pub fn passages(&self) -> Vec<String> {
        let mut v = Vec::new();
        for (_, p) in &self.parts {
            self.walk(p, &mut |t| { v.push(t.to_string()); None }, false);
        }
        v
    }

    /// `None`: nothing is translated, the file stays as it is.
    pub fn join(mut self, tr: &dyn Fn(usize, &str) -> Option<String>, bilingual: bool, lang: &str) -> Result<Option<Vec<u8>>> {
        let (mut i, mut any) = (0, false);
        for (k, (at, p)) in self.parts.iter().enumerate() {
            let mut hit = false;
            let mut new = self.walk(
                p,
                &mut |t| {
                    i += 1;
                    let t = tr(i - 1, t);
                    hit |= t.is_some();
                    t
                },
                bilingual && (k == 0 || self.kind != Kind::Docx),
            );
            if hit {
                let mut s = String::new();
                web::mark_language(&mut new, lang);
                write_nodes(&new, &mut s);
                match (self.kind, locale(lang)) {
                    (Kind::Html, _) => return Ok(Some(s.into_bytes())),
                    (Kind::Pptx, Some((tag, _))) => s = s.replace('\u{2}', tag),
                    (Kind::Pptx, None) => s = s.replace(LANG, ""),
                    _ => {}
                }
                self.entries[*at].set(&s)?;
                any = true;
            }
        }
        if !any {
            return Ok(None);
        }
        if let Some(e) = self.entries.iter_mut().find(|e| self.kind == Kind::Epub && e.name.ends_with(".opf")) {
            let s = web::book_language(&e.text()?, lang);
            e.set(&s)?;
        }
        if let Some(e) = self.entries.iter_mut().find(|e| e.name == "word/styles.xml") {
            let s = set_language(&e.text()?, lang);
            e.set(&s)?;
        }
        Ok(Some(zip(&self.entries)))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const BODY: &str = r#"<?xml version="1.0"?><w:document xmlns:w="x"><w:body>
<w:p w:id="1"><w:pPr><w:pStyle w:val="H1"/></w:pPr><w:bookmarkStart w:id="0"/><w:r><w:rPr><w:lang w:val="en-US"/></w:rPr><w:t>Chest </w:t></w:r><w:r><w:t xml:space="preserve"> tube &amp; care</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>
<w:p><w:r><w:t xml:space="preserve">Give </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">lidocaine </w:t></w:r><w:r><w:t xml:space="preserve">10 mL, see </w:t></w:r><w:hyperlink r:id="r1"><w:r><w:rPr><w:u/></w:rPr><w:t>the guide</w:t></w:r></w:hyperlink><w:r><w:t>.</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="2"/></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>12.5</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Dose</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>TOC \o</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:hyperlink w:anchor="a"><w:r><w:t>1.2</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>Methods</w:t></w:r><w:r><w:tab/></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGEREF a</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink></w:p>
<w:p><w:r><w:t xml:space="preserve"> Outer</w:t></w:r><w:r><w:pict><w:txbxContent><w:p><w:r><w:t>In the box</w:t></w:r></w:p></w:txbxContent></w:pict></w:r></w:p>
</w:body></w:document>"#;

    pub fn entry(name: &str, s: &str) -> Entry {
        let mut e = Entry { name: name.into(), method: 0, time: [0, 0, 33, 0], attrs: [0; 4], utf8: false, crc: 0, size: 0, data: Vec::new() };
        e.set(s).unwrap();
        e
    }

    #[test]
    fn slides_keep_format_and_fit() {
        let p = |t: &str| format!("<p:sld><p:sp><p:txBody><a:bodyPr wrap=\"square\"/><a:p>{t}</a:p></p:txBody></p:sp></p:sld>");
        let one = p("<a:pPr lvl=\"1\"/><a:r><a:rPr lang=\"en-US\" b=\"1\" dirty=\"0\"><a:solidFill/></a:rPr><a:t>Lidocaine</a:t></a:r><a:r><a:rPr lang=\"en-US\"/><a:t> is given slowly &amp; watched for an hour</a:t></a:r><a:r><a:rPr baseline=\"30000\"/><a:t>1</a:t></a:r><a:br/><a:fld id=\"x\"><a:t>3</a:t></a:fld><a:endParaRPr lang=\"en-US\"/>");
        let b = zip(&[entry("ppt/slides/slide10.xml", &p("<a:r><a:t>Last</a:t></a:r>")), entry("ppt/slides/slide2.xml", &one), entry("ppt/slideMasters/slideMaster1.xml", &p("<a:r><a:t>Click</a:t></a:r>"))]);
        let w = Word::open(&b, Kind::Pptx).unwrap();
        assert_eq!(w.passages(), ["<1>Lidocaine</1> is given slowly & watched for an hour", "Last"]);
        let out = w.join(&|i, _| (i == 0).then(|| "Tiêm thật chậm <1>lidocain</1> rồi theo dõi sát người bệnh ít nhất trong vòng một giờ".into()), true, "vi").unwrap().unwrap();
        let e = unzip(&out).unwrap();
        let s = e[1].text().unwrap();
        parse(&s).unwrap();
        assert!(s.contains("<a:r><a:rPr lang=\"vi-VN\" b=\"1\"><a:solidFill/></a:rPr><a:t>lidocain</a:t></a:r>"), "{s}");
        assert!(s.contains("<a:bodyPr wrap=\"square\"><a:normAutofit fontScale=\"") && s.ends_with("<a:t>3</a:t></a:fld><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp></p:sld>"), "{s}");
        assert!(!s.contains('\u{2}') && s.contains("baseline=\"30000\"/><a:t>1</a:t>"));
        assert_eq!((e[0].text().unwrap(), e[2].text().unwrap()), (p("<a:r><a:t>Last</a:t></a:r>"), p("<a:r><a:t>Click</a:t></a:r>")));
    }

    /// A .docx with one part.
    pub fn docx(body: &str) -> Vec<u8> {
        let mk = entry;
        zip(&[mk("word/styles.xml", r#"<w:lang w:val="en-US" w:eastAsia="x"/>"#), mk("word/document.xml", body)])
    }

    fn body_of(b: &[u8]) -> String {
        unzip(b).unwrap()[1].text().unwrap()
    }

    #[test]
    fn a_paragraph_is_one_short_passage() {
        let w = Word::open(&docx(BODY), Kind::Docx).unwrap();
        assert_eq!(w.passages(), ["Chest tube & care", "Give <1>lidocaine</1> 10 mL, see <2>the guide</2>.", "Dose", "Methods", "Outer", "In the box"]);
        assert_eq!(parse(BODY).map(|n| { let mut s = String::new(); write_nodes(&n, &mut s); s }).unwrap(), BODY);
        assert!(w.join(&|_, _| None, false, "vi").unwrap().is_none());
    }

    #[test]
    fn the_translation_keeps_format_links_and_notes() {
        let vi = ["Dẫn lưu & chăm sóc", "Xem <2>hướng dẫn</2>, tiêm <1>lidocain</1> 10 mL.", "Liều", "Phương pháp", "Ngoài", "Trong khung"];
        let out = Word::open(&docx(BODY), Kind::Docx).unwrap().join(&|i, _| Some(vi[i].into()), false, "vi").unwrap().unwrap();
        let s = body_of(&out);
        parse(&s).unwrap();
        assert!(s.contains("Dẫn lưu &amp; chăm sóc") && s.contains(r#"<w:bookmarkStart w:id="0"/>"#));
        assert!(s.contains(r#"<w:hyperlink r:id="r1"><w:r><w:rPr><w:u/></w:rPr><w:t xml:space="preserve">hướng dẫn</w:t></w:r></w:hyperlink>"#), "{s}");
        assert!(s.contains(r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">lidocain</w:t></w:r>"#));
        assert_eq!(s.matches("footnoteReference").count(), 1);
        // The contents line keeps its number, tabs and page.
        let toc = &s[s.find("TOC").unwrap()..];
        assert!(toc.find("1.2").unwrap() < toc.find("Phương pháp").unwrap() && toc.find("Phương pháp").unwrap() < toc.find("PAGEREF").unwrap());
        assert_eq!(s.matches("w:anchor").count(), 1);
        assert!(s.contains("Trong khung") && s.contains("> Ngoài<") && !s.contains("In the box") && s.contains("12.5"));
        assert_eq!(unzip(&out).unwrap()[0].text().unwrap(), r#"<w:lang w:val="vi-VN" w:eastAsia="x"/>"#);
    }

    #[test]
    fn lost_markers_and_two_languages() {
        let w = || Word::open(&docx(BODY), Kind::Docx).unwrap();
        // The AI dropped every marker: the words stay, so does the note mark.
        let s = body_of(&w().join(&|i, _| (i == 1).then(|| "Tiêm <9>10 mL".into()), false, "vi").unwrap().unwrap());
        parse(&s).unwrap();
        assert!(s.contains("Tiêm ") && !s.contains("&lt;9") && s.contains("footnoteReference"));
        let s = body_of(&w().join(&|_, t| Some(format!("VI {t}")), true, "vi").unwrap().unwrap());
        parse(&s).unwrap();
        assert!(s.contains("Dose") && s.contains("VI Dose") && s.find("Dose") < s.find("VI Dose"));
        assert_eq!((s.matches("footnoteReference").count(), s.matches(r#"w:id="1""#).count(), s.matches("<w:pict>").count()), (1, 1, 1));
    }
}
