//! Output PDF: the original page is embedded as vector graphics (figures, tables,
//! lines stay pixel-perfect), each text block is covered with its own background
//! colour and the translation is typeset into the same box.
//!
//! Learner notes: every term the model reported (`Block::terms`) gets a faint dotted
//! underline and a link annotation whose address carries the original term, so
//! hovering shows it in PDF viewers; the web viewer shows a real tooltip.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use krilla::action::LinkAction;
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::configure::{ConfigurationBuilder, PdfVersion};
use krilla::error::KrillaError;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Stroke, StrokeDash};
use krilla::pdf::{PdfDocument, PdfError};
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};
use krilla::{Document, SerializeSettings};
use serde::Serialize;

use crate::layout::{self, Align, Family, Fitted, Metrics};
use crate::page::{Block, PageResult};

/// The medical dictionary a term links to when links are turned on.
pub const MERRIAM_WEBSTER: &str = "https://www.merriam-webster.com/medical/{term}";

#[derive(Debug, Clone)]
pub struct ComposeOptions {
    pub family: Family,
    pub bilingual: bool,
    pub translate_figure_text: bool,
    /// Smallest allowed font size as a fraction of the original (e.g. 0.6).
    pub min_ratio: f32,
    /// Mark learner terms (dotted underline + hover link) in the PDF.
    pub term_marks: bool,
    /// Link target for a term; `{term}` is replaced by the URL-encoded original term.
    /// Empty: no link (the dotted underline only).
    pub term_link: String,
    /// Scanned pages: build a clean page (white, real text, the book's pictures
    /// cut out and put back) instead of covering text on the scan image.
    pub scan_clean: bool,
    /// Bookmarks of the output (pages are the original 0-based page numbers).
    pub outline: Vec<crate::outline::Mark>,
}

impl Default for ComposeOptions {
    fn default() -> Self {
        Self {
            family: Family::Serif,
            bilingual: false,
            translate_figure_text: false,
            min_ratio: 0.6,
            // Off by default: underlines and links get in the way of reading a
            // printed or phone PDF. The web viewer shows terms on hover anyway.
            term_marks: false,
            term_link: String::new(),
            scan_clean: true,
            outline: Vec::new(),
        }
    }
}

/// Where a learner term ended up on the page (points, top-left origin).
#[derive(Debug, Clone, Serialize)]
pub struct TermMark {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub vi: String,
    pub src: String,
}

/// One block after layout.
pub struct BlockPlan {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub bold: bool,
    /// Estimated font size of the original block.
    pub orig_size: f32,
    pub fitted: Fitted,
    pub marks: Vec<TermMark>,
    /// Turned text (90 / 270): `x, y, w, h` are in the turned frame (origin 0)
    /// and `page_box` is where the block is on the page.
    pub rot: u16,
    pub page_box: [f32; 4],
}

fn metrics(family: Family, bold: bool) -> &'static Metrics {
    static M: OnceLock<[Metrics; 4]> = OnceLock::new();
    let all = M.get_or_init(|| {
        [
            Metrics::with_symbols(layout::SERIF_REGULAR, false),
            Metrics::with_symbols(layout::SERIF_BOLD, true),
            Metrics::with_symbols(layout::SANS_REGULAR, false),
            Metrics::with_symbols(layout::SANS_BOLD, true),
        ]
    });
    let i = match family {
        Family::Serif => 0,
        Family::Sans => 2,
    } + bold as usize;
    &all[i]
}

/// odt-agent: the block's own face when known, else the document's.
fn family_of(b: &crate::page::Block, opts: &ComposeOptions) -> Family {
    match b.sans {
        Some(true) => Family::Sans,
        Some(false) => Family::Serif,
        None => opts.family,
    }
}

/// odt-agent: bullet, text and hanging indent of a list item; without one the
/// whole text at the edge of the box.
fn hung(b: &Block) -> (Option<char>, &str, f32) {
    let t = b.text.trim_start();
    let mut c = t.chars();
    match c.next() {
        Some(k) if b.hang > 0.0 && b.rot == 0 && crate::pdftext::is_bullet(k) => (Some(k), c.as_str().trim_start(), b.hang),
        _ => (None, &b.text, 0.0),
    }
}

fn norm_word(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Locate each term phrase among the placed words; one rectangle per line it spans.
fn find_marks(b: &Block, f: &Fitted, m: &Metrics, x: f32, y: f32) -> Vec<TermMark> {
    let mut flat: Vec<(usize, usize, String)> = Vec::new();
    for (li, line) in f.lines.iter().enumerate() {
        for (wi, w) in line.words.iter().enumerate() {
            flat.push((li, wi, norm_word(&w.text)));
        }
    }
    let mut out = Vec::new();
    for t in &b.terms {
        let needle: Vec<String> = layout::nfc(&t.vi)
            .split_whitespace()
            .map(norm_word)
            .filter(|w| !w.is_empty())
            .collect();
        if needle.is_empty() || needle.len() > flat.len() {
            continue;
        }
        let Some(start) = (0..=flat.len() - needle.len())
            .find(|&i| (0..needle.len()).all(|k| flat[i + k].2 == needle[k]))
        else {
            continue;
        };
        let span = &flat[start..start + needle.len()];
        let mut li = span[0].0;
        let mut first = span[0].1;
        let mut last = span[0].1;
        let mut push = |li: usize, a: usize, z: usize| {
            let line = &f.lines[li];
            let wa = &line.words[a];
            let wz = &line.words[z];
            let x0 = x + wa.dx;
            let x1 = x + wz.dx + m.width(&wz.text) * f.size;
            let base = y + line.baseline;
            out.push(TermMark {
                x0,
                y0: base - m.ascender * f.size,
                x1,
                y1: base + 0.25 * f.size,
                vi: t.vi.clone(),
                src: t.src.clone(),
            });
        };
        for &(l, w, _) in &span[1..] {
            if l != li {
                push(li, first, last);
                li = l;
                first = w;
            }
            last = w;
        }
        push(li, first, last);
    }
    out
}

/// Lay out every translated block of a page. Pure computation (no PDF).
/// Boxes measured from the PDF are exactly the original lines: a translation
/// one line longer has nowhere to go and runs into the next paragraph. Within
/// each column (blocks one under the other), a block that needs more lines at
/// its original type size gets them, and the blocks under it move down, as
/// far as the free space at the foot of the column allows (the page's text
/// bottom, or a picture / other block below). Returns (top, height) in points.
fn flow(r: &PageResult, opts: &ComposeOptions) -> Vec<Option<(f32, f32)>> {
    let (w, h) = (r.width_pt, r.height_pt);
    let n = r.blocks.len();
    let mut out = vec![None; n];
    if !r.from_text || n == 0 {
        return out;
    }
    let rect = |b: &Block| {
        [
            b.bbox[1] / 1000.0 * w,
            b.bbox[0] / 1000.0 * h,
            b.bbox[3] / 1000.0 * w,
            b.bbox[2] / 1000.0 * h,
        ]
    };
    let rects: Vec<[f32; 4]> = r.blocks.iter().map(rect).collect();
    let flows = |b: &Block| {
        b.rot == 0
            && !b.skip
            && matches!(
                b.kind.as_str(),
                "paragraph" | "list_item" | "footnote" | "heading" | "caption"
            )
    };
    // The foot of the text area: as far from the bottom as the text starts
    // from the top (footers and page numbers below stop it anyway).
    let text_top = rects.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
    let text_bottom = rects
        .iter()
        .map(|r| r[3])
        .fold(0.0f32, f32::max)
        .max(h - text_top.max(0.06 * h));
    // Columns: flowing blocks whose x ranges overlap mostly.
    let mut cols: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        if !flows(&r.blocks[i]) {
            continue;
        }
        let a = rects[i];
        let found = cols.iter().position(|c| {
            let b = rects[c[0]];
            let ov = a[2].min(b[2]) - a[0].max(b[0]);
            ov > 0.6 * (a[2] - a[0]).min(b[2] - b[0])
        });
        match found {
            Some(k) => cols[k].push(i),
            None => cols.push(vec![i]),
        }
    }
    // odt-agent: a column is cut into chains of blocks strictly one under the
    // other with nothing between them. Blocks side by side (a list of names
    // next to a list of places) stay in their boxes, and a table, picture or
    // kept original line between two paragraphs stops the push: before, the
    // limit was only looked for under the last block of the whole column and
    // a growing paragraph slid over a table in the middle of it.
    let mut chains: Vec<Vec<usize>> = Vec::new();
    for c in cols.iter_mut() {
        c.sort_by(|&a, &b| rects[a][1].total_cmp(&rects[b][1]));
        let side_by_side = |i: usize| {
            c.iter().any(|&j| {
                j != i
                    && rects[j][1] < rects[i][3] - 1.0
                    && rects[i][1] < rects[j][3] - 1.0
            })
        };
        // A short block on one row with something beside it (a place next
        // to a name, a label next to its value) keeps its row: moved down
        // alone it would no longer line up.
        let in_row = |i: usize| {
            let a = rects[i];
            r.blocks[i].lines <= 2
                && rects
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| !c.contains(j))
                    .map(|(_, o)| o)
                    .chain(r.obstacles.iter())
                    .any(|o| (o[1] - a[1]).abs() < 2.0 && (o[2] <= a[0] || o[0] >= a[2]))
        };
        let fixed: Vec<usize> = c
            .iter()
            .copied()
            .filter(|&i| side_by_side(i) || in_row(i))
            .collect();
        let mut cur: Vec<usize> = Vec::new();
        for &i in c.iter().filter(|i| !fixed.contains(i)) {
            if let Some(&prev) = cur.last() {
                let (x0, x1) = (rects[prev][0].min(rects[i][0]), rects[prev][2].max(rects[i][2]));
                let (top, bot) = (rects[prev][3] - 0.5, rects[i][1] + 0.5);
                let between = |o: &[f32; 4]| o[1] >= top && o[3] <= bot && o[0] < x1 && o[2] > x0;
                let blocked = rects
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != prev && j != i && between(o))
                    || r.obstacles.iter().any(between);
                if blocked {
                    chains.push(std::mem::take(&mut cur));
                }
            }
            cur.push(i);
        }
        if !cur.is_empty() {
            chains.push(cur);
        }
    }
    for c in &chains {
        // What is under each block of the chain (other blocks, pictures,
        // kept text) limits how far it may go down: each block, not only the
        // last one (a name beside the last paragraph is under that paragraph).
        let below = |t: usize| {
            let rc = rects[c[t]];
            let under = |o: &[f32; 4]| o[1] >= rc[3] - 0.5 && o[0] < rc[2] && o[2] > rc[0];
            let mut limit = text_bottom;
            for (j, o) in rects.iter().enumerate() {
                if !c.contains(&j) && under(o) {
                    limit = limit.min(o[1] - 3.0);
                }
            }
            // odt-agent: 5 pt clear of a rule or picture (3 pt read as touching).
            for o in r.obstacles.iter().filter(|o| under(o)) {
                limit = limit.min(o[1] - 5.0);
            }
            limit
        };
        // Lines each block needs at its own size.
        let extra: Vec<f32> = c
            .iter()
            .map(|&i| {
                let b = &r.blocks[i];
                let rc = rects[i];
                let size = b.src_size.max(3.5);
                let m = metrics(family_of(b, opts), b.bold);
                // odt-agent: same widening rule as `plan_page` (short lines may use
                // the free space on their right), or a heading that fits on one
                // widened line is counted as two and pushes the page down.
                let align = Align::parse(&b.align);
                let room = ((b.room_x1 / 1000.0 * w) - rc[2]).max(0.0);
                let widen =
                    room > 2.0 && b.lines <= 2 && !matches!(align, Align::Center | Align::Right);
                let f = layout::fit(
                    m,
                    hung(b).1,
                    rc[2] - rc[0] - hung(b).2 + if widen { room } else { 0.0 },
                    1.0e6,
                    size,
                    1.0,
                    Align::parse(&b.align),
                );
                // odt-agent: at the block's own leading (as `layout::fit`
                // tries 1.2 down to 1.08 em): counted at 1.2 em, twelve lines
                // set at 1.14 em "grew" 7 pt and pushed the heading under
                // them onto its rule.
                let lead = if b.lines >= 2 {
                    ((rc[3] - rc[1] - 1.04 * size) / (b.lines - 1) as f32 / size).clamp(1.08, 1.2)
                } else {
                    1.2
                };
                let need = lead * size * f.lines.len().saturating_sub(1) as f32 + 1.05 * size;
                (need - (rc[3] - rc[1])).max(0.0)
            })
            .collect();
        let total: f32 = extra.iter().sum();
        if total <= 0.5 {
            continue;
        }
        // One share k of every block's need, the largest every block allows:
        // block t moves down by everything grown above it plus its own growth.
        let mut k = 1.0f32;
        let mut cum = 0.0;
        for t in 0..c.len() {
            cum += extra[t];
            if cum > 0.0 {
                let free = (below(t) - rects[c[t]][3]).max(0.0);
                k = k.min(free / cum);
            }
        }
        let mut shift = 0.0;
        for (t, &i) in c.iter().enumerate() {
            let rc = rects[i];
            let grow = extra[t] * k;
            out[i] = Some((rc[1] + shift, rc[3] - rc[1] + grow));
            shift += grow;
        }
    }
    out
}

pub fn plan_page(r: &PageResult, opts: &ComposeOptions) -> Vec<BlockPlan> {
    let (w, h) = (r.width_pt, r.height_pt);
    let flowed = flow(r, opts);
    // Size of body text on this page, from multi-line paragraphs. Single-line
    // boxes (page numbers, captions) overestimate size, so they are capped by it.
    let est = |b: &Block| {
        let bh = (b.bbox[2] - b.bbox[0]) / 1000.0 * h;
        let n = b.lines.max(1) as f32;
        bh / ((n - 1.0) * 1.18 + 0.95)
    };
    let mut body: Vec<f32> = r
        .blocks
        .iter()
        .filter(|b| b.lines >= 2 && matches!(b.kind.as_str(), "paragraph" | "list_item"))
        .map(est)
        .collect();
    body.sort_by(|a, b| a.total_cmp(b));
    let body_size = body.get(body.len() / 2).copied();

    let mut plans = Vec::new();
    for (i, b) in r.blocks.iter().enumerate() {
        if b.skip || (b.kind == "figure_text" && !opts.translate_figure_text) {
            continue;
        }
        let [y0, x0, y1, x1] = b.bbox;
        let page_box = [
            x0 / 1000.0 * w,
            y0 / 1000.0 * h,
            x1 / 1000.0 * w,
            y1 / 1000.0 * h,
        ];
        let turned = matches!(b.rot, 90 | 270);
        let (mut bx, mut by) = (page_box[0], page_box[1]);
        let (mut bw, mut bh) = (page_box[2] - page_box[0], page_box[3] - page_box[1]);
        if turned {
            // Laid out in the block's own frame: its width is along the text.
            (bx, by, bw, bh) = (0.0, 0.0, bh, bw);
        } else if let Some((top, height)) = flowed[i] {
            (by, bh) = (top, height);
        }
        if bw < 2.0 || bh < 2.0 {
            continue;
        }
        let mut orig = if b.src_size > 0.5 { b.src_size } else { est(b) };
        if b.src_size <= 0.5 && b.lines <= 1 && b.kind != "heading" {
            if let Some(body) = body_size {
                orig = orig.min(body);
            }
        }
        let m = metrics(family_of(b, opts), b.bold);
        let align = Align::parse(&b.align);
        // Short lines (contents, names, headings, captions) may widen into the
        // free space on their right instead of wrapping into a box made for one line.
        let room = (b.room_x1 - x1).max(0.0) / 1000.0 * w;
        let may_widen =
            !turned && room > 2.0 && b.lines <= 2 && !matches!(align, Align::Center | Align::Right);
        // odt-agent: the text of a list item hangs beside its bullet.
        let (_, text, hang) = hung(b);
        (bx, bw) = (bx + hang, bw - hang);
        let (fitted, bw) = fit_best(
            m,
            text,
            bw,
            bh,
            orig,
            opts.min_ratio,
            align,
            may_widen.then_some(room),
        );
        let marks = if opts.term_marks && !turned {
            find_marks(b, &fitted, m, bx, by)
        } else {
            Vec::new()
        };
        plans.push(BlockPlan {
            index: i,
            x: bx,
            y: by,
            w: bw,
            h: bh,
            bold: b.bold,
            orig_size: orig.clamp(3.5, 72.0),
            fitted,
            marks,
            rot: if turned { b.rot } else { 0 },
            page_box,
        });
    }
    harmonize(r, opts, &mut plans);
    plans
}

/// Fit a block: at its own width first; widened into free space when that
/// keeps a bigger type; and when it still overflows, smaller (down to 45 %)
/// rather than spilling onto the next block.
#[allow(clippy::too_many_arguments)]
fn fit_best(
    m: &Metrics,
    text: &str,
    w: f32,
    h: f32,
    orig: f32,
    min_ratio: f32,
    align: Align,
    room: Option<f32>,
) -> (Fitted, f32) {
    let mut best = (layout::fit(m, text, w, h, orig, min_ratio, align), w);
    if let Some(extra) = room {
        if best.0.overflow || best.0.size < orig * 0.97 {
            // Only as wide as the text needs.
            let wide = layout::fit(m, text, w + extra, h, orig, min_ratio, align);
            if !wide.overflow && (best.0.overflow || wide.size > best.0.size + 0.05) {
                let used = wide
                    .lines
                    .iter()
                    .filter_map(|l| l.words.last())
                    .map(|wd| wd.dx + m.width(&wd.text) * wide.size)
                    .fold(w, f32::max)
                    .min(w + extra);
                best = (wide, used);
            }
        }
    }
    if best.0.overflow {
        let smaller = layout::fit(m, text, best.1, h, orig, min_ratio.min(0.45), align);
        best.0 = smaller;
    }
    best
}

/// One type size for blocks that were the same size in the original (same kind,
/// weight and size): lines of a table of contents, a list of names, body
/// paragraphs. A block that fits at the group's usual size does not stay larger
/// than its neighbours; one that needs less stays smaller (no overflow).
fn harmonize(r: &PageResult, opts: &ComposeOptions, plans: &mut [BlockPlan]) {
    let key = |p: &BlockPlan| {
        let b = &r.blocks[p.index];
        (b.kind.clone(), b.bold, (p.orig_size * 2.0).round() as i32)
    };
    let mut groups: HashMap<(String, bool, i32), Vec<usize>> = HashMap::new();
    for (i, p) in plans.iter().enumerate() {
        if r.blocks[p.index].src_size > 0.5 {
            groups.entry(key(p)).or_default().push(i);
        }
    }
    for (k, idx) in groups.iter() {
        // odt-agent: table cells of one size harmonize from two cells on (not three);
        // a cell that would need less goes back to the AI to be shortened.
        let table = k.0 == "table_cell";
        if idx.len() < if table { 2 } else { 3 } {
            continue;
        }
        let mut sizes: Vec<f32> = idx.iter().map(|&i| plans[i].fitted.size).collect();
        sizes.sort_by(|a, b| a.total_cmp(b));
        let typical = sizes[sizes.len() / 2];
        for &i in idx {
            let p = &mut plans[i];
            if p.fitted.size > typical + 0.05 {
                let b = &r.blocks[p.index];
                let m = metrics(family_of(b, opts), b.bold);
                p.fitted = layout::fit(m, hung(b).1, p.w, p.h, typical, 1.0, Align::parse(&b.align));
                p.marks = if opts.term_marks {
                    find_marks(b, &p.fitted, m, p.x, p.y)
                } else {
                    Vec::new()
                };
            }
        }
    }
}

/// Blocks worth a "write it shorter" call, with the character budget to ask for.
///
/// A block qualifies when it overflows its box, or had to shrink below 85 % of the
/// original type size. The budget is the original length ±tolerance (as counted by
/// the model); without that count, it is scaled from how much of the text fits.
pub fn shorten_candidates(
    r: &PageResult,
    opts: &ComposeOptions,
    tolerance_pct: u32,
) -> Vec<(usize, usize)> {
    plan_page(r, opts)
        .into_iter()
        .filter(|p| p.fitted.overflow || p.fitted.size < p.orig_size * 0.85)
        .filter_map(|p| {
            let b = &r.blocks[p.index];
            let len = b.text.chars().count();
            let budget = if b.src_chars > 0 {
                (b.src_chars as f32 * (1.0 + tolerance_pct as f32 / 100.0)).floor() as usize
            } else {
                let lh = p.fitted.size * 1.12;
                let needed = lh * p.fitted.lines.len() as f32;
                let ratio = (p.h / needed.max(1.0)).clamp(0.2, 1.0) * (p.fitted.size / p.orig_size);
                (len as f32 * ratio * 0.92).floor() as usize
            };
            (budget < len).then_some((p.index, budget.max(8)))
        })
        .collect()
}

/// PDF bytes, overflowing pages, term marks per page.
type Built = (Vec<u8>, Vec<usize>, Vec<Vec<TermMark>>);

struct Fonts {
    /// [serif regular, serif bold, sans regular, sans bold]
    text: [Font; 4],
    sym_regular: Font,
    sym_bold: Font,
    math: Font,
}

impl Fonts {
    fn new() -> Self {
        let mk = |family: Family, bold: bool| {
            Font::new(layout::font_bytes(family, bold).into(), 0).expect("font nhúng")
        };
        Self {
            text: [
                mk(Family::Serif, false),
                mk(Family::Serif, true),
                mk(Family::Sans, false),
                mk(Family::Sans, true),
            ],
            sym_regular: Font::new(layout::SYMBOLS_REGULAR.into(), 0).expect("font ký hiệu"),
            sym_bold: Font::new(layout::SYMBOLS_BOLD.into(), 0).expect("font ký hiệu"),
            math: Font::new(layout::MATH.into(), 0).expect("font toán"),
        }
    }
    fn get(&self, family: Family, bold: bool) -> &Font {
        &self.text[(family == Family::Sans) as usize * 2 + bold as usize]
    }
}

fn fill(c: [u8; 3]) -> Fill {
    Fill {
        paint: rgb::Color::new(c[0], c[1], c[2]).into(),
        opacity: NormalizedF32::ONE,
        rule: FillRule::NonZero,
    }
}

fn encode_term(t: &str) -> String {
    let mut s = String::new();
    for b in t.trim().to_lowercase().bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' => s.push(b as char),
            b' ' => s.push_str("%20"),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// Typeset one translated page on top of the embedded original.
/// Returns (overflowed?, term marks).
fn overlay(
    surface: &mut Surface,
    r: &PageResult,
    fonts: &Fonts,
    opts: &ComposeOptions,
    no_cover: Option<&HashSet<usize>>,
) -> (bool, Vec<TermMark>) {
    let plans = plan_page(r, opts);
    let mut overflow = false;
    let mut marks = Vec::new();
    // odt-agent: every cover first, then every text: a cover drawn later can
    // no longer hide a neighbour's new text. Covers take both the original box
    // (where the old text is) and the planned box (where the new text goes).
    let pad = 1.2;
    for p in &plans {
        let b = &r.blocks[p.index];
        if no_cover.is_some_and(|s| s.contains(&p.index)) {
            continue;
        }
        let mut rects = Vec::new();
        if p.rot != 0 {
            let pb = p.page_box;
            rects.push(Rect::from_ltrb(pb[0] - pad, pb[1] - pad, pb[2] + pad, pb[3] + pad));
        } else {
            rects.push(Rect::from_xywh(p.x - pad, p.y - pad, p.w + 2.0 * pad, p.h + 2.0 * pad));
            let [y0, x0, y1, x1] = b.bbox;
            let (w, h) = (r.width_pt / 1000.0, r.height_pt / 1000.0);
            rects.push(Rect::from_ltrb(x0 * w - pad, y0 * h - pad, x1 * w + pad, y1 * h + pad));
        }
        for rect in rects.into_iter().flatten() {
            let mut pb = PathBuilder::new();
            pb.push_rect(rect);
            if let Some(path) = pb.finish() {
                surface.set_stroke(None);
                surface.set_fill(Some(fill(b.bg)));
                surface.draw_path(&path);
            }
        }
    }
    for p in plans {
        let b = &r.blocks[p.index];
        let font = fonts.get(family_of(b, opts), p.bold);
        overflow |= p.fitted.overflow;
        surface.set_fill(Some(fill(b.fg)));
        // Turned text: draw in the block's frame, turned onto its page box.
        let pb = p.page_box;
        let turn = match p.rot {
            90 => Some(Transform::from_row(0.0, -1.0, 1.0, 0.0, pb[0], pb[3])),
            270 => Some(Transform::from_row(0.0, 1.0, -1.0, 0.0, pb[2], pb[1])),
            _ => None,
        };
        if let Some(t) = turn {
            surface.push_transform(&t);
        }
        let m = metrics(family_of(b, opts), p.bold);
        let sym = if p.bold {
            &fonts.sym_bold
        } else {
            &fonts.sym_regular
        };
        if let ((Some(k), _, hang), Some(line)) = (hung(b), p.fitted.lines.first()) {
            surface.set_fill(Some(fill(b.bullet_fg.unwrap_or(b.fg))));
            let s = k.to_string();
            for (piece, face) in m.runs(&s) {
                let f = match face {
                    layout::Face::Text => font.clone(),
                    layout::Face::Symbols => sym.clone(),
                    layout::Face::Math => fonts.math.clone(),
                };
                let at = Point::from_xy(p.x - hang, p.y + line.baseline);
                surface.draw_text(at, f, p.fitted.size, piece, false, TextDirection::Auto);
            }
            surface.set_fill(Some(fill(b.fg)));
        }
        for line in &p.fitted.lines {
            for (i, word) in line.words.iter().enumerate() {
                // odt-agent: the space after a word is written too. Readers that
                // guess it from the gap join words ("ởngười") when searching.
                let gap = line.words.get(i + 1).is_some_and(|n| n.dx > word.dx + m.width(&word.text) * p.fitted.size + 0.05 * p.fitted.size);
                let spaced = if gap { format!("{} ", word.text) } else { word.text.clone() };
                // Symbols the text font lacks (≥, →, ≈…) come from the symbols font.
                let mut x = p.x + word.dx;
                for (piece, face) in m.runs(&spaced) {
                    surface.draw_text(
                        Point::from_xy(x, p.y + line.baseline),
                        match face {
                            layout::Face::Text => font.clone(),
                            layout::Face::Symbols => sym.clone(),
                            layout::Face::Math => fonts.math.clone(),
                        },
                        p.fitted.size,
                        piece,
                        false,
                        TextDirection::Auto,
                    );
                    x += m.width(piece) * p.fitted.size;
                }
            }
        }
        // Dotted underline under learner terms.
        for mk in &p.marks {
            let uy = mk.y1 - 0.08 * p.fitted.size;
            let mut pb = PathBuilder::new();
            pb.move_to(mk.x0, uy);
            pb.line_to(mk.x1, uy);
            if let Some(path) = pb.finish() {
                surface.set_fill(None);
                surface.set_stroke(Some(Stroke {
                    paint: rgb::Color::new(b.fg[0], b.fg[1], b.fg[2]).into(),
                    width: (p.fitted.size * 0.06).clamp(0.4, 0.9),
                    opacity: NormalizedF32::new(0.55).unwrap(),
                    dash: Some(StrokeDash {
                        array: vec![0.8, 1.4],
                        offset: 0.0,
                    }),
                    ..Default::default()
                }));
                surface.draw_path(&path);
                surface.set_stroke(None);
            }
        }
        if turn.is_some() {
            surface.pop();
        }
        marks.extend(p.marks);
    }
    (overflow, marks)
}

/// The bookmark tree: each mark goes under the last mark of a smaller level.
fn build_outline(
    marks: &[crate::outline::Mark],
    pages: &[usize],
    bilingual: bool,
    sizes: &[(f32, f32)],
) -> krilla::outline::Outline {
    use krilla::destination::XyzDestination;
    use krilla::outline::{Outline, OutlineNode};
    // A node and the path of its parents, built bottom-up at the end.
    struct N {
        node: OutlineNode,
        level: usize,
        kids: Vec<usize>,
    }
    let pos: HashMap<usize, usize> = pages.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    let mut all: Vec<N> = Vec::new();
    let mut roots: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for m in marks {
        let Some(&out) = pos.get(&m.page) else {
            continue;
        };
        let w = sizes.get(m.page).map(|s| s.0).unwrap_or(0.0);
        let x = if bilingual { w } else { 0.0 };
        let dest = XyzDestination::new(out, Point::from_xy(x, m.y.unwrap_or(0.0)));
        let i = all.len();
        all.push(N {
            node: OutlineNode::new(m.title.clone(), dest),
            level: m.level.max(1),
            kids: Vec::new(),
        });
        while stack
            .last()
            .is_some_and(|&t| all[t].level >= m.level.max(1))
        {
            stack.pop();
        }
        match stack.last() {
            Some(&parent) => all[parent].kids.push(i),
            None => roots.push(i),
        }
        stack.push(i);
    }
    // Children first (they come after their parent in `all`).
    let mut built: Vec<Option<OutlineNode>> = all.iter().map(|_| None).collect();
    for i in (0..all.len()).rev() {
        let mut node = all[i].node.clone();
        for &k in &all[i].kids {
            if let Some(c) = built[k].take() {
                node.push_child(c);
            }
        }
        built[i] = Some(node);
    }
    let mut outline = Outline::new();
    for r in roots {
        if let Some(n) = built[r].take() {
            outline.push_child(n.with_open(false));
        }
    }
    outline
}

/// A parsed source PDF, ready to embed pages from. Parse once, reuse (parsing
/// and hashing a 1000-page book for every preview page is what made previews slow).
#[derive(Clone)]
pub struct Source {
    doc: PdfDocument,
    sizes: Vec<(f32, f32)>,
}

impl Source {
    pub fn new(bytes: &[u8]) -> anyhow::Result<Self> {
        let pdf = krilla::pdf::Pdf::new(bytes.to_vec())
            .map_err(|e| anyhow::anyhow!("không mở được PDF để ghi: {e:?}"))?;
        let sizes = pdf.pages().iter().map(|p| p.render_dimensions()).collect();
        Ok(Self {
            doc: PdfDocument::new(Arc::new(pdf)),
            sizes,
        })
    }
}

/// What to draw: original pages, the same pages with old text removed, and which
/// blocks need no cover because their old text is gone.
struct Inputs<'a> {
    original: &'a Source,
    cleaned: Option<&'a Source>,
    no_cover: &'a HashMap<usize, HashSet<usize>>,
    /// Scanned pages built again on a white page: their pictures, cut out.
    clean: &'a HashMap<usize, Vec<crate::scanpage::Picture>>,
}

fn build(
    inp: &Inputs,
    pages: &[usize],
    results: &HashMap<usize, PageResult>,
    opts: &ComposeOptions,
    version: PdfVersion,
    progress: &dyn Fn(usize, usize),
) -> Result<Built, KrillaError> {
    let mut settings = SerializeSettings::default();
    if let Ok(cfg) = ConfigurationBuilder::new().with_version(version).finish() {
        settings.configuration = cfg;
    }
    let mut doc = Document::new_with(settings);
    let sizes = &inp.original.sizes;
    let translated = inp.cleaned.unwrap_or(inp.original);
    let fonts = Fonts::new();
    let mut overflow_pages = Vec::new();
    let mut all_marks = Vec::new();

    for (done, &idx) in pages.iter().enumerate() {
        if done % 10 == 0 {
            progress(done, pages.len());
        }
        let Some(&(w, h)) = sizes.get(idx) else {
            continue;
        };
        let page_w = if opts.bilingual { w * 2.0 } else { w };
        let Some(size) = Size::from_wh(page_w, h) else {
            continue;
        };
        let mut page = doc.start_page_with(PageSettings::new(size));
        let mut surface = page.surface();
        let orig_size = Size::from_wh(w, h).unwrap();
        let dx = if opts.bilingual { w } else { 0.0 };
        let has_result = results.contains_key(&idx);
        if opts.bilingual {
            surface.draw_pdf_page(&inp.original.doc, orig_size, idx);
            surface.push_transform(&Transform::from_translate(w, 0.0));
        }
        let clean = inp.clean.get(&idx).filter(|_| has_result);
        if let Some(pics) = clean {
            // A scan rebuilt: white page, the book's pictures where they were.
            for pic in pics {
                let Ok(img) = krilla::image::Image::from_jpeg(pic.jpeg.clone().into(), true) else {
                    continue;
                };
                let (pw, ph) = (pic.rect[2] - pic.rect[0], pic.rect[3] - pic.rect[1]);
                if let Some(sz) = Size::from_wh(pw, ph) {
                    surface.push_transform(&Transform::from_translate(pic.rect[0], pic.rect[1]));
                    surface.draw_image(img, sz);
                    surface.pop();
                }
            }
        } else {
            let src = if has_result { translated } else { inp.original };
            surface.draw_pdf_page(&src.doc, orig_size, idx);
        }
        let mut marks = Vec::new();
        if let Some(r) = results.get(&idx) {
            // Results were measured on the same page, but keep the real size.
            let mut r = PageResult {
                width_pt: w,
                height_pt: h,
                ..r.clone()
            };
            let all: HashSet<usize>;
            let skip = if clean.is_some() {
                // Nothing to cover on a white page; grey scan ink becomes black text.
                for b in &mut r.blocks {
                    let l = (b.fg[0] as u32 * 30 + b.fg[1] as u32 * 59 + b.fg[2] as u32 * 11) / 100;
                    let s = b.fg.iter().max().unwrap() - b.fg.iter().min().unwrap();
                    if l < 140 && s < 40 {
                        b.fg = [20, 20, 20];
                    }
                }
                all = (0..r.blocks.len()).collect();
                Some(&all)
            } else {
                inp.cleaned.and(inp.no_cover.get(&idx))
            };
            let (ov, m) = overlay(&mut surface, &r, &fonts, opts, skip);
            if ov {
                overflow_pages.push(idx);
            }
            marks = m;
        }
        if opts.bilingual {
            surface.pop();
        }
        surface.finish();
        for mk in marks.iter().filter(|_| !opts.term_link.is_empty()) {
            if let Some(rect) = Rect::from_ltrb(mk.x0 + dx, mk.y0, mk.x1 + dx, mk.y1) {
                let url = opts.term_link.replace("{term}", &encode_term(&mk.src));
                page.add_annotation(Annotation::new_link(
                    LinkAnnotation::new(rect, Target::Action(LinkAction::new(url).into())),
                    Some(format!("{} — {}", mk.vi, mk.src)),
                ));
            }
        }
        page.finish();
        all_marks.push(marks);
    }
    if !opts.outline.is_empty() {
        doc.set_outline(build_outline(&opts.outline, pages, opts.bilingual, sizes));
    }
    progress(pages.len(), pages.len());
    Ok((doc.finish()?, overflow_pages, all_marks))
}

fn build_any_version(
    inp: &Inputs,
    pages: &[usize],
    results: &HashMap<usize, PageResult>,
    opts: &ComposeOptions,
    progress: &dyn Fn(usize, usize),
) -> anyhow::Result<Built> {
    match build(inp, pages, results, opts, PdfVersion::Pdf17, progress) {
        Ok(v) => Ok(v),
        Err(KrillaError::Pdf(_, PdfError::VersionMismatch(v), _)) => {
            build(inp, pages, results, opts, v, progress)
                .map_err(|e| anyhow::anyhow!("lỗi ghi PDF: {e:?}"))
        }
        Err(e) => Err(anyhow::anyhow!("lỗi ghi PDF: {e:?}")),
    }
}

/// Build the translated PDF for `pages` (0-based). Pages without a result are
/// copied unchanged. `cleaned` is the same book with the old text of translated
/// blocks removed (see `strip`); `no_cover` lists, per page, the blocks whose old
/// text it removed. Returns the PDF bytes and the pages where text overflowed.
pub fn compose(
    original: &[u8],
    cleaned: Option<&[u8]>,
    no_cover: &HashMap<usize, HashSet<usize>>,
    pages: &[usize],
    results: &HashMap<usize, PageResult>,
    opts: &ComposeOptions,
) -> anyhow::Result<(Vec<u8>, Vec<usize>)> {
    compose_with(
        original,
        cleaned,
        no_cover,
        &HashMap::new(),
        pages,
        results,
        opts,
    )
}

/// `compose`, with scanned pages rebuilt clean (see `scanpage`).
pub fn compose_with(
    original: &[u8],
    cleaned: Option<&[u8]>,
    no_cover: &HashMap<usize, HashSet<usize>>,
    clean: &HashMap<usize, Vec<crate::scanpage::Picture>>,
    pages: &[usize],
    results: &HashMap<usize, PageResult>,
    opts: &ComposeOptions,
) -> anyhow::Result<(Vec<u8>, Vec<usize>)> {
    compose_with_progress(
        original,
        cleaned,
        no_cover,
        clean,
        pages,
        results,
        opts,
        &|_, _| {},
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compose_with_progress(
    original: &[u8],
    cleaned: Option<&[u8]>,
    no_cover: &HashMap<usize, HashSet<usize>>,
    clean: &HashMap<usize, Vec<crate::scanpage::Picture>>,
    pages: &[usize],
    results: &HashMap<usize, PageResult>,
    opts: &ComposeOptions,
    progress: &dyn Fn(usize, usize),
) -> anyhow::Result<(Vec<u8>, Vec<usize>)> {
    let original = Source::new(original)?;
    let cleaned = cleaned.and_then(|c| Source::new(c).ok());
    let inp = Inputs {
        original: &original,
        cleaned: cleaned.as_ref(),
        no_cover,
        clean,
    };
    match build_any_version(&inp, pages, results, opts, progress) {
        Ok((pdf, ov, _)) => Ok((pdf, ov)),
        // A rewritten file krilla cannot embed: fall back to covering.
        Err(_) if cleaned.is_some() => {
            let inp = Inputs {
                original: &original,
                cleaned: None,
                no_cover,
                clean,
            };
            build_any_version(&inp, pages, results, opts, progress).map(|(pdf, ov, _)| (pdf, ov))
        }
        Err(e) => Err(e),
    }
}

/// A rendered preview of one translated page for the live viewer.
#[derive(Debug, Clone, Serialize)]
pub struct PagePreview {
    pub page: usize,
    pub width_pt: f32,
    pub height_pt: f32,
    pub model: String,
    pub overflow: bool,
    pub marks: Vec<TermMark>,
    #[serde(skip)]
    pub png: Vec<u8>,
}

/// Compose one page and rasterise it to PNG (for showing pages as they finish).
pub fn preview_page(
    original: &Source,
    idx: usize,
    result: &PageResult,
    opts: &ComposeOptions,
    scale: f32,
) -> anyhow::Result<PagePreview> {
    let mut single = opts.clone();
    single.bilingual = false;
    let mut results = HashMap::new();
    results.insert(idx, result.clone());
    let none = HashMap::new();
    let no_pics = HashMap::new();
    let inp = Inputs {
        original,
        cleaned: None,
        no_cover: &none,
        clean: &no_pics,
    };
    let (pdf, overflow, mut marks) =
        build_any_version(&inp, &[idx], &results, &single, &|_, _| {})?;
    let png = crate::render::render_png(&pdf, 0, scale)?;
    let (w, h) = crate::render::page_size(&pdf, 0)?;
    Ok(PagePreview {
        page: idx,
        width_pt: w,
        height_pt: h,
        model: result.model.clone(),
        overflow: !overflow.is_empty(),
        marks: marks.pop().unwrap_or_default(),
        png,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(top: f32, lines: u32, text: &str) -> Block {
        // 10 pt type, 12 pt leading, on a 500 × 700 pt page, x 50–350.
        let bot = top + 12.0 * (lines - 1) as f32 + 10.4;
        Block {
            bbox: [top / 700.0 * 1000.0, 100.0, bot / 700.0 * 1000.0, 700.0],
            kind: "paragraph".into(),
            text: text.into(),
            bold: false,
            align: "justify".into(),
            lines,
            bg: [255; 3],
            fg: [0; 3],
            src_chars: 1,
            terms: Vec::new(),
            src_size: 10.0,
            skip: false,
            room_x1: 0.0,
            sans: None,
            hang: 0.0,
            bullet_fg: None,
            rot: 0,
        }
    }

    /// A translation one line longer than its paragraph gets the line, and the
    /// paragraph under it moves down (free space at the foot of the column)
    /// instead of the two running into each other; the type stays 10 pt.
    #[test]
    fn longer_paragraph_pushes_the_next_one_down() {
        let long =
            "Người bệnh được đưa đến phòng mổ cấp cứu bởi khoa phẫu thuật mạch máu. ".repeat(4);
        let r = PageResult {
            width_pt: 500.0,
            height_pt: 700.0,
            blocks: vec![
                para(60.0, 3, &long),
                para(100.0, 2, "Người bệnh cải thiện trong 72 giờ."),
            ],
            model: String::new(),
            shortened: 0,
            coverage: 1.0,
            from_text: true,
            obstacles: Vec::new(),
        };
        let plans = plan_page(&r, &ComposeOptions::default());
        let (a, b) = (&plans[0], &plans[1]);
        assert!(
            !a.fitted.overflow && (a.fitted.size - 10.0).abs() < 0.01,
            "{} {}",
            a.fitted.size,
            a.fitted.lines.len()
        );
        assert!(a.fitted.lines.len() > 3);
        // The second starts below the end of the first.
        let a_end = a.y + a.fitted.lines.last().unwrap().baseline + 0.3 * a.fitted.size;
        assert!(b.y >= a_end, "{} < {a_end}", b.y);
    }
}
