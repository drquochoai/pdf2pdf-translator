//! Remove the original text from the page itself, not just paint over it.
//!
//! The vision model's boxes are approximate: often the first line of a paragraph,
//! or a heading, falls just outside its box, and the old text showed through. This
//! module reads the real text runs of each page from the PDF content stream
//! (position, size, visibility), then:
//!
//! 1. **snaps** every translated block to the runs it belongs to (a missed first
//!    line, a heading just above), and records the true font size; and
//! 2. **strips** those runs from the content stream (also inside form XObjects),
//!    so the old text is gone from the output: not visible, not selectable, not
//!    searchable. Figure labels that are not translated are left alone.
//!
//! Scanned pages have no visible text runs; their blocks are still covered with
//! the background colour by `compose` (invisible OCR text, if any, is removed).
//! Pages this module cannot read safely (rotated, encrypted, unparsable) simply
//! keep the old cover-only behaviour.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::page::PageResult;

/// One text-showing operation, in page points (top-left origin, y down).
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Run {
    /// Start of the baseline.
    pub x: f32,
    pub y: f32,
    /// Font size in page points.
    pub size: f32,
    /// Estimated advance width (rough: no font metrics for CID fonts).
    pub w: f32,
    /// Drawn with a visible rendering mode (not 3/7: OCR layers are invisible).
    pub visible: bool,
    /// Glyphs shown (to weigh how much text a line carries).
    #[serde(default)]
    pub chars: u32,
    /// odt-agent: the font is bold (name or weight of the font dictionary;
    /// Type1 fonts give no weight to the text-layer reader).
    #[serde(default)]
    pub bold: bool,
    /// odt-agent: the font is a sans-serif face (by name).
    #[serde(default)]
    pub sans: bool,
}

type M = [f64; 6];
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a × b` (apply `a` first, then `b`), PDF row-vector convention.
fn mul(a: &M, b: &M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn num(o: &Object) -> f64 {
    match o {
        Object::Integer(i) => *i as f64,
        Object::Real(r) => *r as f64,
        _ => 0.0,
    }
}

fn mat(ops: &[Object]) -> Option<M> {
    (ops.len() == 6).then(|| {
        [
            num(&ops[0]),
            num(&ops[1]),
            num(&ops[2]),
            num(&ops[3]),
            num(&ops[4]),
            num(&ops[5]),
        ]
    })
}

#[derive(Clone)]
struct FontInfo {
    two_byte: bool,
    first: i64,
    widths: Vec<f32>,
    /// Type0 fonts: glyph widths by CID (`/W` of the descendant font) and the default.
    cid_widths: Arc<HashMap<u32, f32>>,
    dw: f32,
    bold: bool,
    sans: bool,
}

impl FontInfo {
    /// Advance in text-space units (1/1000 em) of a string, plus glyph count and spaces.
    fn measure(&self, s: &[u8]) -> (f64, usize, usize) {
        if self.two_byte {
            let n = s.len() / 2;
            let mut w = 0.0;
            let mut spaces = 0;
            for c in s.chunks_exact(2) {
                let cid = u16::from_be_bytes([c[0], c[1]]) as u32;
                w += self.cid_widths.get(&cid).copied().unwrap_or(self.dw) as f64;
                if cid == 32 {
                    spaces += 1;
                }
            }
            return (w, n, spaces);
        }
        let mut w = 0.0;
        let mut spaces = 0;
        for &b in s {
            if b == b' ' {
                spaces += 1;
            }
            let i = b as i64 - self.first;
            w += if i >= 0 && (i as usize) < self.widths.len() && self.widths[i as usize] > 0.0 {
                self.widths[i as usize] as f64
            } else {
                500.0
            };
        }
        (w, s.len(), spaces)
    }
}

#[derive(Clone)]
struct State {
    ctm: M,
    font: Option<FontInfo>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    tr: i64,
}

impl State {
    fn new(ctm: M) -> Self {
        Self {
            ctm,
            font: None,
            size: 0.0,
            tc: 0.0,
            tw: 0.0,
            th: 1.0,
            tl: 0.0,
            tr: 0,
        }
    }
}

/// Per-page lookups shared by the walk.
struct Walker<'a> {
    doc: &'a Document,
    /// PDF user space → page points (top-left origin).
    base: M,
    runs: Vec<Run>,
    /// Run ids (walk order) to remove; empty during analysis.
    drop: &'a HashSet<usize>,
    /// New objects created while stripping (forms with text removed).
    pending: Vec<(ObjectId, Object)>,
    next_id: u32,
    depth: u32,
    /// Fonts already read, by (resources, name).
    fonts: HashMap<(usize, Vec<u8>), Option<FontInfo>>,
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Object> {
    doc.dereference(o).ok().map(|(_, o)| o)
}

fn dict_of<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match deref(doc, o)? {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn font_info(doc: &Document, res: &Dictionary, name: &[u8]) -> Option<FontInfo> {
    let fonts = dict_of(doc, res.get(b"Font").ok()?)?;
    let f = dict_of(doc, fonts.get(name).ok()?)?;
    let two_byte = f
        .get(b"Subtype")
        .ok()
        .and_then(|s| s.as_name().ok())
        .is_some_and(|n| n == b"Type0");
    let first = f.get(b"FirstChar").ok().map(num).unwrap_or(0.0) as i64;
    let widths = f
        .get(b"Widths")
        .ok()
        .and_then(|w| deref(doc, w))
        .and_then(|w| w.as_array().ok())
        .map(|a| {
            a.iter()
                .map(|x| num(deref(doc, x).unwrap_or(x)) as f32)
                .collect()
        })
        .unwrap_or_default();
    let (cid_widths, dw) = if two_byte {
        cid_widths(doc, f)
    } else {
        (HashMap::new(), 0.0)
    };
    let (bold, sans) = font_style(doc, f);
    Some(FontInfo {
        two_byte,
        first,
        widths,
        cid_widths: Arc::new(cid_widths),
        dw,
        bold,
        sans,
    })
}

/// Bold / sans-serif from the font dictionary: the base font name (subset
/// prefix dropped) and the descriptor's weight (Type0: the descendant's).
fn font_style(doc: &Document, f: &Dictionary) -> (bool, bool) {
    let mut name = f
        .get(b"BaseFont")
        .ok()
        .and_then(|n| n.as_name().ok())
        .map(|n| String::from_utf8_lossy(n).to_ascii_lowercase())
        .unwrap_or_default();
    if let Some((_, rest)) = name.split_once('+') {
        name = rest.to_string();
    }
    let desc = f
        .get(b"FontDescriptor")
        .ok()
        .and_then(|d| dict_of(doc, d))
        .or_else(|| {
            let d = f.get(b"DescendantFonts").ok().and_then(|a| deref(doc, a))?;
            let first = d.as_array().ok()?.first()?;
            dict_of(doc, dict_of(doc, first)?.get(b"FontDescriptor").ok()?)
        });
    let weight = desc
        .and_then(|d| d.get(b"FontWeight").ok())
        .map(num)
        .unwrap_or(0.0);
    style_of_name(&name, weight)
}

fn style_of_name(name: &str, weight: f64) -> (bool, bool) {
    // "TimesNRMT-Bold", "Minion-Semibold", "Arial,Bold", "HelveticaNeue-Heavy",
    // "MyriadPro-Bd"; "-BoldItalic" too.
    let tail = name.rsplit(['-', ',']).next().unwrap_or("");
    let bold = weight >= 600.0
        || ["bold", "black", "heavy", "semibold", "demi", "extrab", "ultrab"]
            .iter()
            .any(|w| name.contains(w))
        || matches!(tail, "bd" | "sb" | "bdit" | "sbit" | "blk" | "hv")
        // odt-agent: LaTeX's own names: LinLibertineTB, LinBiolinumTB(O),
        // LinLibertineTZ (semibold), CMBX10, SFBX1000, CMSSBX10, NimbusRomNo9L-Medi.
        || ((name.contains("libertine") || name.contains("biolinum"))
            && ["tb", "tbo", "tbi", "tz", "tzi"].iter().any(|t| name.ends_with(t)))
        || ["cmbx", "sfbx", "ecbx", "lmbx", "cmssbx", "cmb10"].iter().any(|w| name.starts_with(w))
        || tail == "medi" || tail == "mediital";
    let sans = [
        "arial", "helvetica", "sans", "frutiger", "myriad", "univers", "gill", "verdana",
        "tahoma", "calibri", "segoe", "futura", "optima", "avenir", "franklin", "syntax",
        "rotis", "officina", "akzidenz", "trebuchet", "lucida", "dinpro", "din-", "corbel",
        "candara", "biolinum", "cmss", "sfss", "lmss", "roboto", "opensans", "lato", "source sans", "sourcesans", "meta",
    ]
    .iter()
    .any(|w| name.contains(w));
    (bold, sans)
}

/// `/W` and `/DW` of a Type0 font's descendant: `[c [w1 w2 …] c1 c2 w …]`.
/// Real widths make line extents exact (the old 550/1000 em guess was off by
/// up to a third for narrow or wide fonts).
fn cid_widths(doc: &Document, f: &Dictionary) -> (HashMap<u32, f32>, f32) {
    let mut out = HashMap::new();
    let desc = f
        .get(b"DescendantFonts")
        .ok()
        .and_then(|d| deref(doc, d))
        .and_then(|d| d.as_array().ok())
        .and_then(|a| a.first())
        .and_then(|d| dict_of(doc, d));
    let Some(desc) = desc else {
        return (out, 550.0);
    };
    let dw = desc.get(b"DW").ok().map(num).unwrap_or(1000.0) as f32;
    let w = desc
        .get(b"W")
        .ok()
        .and_then(|w| deref(doc, w))
        .and_then(|w| w.as_array().ok());
    if let Some(w) = w {
        let mut i = 0;
        while i < w.len() {
            let first = num(deref(doc, &w[i]).unwrap_or(&w[i])) as u32;
            match w.get(i + 1).and_then(|x| deref(doc, x)) {
                Some(Object::Array(list)) => {
                    for (k, x) in list.iter().enumerate() {
                        out.insert(first + k as u32, num(deref(doc, x).unwrap_or(x)) as f32);
                    }
                    i += 2;
                }
                Some(last) if i + 2 < w.len() => {
                    let last = num(last) as u32;
                    let width = num(deref(doc, &w[i + 2]).unwrap_or(&w[i + 2])) as f32;
                    for c in first..=last.min(first + 65_535) {
                        out.insert(c, width);
                    }
                    i += 3;
                }
                _ => break,
            }
        }
    }
    (out, dw)
}

fn is_show(op: &str) -> bool {
    matches!(op, "Tj" | "TJ" | "'" | "\"")
}

/// What to do with one show operation in the output.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Keep,
    Drop,
    /// Removed, but its advance is still needed by a kept run after it on the
    /// same line: drawn with rendering mode 3 (invisible).
    Hide,
}

impl Walker<'_> {
    /// Walk one content stream. Returns the new operations when something was
    /// removed (`None` = unchanged) and the resources to use with them.
    fn walk(
        &mut self,
        ops: &[Operation],
        res: &Dictionary,
        ctm: M,
    ) -> (Option<Vec<Operation>>, Option<Dictionary>) {
        let mut st = State::new(ctm);
        let mut stack: Vec<State> = Vec::new();
        let (mut tm, mut tlm) = (ID, ID);
        // Pass 1: positions and fates of every show op.
        let mut fates: Vec<Fate> = vec![Fate::Keep; ops.len()];
        let mut chain: Vec<usize> = Vec::new();
        // odt-agent: TJ operators only partly removed, with what is left of them.
        let mut partly: HashMap<usize, Vec<Object>> = HashMap::new();
        let mut forms: Vec<(usize, M)> = Vec::new();
        let close_chain = |chain: &mut Vec<usize>, fates: &mut Vec<Fate>| {
            if let Some(last_kept) = chain.iter().rposition(|&i| fates[i] == Fate::Keep) {
                for &i in &chain[..last_kept] {
                    if fates[i] == Fate::Drop {
                        fates[i] = Fate::Hide;
                    }
                }
            }
            chain.clear();
        };
        for (i, op) in ops.iter().enumerate() {
            let a = &op.operands;
            match op.operator.as_str() {
                "q" => stack.push(st.clone()),
                "Q" => {
                    if let Some(s) = stack.pop() {
                        st = s;
                    }
                }
                "cm" => {
                    if let Some(m) = mat(a) {
                        st.ctm = mul(&m, &st.ctm);
                    }
                }
                "BT" => {
                    tm = ID;
                    tlm = ID;
                    close_chain(&mut chain, &mut fates);
                }
                "ET" => close_chain(&mut chain, &mut fates),
                "Tf" if a.len() == 2 => {
                    st.size = num(&a[1]);
                    st.font = a[0].as_name().ok().and_then(|n| {
                        // Parsing a font's width table on every Tf is slow on long books.
                        let k = (res as *const Dictionary as usize, n.to_vec());
                        if let Some(f) = self.fonts.get(&k) {
                            return f.clone();
                        }
                        let f = font_info(self.doc, res, n);
                        self.fonts.insert(k, f.clone());
                        f
                    });
                }
                "Tc" if a.len() == 1 => st.tc = num(&a[0]),
                "Tw" if a.len() == 1 => st.tw = num(&a[0]),
                "Tz" if a.len() == 1 => st.th = num(&a[0]) / 100.0,
                "TL" if a.len() == 1 => st.tl = num(&a[0]),
                "Tr" if a.len() == 1 => st.tr = num(&a[0]) as i64,
                "Td" | "TD" if a.len() == 2 => {
                    let (tx, ty) = (num(&a[0]), num(&a[1]));
                    if op.operator == "TD" {
                        st.tl = -ty;
                    }
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, tx, ty], &tlm);
                    tm = tlm;
                    close_chain(&mut chain, &mut fates);
                }
                "Tm" => {
                    if let Some(m) = mat(a) {
                        tlm = m;
                        tm = m;
                    }
                    close_chain(&mut chain, &mut fates);
                }
                "T*" => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.tl], &tlm);
                    tm = tlm;
                    close_chain(&mut chain, &mut fates);
                }
                "Do" if self.depth < 4 => {
                    forms.push((i, st.ctm));
                }
                o if is_show(o) => {
                    if o == "'" || o == "\"" {
                        if o == "\"" && a.len() == 3 {
                            st.tw = num(&a[0]);
                            st.tc = num(&a[1]);
                        }
                        tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -st.tl], &tlm);
                        tm = tlm;
                        close_chain(&mut chain, &mut fates);
                    }
                    // Origin and size in page points.
                    let trm = mul(&tm, &st.ctm);
                    let page = mul(&trm, &self.base);
                    let size = (st.size * (page[2] * page[2] + page[3] * page[3]).sqrt()) as f32;
                    let xscale = (page[0] * page[0] + page[1] * page[1]).sqrt();
                    // Advance in text space.
                    let font = st.font.clone().unwrap_or(FontInfo {
                        two_byte: false,
                        first: 0,
                        widths: Vec::new(),
                        cid_widths: Arc::new(HashMap::new()),
                        dw: 550.0,
                        bold: false,
                        sans: false,
                    });
                    let mut adv = 0.0;
                    let mut glyphs = 0usize;
                    let run = |from: f64, to: f64, glyphs: usize| Run {
                        x: (page[4] + from * page[0]) as f32,
                        y: (page[5] + from * page[1]) as f32,
                        size,
                        w: ((to - from) * xscale) as f32,
                        visible: !matches!(st.tr, 3 | 7),
                        chars: glyphs as u32,
                        bold: font.bold || st.tr == 2,
                        sans: font.sans,
                    };
                    // odt-agent: LaTeX prints a table row (or a header's two ends)
                    // as one TJ with wide jumps between the cells. Each part
                    // counts as its own run, so one cell can go and the others
                    // stay. Only with real widths: a removed part leaves a jump
                    // of its exact width.
                    let unit = st.size * st.th / 1000.0;
                    let exact = unit.abs() > 1e-9 && (font.two_byte || !font.widths.is_empty());
                    // (start, end, glyphs, first element, one past the last)
                    let mut parts: Vec<(f64, f64, usize, usize, usize)> = Vec::new();
                    let measure = |s: &[u8], glyphs: &mut usize| {
                        let (w, n, sp) = font.measure(s);
                        *glyphs += n;
                        (w / 1000.0 * st.size + n as f64 * st.tc + sp as f64 * st.tw) * st.th
                    };
                    match o {
                        "TJ" => {
                            let els = a.first().and_then(|x| x.as_array().ok());
                            let (mut from, mut first, mut seen) = (0.0, 0, 0);
                            for (k, el) in els.into_iter().flatten().enumerate() {
                                match el {
                                    Object::String(s, _) => adv += measure(s, &mut glyphs),
                                    other => {
                                        let n = num(other);
                                        if exact && n < -800.0 && glyphs > seen {
                                            parts.push((from, adv, glyphs - seen, first, k));
                                            seen = glyphs;
                                            adv -= n * unit;
                                            (from, first) = (adv, k + 1);
                                        } else {
                                            adv -= n * unit;
                                            if exact && glyphs == seen {
                                                // A jump before any text: the part starts after it.
                                                (from, first) = (adv, k + 1);
                                            }
                                        }
                                    }
                                }
                            }
                            if glyphs > seen {
                                parts.push((from, adv, glyphs - seen, first, els.map_or(0, |e| e.len())));
                            }
                        }
                        _ => {
                            if let Some(Object::String(s, _)) = a.last() {
                                adv += measure(s, &mut glyphs);
                            }
                        }
                    }
                    let id = self.runs.len();
                    if parts.len() > 1 {
                        for p in &parts {
                            self.runs.push(run(p.0, p.1, p.2));
                        }
                        let gone = (0..parts.len()).filter(|k| self.drop.contains(&(id + k))).count();
                        if gone == parts.len() {
                            fates[i] = Fate::Drop;
                        } else if gone > 0 {
                            let mut els = a[0].as_array().cloned().unwrap_or_default();
                            for (k, p) in parts.iter().enumerate() {
                                if self.drop.contains(&(id + k)) {
                                    for e in &mut els[p.3..p.4] {
                                        *e = Object::Integer(0);
                                    }
                                    els[p.3] = Object::Real((-(p.1 - p.0) / unit) as f32);
                                }
                            }
                            partly.insert(i, els);
                        }
                    } else {
                        // With a jump before the text the start is the text's.
                        let (from, to) = parts.first().map_or((0.0, adv), |p| (p.0, p.1));
                        self.runs.push(run(from, to, glyphs));
                        if self.drop.contains(&id) {
                            fates[i] = Fate::Drop;
                        }
                    }
                    tm = mul(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], &tm);
                    chain.push(i);
                }
                _ => {}
            }
        }
        close_chain(&mut chain, &mut fates);

        // Form XObjects: walk inside them in place (same run numbering both passes).
        let mut new_names: HashMap<usize, Vec<u8>> = HashMap::new();
        let mut xobj_add: Vec<(Vec<u8>, ObjectId)> = Vec::new();
        let xobjects = res.get(b"XObject").ok().and_then(|x| dict_of(self.doc, x));
        for (i, ctm) in forms {
            let Some(name) = ops[i].operands.first().and_then(|n| n.as_name().ok()) else {
                continue;
            };
            let Some(Ok(id)) = xobjects
                .and_then(|x| x.get(name).ok())
                .map(|o| o.as_reference())
            else {
                continue;
            };
            let Ok(Object::Stream(s)) = self.doc.get_object(id) else {
                continue;
            };
            if s.dict.get(b"Subtype").ok().and_then(|t| t.as_name().ok())
                != Some(b"Form".as_slice())
            {
                continue;
            }
            let matrix = s
                .dict
                .get(b"Matrix")
                .ok()
                .and_then(|m| deref(self.doc, m))
                .and_then(|m| m.as_array().ok())
                .and_then(|m| mat(m))
                .unwrap_or(ID);
            let Ok(data) = s
                .decompressed_content()
                .or_else(|_| Ok::<_, ()>(s.content.clone()))
            else {
                continue;
            };
            let Ok(content) = Content::decode(&data) else {
                continue;
            };
            let own = s
                .dict
                .get(b"Resources")
                .ok()
                .and_then(|r| dict_of(self.doc, r))
                .cloned()
                .unwrap_or_else(|| res.clone());
            self.depth += 1;
            let (changed, new_res) = self.walk(&content.operations, &own, mul(&matrix, &ctm));
            self.depth -= 1;
            if let Some(new_ops) = changed {
                let mut dict = s.dict.clone();
                dict.remove(b"Filter");
                dict.remove(b"DecodeParms");
                dict.remove(b"Length");
                if let Some(r) = new_res {
                    dict.set("Resources", Object::Dictionary(r));
                }
                let bytes = Content {
                    operations: new_ops,
                }
                .encode()
                .unwrap_or_default();
                let mut stream = Stream::new(dict, bytes);
                let _ = stream.compress();
                let nid = (self.next_id, 0);
                self.next_id += 1;
                self.pending.push((nid, Object::Stream(stream)));
                let nm = format!("ODTx{}", nid.0).into_bytes();
                xobj_add.push((nm.clone(), nid));
                new_names.insert(i, nm);
            }
        }

        let changed = fates.iter().any(|f| *f != Fate::Keep) || !new_names.is_empty() || !partly.is_empty();
        if !changed {
            return (None, None);
        }
        // Pass 2: emit.
        let mut out = Vec::with_capacity(ops.len());
        let mut tr = 0i64;
        for (i, op) in ops.iter().enumerate() {
            if op.operator == "Tr" {
                tr = op.operands.first().map(num).unwrap_or(0.0) as i64;
            }
            if let Some(nm) = new_names.get(&i) {
                out.push(Operation::new("Do", vec![Object::Name(nm.clone())]));
                continue;
            }
            if let Some(els) = partly.remove(&i) {
                out.push(Operation::new("TJ", vec![Object::Array(els)]));
                continue;
            }
            match fates[i] {
                Fate::Keep => out.push(op.clone()),
                Fate::Hide => {
                    out.push(Operation::new("Tr", vec![Object::Integer(3)]));
                    out.push(op.clone());
                    out.push(Operation::new("Tr", vec![Object::Integer(tr)]));
                }
                Fate::Drop => match op.operator.as_str() {
                    "'" => out.push(Operation::new("T*", vec![])),
                    "\"" => {
                        let a = &op.operands;
                        if a.len() == 3 {
                            out.push(Operation::new("Tw", vec![a[0].clone()]));
                            out.push(Operation::new("Tc", vec![a[1].clone()]));
                        }
                        out.push(Operation::new("T*", vec![]));
                    }
                    _ => {}
                },
            }
        }
        let new_res = if xobj_add.is_empty() {
            None
        } else {
            let mut r = res.clone();
            let mut x = xobjects.cloned().unwrap_or_default();
            for (nm, id) in xobj_add {
                x.set(nm, Object::Reference(id));
            }
            r.set("XObject", Object::Dictionary(x));
            Some(r)
        };
        (Some(out), new_res)
    }
}

fn inherited<'a>(doc: &'a Document, page: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut d = doc.get_dictionary(page).ok()?;
    for _ in 0..32 {
        if let Ok(v) = d.get(key) {
            return deref(doc, v);
        }
        d = d
            .get(b"Parent")
            .ok()
            .and_then(|p| p.as_reference().ok())
            .and_then(|p| doc.get_dictionary(p).ok())?;
    }
    None
}

fn rect(o: Option<&Object>, doc: &Document) -> Option<[f64; 4]> {
    let a = o?.as_array().ok()?;
    if a.len() != 4 {
        return None;
    }
    let v: Vec<f64> = a.iter().map(|x| num(deref(doc, x).unwrap_or(x))).collect();
    Some([
        v[0].min(v[2]),
        v[1].min(v[3]),
        v[0].max(v[2]),
        v[1].max(v[3]),
    ])
}

/// User space → page points with top-left origin, or `None` for rotated pages.
fn page_base(doc: &Document, page: ObjectId) -> Option<M> {
    let rot = inherited(doc, page, b"Rotate").map(num).unwrap_or(0.0) as i64;
    if rot.rem_euclid(360) != 0 {
        return None;
    }
    let media = rect(inherited(doc, page, b"MediaBox"), doc)?;
    let crop = rect(inherited(doc, page, b"CropBox"), doc).unwrap_or(media);
    let x0 = crop[0].max(media[0]);
    let y1 = crop[3].min(media[3]);
    Some([1.0, 0.0, 0.0, -1.0, -x0, y1])
}

fn page_resources(doc: &Document, page: ObjectId) -> Dictionary {
    inherited(doc, page, b"Resources")
        .and_then(|r| match r {
            Object::Dictionary(d) => Some(d.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn walk_page<'a>(
    doc: &'a Document,
    page: ObjectId,
    drop: &'a HashSet<usize>,
    next_id: u32,
) -> Option<(Walker<'a>, Option<Vec<Operation>>, Option<Dictionary>)> {
    let base = page_base(doc, page)?;
    let content = Content::decode(&doc.get_page_content(page).ok()?).ok()?;
    let res = page_resources(doc, page);
    let mut w = Walker {
        doc,
        base,
        runs: Vec::new(),
        drop,
        pending: Vec::new(),
        next_id,
        depth: 0,
        fonts: HashMap::new(),
    };
    let (ops, new_res) = w.walk(&content.operations, &res, ID);
    Some((w, ops, new_res))
}

fn load(bytes: &[u8]) -> Option<Document> {
    let doc = Document::load_mem(bytes).ok()?;
    (!doc.is_encrypted()).then_some(doc)
}

/// odt-agent: the document parsed once, then the runs of one page at a time.
pub struct Analyzer {
    doc: Document,
    ids: std::collections::BTreeMap<u32, ObjectId>,
}

impl Analyzer {
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let doc = load(bytes)?;
        let ids = doc.get_pages();
        Some(Analyzer { doc, ids })
    }

    /// Text runs of one page (0-based).
    pub fn runs(&self, p: usize) -> Option<Vec<Run>> {
        let &id = self.ids.get(&(p as u32 + 1))?;
        walk_page(&self.doc, id, &HashSet::new(), u32::MAX).map(|(w, _, _)| w.runs)
    }

    /// Runs of many pages on `threads` threads (the document is shared).
    pub fn runs_many(&self, pages: &[usize], threads: usize) -> HashMap<usize, Vec<Run>> {
        let chunk = pages.len().div_ceil(threads.max(1)).max(1);
        std::thread::scope(|sc| {
            let hs: Vec<_> = pages
                .chunks(chunk)
                .map(|c| sc.spawn(move || c.iter().filter_map(|&p| self.runs(p).map(|r| (p, r))).collect::<Vec<_>>()))
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        })
    }

    /// `strip` on the document already parsed (no second parse).
    pub fn strip(self, erase: &HashMap<usize, HashSet<usize>>) -> Option<Vec<u8>> {
        strip_doc(self.doc, erase, |_, _| {})
    }
}

/// Text runs of the given pages (0-based). Pages that cannot be read are absent.
pub fn analyze(bytes: &[u8], pages: &[usize]) -> HashMap<usize, Vec<Run>> {
    let mut out = HashMap::new();
    let Some(doc) = load(bytes) else {
        return out;
    };
    let ids = doc.get_pages();
    let none = HashSet::new();
    for &p in pages {
        let Some(&id) = ids.get(&(p as u32 + 1)) else {
            continue;
        };
        if let Some((w, _, _)) = walk_page(&doc, id, &none, u32::MAX) {
            out.insert(p, w.runs);
        }
    }
    out
}

/// Which runs belong to which block, after snapping. Also moves the block boxes.
#[derive(Debug, Default, Clone)]
pub struct Assignment {
    /// Run ids to remove from the page.
    pub erase: HashSet<usize>,
    /// Blocks whose visible original text was found (no cover needed once stripped).
    pub has_visible: HashSet<usize>,
    /// Share of the page's visible text (by glyphs, figure labels left out) that
    /// belongs to a translated block: 1.0 = every original line is replaced.
    /// Below ~0.85 the model skipped text or gave boxes that match nothing.
    pub coverage: f32,
    /// Visible glyphs of lines no block took (they stay in the original language).
    pub uncovered_chars: u32,
    /// Blocks the model gave that match no original line (not drawn).
    pub orphan_blocks: usize,
    /// How the model's boxes were corrected (shift/scale/swap), for the log.
    pub correction: Option<String>,
}

/// One printed line of the original page: neighbouring runs on one baseline.
#[derive(Debug, Clone)]
pub struct Line {
    pub runs: Vec<usize>,
    pub x0: f32,
    pub x1: f32,
    /// Top of the ascenders and bottom of the descenders (points, y down).
    pub top: f32,
    pub bot: f32,
    pub base: f32,
    pub size: f32,
    pub chars: u32,
    pub visible: bool,
}

/// Group runs into printed lines: same baseline (±0.3 em) and close enough on
/// the line (a gap wider than ~1.6 em is a column gap, a tab or a page number).
pub fn lines_of(runs: &[Run]) -> Vec<Line> {
    let order: Vec<usize> = (0..runs.len())
        .filter(|&i| {
            let r = &runs[i];
            r.size > 0.5 && r.x.is_finite() && r.y.is_finite() && (r.chars > 0 || r.w > 0.0)
        })
        .collect();
    let gut = gutters(runs, &order);
    lines_with(runs, order, &gut)
}

fn run_x1(r: &Run) -> f32 {
    r.x + if r.w > 0.0 {
        r.w
    } else {
        0.5 * r.size * r.chars.max(1) as f32
    }
}

/// Column gutters: strips of the page width, between text on both sides, that
/// (almost) no run crosses. Two-column books often leave only ~1 em between the
/// columns, which is less than the gap allowed inside a line, so without this a
/// left-column line and the right-column line on the same baseline become one
/// line — then one block swallows text of the other column.
pub fn gutters(runs: &[Run], order: &[usize]) -> Vec<(f32, f32)> {
    if order.len() < 12 {
        return Vec::new();
    }
    let x0 = order
        .iter()
        .map(|&i| runs[i].x)
        .fold(f32::MAX, f32::min)
        .max(0.0);
    let x1 = order
        .iter()
        .map(|&i| run_x1(&runs[i]))
        .fold(f32::MIN, f32::max);
    if !(x1 - x0).is_finite() || x1 - x0 <= 40.0 || x1 - x0 > 20_000.0 {
        return Vec::new();
    }
    let n = (x1 - x0).ceil() as usize + 1;
    // Glyphs over each point of the width, and lines (baselines) crossing it.
    let mut ink = vec![0f32; n];
    for &i in order {
        let r = &runs[i];
        let (a, b) = (
            ((r.x - x0).max(0.0)) as usize,
            ((run_x1(r) - x0).max(0.0) as usize).min(n - 1),
        );
        let per = r.chars.max(1) as f32 / (b + 1 - a.min(b)) as f32;
        for v in ink.iter_mut().take(b + 1).skip(a.min(b)) {
            *v += per;
        }
    }
    let total: f32 = ink.iter().sum();
    let mut sizes: Vec<f32> = order.iter().map(|&i| runs[i].size).collect();
    sizes.sort_by(f32::total_cmp);
    let em = sizes[sizes.len() / 2];
    // Ink of a well-filled point of the width: a gutter has almost none.
    let mut filled: Vec<f32> = ink.iter().copied().filter(|v| *v > 0.0).collect();
    filled.sort_by(f32::total_cmp);
    let typical = filled.get(filled.len() / 2).copied().unwrap_or(0.0);
    let empty = (0.04 * typical).max(0.0);
    let mut out = Vec::new();
    let mut k = 0;
    let mut left = 0.0;
    while k < n {
        if ink[k] <= empty {
            let start = k;
            let mut gap_ink = 0.0;
            while k < n && ink[k] <= empty {
                gap_ink += ink[k];
                k += 1;
            }
            let (ga, gb) = (x0 + start as f32, x0 + k as f32);
            let right = total - left - gap_ink;
            // Wide enough to be a gutter, narrow enough not to be a margin,
            // with real text on both sides.
            if gb - ga >= 0.5 * em
                && gb - ga <= 8.0 * em
                && left >= 0.15 * total
                && right >= 0.15 * total
            {
                out.push((ga, gb));
            }
            left += gap_ink;
        } else {
            left += ink[k];
            k += 1;
        }
    }
    out
}

fn lines_with(runs: &[Run], mut order: Vec<usize>, gut: &[(f32, f32)]) -> Vec<Line> {
    order.sort_by(|&a, &b| {
        runs[a]
            .y
            .total_cmp(&runs[b].y)
            .then(runs[a].x.total_cmp(&runs[b].x))
    });
    let mut lines: Vec<Line> = Vec::new();
    for i in order {
        let r = &runs[i];
        let s = r.size;
        let rw = if r.w > 0.0 {
            r.w
        } else {
            0.5 * s * r.chars.max(1) as f32
        };
        let rx1 = r.x + rw;
        let found = lines.iter_mut().rev().take(40).find(|l| {
            (l.base - r.y).abs() <= 0.3 * l.size.max(s)
                && r.x >= l.x0 - 0.6 * s
                && r.x - l.x1 <= 1.6 * s.max(l.size)
                && (l.size / s - 1.0).abs() < 0.6
                // Never across a column gutter.
                && !gut.iter().any(|g| l.x1 <= g.0 + 1.0 && r.x >= g.1 - 1.0)
        });
        match found {
            Some(l) => {
                l.runs.push(i);
                l.x0 = l.x0.min(r.x);
                l.x1 = l.x1.max(rx1);
                l.top = l.top.min(r.y - 0.8 * s);
                l.bot = l.bot.max(r.y + 0.24 * s);
                l.chars += r.chars.max(1);
                l.visible |= r.visible;
                // Size of the line = size of most of its glyphs.
                if r.chars as f32 > l.chars as f32 * 0.5 {
                    l.size = s;
                }
            }
            None => lines.push(Line {
                runs: vec![i],
                x0: r.x,
                x1: rx1,
                top: r.y - 0.8 * s,
                bot: r.y + 0.24 * s,
                base: r.y,
                size: s,
                chars: r.chars.max(1),
                visible: r.visible,
            }),
        }
    }
    lines
}

/// A correction of the model's boxes: optionally read as [x0,y0,x1,y1]
/// (small models swap the axes), then scaled and shifted.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fix {
    swap: bool,
    sy: f32,
    dy: f32,
    dx: f32,
}

const NO_FIX: Fix = Fix {
    swap: false,
    sy: 1.0,
    dy: 0.0,
    dx: 0.0,
};

fn boxes_with(result: &PageResult, f: Fix) -> Vec<[f32; 4]> {
    let (w, h) = (result.width_pt.max(1.0), result.height_pt.max(1.0));
    result
        .blocks
        .iter()
        .map(|b| {
            let [a, c, d, e] = b.bbox;
            let (y0, x0, y1, x1) = if f.swap { (c, a, e, d) } else { (a, c, d, e) };
            [
                x0 / 1000.0 * w + f.dx,
                y0 / 1000.0 * h * f.sy + f.dy,
                x1 / 1000.0 * w + f.dx,
                y1 / 1000.0 * h * f.sy + f.dy,
            ]
        })
        .collect()
}

/// How much of a line lies in a box: vertical share × horizontal share, with a
/// little vertical tolerance (boxes are drawn around ink, lines include leading).
fn overlap(l: &Line, b: &[f32; 4]) -> f32 {
    let tol = 0.25 * l.size;
    let v = ((l.bot).min(b[3] + tol) - (l.top).max(b[1] - tol)).max(0.0) / (l.bot - l.top).max(0.1);
    let hz = ((l.x1).min(b[2]) - (l.x0).max(b[0])).max(0.0) / (l.x1 - l.x0).max(0.1);
    v.min(1.0) * hz.min(1.0)
}

/// Glyphs of the text lines the boxes would cover (the score of a correction).
fn score(lines: &[Line], boxes: &[[f32; 4]], use_box: &[bool]) -> f32 {
    let mut s = 0.0;
    let mut used = vec![false; boxes.len()];
    for l in lines.iter().filter(|l| l.visible) {
        let mut best = (0.0f32, usize::MAX);
        for (i, b) in boxes.iter().enumerate() {
            if !use_box[i] {
                continue;
            }
            let o = overlap(l, b);
            if o > best.0 {
                best = (o, i);
            }
        }
        if best.0 >= 0.35 {
            s += best.0 * l.chars as f32;
            used[best.1] = true;
        }
    }
    // A correction that leaves many boxes on empty paper is worse.
    let empty = used
        .iter()
        .zip(use_box)
        .filter(|(u, e)| **e && !**u)
        .count();
    s - empty as f32 * 3.0
}

/// Find the correction of the model's boxes that lays them best over the real
/// lines: as given; axes swapped; shifted up/down by up to 15 % of the page,
/// scaled ±8 %, shifted sideways ±4 %. Kept only when clearly better.
fn best_fix(result: &PageResult, lines: &[Line], use_box: &[bool]) -> (Fix, f32, f32) {
    let h = result.height_pt.max(1.0);
    let w = result.width_pt.max(1.0);
    let base = score(lines, &boxes_with(result, NO_FIX), use_box);
    let threshold = base * 1.08 + 4.0;
    // Even a perfect correction cannot score more than one point per glyph.
    let ceiling: f32 = lines.iter().filter(|l| l.visible).map(|l| l.chars as f32).sum();
    if ceiling <= threshold {
        return (NO_FIX, base, base);
    }
    let mut best = (NO_FIX, base);
    'search: for swap in [false, true] {
        for sy in [0.92f32, 0.96, 1.0, 1.04, 1.08] {
            // Scale around the middle of the page so the shift search stays centred.
            let centre = 0.5 * h * (1.0 - sy);
            for k in -38i32..=38 {
                let dy = centre + k as f32 * 0.004 * h;
                for dxk in [-2i32, -1, 0, 1, 2] {
                    let f = Fix {
                        swap,
                        sy,
                        dy,
                        dx: dxk as f32 * 0.02 * w,
                    };
                    if f == NO_FIX {
                        continue;
                    }
                    let sc = score(lines, &boxes_with(result, f), use_box);
                    if sc > best.1 {
                        best = (f, sc);
                        if sc >= ceiling {
                            break 'search;
                        }
                    }
                }
            }
        }
    }
    // Small gains are noise: keep the model's boxes unless clearly better.
    if best.1 > threshold {
        (best.0, base, best.1)
    } else {
        (NO_FIX, base, base)
    }
}

/// Snap the blocks of a page to its printed lines and decide which runs to erase.
///
/// 1. The page's runs are grouped into lines (exact positions from the PDF).
/// 2. The model's boxes are corrected as a whole when they are shifted, scaled
///    or have swapped axes (`best_fix`).
/// 3. Every line goes to the block that covers most of it; a line just outside
///    any block (a missed first line) goes to the nearest block of its column.
/// 4. A block's box becomes exactly the union of its lines: the translation is
///    printed where the original was, never on a neighbour. Blocks matching no
///    line are not drawn. Lines no block took keep their original text.
///
/// Idempotent: on a page snapped before, the boxes already sit on the lines.
pub fn snap(result: &mut PageResult, runs: &[Run], translate_figure_text: bool) -> Assignment {
    if result.from_text {
        return snap_exact(result, runs);
    }
    let (w, h) = (result.width_pt.max(1.0), result.height_pt.max(1.0));
    let lines = lines_of(runs);
    let visible_chars: u32 = lines.iter().filter(|l| l.visible).map(|l| l.chars).sum();
    // A text layer worth trusting: some visible lines with real glyphs.
    let text_page = lines.iter().filter(|l| l.visible).count() >= 3 && visible_chars >= 40;
    let erasable: Vec<bool> = result
        .blocks
        .iter()
        .map(|b| (b.kind != "figure_text" || translate_figure_text) && !b.text.trim().is_empty())
        .collect();
    let mut a = Assignment {
        coverage: 1.0,
        ..Default::default()
    };
    let fix = if text_page {
        let (f, before, after) = best_fix(result, &lines, &erasable);
        if f != NO_FIX {
            a.correction = Some(format!(
                "{}dịch {:+.0}pt dọc, {:+.0}pt ngang, tỉ lệ {:.2} (phủ {:.0} → {:.0} ký tự)",
                if f.swap { "đảo trục x/y, " } else { "" },
                f.dy,
                f.dx,
                f.sy,
                before.max(0.0),
                after
            ));
        }
        f
    } else {
        NO_FIX
    };
    let boxes = boxes_with(result, fix);
    // Lines inside a figure whose labels stay untranslated.
    let kept_label = |l: &Line| {
        let (cx, cy) = ((l.x0 + l.x1) / 2.0, (l.top + l.bot) / 2.0);
        boxes
            .iter()
            .zip(&erasable)
            .any(|(b, e)| !e && cx >= b[0] && cx <= b[2] && cy >= b[1] && cy <= b[3])
    };
    let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let mut owner: Vec<Option<usize>> = vec![None; lines.len()];
    for (li, l) in lines.iter().enumerate() {
        if kept_label(l) {
            continue;
        }
        let mut best: Option<(f32, f32, usize)> = None; // (overlap, -area, block)
        for (bi, b) in boxes.iter().enumerate() {
            if !erasable[bi] {
                continue;
            }
            let o = overlap(l, b);
            if o < 0.3 {
                continue;
            }
            let cand = (o, -area(b), bi);
            if best.is_none_or(|x| (cand.0, cand.1) > (x.0, x.1)) {
                best = Some(cand);
            }
        }
        owner[li] = best.map(|x| x.2);
    }
    // Missed lines: just above/below a block of the same column and type size.
    for _ in 0..2 {
        let mut changed = false;
        for li in 0..lines.len() {
            if owner[li].is_some() || kept_label(&lines[li]) {
                continue;
            }
            let l = &lines[li];
            let mut best: Option<(f32, usize)> = None;
            for (lj, o) in owner.iter().enumerate() {
                let Some(bi) = *o else { continue };
                let m = &lines[lj];
                let gap = (m.top - l.bot).max(l.top - m.bot);
                let hz = (l.x1.min(m.x1) - l.x0.max(m.x0)) / (l.x1 - l.x0).max(0.1);
                let same_size = (m.size / l.size - 1.0).abs() < 0.12;
                if gap <= 0.6 * l.size && hz >= 0.5 && same_size && best.is_none_or(|b| gap < b.0) {
                    best = Some((gap, bi));
                }
            }
            if let Some((_, bi)) = best {
                owner[li] = Some(bi);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Boxes = union of their lines.
    let mut per_block: HashMap<usize, Vec<usize>> = HashMap::new();
    for (li, o) in owner.iter().enumerate() {
        if let Some(bi) = o {
            per_block.entry(*bi).or_default().push(li);
        }
    }
    let mut covered = 0u32;
    let mut counted = 0u32;
    for (li, l) in lines.iter().enumerate() {
        if !l.visible || kept_label(l) {
            continue;
        }
        counted += l.chars;
        if owner[li].is_some() {
            covered += l.chars;
        }
    }
    if text_page && counted > 0 {
        a.coverage = covered as f32 / counted as f32;
        a.uncovered_chars = counted - covered;
    }
    let mut final_boxes: Vec<Option<[f32; 4]>> = vec![None; result.blocks.len()];
    for (bi, ls) in &per_block {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &li in ls {
            let l = &lines[li];
            b[0] = b[0].min(l.x0);
            b[1] = b[1].min(l.top);
            b[2] = b[2].max(l.x1);
            b[3] = b[3].max(l.bot);
            for &ri in &l.runs {
                a.erase.insert(ri);
                if runs[ri].visible {
                    a.has_visible.insert(*bi);
                }
            }
        }
        final_boxes[*bi] = Some(b);
    }
    // Free space to the right of each box, up to the next text on those lines
    // (another block, a page number, the other column) or the page's text edge.
    // The text area's right edge: the widest line, or the mirror of the left
    // margin (a page of short lines still has the usual right margin).
    let left_margin = lines
        .iter()
        .filter(|l| l.visible)
        .map(|l| l.x0)
        .fold(f32::MAX, f32::min);
    let text_right = lines
        .iter()
        .filter(|l| l.visible)
        .map(|l| l.x1)
        .fold(0.0f32, f32::max)
        .max(if left_margin < w / 2.0 {
            w - left_margin
        } else {
            0.0
        })
        .min(w - 18.0);
    // odt-agent: pictures and kept text on the right stop a widening line too.
    let obst = result.obstacles.clone();
    for bi in 0..result.blocks.len() {
        let blk = &mut result.blocks[bi];
        match final_boxes[bi] {
            Some(b) => {
                let mut limit = text_right.max(b[2]);
                for (li, l) in lines.iter().enumerate() {
                    if owner[li] == Some(bi) || l.bot <= b[1] + 0.5 || l.top >= b[3] - 0.5 {
                        continue;
                    }
                    if l.x0 >= b[2] - 0.5 {
                        limit = limit.min(l.x0 - 0.8 * l.size);
                    }
                }
                for (bj, other) in final_boxes.iter().enumerate() {
                    let Some(o) = other else { continue };
                    if bj == bi || o[3] <= b[1] + 0.5 || o[1] >= b[3] - 0.5 {
                        continue;
                    }
                    if o[0] >= b[2] - 0.5 {
                        limit = limit.min(o[0] - 6.0);
                    }
                }
                blk.bbox = [
                    (b[1] / h * 1000.0).clamp(0.0, 1000.0),
                    (b[0] / w * 1000.0).clamp(0.0, 1000.0),
                    (b[3] / h * 1000.0).clamp(0.0, 1000.0),
                    (b[2] / w * 1000.0).clamp(0.0, 1000.0),
                ];
                for o in &obst {
                    if o[3] > b[1] + 0.5 && o[1] < b[3] - 0.5 && o[0] >= b[2] - 0.5 {
                        limit = limit.min(o[0] - 6.0);
                    }
                }
                blk.room_x1 = (limit.max(b[2]) / w * 1000.0).clamp(blk.bbox[3], 1000.0);
                let ls = &per_block[&bi];
                let mut sizes: Vec<f32> = ls.iter().map(|&li| lines[li].size).collect();
                sizes.sort_by(|x, y| x.total_cmp(y));
                blk.src_size = sizes[sizes.len() / 2];
                blk.lines = ls.len() as u32;
                blk.skip = false;
            }
            None => {
                if text_page && erasable[bi] {
                    // Points at nothing printed: drawing it would cover other text.
                    blk.skip = true;
                    a.orphan_blocks += 1;
                } else {
                    blk.skip = false;
                }
                blk.room_x1 = 0.0;
            }
        }
    }
    a
}

/// Boxes measured from the PDF's own text: they stay exactly where they are.
/// A run of the original is removed when it starts inside a translated box;
/// text the model returned unchanged (references, names) is not in the result,
/// so its original stays untouched.
fn snap_exact(result: &mut PageResult, runs: &[Run]) -> Assignment {
    let (w, h) = (result.width_pt.max(1.0), result.height_pt.max(1.0));
    let mut a = Assignment {
        coverage: if result.coverage >= 0.0 {
            result.coverage
        } else {
            1.0
        },
        ..Default::default()
    };
    let rects: Vec<[f32; 4]> = result
        .blocks
        .iter()
        .map(|b| {
            [
                b.bbox[1] / 1000.0 * w,
                b.bbox[0] / 1000.0 * h,
                b.bbox[3] / 1000.0 * w,
                b.bbox[2] / 1000.0 * h,
            ]
        })
        .collect();
    let mut needs_cover: HashSet<usize> = HashSet::new();
    for (ri, r) in runs.iter().enumerate() {
        if r.size <= 0.0 || !r.x.is_finite() || !r.y.is_finite() {
            continue;
        }
        // A point just inside the start of the run, half an x-height up (for
        // turned text, the start point itself).
        let (px, py) = (
            r.x + 0.3 * r.size.min(run_x1(r) - r.x).max(0.0),
            r.y - 0.3 * r.size,
        );
        let m = 0.15 * r.size;
        let inside = |b: &[f32; 4], x: f32, y: f32, m: f32| {
            x >= b[0] - m && x <= b[2] + m && y >= b[1] - m && y <= b[3] + m
        };
        // odt-agent: the loose second try (baseline near a box) never takes a
        // line that sits in text kept in the original language or in a
        // picture (`obstacles`): it erased a kept name just above a
        // translated box and nothing was drawn in its place.
        let kept = result
            .obstacles
            .iter()
            .any(|o| inside(o, px, py, 0.0));
        let hit = rects.iter().position(|b| inside(b, px, py, m)).or_else(|| {
            if kept {
                return None;
            }
            rects
                .iter()
                .position(|b| inside(b, r.x, r.y, 0.35 * r.size))
        });
        if let Some(bi) = hit {
            let b = rects[bi];
            // One text operator that runs on past the box (a table row written
            // as one string): removing it would remove the other cells too.
            // Keep it, and cover the box instead.
            let upright = result.blocks[bi].rot == 0;
            if upright && run_x1(r) > b[2] + 1.5 * r.size {
                needs_cover.insert(bi);
                continue;
            }
            a.erase.insert(ri);
            if r.visible {
                a.has_visible.insert(bi);
            }
        }
    }
    for bi in &needs_cover {
        a.has_visible.remove(bi);
    }
    // Free space to the right: never into the next column (any box starting to
    // the right, at any height), nor past the right edge of the page's text.
    let text_right = rects
        .iter()
        .map(|b| b[2])
        .fold(0.0f32, f32::max)
        .min(w - 18.0);
    let obst = result.obstacles.clone();
    for (bi, blk) in result.blocks.iter_mut().enumerate() {
        let b = rects[bi];
        let mut limit = text_right.max(b[2]);
        // odt-agent: a table cell looks only along its own row (the next
        // table down starts further left and is no column boundary).
        let cell = blk.kind == "table_cell";
        // odt-agent: the caller's room (`room_x1` set from the block's own
        // column) is the bound; then only what is not above the block (and,
        // for one line, within a line under it) stops it. Table cells above
        // a heading ("Notch-1" over "Veins") squeezed it to half its size.
        let given = blk.room_x1 / 1000.0 * w;
        let column_known = given > b[2] + 0.5;
        if column_known {
            limit = limit.min(given);
        }
        let line = (b[3] - b[1]).max(1.0);
        let in_way = |o: &[f32; 4]| {
            !column_known || (o[3] > b[1] + 0.5 && (blk.lines > 1 || o[1] < b[3] + 1.3 * line))
        };
        for (bj, o) in rects.iter().enumerate() {
            let row = o[1] < b[3] - 0.5 && o[3] > b[1] + 0.5;
            if bj != bi && o[0] >= b[2] - 0.5 && (row || (!cell && in_way(o))) {
                limit = limit.min(o[0] - 6.0);
            }
        }
        // Text left untranslated (references…) is not in `rects`: the page's
        // original lines to the right count too.
        for r in runs {
            if r.size > 0.0 && r.x >= b[2] - 0.5 && r.y > b[1] && r.y - r.size < b[3] {
                limit = limit.min(r.x - 0.8 * r.size);
            }
        }
        for o in &obst {
            if o[3] > b[1] + 0.5 && o[1] < b[3] - 0.5 && o[0] >= b[2] - 0.5 {
                limit = limit.min(o[0] - 6.0);
            }
        }
        blk.room_x1 = (limit.max(b[2]) / w * 1000.0).clamp(blk.bbox[3], 1000.0);
        blk.skip = false;
    }
    a
}

/// Rewrite the PDF with the given runs removed from the given pages.
/// Returns `None` when the file cannot be rewritten safely (caller falls back to covers).
pub fn strip(bytes: &[u8], erase: &HashMap<usize, HashSet<usize>>) -> Option<Vec<u8>> {
    strip_with_progress(bytes, erase, |_, _| {})
}

pub(crate) fn strip_with_progress(
    bytes: &[u8],
    erase: &HashMap<usize, HashSet<usize>>,
    progress: impl Fn(usize, usize),
) -> Option<Vec<u8>> {
    strip_doc(load(bytes)?, erase, progress)
}

fn strip_doc(
    mut doc: Document,
    erase: &HashMap<usize, HashSet<usize>>,
    progress: impl Fn(usize, usize),
) -> Option<Vec<u8>> {
    let ids = doc.get_pages();
    let mut changed = false;
    let mut pages: Vec<_> = erase.iter().filter(|(_, s)| !s.is_empty()).collect();
    pages.sort_by_key(|(p, _)| **p);
    for (done, (&p, drop)) in pages.iter().copied().enumerate() {
        if done % 10 == 0 {
            progress(done, pages.len());
        }
        let Some(&id) = ids.get(&(p as u32 + 1)) else {
            continue;
        };
        let next = doc.max_id + 1;
        let Some((w, Some(ops), new_res)) = walk_page(&doc, id, drop, next) else {
            continue;
        };
        let pending = w.pending;
        for (oid, obj) in pending {
            doc.objects.insert(oid, obj);
            doc.max_id = doc.max_id.max(oid.0);
        }
        let Ok(bytes) = (Content { operations: ops }).encode() else {
            continue;
        };
        let mut stream = Stream::new(Dictionary::new(), bytes);
        let _ = stream.compress();
        let cid = doc.add_object(Object::Stream(stream));
        if let Ok(pd) = doc.get_dictionary_mut(id) {
            pd.set("Contents", Object::Reference(cid));
            if let Some(r) = new_res {
                pd.set("Resources", Object::Dictionary(r));
            }
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    progress(pages.len(), pages.len());
    let mut out = Vec::new();
    doc.save_to(&mut out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(x: f32, y: f32, chars: u32) -> Run {
        Run {
            x,
            y,
            size: 10.0,
            w: 5.0 * chars as f32,
            visible: true,
            chars,
            bold: false,
            sans: false,
        }
    }

    #[test]
    fn font_names_give_weight_and_family() {
        assert_eq!(style_of_name("timesnrmt-bold", 0.0), (true, false));
        assert_eq!(style_of_name("timesnrmt-roman", 400.0), (false, false));
        assert_eq!(style_of_name("arial,bolditalic", 0.0), (true, true));
        assert_eq!(style_of_name("myriadpro-bd", 0.0), (true, true));
        assert_eq!(style_of_name("minionpro-regular", 700.0), (true, false));
    }

    /// A table row written as one TJ: each cell is a run; removing one leaves
    /// the others where they were.
    #[test]
    fn cells_of_one_operator_come_apart() {
        let doc = Document::new();
        let mut font = Dictionary::new();
        font.set("Type", Object::Name(b"Font".to_vec()));
        font.set("Subtype", Object::Name(b"Type1".to_vec()));
        font.set("BaseFont", Object::Name(b"ABCDEF+LinLibertineTB".to_vec()));
        font.set("FirstChar", Object::Integer(0));
        font.set("Widths", Object::Array(vec![Object::Integer(500); 128]));
        let mut fonts = Dictionary::new();
        fonts.set("F1", Object::Dictionary(font));
        let mut res = Dictionary::new();
        res.set("Font", Object::Dictionary(fonts));
        let walk = |ops: &[Operation], drop: &HashSet<usize>| {
            let mut w = Walker { doc: &doc, base: ID, runs: Vec::new(), drop, pending: Vec::new(), next_id: 1, depth: 0, fonts: HashMap::new() };
            let out = w.walk(ops, &res, ID).0;
            (w.runs, out)
        };
        let src = b"BT /F1 10 Tf 100 50 Td [(User)-20(dep)-3000(E1)-1000(Ads)]TJ ( tail) Tj ET";
        let ops = Content::decode(src).unwrap().operations;
        let (runs, none) = walk(&ops, &HashSet::new());
        assert!(none.is_none());
        let xs: Vec<f32> = runs.iter().map(|r| r.x).collect();
        assert_eq!(xs, [100.0, 165.2, 185.2, 200.2]);
        assert!(runs.iter().all(|r| r.bold));
        let (_, out) = walk(&ops, &HashSet::from([0, 2]));
        let (left, _) = walk(&out.unwrap(), &HashSet::new());
        let xs: Vec<f32> = left.iter().map(|r| (r.x * 10.0).round() / 10.0).collect();
        assert_eq!(xs, [165.2, 200.2]);
    }

    /// Two columns 12 pt apart (narrower than the gap allowed inside a line),
    /// same baselines: every line stays in its column. Words of a justified
    /// line still make one line.
    #[test]
    fn narrow_gutter_keeps_columns_apart() {
        let mut runs = Vec::new();
        for k in 0..30 {
            let y = 100.0 + 12.0 * k as f32;
            // Left column 44–244, words with ~4 pt spaces.
            let mut x = 44.0;
            while x < 230.0 {
                runs.push(run(x, y, 6));
                x += 34.0;
            }
            runs.push(run(214.0 + 0.0, y, 6)); // last word ends at 244
                                               // Right column from 256.
            let mut x = 256.0;
            while x < 430.0 {
                runs.push(run(x, y, 6));
                x += 34.0;
            }
        }
        let lines = lines_of(&runs);
        assert!(
            lines.iter().all(|l| l.x1 <= 245.0 || l.x0 >= 255.0),
            "a line crosses the gutter"
        );
        assert_eq!(lines.len(), 60);
        // One column only: no gutter is invented in the gaps between words.
        let single: Vec<Run> = runs.iter().filter(|r| r.x < 250.0).cloned().collect();
        assert_eq!(lines_of(&single).len(), 30);
    }
}
