//! Text boxes measured from the PDF itself.
//!
//! For a page with a real text layer the software does not need the model to
//! guess where the text is: every glyph has an exact position, size and width
//! in the file. This module reads them (top-left origin, points, the same space
//! as `strip::Run`), finds the columns, joins glyphs into lines and lines into
//! blocks (paragraph, heading, list item, caption…), and gives each block its
//! exact box: x, y, width, height, type size and line spacing. Only the text of
//! the blocks goes to the model; the translation comes back into the same box.

use hayro::hayro_interpret::font::{Glyph as HGlyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::kurbo::{Affine, BezPath, Rect};
use hayro::hayro_interpret::{
    interpret_page, BlendMode, Paint, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::Pdf;
use crate::profile::Profile;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One glyph of the text layer.
#[derive(Debug, Clone)]
pub struct Glyph {
    /// Start of the glyph on its baseline (points, top-left origin).
    pub x: f32,
    pub y: f32,
    /// Advance width in points (0 = unknown).
    pub adv: f32,
    /// Type size in points.
    pub size: f32,
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub visible: bool,
    /// Reading direction: 0 = normal, 90 = the line runs up the page (page
    /// turned left), 270 = the line runs down the page.
    pub rot: u16,
    /// odt-agent: typeface id (hash of the font name without its subset
    /// prefix; 0 = unknown) and fill colour 0xRRGGBB: what a book's styles
    /// (body, heading levels) are told apart by.
    pub font: u32,
    pub color: u32,
}

/// odt-agent: FNV-1a of a font name (stable across runs and machines).
pub fn font_id(name: &str) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h.max(1)
}

/// What the text layer of one page holds.
#[derive(Debug, Clone, Default)]
pub struct PageGlyphs {
    pub width: f32,
    pub height: f32,
    pub glyphs: Vec<Glyph>,
    /// Pictures drawn on the page: [x0, y0, x1, y1] in points.
    pub images: Vec<[f32; 4]>,
}

struct Collector {
    out: Vec<Glyph>,
    images: Vec<[f32; 4]>,
}

impl Device<'_> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, mode: &DrawMode) {
        let visible = !matches!(mode, DrawMode::Invisible);
        let color = match &props.paint {
            Paint::Color(c) => {
                let [r, g, b, _] = c.to_rgba().to_rgba8();
                u32::from_be_bytes([0, r, g, b])
            }
            _ => 0,
        };
        let mut style: Option<(bool, bool, u32)> = None;
        for g in run.glyphs() {
            let t = match g.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => continue,
            };
            // odt-agent: PDFs printed by Chrome / Skia name the space "\t". Left
            // as a control character it made whole books look like broken text,
            // and every page went to the AI as a picture.
            let t = if t.contains(['\t', '\n', '\r']) { t.replace(['\t', '\n', '\r'], " ") } else { t };
            let (bold, italic, font) = *style.get_or_insert_with(|| match &**g {
                HGlyph::Outline(o) => o
                    .font_data()
                    .map(|d| {
                        let full = d.postscript_name.unwrap_or_default();
                        // "ABCDEF+Minion-Bold": the subset tag differs between pages.
                        let base = full.split_once('+').map_or(full.as_str(), |x| x.1);
                        let font = if base.is_empty() { (d.cache_key as u32).max(1) } else { font_id(base) };
                        let name = full.to_ascii_lowercase();
                        let bold = d.weight.is_some_and(|w| w >= 600)
                            || ["bold", "demi", "semibold", "black", "heavy"]
                                .iter()
                                .any(|w| name.contains(w));
                        let italic =
                            d.is_italic || name.contains("italic") || name.contains("oblique");
                        (bold, italic, font)
                    })
                    // Type1 fonts give no data: tell them apart by their program.
                    .unwrap_or_else(|| (false, false, (o.identifier().font_key() as u32).max(1))),
                HGlyph::Type3(_) => (false, false, 3),
            });
            // The glyph's own matrix is relative to the current transform (cm, page).
            let tr = props.transform * g.transform();
            let p = tr.translation();
            let [a, b, c, d, ..] = tr.as_coeffs();
            // Direction of the baseline on the page (y down): along x = normal,
            // up the page = 90, down the page = 270. Slanted / upside-down text
            // is left as printed.
            let (len, up) = ((a * a + b * b).sqrt(), (c * c + d * d).sqrt());
            if len <= 1e-9 || up <= 1e-9 {
                continue;
            }
            let (ux, uy) = (a / len, b / len);
            let rot = if ux > 0.95 {
                0u16
            } else if uy < -0.95 {
                90
            } else if uy > 0.95 {
                270
            } else {
                continue;
            };
            let adv = match &**g {
                HGlyph::Outline(o) => o.advance_width().unwrap_or(0.0) as f64,
                HGlyph::Type3(t3) => t3.advance_width().unwrap_or(0.0) as f64,
            };
            // Outlines are in a 1000-unit em: the matrix scale ×1000 is the size.
            let size = (up * 1000.0) as f32;
            self.out.push(Glyph {
                x: p.x as f32,
                y: p.y as f32,
                adv: (adv * len) as f32,
                size,
                text: t,
                bold,
                italic,
                visible,
                rot,
                font,
                color,
            });
        }
    }
    fn draw_image(&mut self, img: Image<'_, '_>, props: ImageDrawProps<'_>) {
        // The transform maps the image's pixel grid onto the page.
        let (iw, ih) = (img.width().max(1) as f64, img.height().max(1) as f64);
        let r = props
            .transform
            .transform_rect_bbox(Rect::new(0.0, 0.0, iw, ih));
        self.images
            .push([r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]);
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Glyphs of the given pages (0-based), in the same space as `strip::Run`.
pub fn read(bytes: &[u8], pages: &[usize]) -> HashMap<usize, PageGlyphs> {
    let mut out = HashMap::new();
    let mut it = pages.iter().copied();
    read_each(bytes, || it.next(), |p, g| {
        if let Some(g) = g {
            out.insert(p, g);
        }
    });
    out
}

/// odt-agent: the document parsed once, then the pages `next` hands out, one
/// by one, to `sink` (a 3000-page book was parsed again for every 32 pages).
/// `false` = the PDF cannot be read.
pub fn read_each(
    bytes: &[u8],
    mut next: impl FnMut() -> Option<usize>,
    mut sink: impl FnMut(usize, Option<PageGlyphs>),
) -> bool {
    let Ok(pdf) = Pdf::new(bytes.to_vec()) else {
        return false;
    };
    let cache = InterpreterCache::new();
    let all = pdf.pages();
    while let Some(p) = next() {
        let Some(page) = all.get(p) else {
            sink(p, None);
            continue;
        };
        let (w, h) = page.render_dimensions();
        let mut c = Collector {
            out: Vec::new(),
            images: Vec::new(),
        };
        let mut ctx = Context::new(
            Affine::new(page.initial_transform(true).as_coeffs()),
            Rect::new(0.0, 0.0, w as f64, h as f64),
            &cache,
            pdf.xref(),
            InterpreterSettings::default(),
        );
        interpret_page(page, &mut ctx, &mut c);
        sink(
            p,
            Some(PageGlyphs {
                width: w,
                height: h,
                glyphs: c.out,
                images: c.images,
            }),
        );
    }
    true
}

/// One line of text measured from the glyphs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TLine {
    pub x0: f32,
    pub x1: f32,
    pub base: f32,
    pub size: f32,
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub visible: bool,
    /// A cell of a table: never joined with the lines above or below.
    #[serde(default)]
    pub cell: bool,
    /// odt-agent: typeface id and colour of most of its letters (see `Glyph`).
    #[serde(default)]
    pub font: u32,
    #[serde(default)]
    pub color: u32,
    /// odt-agent: the line starts with a list bullet: where the text after it
    /// starts, and the bullet's own colour.
    #[serde(default)]
    pub bullet: Option<(f32, u32)>,
}

impl TLine {
    pub fn top(&self) -> f32 {
        self.base - 0.8 * self.size
    }
    pub fn bot(&self) -> f32 {
        self.base + 0.24 * self.size
    }
}

/// One block to translate, with its exact place on the page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SrcBlock {
    pub id: usize,
    pub kind: String,
    pub text: String,
    /// [x0, top, x1, bottom] in points.
    pub rect: [f32; 4],
    /// Type size of the body of the block, points.
    pub size: f32,
    /// Distance between baselines (0 = one line).
    pub leading: f32,
    pub lines: u32,
    pub bold: bool,
    pub italic: bool,
    pub align: String,
    /// Column index (0 = left), or `usize::MAX` for text across the columns.
    pub col: usize,
    /// Translate it (false: page number, symbols: kept as printed).
    pub translate: bool,
    /// Continues the sentence of the block before it (text running on in the next column).
    pub cont: bool,
    /// Reading direction of the block (0, 90, 270): its rect is on the page,
    /// the text is laid out along the direction.
    pub rot: u16,
    /// odt-agent: typeface from the content stream's fonts (Some(true) = sans).
    #[serde(default)]
    pub sans: Option<bool>,
    /// odt-agent: a list item whose lines hang beside its bullet: distance from
    /// the bullet to the text (0 = none) and the bullet's colour 0xRRGGBB.
    #[serde(default)]
    pub hang: f32,
    #[serde(default)]
    pub bullet_color: u32,
}

/// odt-agent: signs that only ever start a list item (a dash may be a dash).
pub fn is_bullet(c: char) -> bool {
    matches!(
        c,
        '•' | '▪' | '◦' | '■' | '□' | '●' | '○' | '◆' | '◇' | '♦' | '❖' | '➢' | '➤' | '►' | '▶' | '▸' | '✓' | '✔'
    )
}

fn has_bullet(t: &str) -> bool {
    let mut c = t.trim_start().chars();
    c.next().is_some_and(is_bullet) && c.next().is_some_and(char::is_whitespace)
}

fn bullet_of(g: &[&Glyph]) -> Option<(f32, u32)> {
    let mut it = g.iter().filter(|g| !g.text.trim().is_empty());
    let b = it.next()?;
    let mut c = b.text.trim().chars();
    if !c.next().is_some_and(is_bullet) || c.next().is_some() {
        return None;
    }
    it.next().map(|t| (t.x, b.color))
}

/// odt-agent: a bracket that goes on with the sentence, "(CASE 2-1).", not the
/// label of a list item, "(B) …".
fn opens_aside(t: &str) -> bool {
    t.strip_prefix('(').is_some_and(|r| r.chars().take(5).all(|c| c != ')'))
}

/// odt-agent: text no reader could make sense of: far more letters on a line
/// than fit at its type size, lines printed over each other in one string.
/// An AI asked to translate it makes something up.
fn jumbled(text: &str, width: f32, lines: usize, size: f32) -> bool {
    let n = text.chars().filter(|c| !c.is_whitespace()).count();
    n >= 30 && (n as f32) * 0.2 * size > width * lines.max(1) as f32
}

/// The page split into blocks, or why it cannot be (then the model reads the image).
#[derive(Debug, Clone, Default)]
pub struct PageLayout {
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<SrcBlock>,
    pub columns: usize,
    pub gutters: Vec<(f32, f32)>,
    /// Pictures drawn on the page (points).
    pub images: Vec<[f32; 4]>,
    pub body_size: f32,
    /// Boxes from the invisible OCR text of a scanned page.
    pub ocr: bool,
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

fn glyph_x1(g: &Glyph) -> f32 {
    g.x + if g.adv > 0.0 { g.adv } else { 0.5 * g.size }
}

/// Column gutters: vertical strips of the page that (almost) no row of text
/// crosses, with text on both sides. `spans` are glyph extents (x0, x1, baseline).
/// Counted in rows, not ink, so a heading or caption across the columns does not
/// hide the gutter of the twenty rows below it.
pub fn find_gutters(spans: &[(f32, f32, f32)], em: f32) -> Vec<(f32, f32)> {
    find_gutters_opt(spans, em, false)
}

/// `trim`: a run of near-empty x wider than 8 em (a ragged-right column, a list
/// of names) is cut down to its emptiest stretch before the width test.
fn find_gutters_opt(spans: &[(f32, f32, f32)], em: f32, trim: bool) -> Vec<(f32, f32)> {
    if spans.len() < 12 || em <= 0.0 {
        return Vec::new();
    }
    let x0 = spans.iter().map(|s| s.0).fold(f32::MAX, f32::min).max(0.0);
    let x1 = spans.iter().map(|s| s.1).fold(f32::MIN, f32::max);
    if !(x1 - x0).is_finite() || x1 - x0 <= 40.0 || x1 - x0 > 20_000.0 {
        return Vec::new();
    }
    let n = (x1 - x0).ceil() as usize + 1;
    // Rows: glyphs whose baselines are within a third of an em.
    let mut by_row: Vec<(f32, f32, f32)> = spans.to_vec();
    by_row.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut rows = vec![0u32; n];
    let mut mark = vec![false; n];
    let mut i = 0;
    while i < by_row.len() {
        let base = by_row[i].2;
        let mut j = i;
        mark.iter_mut().for_each(|m| *m = false);
        while j < by_row.len() && by_row[j].2 - base <= 0.33 * em {
            let (a, b, _) = by_row[j];
            let ia = ((a - x0).max(0.0) as usize).min(n - 1);
            let ib = ((b - x0).max(0.0) as usize).min(n - 1);
            for m in mark.iter_mut().take(ib + 1).skip(ia.min(ib)) {
                *m = true;
            }
            j += 1;
        }
        for (r, m) in rows.iter_mut().zip(&mark) {
            *r += *m as u32;
        }
        i = j;
    }
    let mut filled: Vec<f32> = rows.iter().filter(|v| **v > 0).map(|v| *v as f32).collect();
    let typical = median(&mut filled);
    if typical < if trim { 3.0 } else { 5.0 } {
        return Vec::new();
    }
    // One row across (a heading, a wide caption) still leaves the gutter.
    let empty = ((0.12 * typical).floor() as u32).max(1);
    let total: f32 = rows.iter().map(|v| *v as f32).sum();
    let mut out = Vec::new();
    let (mut k, mut left) = (0usize, 0f32);
    while k < n {
        if rows[k] <= empty {
            let start = k;
            let mut gap = 0.0;
            while k < n && rows[k] <= empty {
                gap += rows[k] as f32;
                k += 1;
            }
            let (mut ga, mut gb) = (x0 + start as f32, x0 + k as f32);
            if trim && gb - ga > 8.0 * em {
                // odt-agent: the longest stretch at the run's lowest count.
                let low = rows[start..k].iter().copied().min().unwrap_or(0);
                let (mut best, mut run) = ((start, start), start);
                for x in start..=k {
                    if x == k || rows[x] > low {
                        if x - run > best.1 - best.0 {
                            best = (run, x);
                        }
                        run = x + 1;
                    }
                }
                ga = x0 + best.0 as f32;
                gb = x0 + best.1 as f32;
            }
            let right = total - left - gap;
            if gb - ga >= 0.5 * em
                && (gb - ga <= 8.0 * em || (trim && gb - ga <= 0.2 * (x1 - x0)))
                && left >= 0.15 * total
                && right >= 0.15 * total
            {
                out.push((ga, gb));
            }
            left += gap;
        } else {
            left += rows[k] as f32;
            k += 1;
        }
    }
    out
}

/// odt-agent: gutters from the running text only. Figure labels, a caption
/// across the page, the running header/footer and a watermark are set smaller
/// than the body; on a page that is half figure they cross the gutter in more
/// rows than `find_gutters` tolerates, so a two-column page was read as one
/// column (lines of both columns joined, paragraphs cut into single lines).
/// Only glyphs of one text size (±12%) are counted. The size with the most
/// letters is usually the body, but on a page that is mostly figure the labels
/// win: the sizes are tried in order of letters (each with at least a fifth of
/// the leader's letters, at most three) and the first that has gutters is used.
pub fn body_gutters(glyphs: &[Glyph], em: f32) -> Vec<(f32, f32)> {
    let mut by_size: HashMap<i32, usize> = HashMap::new();
    for g in glyphs {
        let n = g.text.chars().filter(|c| c.is_alphabetic()).count();
        if n > 0 && g.size > 0.5 {
            *by_size.entry((g.size * 4.0).round() as i32).or_default() += n;
        }
    }
    let mut sizes: Vec<(i32, usize)> = by_size.into_iter().collect();
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    let lead = sizes.first().map(|s| s.1).unwrap_or(0);
    let tries: Vec<(f32, Vec<(f32, f32, f32)>)> = sizes
        .iter()
        .take(3)
        .take_while(|s| s.1 * 5 >= lead)
        .map(|&(q, _)| {
            let body = q as f32 / 4.0;
            let spans = glyphs
                .iter()
                .filter(|g| !g.text.trim().is_empty() && (g.size / body - 1.0).abs() <= 0.12)
                .map(|g| (g.x, glyph_x1(g), g.y))
                .collect();
            (body, spans)
        })
        .collect();
    // Gutters of a smaller size (a table, figure labels) that larger text
    // crosses in many rows are not columns of the page: the prose runs
    // across them (a one-column page with a two-column table).
    let crossed = |k: usize, out: &[(f32, f32)]| -> bool {
        tries.iter().filter(|t| t.0 > tries[k].0 * 1.12).any(|t| {
            let rows = row_count(&t.1, t.0);
            out.iter().any(|g| {
                let n = rows_over(&t.1, t.0, *g);
                n >= 3 && n as f32 >= 0.4 * rows as f32
            })
        })
    };
    for (k, (body, spans)) in tries.iter().enumerate() {
        let out = find_gutters_opt(spans, if em > 0.0 { em } else { *body }, true);
        if !out.is_empty() && !crossed(k, &out) {
            return out;
        }
    }
    // A table or a long line of the body size across the page still crosses
    // the gutter: look for it locally, in a run of rows.
    for (k, (body, spans)) in tries.iter().enumerate() {
        let out = run_gutters(spans, *body, 6);
        if !out.is_empty() && !crossed(k, &out) {
            return out;
        }
    }
    // odt-agent: one column holds only a few lines of running text (the rest
    // is a figure), so it is under 15% of the text and too short for a run of
    // six: three or more rows of prose on both sides of the strip, every one,
    // and no line of the body size through it anywhere on the page.
    for (k, (body, spans)) in tries.iter().enumerate() {
        let out: Vec<(f32, f32)> = run_gutters(spans, *body, 3)
            .into_iter()
            .filter(|g| rows_over(spans, *body, *g) == 0)
            .collect();
        if !out.is_empty() && !crossed(k, &out) {
            return out;
        }
    }
    Vec::new()
}

/// odt-agent: a stretch of the page (top to bottom) and the gutters that hold
/// in it. `base` numbers its columns apart from the other bands' (column ids
/// are unique on the page).
#[derive(Debug, Clone, PartialEq)]
pub struct Band {
    pub y0: f32,
    pub y1: f32,
    pub gutters: Vec<(f32, f32)>,
    pub base: usize,
}

/// odt-agent: where on the page each gutter holds. A gutter found for the
/// page (or known from the book) is a column break only where the running text
/// is set in columns: a table, a figure or a caption across the page has text
/// in the strip (a cell starting in it, a line running through it) and there
/// the columns stop. Applied to the whole page, the gutter cut every row of a
/// wide table in two (a cell's first line in one "column", its indented
/// lines in the other: translated as fragments, some twice, some not at all).
///
/// The rule, the same for every book: the page is cut into rows (baselines
/// within a third of the type size); a row *intrudes* when one of its runs of
/// text covers half the strip or more. Between intruding rows the gutter holds
/// only where it has evidence of columns: two or more rows with a run in a
/// body size (`body`, ±12%) that sits on the column edge (starts or ends
/// within 1.5 em of the edge on its side of the gutter): prose, a list, an
/// index. Rows of a table between its full rows have no such run. One
/// intruding row between two held stretches (a line poking into the gutter)
/// does not break them. Rows with the same held gutters form a band.
pub fn gutter_bands(glyphs: &[Glyph], gutters: &[(f32, f32)], body: &[f32]) -> Vec<Band> {
    let whole = |g: Vec<(f32, f32)>| vec![Band { y0: f32::MIN, y1: f32::MAX, gutters: g, base: 0 }];
    if gutters.is_empty() {
        return whole(Vec::new());
    }
    let mut gs: Vec<&Glyph> = glyphs
        .iter()
        .filter(|g| g.size > 0.5 && g.x.is_finite() && g.y.is_finite() && !g.text.trim().is_empty())
        .collect();
    gs.sort_by(|a, b| a.y.total_cmp(&b.y));
    // Rows: (baseline, runs (x0, x1, largest size)).
    let mut rows: Vec<(f32, Vec<(f32, f32, f32)>)> = Vec::new();
    let mut i = 0;
    while i < gs.len() {
        let (base, tol) = (gs[i].y, 0.33 * gs[i].size);
        let mut v: Vec<(f32, f32, f32)> = Vec::new();
        while i < gs.len() && gs[i].y - base <= tol {
            v.push((gs[i].x, glyph_x1(gs[i]), gs[i].size));
            i += 1;
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut runs: Vec<(f32, f32, f32)> = Vec::new();
        for (a, b, s) in v {
            match runs.last_mut() {
                Some(r) if a <= r.1 + 0.6 * s.max(r.2) => {
                    r.1 = r.1.max(b);
                    r.2 = r.2.max(s);
                }
                _ => runs.push((a, b, s)),
            }
        }
        rows.push((base, runs));
    }
    let n = rows.len();
    if n == 0 {
        return whole(gutters.to_vec());
    }
    let x0 = rows.iter().flat_map(|r| r.1.iter().map(|v| v.0)).fold(f32::MAX, f32::min);
    let x1 = rows.iter().flat_map(|r| r.1.iter().map(|v| v.1)).fold(f32::MIN, f32::max);
    let mut gs_sorted = gutters.to_vec();
    gs_sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let is_body = |s: f32| body.iter().any(|b| *b > 0.5 && (s / b - 1.0).abs() <= 0.12);
    // held[k][r]: gutter k holds at row r.
    let mut held: Vec<Vec<bool>> = Vec::new();
    for (k, g) in gs_sorted.iter().enumerate() {
        let left_edge = if k > 0 { gs_sorted[k - 1].1 } else { x0 };
        let right_edge = gs_sorted.get(k + 1).map(|n| n.0).unwrap_or(x1);
        let half = 0.5 * (g.1 - g.0);
        let intr: Vec<bool> = rows
            .iter()
            .map(|r| r.1.iter().any(|v| v.1.min(g.1) - v.0.max(g.0) >= half))
            .collect();
        let evid: Vec<bool> = rows
            .iter()
            .map(|r| {
                r.1.iter().any(|v| {
                    let em = 1.5 * v.2;
                    let left = v.1 <= g.0 + 1.0 && v.0 >= left_edge - 1.0;
                    let right = v.0 >= g.1 - 1.0 && v.1 <= right_edge + 1.0;
                    is_body(v.2)
                        && ((left && (v.0 - left_edge <= em || g.0 - v.1 <= em))
                            || (right && (v.0 - g.1 <= em || right_edge - v.1 <= em)))
                })
            })
            .collect();
        // Text of any size on both sides of the gutter (a page of references
        // set smaller than the body; the two columns' baselines need not line
        // up). Cells on one side only are not that.
        // The text runs up to the gutter (justified or nearly): table cells
        // either side of a gap in a table stop short of it.
        let lside: Vec<bool> = rows
            .iter()
            .map(|r| r.1.iter().any(|v| v.1 <= g.0 + 1.0 && v.0 >= left_edge - 1.0 && g.0 - v.1 <= 1.5 * v.2))
            .collect();
        let rside: Vec<bool> = rows
            .iter()
            .map(|r| r.1.iter().any(|v| v.0 >= g.1 - 1.0 && v.1 <= right_edge + 1.0 && v.0 - g.1 <= 1.5 * v.2))
            .collect();
        let mut act = vec![false; n];
        let mut r = 0;
        while r < n {
            if intr[r] {
                r += 1;
                continue;
            }
            let s = r;
            while r < n && !intr[r] {
                r += 1;
            }
            let count = |v: &[bool]| (s..r).filter(|&q| v[q]).count();
            if count(&evid) >= 2 || (count(&lside) >= 2 && count(&rside) >= 2) {
                act[s..r].iter_mut().for_each(|a| *a = true);
            }
        }
        for r in 1..n.saturating_sub(1) {
            if !act[r] && act[r - 1] && act[r + 1] {
                act[r] = true;
            }
        }
        held.push(act);
    }
    let mask = |r: usize| -> Vec<(f32, f32)> {
        gs_sorted.iter().enumerate().filter(|(k, _)| held[*k][r]).map(|(_, g)| *g).collect()
    };
    let mut out: Vec<Band> = Vec::new();
    let mut base = 0;
    for r in 0..n {
        let m = mask(r);
        if out.last().is_some_and(|b| b.gutters == m) {
            continue;
        }
        let y = if r == 0 { f32::MIN } else { (rows[r - 1].0 + rows[r].0) / 2.0 };
        if let Some(last) = out.last_mut() {
            last.y1 = y;
            base += last.gutters.len() + 1;
        }
        out.push(Band { y0: y, y1: f32::MAX, gutters: m, base });
    }
    out
}

/// Index of the band holding baseline `y`.
fn band_of(bands: &[Band], y: f32) -> usize {
    bands.iter().position(|b| y >= b.y0 && y < b.y1).unwrap_or(bands.len().saturating_sub(1))
}

/// Rows of text (baselines within a third of `size`).
fn row_count(spans: &[(f32, f32, f32)], size: f32) -> usize {
    let mut ys: Vec<f32> = spans.iter().map(|s| s.2).collect();
    ys.sort_by(f32::total_cmp);
    let (mut n, mut base) = (0, f32::MIN);
    for y in ys {
        if y - base > 0.33 * size {
            n += 1;
            base = y;
        }
    }
    n
}

/// Rows with a glyph inside the strip `g`.
fn rows_over(spans: &[(f32, f32, f32)], size: f32, g: (f32, f32)) -> usize {
    let inside: Vec<(f32, f32, f32)> = spans
        .iter()
        .filter(|s| s.1 > g.0 + 1.0 && s.0 < g.1 - 1.0)
        .copied()
        .collect();
    row_count(&inside, size)
}

/// odt-agent: a gutter that holds for a run of consecutive rows (a two-column
/// stretch between a wide table and the page foot). Each row is cut into its
/// text stretches; a hole of at least one em with text on both sides is a
/// candidate. Six or more consecutive rows whose holes share a strip at least
/// one em wide, two thirds of them with each side covering 30% of the text
/// width (running prose, not table cells), make that strip a gutter.
fn run_gutters(spans: &[(f32, f32, f32)], body: f32, min_rows: usize) -> Vec<(f32, f32)> {
    if spans.len() < 40 || body <= 0.0 {
        return Vec::new();
    }
    let x0 = spans.iter().map(|s| s.0).fold(f32::MAX, f32::min);
    let x1 = spans.iter().map(|s| s.1).fold(f32::MIN, f32::max);
    let width = x1 - x0;
    if !width.is_finite() || width < 20.0 * body {
        return Vec::new();
    }
    let mut by_row: Vec<(f32, f32, f32)> = spans.to_vec();
    by_row.sort_by(|a, b| a.2.total_cmp(&b.2));
    // Per row: holes (a, b, full) where full = both sides cover 30%.
    let mut rows: Vec<Vec<(f32, f32, bool)>> = Vec::new();
    let mut i = 0;
    while i < by_row.len() {
        let base = by_row[i].2;
        let mut j = i;
        let mut iv: Vec<(f32, f32)> = Vec::new();
        while j < by_row.len() && by_row[j].2 - base <= 0.33 * body {
            iv.push((by_row[j].0, by_row[j].1));
            j += 1;
        }
        i = j;
        iv.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (a, b) in iv {
            match merged.last_mut() {
                Some(m) if a <= m.1 + 0.6 * body => m.1 = m.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        let covered = |lo: f32, hi: f32| -> f32 {
            merged.iter().map(|m| (m.1.min(hi) - m.0.max(lo)).max(0.0)).sum()
        };
        let mut holes = Vec::new();
        for w in merged.windows(2) {
            let (a, b) = (w[0].1, w[1].0);
            if b - a >= body {
                let full = covered(x0, a) >= 0.3 * width && covered(b, x1) >= 0.3 * width;
                holes.push((a, b, full));
            }
        }
        rows.push(holes);
    }
    let mut out: Vec<(f32, f32)> = Vec::new();
    for start in 0..rows.len() {
        for &(a, b, f) in &rows[start] {
            // Grow a run downward from this hole.
            let (mut lo, mut hi, mut n, mut full) = (a, b, 1usize, f as usize);
            for row in &rows[start + 1..] {
                let next = row
                    .iter()
                    .filter(|h| h.1.min(hi) - h.0.max(lo) >= body)
                    .max_by(|p, q| (p.1.min(hi) - p.0.max(lo)).total_cmp(&(q.1.min(hi) - q.0.max(lo))));
                let Some(&(na, nb, nf)) = next else { break };
                lo = lo.max(na);
                hi = hi.min(nb);
                n += 1;
                full += nf as usize;
            }
            // Short runs (under six rows) must be prose on both sides in every row.
            let enough = if n >= 6 { full * 3 >= n * 2 } else { full == n };
            if n >= min_rows && enough && hi - lo <= 8.0 * body {
                if let Some(g) = out.iter_mut().find(|g| g.0 < hi && g.1 > lo) {
                    // Same gutter seen from another run: keep the common strip.
                    if hi.min(g.1) - lo.max(g.0) >= 0.5 * body {
                        *g = (lo.max(g.0), hi.min(g.1));
                    }
                } else {
                    out.push((lo, hi));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Glyphs → lines: same baseline, close enough, never across a gutter.
/// Superscripts (citation numbers) join the line they sit on.
pub fn make_lines(glyphs: &[Glyph], gutters: &[(f32, f32)]) -> Vec<TLine> {
    make_lines_gap(glyphs, gutters, 1.6)
}

/// `make_lines` with the widest gap inside a line, in ems (OCR words are placed
/// one by one and their fonts rarely match the scan: gaps vary more).
pub fn make_lines_gap(glyphs: &[Glyph], gutters: &[(f32, f32)], gap_em: f32) -> Vec<TLine> {
    let mut order: Vec<usize> = (0..glyphs.len())
        .filter(|&i| glyphs[i].size > 0.5 && glyphs[i].x.is_finite() && glyphs[i].y.is_finite())
        .collect();
    order.sort_by(|&a, &b| {
        glyphs[a]
            .y
            .total_cmp(&glyphs[b].y)
            .then(glyphs[a].x.total_cmp(&glyphs[b].x))
    });
    struct L {
        g: Vec<usize>,
        x0: f32,
        x1: f32,
        base: f32,
        size: f32,
        split: bool,
    }
    // Joining text that starts left of a gutter with text right of it, over a gap
    // wider than a space: that is the next column, not the same line. (A heading
    // across the columns has only normal spaces where the gutter is.)
    let crosses = |lx0: f32, lx1: f32, x: f32, size: f32| {
        gutters
            .iter()
            .any(|g| lx0 < g.0 && x >= g.1 - 1.0 && x - lx1 > 0.35 * size)
    };
    let mut lines: Vec<L> = Vec::new();
    for i in order {
        let g = &glyphs[i];
        let s = g.size;
        let gx1 = glyph_x1(g);
        let found = lines.iter_mut().rev().take(60).find(|l| {
            (l.base - g.y).abs() <= 0.3 * l.size.max(s)
                && g.x >= l.x0 - 0.6 * s
                && g.x - l.x1 <= gap_em * s.max(l.size)
                && (l.size / s - 1.0).abs() < 0.6
                && !crosses(l.x0, l.x1, g.x, s)
        });
        match found {
            Some(l) => {
                l.g.push(i);
                l.x0 = l.x0.min(g.x);
                l.x1 = l.x1.max(gx1);
            }
            None => lines.push(L {
                g: vec![i],
                x0: g.x,
                x1: gx1,
                base: g.y,
                size: s,
                split: false,
            }),
        }
    }
    // odt-agent: a table set tight prints two cells with no space between
    // ("Internal Jugular VeinNo"). Cut a line at a glyph that touches the
    // letter before it (no space) when two or more other lines start at that
    // very x: that is a column of cells.
    // Cells found in one pass become line starts for the next (a row whose
    // neighbours were still glued to other cells).
    for _pass in 0..3 {
        let starts: Vec<(f32, f32, f32)> = lines.iter().map(|l| (l.x0, l.base, l.x1 - l.x0)).collect();
        // odt-agent: also cut at a gap wider than any justified space (a row of
        // cells set close: "Reendothelialization   Intimal SMC replication") when
        // other lines start at that x — and cut every such place, not just one.
        let starts_at = |x: f32, base: f32, size: f32, cell: f32| {
            starts
                .iter()
                .filter(|&&(x0, b, w)| {
                    (x0 - x).abs() < 0.8 && w < cell && (b - base).abs() > 0.5 * size && (b - base).abs() < 80.0
                })
                .count()
        };
        let column_at = |x: f32, base: f32, size: f32, cell: f32| starts_at(x, base, size, cell) >= 2;
        // odt-agent: a column of wide cells (a table's "Phenotype" column of
        // whole sentences) is a column too: three or more lines nearby start at
        // that very x. Two cells set 1.5 em apart were read as one line
        // ("Signaling proteins that negatively Spred1/2 double-knockout…").
        // A cell that wraps with a hanging indent starts its later lines a little
        // right of `x` ("Lower concentrations…" / "troponins in RIPC…").
        let wide_column_at = |x: f32, base: f32, size: f32| {
            starts
                .iter()
                .filter(|&&(x0, b, _)| {
                    x0 - x > -0.8 && x0 - x < 0.8 * size && (b - base).abs() > 0.5 * size && (b - base).abs() < 80.0
                })
                .count()
                >= 3
        };
        let mut cut: Vec<L> = Vec::new();
        for l in &mut lines {
            l.g.sort_by(|&a, &b| glyphs[a].x.total_cmp(&glyphs[b].x));
            loop {
                let line_x1 = l.g.iter().map(|&i| glyph_x1(&glyphs[i])).fold(l.x0, f32::max);
                let at = (1..l.g.len()).rev().find(|&k| {
                    let (p, g) = (&glyphs[l.g[k - 1]], &glyphs[l.g[k]]);
                    let (Some(a), Some(b)) = (p.text.chars().last(), g.text.chars().next()) else {
                        return false;
                    };
                    let gap = g.x - glyph_x1(p);
                    // Word boundary without a space: "VeinNo", "Depth0.5".
                    let boundary = (a.is_lowercase() && b.is_uppercase()) || (a.is_alphabetic() && b.is_ascii_digit());
                    let tight = boundary && gap < 0.15 * g.size;
                    let wide = gap > 0.9 * g.size && b.is_alphanumeric();
                    // A spaced cell may be wider than a glued one; still far
                    // narrower than a column of prose.
                    let cell = if tight { 8.0 } else { 12.0 } * g.size;
                    ((tight || wide) && line_x1 - g.x < cell && column_at(g.x, l.base, l.size, cell))
                        || (wide && wide_column_at(g.x, l.base, l.size))
                });
                let Some(k) = at else { break };
                let rest = l.g.split_off(k);
                let x0 = glyphs[rest[0]].x;
                let x1 = rest
                    .iter()
                    .map(|&i| glyph_x1(&glyphs[i]))
                    .fold(x0, f32::max);
                l.x1 =
                    l.g.iter()
                        .map(|&i| glyph_x1(&glyphs[i]))
                        .fold(l.x0, f32::max);
                cut.push(L { g: rest, x0, x1, base: l.base, size: l.size, split: true });
            }
        }
        if cut.is_empty() {
            break;
        }
        lines.extend(cut);
    }
    // The size of a line = size of most of its letters.
    for l in &mut lines {
        let mut sz: Vec<f32> =
            l.g.iter()
                .filter(|&&i| glyphs[i].text.trim().chars().any(char::is_alphanumeric))
                .map(|&i| glyphs[i].size)
                .collect();
        if !sz.is_empty() {
            l.size = median(&mut sz);
        }
        // odt-agent: a line of small capitals between full-size marks, "(CASE
        // 2-1).", is a line of the full size, not a label.
        let mut marks: Vec<f32> =
            l.g.iter()
                .filter(|&&i| matches!(glyphs[i].text.trim(), "(" | ")" | "." | ","))
                .map(|&i| glyphs[i].size)
                .collect();
        let caps = !l.g.iter().any(|&i| glyphs[i].text.chars().any(char::is_lowercase));
        if caps && marks.len() >= 2 {
            let m = median(&mut marks);
            if m > 1.1 * l.size && m < 1.4 * l.size {
                l.size = m;
            }
        }
        let mut bs: Vec<f32> =
            l.g.iter()
                .filter(|&&i| (glyphs[i].size - l.size).abs() < 0.1 * l.size)
                .map(|&i| glyphs[i].y)
                .collect();
        if !bs.is_empty() {
            l.base = median(&mut bs);
        }
    }
    // Superscripts / subscripts: a small piece next to (or inside) a bigger line.
    let mut k = 0;
    while k < lines.len() {
        let small = &lines[k];
        let host = (0..lines.len()).filter(|&j| j != k).find(|&j| {
            let h = &lines[j];
            small.size < 0.85 * h.size
                // odt-agent: a drop cap ("L", 90 pt) is no line to hang
                // superscripts on: it took in every line around it.
                && !(h.g.len() <= 2 && h.size > 2.0 * small.size && (h.size > 2.5 * small.size || small.g.len() >= 4))
                && (small.base - h.base).abs() <= 0.6 * h.size
                && small.x0 <= h.x1 + 1.0 * h.size
                && small.x1 >= h.x0 - 1.0 * h.size
                && !crosses(
                    h.x0.min(small.x0),
                    h.x1.min(small.x1),
                    h.x0.max(small.x0),
                    h.size,
                )
        });
        if let Some(j) = host {
            let moved = std::mem::take(&mut lines[k].g);
            let (sx0, sx1) = (lines[k].x0, lines[k].x1);
            let h = &mut lines[j];
            h.g.extend(moved);
            h.x0 = h.x0.min(sx0);
            h.x1 = h.x1.max(sx1);
            lines.remove(k);
            continue;
        }
        k += 1;
    }
    let starts: Vec<(f32, f32, f32)> = lines.iter().map(|l| (l.x0, l.base, l.x1 - l.x0)).collect();
    let column_at = |x: f32, base: f32, size: f32, cell: f32| {
        starts
            .iter()
            .filter(|&&(x0, b, w)| {
                (x0 - x).abs() < 0.8 && w < cell && (b - base).abs() > 0.5 * size && (b - base).abs() < 80.0
            })
            .count()
            >= 2
    };
    let wide_column_at = |x: f32, base: f32, size: f32| {
        starts
            .iter()
            .filter(|&&(x0, b, _)| {
                x0 - x > -0.8 && x0 - x < 0.8 * size && (b - base).abs() > 0.5 * size && (b - base).abs() < 80.0
            })
            .count()
            >= 3
    };
    // A superscript leaves a gap in its line wider than a space: with it now in
    // the line, the two halves of the line are joined again.
    loop {
        let mut joined = false;
        'outer: for a in 0..lines.len() {
            for b in 0..lines.len() {
                if a == b {
                    continue;
                }
                let (la, lb) = (&lines[a], &lines[b]);
                if (la.base - lb.base).abs() <= 0.3 * la.size.max(lb.size)
                    && (la.size / lb.size - 1.0).abs() < 0.15
                    && lb.x0 >= la.x0
                    && lb.x0 - la.x1 <= gap_em * la.size.max(lb.size)
                    && !lb.split
                    && !crosses(la.x0, la.x1, lb.x0, la.size)
                    // odt-agent: not across the gap between two table cells.
                    && !(lb.x0 - la.x1 > 0.9 * lb.size
                        && ((lb.x1 - lb.x0 < 12.0 * lb.size
                            && column_at(lb.x0, lb.base, lb.size, 12.0 * lb.size))
                            || wide_column_at(lb.x0, lb.base, lb.size)))
                {
                    let moved = std::mem::take(&mut lines[b].g);
                    let x1 = lines[b].x1;
                    lines[a].g.extend(moved);
                    lines[a].x1 = lines[a].x1.max(x1);
                    lines.remove(b);
                    joined = true;
                    break 'outer;
                }
            }
        }
        if !joined {
            break;
        }
    }
    let mut out: Vec<TLine> = lines
        .into_iter()
        .map(|mut l| {
            l.g.sort_by(|&a, &b| glyphs[a].x.total_cmp(&glyphs[b].x));
            let mut text = String::new();
            let mut prev_end: Option<f32> = None;
            let space = word_space(&l.g.iter().map(|&i| &glyphs[i]).collect::<Vec<_>>(), l.size);
            let mut prev_digit = false;
            let (mut nb, mut ni, mut nv) = (0usize, 0usize, 0usize);
            let (mut fonts, mut colors) = (HashMap::<u32, usize>::new(), HashMap::<u32, usize>::new());
            for &i in &l.g {
                let g = &glyphs[i];
                if let Some(end) = prev_end {
                    // Digit groups ("34 304") keep the old limit: one number.
                    let digits = prev_digit && g.text.starts_with(|c: char| c.is_ascii_digit());
                    if g.x - end > if digits { 0.2 } else { space } * l.size && !text.ends_with(' ') && !g.text.starts_with(' ')
                    {
                        text.push(' ');
                    }
                }
                // Raised / lowered small type (10⁵, citation¹², CO₂) keeps its
                // place as Unicode superscript / subscript: "105" would change
                // the number.
                let small = g.size < 0.85 * l.size;
                let up = l.base - g.y > 0.18 * l.size;
                let down = g.y - l.base > 0.1 * l.size;
                match (small && up, small && down) {
                    (true, _) => text.push_str(&shift_script(&g.text, true)),
                    (_, true) => text.push_str(&shift_script(&g.text, false)),
                    _ => text.push_str(&g.text),
                }
                prev_end = Some(glyph_x1(g).max(prev_end.unwrap_or(f32::MIN)));
                prev_digit = g.text.ends_with(|c: char| c.is_ascii_digit());
                nb += g.bold as usize;
                ni += g.italic as usize;
                nv += g.visible as usize;
                if g.text.chars().any(char::is_alphanumeric) {
                    *fonts.entry(g.font).or_insert(0) += 1;
                    *colors.entry(g.color).or_insert(0) += 1;
                }
            }
            let n = l.g.len().max(1);
            let top = |m: &HashMap<u32, usize>| m.iter().max_by_key(|&(k, v)| (*v, *k)).map_or(0, |x| *x.0);
            TLine {
                x0: l.x0,
                x1: l.x1,
                base: l.base,
                size: l.size,
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                bold: nb * 2 > n,
                italic: ni * 2 > n,
                visible: nv * 2 > n,
                cell: false,
                bullet: bullet_of(&l.g.iter().map(|&i| &glyphs[i]).collect::<Vec<_>>()),
                font: top(&fonts),
                color: top(&colors),
            }
        })
        .filter(|l| !l.text.is_empty())
        .collect();
    join_drop_caps(&mut out);
    out
}

/// odt-agent: a drop cap is the first letter of the line at its top ("L" +
/// "ewy body dementia"). The letter goes to that line, and the lines beside it
/// start at the edge of the text under it: one paragraph again.
fn join_drop_caps(lines: &mut Vec<TLine>) {
    let mut k = 0;
    while k < lines.len() {
        let c = lines[k].clone();
        let letter = c.text.chars().count() == 1 && c.text.chars().all(char::is_alphabetic);
        let mut beside: Vec<usize> = Vec::new();
        if letter {
            beside = (0..lines.len())
                .filter(|&j| {
                    let l = &lines[j];
                    j != k
                        && c.size > 2.0 * l.size
                        && l.x0 >= c.x0 + 0.2 * c.size
                        && l.x0 - c.x1 < 1.5 * l.size
                        && l.base > c.base - 0.8 * c.size
                        && l.base < c.base + 0.3 * l.size
                })
                .collect();
            beside.sort_by(|&a, &b| lines[a].base.total_cmp(&lines[b].base));
        }
        if beside.len() < 2 || !lines[beside[0]].text.starts_with(char::is_alphabetic) {
            k += 1;
            continue;
        }
        let first = beside[0];
        let size = lines[first].size;
        // The letter's side bearing may reach into the gutter: the edge is
        // that of the lines right under it.
        let edge = lines
            .iter()
            .filter(|l| (l.size / size - 1.0).abs() < 0.1)
            .filter(|l| l.base > c.base + 0.3 * size && l.base < c.base + 2.5 * size)
            .map(|l| l.x0)
            .filter(|x| (x - c.x0).abs() < 0.2 * c.size)
            .fold(f32::MAX, f32::min);
        let edge = if edge < f32::MAX { edge } else { c.x0 };
        // "A 45-year-old man", "I have": a word of its own keeps its space.
        let apart = lines[first].text.starts_with(char::is_uppercase)
            || (matches!(c.text.as_str(), "A" | "I") && lines[first].x0 - c.x1 > 0.6 * size);
        lines[first].text = format!("{}{}{}", c.text, if apart { " " } else { "" }, lines[first].text);
        for &j in &beside {
            lines[j].x0 = edge;
        }
        lines.remove(k);
    }
}

/// odt-agent: the narrowest gap that is a space in this line, in ems. Usually
/// 0.2, but LaTeX squeezes a full line's spaces below that ("Weorganizeour…"):
/// when the gaps fall in two clear groups (letters touching, words apart), the
/// limit is between the groups.
fn word_space(g: &[&Glyph], size: f32) -> f32 {
    const USUAL: f32 = 0.2;
    let mut gaps: Vec<f32> = g
        .windows(2)
        .filter(|w| !w[0].text.trim().is_empty() && !w[1].text.trim().is_empty())
        .map(|w| (w[1].x - glyph_x1(w[0])) / size.max(0.1))
        .collect();
    if gaps.len() < 12 || g.iter().any(|g| g.text.trim().is_empty()) {
        return USUAL;
    }
    gaps.sort_by(|a, b| a.total_cmp(b));
    // Most gaps are inside words; the jump up to the first real space.
    let from = gaps.len() / 2;
    (from + 1..gaps.len())
        .filter(|&k| gaps[k - 1] <= 0.1 && gaps[k] >= 0.11 && gaps[k] - gaps[k - 1] >= 0.06)
        .map(|k| (gaps[k] + gaps[k - 1]) / 2.0)
        .next()
        .map_or(USUAL, |t| t.clamp(0.08, USUAL))
}

/// Column of a line between the gutters; across one = `usize::MAX`.
fn line_col(l: &TLine, gutters: &[(f32, f32)]) -> usize {
    let mut c = 0;
    for g in gutters {
        if l.x0 < g.0 + 1.0 && l.x1 > g.1 - 1.0 {
            return usize::MAX;
        }
        if l.x0 >= g.1 - 1.0 {
            c += 1;
        }
    }
    c
}

/// Table cells: a row with three or more separate pieces of short text (or
/// numbers) is a table row; short pieces in rows next to it (a wrapped cell,
/// an "Average" row) belong to the table too. Three columns of running text
/// have long pieces and are not a table.
fn mark_cells(lines: &mut [TLine], col: &[usize], body: &[f32]) {
    let n = lines.len();
    // odt-agent: digits counted against characters, not bytes, and a line 20
    // em wide or more is running text, never a cell: "old range of £20,000 to
    // £30,000 ($28,400 to $42,600 in US" (a third digits) beside a table in
    // the other column was cut out of its paragraph and translated alone.
    let short = |l: &TLine| {
        let t = l.text.trim();
        let chars = t.chars().filter(|c| !c.is_whitespace()).count();
        let digits = t.chars().filter(|c| c.is_ascii_digit()).count();
        (t.chars().count() <= 28 || digits * 3 >= chars) && l.x1 - l.x0 < 20.0 * l.size
    };
    // odt-agent: text set smaller than the body, in pieces under 20 em, is a
    // table's text even when its cells hold whole phrases ("Atypical
    // antidepressant with dopaminergic" | "Start with 150 mg daily…"). Three
    // columns of running text are body size, and a found gutter keeps them
    // apart anyway.
    // odt-agent: a title is no cell, whatever small lines stand beside it.
    let lead = body.iter().copied().fold(0.0f32, f32::max);
    let title = |l: &TLine| {
        lead > 0.5 && l.size > 1.5 * lead && l.text.chars().filter(|c| c.is_alphabetic()).count() >= 4
    };
    let small_size = |l: &TLine| body.iter().any(|b| *b > 0.5 && l.size < 0.92 * b);
    let small = |l: &TLine| small_size(l) && l.x1 - l.x0 < 20.0 * l.size;
    let cellish = |l: &TLine| short(l) || small(l);
    let same_row = |a: &TLine, b: &TLine| (a.base - b.base).abs() <= 0.3 * a.size.max(b.size);
    let apart = |a: &TLine, b: &TLine| {
        let s = a.size.max(b.size);
        b.x0 > a.x1 + 0.8 * s || a.x0 > b.x1 + 0.8 * s
    };
    let label = |l: &TLine| {
        let mut c = l.text.trim().chars();
        matches!((c.next(), c.next()), (Some(a), None) if a.is_alphabetic())
    };
    let mut cell = vec![false; n];
    for i in 0..n {
        // odt-agent: a long line (running text) is a cell only by pieces of
        // its own column: figure labels or a table in the other column on
        // the same baseline made a line of prose a "cell" (cut out of its
        // paragraph, translated alone, the text came out twice).
        let own = cellish(&lines[i]);
        let row: Vec<usize> = (0..n)
            .filter(|&j| same_row(&lines[i], &lines[j]) && (j == i || apart(&lines[i], &lines[j])))
            .filter(|&j| own || col[j] == col[i])
            .collect();
        let shorts = row.iter().filter(|&&j| cellish(&lines[j])).count();
        // odt-agent: a lone letter may be a figure's panel label ("A", "b"):
        // two of them beside a caption line made the caption a table. A row
        // needs two pieces besides such letters.
        let words = row.iter().filter(|&&j| !label(&lines[j])).count();
        if row.len() >= 3 && words >= 2 && shorts * 3 >= row.len() * 2 {
            cell[i] = true;
        }
    }
    // odt-agent: a table of two columns ("Clinical Feature" | "Score"): rows
    // of two cell-like pieces whose right pieces start at one x, three rows
    // or more near each other.
    let pairs: Vec<Option<usize>> = (0..n)
        .map(|i| {
            let row: Vec<usize> = (0..n)
                .filter(|&j| same_row(&lines[i], &lines[j]) && col[j] == col[i])
                .collect();
            if row.len() != 2 {
                return None;
            }
            let (a, b) = (row[0], row[1]);
            let (l, r) = if lines[a].x0 <= lines[b].x0 { (a, b) } else { (b, a) };
            // The left (label) cell may run wide; it is still set small.
            let ok = cellish(&lines[r]) && (cellish(&lines[l]) || small_size(&lines[l]));
            (ok && apart(&lines[l], &lines[r])).then_some(r)
        })
        .collect();
    for i in 0..n {
        let Some(r) = pairs[i] else { continue };
        let (x, base, size) = (lines[r].x0, lines[r].base, lines[r].size);
        let others = (0..n)
            .filter_map(|j| pairs[j])
            .filter(|&q| (lines[q].base - base).abs() > 0.5 * size && (lines[q].base - base).abs() < 80.0)
            .filter(|&q| (lines[q].x0 - x).abs() < 1.0)
            .collect::<std::collections::HashSet<_>>()
            .len();
        if others >= 2 {
            cell[i] = true;
        }
    }
    // Grow the table to short lines right above / below a cell, under its column.
    // odt-agent: until nothing changes; three passes left the rest of a long
    // cell outside the table, one block a line.
    loop {
        let snapshot = cell.clone();
        for i in 0..n {
            if cell[i] {
                continue;
            }
            let l = &lines[i];
            let short_l = cellish(l);
            let near = (0..n).any(|j| {
                let u = &lines[j];
                snapshot[j]
                    && if short_l {
                        (l.base - u.base).abs() <= 1.6 * l.size.max(u.size)
                            && l.x0 < u.x1 + 0.5 * l.size
                            && l.x1 > u.x0 - 0.5 * l.size
                    } else {
                        // odt-agent: the next line of a wide cell, set under
                        // it (flush or hanging indent) at the same size.
                        let dx = l.x0 - u.x0;
                        small_size(l)
                            && dx > -1.0
                            && dx <= 1.5 * l.size
                            && l.base - u.base > 0.8 * l.size
                            && l.base - u.base < 1.5 * l.size
                            && (l.size / u.size - 1.0).abs() <= 0.08
                            && l.x1 <= u.x1 + 2.0 * l.size
                    }
            });
            if near {
                cell[i] = true;
            }
        }
        if cell == snapshot {
            break;
        }
    }
    for (l, c) in lines.iter_mut().zip(cell) {
        l.cell = c && !title(l);
    }
}

/// Digits and signs as superscript (`up`) or subscript characters; anything
/// else unchanged.
pub fn shift_script(t: &str, up: bool) -> String {
    const SUP: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    const SUB: [char; 10] = ['₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇', '₈', '₉'];
    t.chars()
        .map(|c| match c {
            '0'..='9' => {
                let d = c as usize - '0' as usize;
                if up {
                    SUP[d]
                } else {
                    SUB[d]
                }
            }
            '+' => {
                if up {
                    '⁺'
                } else {
                    '₊'
                }
            }
            '-' | '−' => {
                if up {
                    '⁻'
                } else {
                    '₋'
                }
            }
            '(' => {
                if up {
                    '⁽'
                } else {
                    '₍'
                }
            }
            ')' => {
                if up {
                    '⁾'
                } else {
                    '₎'
                }
            }
            'n' if up => 'ⁿ',
            _ => c,
        })
        .collect()
}

/// Starts a list item / reference: "12.", "3)", "a)", "•", "–".
fn starts_item(t: &str) -> bool {
    let t = t.trim_start();
    let mut chars = t.chars();
    let Some(c0) = chars.next() else { return false };
    if matches!(
        c0,
        '•' | '·' | '▪' | '◦' | '■' | '□' | '●' | '○' | '–' | '—' | '-' | '*'
    ) {
        return t.chars().nth(1).is_some_and(char::is_whitespace);
    }
    if is_bullet(c0) {
        return has_bullet(t);
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() && digits.len() <= 3 {
        let rest = &t[digits.len()..];
        return (rest.starts_with(". ") || rest.starts_with(") ") || rest.starts_with('.'))
            && !rest.starts_with(".0")
            && !rest[1..].starts_with(|c: char| c.is_ascii_digit());
    }
    if c0.is_ascii_lowercase() {
        return t[1..].starts_with(") ");
    }
    false
}

fn ends_sentence(t: &str) -> bool {
    t.trim_end()
        .ends_with(['.', ':', '?', '!', ';', '”', '"', ')'])
}

/// odt-agent: a cell that wraps keeps its later lines indented under its
/// first (a hanging indent): "Endothelial cell" / "  denudation". Each line
/// stood alone and the AI, seeing half phrases, merged or moved them between
/// cells. A one-line cell group right under the last line of another, one
/// line step down, indented by 0.3–1.5 em, is joined to it.
fn join_cells(groups: Vec<(usize, Vec<usize>)>, lines: &[TLine]) -> Vec<(usize, Vec<usize>)> {
    let mut groups: Vec<Option<(usize, Vec<usize>)>> = groups.into_iter().map(Some).collect();
    let mut order: Vec<usize> = (0..groups.len()).collect();
    let first = |g: &Option<(usize, Vec<usize>)>| g.as_ref().map(|g| lines[g.1[0]].base).unwrap_or(0.0);
    order.sort_by(|&a, &b| first(&groups[a]).total_cmp(&first(&groups[b])));
    // odt-agent: a line ending in a page number and a capital after it are
    // two entries of a contents list ("Aspirin 540" / "Mechanism of Action
    // 540"), not one cell wrapped.
    let new_entry = |u: &TLine, l: &TLine| {
        let last = u.text.split_whitespace().last().unwrap_or("");
        !last.is_empty()
            && last.chars().all(|c| c.is_ascii_digit() || matches!(c, '–' | '-' | ','))
            && last.chars().any(|c| c.is_ascii_digit())
            && l.text.trim_start().chars().next().is_some_and(char::is_uppercase)
    };
    let wrapped = |u: &TLine, l: &TLine| {
        let word = l.text.split_whitespace().next().unwrap_or("");
        let need = (word.chars().count() as f32 + 1.0) * 0.6 * l.size + 0.5 * l.size;
        // A wrapped line is a run of words; one name a line is a list.
        u.text.split_whitespace().count() >= 4
            && !word.is_empty()
            && !l.text.trim_start().starts_with(['•', '–', '-', '*'])
            && u.x1.max(l.x1) - u.x1 <= need
    };
    for (pos, &k) in order.iter().enumerate() {
        let Some((c, idx)) = groups[k].clone() else { continue };
        let l = &lines[idx[0]];
        if idx.len() != 1 || !l.cell {
            continue;
        }
        let host = order[..pos].iter().rev().copied().find(|&h| {
            let Some((hc, hidx)) = &groups[h] else { return false };
            let u = &lines[*hidx.last().unwrap()];
            *hc == c
                && !new_entry(u, l)
                && hidx.iter().all(|&i| lines[i].cell)
                && (u.size / l.size - 1.0).abs() <= 0.08
                && l.base - u.base > 0.8 * l.size
                && l.base - u.base < 1.5 * l.size
                && ((l.x0 - u.x0 >= 0.3 * l.size && l.x0 - u.x0 <= 1.5 * l.size)
                    || (hidx.len() >= 2 && (l.x0 - u.x0).abs() < 1.0)
                    // odt-agent: flush under a line that is full (the next
                    // word would not have fitted after it): wrapped text, a
                    // caption beside a chart whose labels made it look like
                    // a table. A list of short cells has room and stays apart.
                    || ((l.x0 - u.x0).abs() < 1.0 && wrapped(u, l)))
                && l.x0 < u.x1
        });
        if let Some(h) = host {
            groups[h].as_mut().unwrap().1.push(idx[0]);
            groups[k] = None;
        }
    }
    groups.into_iter().flatten().collect()
}

/// odt-agent: a paragraph that runs over the edge of a band (a row of chart
/// labels across the gutter beside a caption) was cut in two there. A block
/// whose last line is full (wrapped) is joined with the block that starts right
/// under it, flush or a little indented, in the next band, same size.
fn join_bands(groups: Vec<(usize, Vec<usize>)>, lines: &[TLine], lband: &[usize]) -> Vec<(usize, Vec<usize>)> {
    let mut groups: Vec<Option<(usize, Vec<usize>)>> = groups.into_iter().map(Some).collect();
    let mut order: Vec<usize> = (0..groups.len()).collect();
    let first = |g: &Option<(usize, Vec<usize>)>| g.as_ref().map(|g| lines[g.1[0]].base).unwrap_or(0.0);
    order.sort_by(|&a, &b| first(&groups[a]).total_cmp(&first(&groups[b])));
    for (pos, &k) in order.iter().enumerate() {
        let Some((_, idx)) = groups[k].clone() else { continue };
        let l = &lines[idx[0]];
        let word = l.text.split_whitespace().next().unwrap_or("");
        if word.is_empty() || starts_item(&l.text) {
            continue;
        }
        let need = (word.chars().count() as f32 + 1.0) * 0.6 * l.size + 0.5 * l.size;
        let host = order[..pos].iter().rev().copied().find(|&h| {
            let Some((_, hidx)) = &groups[h] else { return false };
            let u = &lines[*hidx.last().unwrap()];
            let right = hidx.iter().map(|&i| lines[i].x1).fold(l.x1, f32::max);
            lband[*hidx.last().unwrap()] != lband[idx[0]]
                && u.cell == l.cell
                && (u.size / l.size - 1.0).abs() <= 0.08
                && l.base - u.base > 0.8 * l.size
                && l.base - u.base < 1.5 * l.size
                && l.x0 - u.x0 > -1.0
                && l.x0 - u.x0 < 1.5 * l.size
                && right - u.x1 <= need
                && u.text.split_whitespace().count() >= 4
        });
        if let Some(h) = host {
            let moved = groups[k].take().unwrap().1;
            groups[h].as_mut().unwrap().1.extend(moved);
        }
    }
    groups.into_iter().flatten().collect()
}

/// odt-agent: a short small line is taken for a label of a figure and stays as
/// printed; the subheads and row names of a table set in small type are such
/// lines too ("Required features"). One that stands in running small text is
/// text: flush with it right above or below, or on the row of it.
fn text_labels(blocks: &mut [SrcBlock], label: &[bool]) {
    let words = |b: &SrcBlock| {
        !b.text.contains(['@', '/']) && b.text.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 3)
    };
    let mut open: Vec<usize> = (0..blocks.len()).filter(|&i| label[i] && words(&blocks[i])).collect();
    let mut text: Vec<usize> = (0..blocks.len())
        .filter(|&i| {
            let b = &blocks[i];
            matches!(b.kind.as_str(), "footnote" | "list_item" | "paragraph")
                && b.translate
                && (b.lines >= 2 || b.text.chars().count() >= 30 || has_bullet(&b.text))
        })
        .collect();
    while let Some(p) = open.iter().position(|&i| {
        let b = &blocks[i];
        text.iter().any(|&j| {
            let o = &blocks[j];
            let gap = (o.rect[1] - b.rect[3]).max(b.rect[1] - o.rect[3]);
            let flush = (o.rect[0] - b.rect[0]).abs() < 1.5 && gap < 1.5 * b.size;
            let row = (o.rect[1] - b.rect[1]).abs() < 0.3 * b.size && o.rect[0] > b.rect[2];
            (o.size / b.size - 1.0).abs() < 0.2 && (flush || row)
        })
    }) {
        let i = open.remove(p);
        blocks[i].kind = "footnote".into();
        text.push(i);
    }
}

/// Join the lines of a block into flowing text (hyphenated words re-joined).
/// odt-agent: a line that ends although the next line's first word would
/// have fitted after it ends on purpose: a name in a list of names, a line of
/// an address, the last line of a paragraph. The group is cut there, so each
/// such line (or paragraph) is a block of its own and keeps its place. Joined,
/// a list of four names came out as one wrapped paragraph that ran over its
/// neighbours.
fn split_hard_breaks(
    groups: Vec<(usize, Vec<usize>)>,
    lines: &[TLine],
) -> Vec<(usize, Vec<usize>)> {
    let mut out = Vec::new();
    for (c, idx) in groups {
        if idx.len() < 2 || idx.iter().any(|&i| lines[i].cell) {
            out.push((c, idx));
            continue;
        }
        let x0 = idx.iter().map(|&i| lines[i].x0).fold(f32::MAX, f32::min);
        let x1 = idx.iter().map(|&i| lines[i].x1).fold(f32::MIN, f32::max);
        let mut cur = vec![idx[0]];
        for w in idx.windows(2) {
            let (a, b) = (&lines[w[0]], &lines[w[1]]);
            let first = b.text.split_whitespace().next().unwrap_or("");
            // Generous width estimate of the word (0.6 em a letter) plus a space.
            let need = (first.chars().count() as f32 + 1.0) * 0.6 * a.size + 0.5 * a.size;
            let hyphen = a.text.ends_with('-') || a.text.ends_with('\u{ad}');
            // Ragged on the left as well (centred / right-aligned lines): the
            // room is on both sides.
            let room = (x1 - a.x1) + if (a.x0 - x0) > a.size { a.x0 - x0 } else { 0.0 };
            if !hyphen && !first.is_empty() && room > need {
                out.push((c, std::mem::take(&mut cur)));
            }
            cur.push(w[1]);
        }
        out.push((c, cur));
    }
    out
}

fn join_lines(lines: &[&TLine]) -> String {
    let mut out = String::new();
    for l in lines {
        if out.is_empty() {
            out.push_str(&l.text);
            continue;
        }
        let next_lower = l.text.chars().next().is_some_and(|c| c.is_lowercase());
        if (out.ends_with('-') || out.ends_with('\u{ad}')) && next_lower {
            out.pop();
            out.push_str(&l.text);
        } else {
            out.push(' ');
            out.push_str(&l.text);
        }
    }
    out
}

/// odt-agent: the gutter beside a sidebar ("KEY POINTS" in the margin): too
/// little text for `find_gutters`, so its lines and those of the prose beside
/// it were read in turn. Five or more small lines flush at one x, next to five
/// or more lines of prose, on baselines of their own (in a table the rows line
/// up), and hardly a line of the page across the strip between.
fn side_column(glyphs: &[Glyph], body: f32) -> Option<(f32, f32)> {
    struct Run {
        x0: f32,
        x1: f32,
        y: f32,
        size: f32,
        n: usize,
    }
    if body <= 0.5 {
        return None;
    }
    let mut gs: Vec<&Glyph> = glyphs
        .iter()
        .filter(|g| g.size > 0.5 && g.x.is_finite() && g.y.is_finite() && !g.text.trim().is_empty())
        .collect();
    gs.sort_by(|a, b| ((a.y * 2.0).round()).total_cmp(&(b.y * 2.0).round()).then(a.x.total_cmp(&b.x)));
    let mut runs: Vec<Run> = Vec::new();
    for g in gs {
        match runs.last_mut() {
            Some(r) if (r.y - g.y).abs() <= 0.6 && g.x - r.x1 < 0.9 * g.size.max(r.size) => {
                r.x1 = r.x1.max(glyph_x1(g));
                r.size = r.size.max(g.size);
                r.n += 1;
            }
            _ => runs.push(Run { x0: g.x, x1: glyph_x1(g), y: g.y, size: g.size, n: 1 }),
        }
    }
    let small = |r: &Run| r.size < 0.92 * body && r.n >= 8;
    let prose = |r: &Run| (r.size / body - 1.0).abs() <= 0.12 && r.x1 - r.x0 > 15.0 * body;
    for s in runs.iter().filter(|r| small(r)) {
        // The sidebar's lines from this one down, a line step (or a paragraph
        // gap) apart.
        let mut side: Vec<&Run> = Vec::new();
        for r in runs.iter().filter(|r| small(r) && (r.x0 - s.x0).abs() < 1.0 && r.y >= s.y) {
            if side.last().is_some_and(|l| r.y - l.y > 3.0 * r.size) {
                break;
            }
            side.push(r);
        }
        if side.len() < 5 {
            continue;
        }
        let (y0, y1) = (s.y - body, side[side.len() - 1].y + body);
        let (sx0, sx1) = (s.x0, side.iter().map(|r| r.x1).fold(f32::MIN, f32::max));
        // A short sidebar stands beside few lines: the prose goes on under it.
        let main: Vec<&Run> = runs.iter().filter(|r| prose(r) && r.y > y0 && r.y < y1 + 8.0 * body).collect();
        if main.len() < 5 || main.iter().filter(|r| r.y < y1).count() < 2 {
            continue;
        }
        let (mx0, mx1) = (
            main.iter().map(|r| r.x0).fold(f32::MAX, f32::min),
            main.iter().map(|r| r.x1).fold(f32::MIN, f32::max),
        );
        let g = if mx1 < sx0 { (mx1, sx0) } else { (sx1, mx0) };
        let level = side.iter().filter(|r| main.iter().any(|m| (m.y - r.y).abs() < 0.1 * body)).count();
        let across = runs.iter().filter(|r| r.x0 < g.0 - 1.0 && r.x1 > g.1 + 1.0).count();
        if g.1 - g.0 >= 0.6 * body && level * 2 < side.len() && across <= 2 {
            return Some(g);
        }
    }
    None
}

/// Split the page into blocks. `None`: no usable text layer (scanned page,
/// invisible OCR text, or glyphs without readable letters).
pub fn layout(pg: &PageGlyphs) -> Option<PageLayout> {
    layout_with(pg, None)
}

/// odt-agent: `layout` told the book's styles and column patterns.
pub fn layout_with(pg: &PageGlyphs, prof: Option<&Profile>) -> Option<PageLayout> {
    let letters = |r: u16| {
        pg.glyphs
            .iter()
            .filter(|g| g.rot == r)
            .map(|g| g.text.chars().filter(|c| c.is_alphabetic()).count())
            .sum::<usize>()
    };
    let counts = [(0u16, letters(0)), (90, letters(90)), (270, letters(270))];
    if counts[1].1 + counts[2].1 == 0 {
        return layout_upright(pg, 40, prof);
    }
    // Text in several directions (a page turned sideways, a label up the
    // margin): each direction is laid out on its own, upright, then put back.
    let main_dir = counts.iter().max_by_key(|c| c.1).map(|c| c.0).unwrap_or(0);
    let mut main: Option<PageLayout> = None;
    let mut extra: Vec<SrcBlock> = Vec::new();
    for (dir, n) in counts {
        if n == 0 {
            continue;
        }
        let frame = to_frame(pg, dir);
        let min = if dir == main_dir { 40 } else { 8 };
        let Some(mut l) = layout_upright(&frame, min, if dir == 0 { prof } else { None }) else {
            continue;
        };
        for b in &mut l.blocks {
            b.rect = from_frame(b.rect, dir, pg.width, pg.height);
            b.rot = dir;
        }
        if dir == main_dir {
            l.width = pg.width;
            l.height = pg.height;
            l.images = pg.images.clone();
            main = Some(l);
        } else {
            extra.extend(l.blocks);
        }
    }
    let mut main = main?;
    main.blocks.extend(extra);
    for (i, b) in main.blocks.iter_mut().enumerate() {
        b.id = i + 1;
    }
    Some(main)
}

/// The glyphs of one direction, turned so that they read left to right.
fn to_frame(pg: &PageGlyphs, dir: u16) -> PageGlyphs {
    let (w, h) = (pg.width, pg.height);
    let map = |x: f32, y: f32| match dir {
        90 => (h - y, x),
        270 => (y, w - x),
        _ => (x, y),
    };
    let glyphs = pg
        .glyphs
        .iter()
        .filter(|g| g.rot == dir)
        .map(|g| {
            let (x, y) = map(g.x, g.y);
            Glyph {
                x,
                y,
                rot: 0,
                ..g.clone()
            }
        })
        .collect();
    let images = pg
        .images
        .iter()
        .map(|r| {
            let (ax, ay) = map(r[0], r[1]);
            let (bx, by) = map(r[2], r[3]);
            [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
        })
        .collect();
    let (fw, fh) = if dir == 0 { (w, h) } else { (h, w) };
    PageGlyphs {
        width: fw,
        height: fh,
        glyphs,
        images,
    }
}

/// A rectangle of the turned frame back on the page.
fn from_frame(r: [f32; 4], dir: u16, w: f32, h: f32) -> [f32; 4] {
    match dir {
        90 => [r[1], h - r[2], r[3], h - r[0]],
        270 => [w - r[3], r[0], w - r[1], r[2]],
        _ => r,
    }
}

fn layout_upright(pg: &PageGlyphs, min_letters: usize, prof: Option<&Profile>) -> Option<PageLayout> {
    let (w, h) = (pg.width.max(1.0), pg.height.max(1.0));
    // A scan with an OCR layer: the picture of the page is drawn and the text
    // is invisible on top. The OCR words have real positions: use them.
    let invisible = pg.glyphs.iter().filter(|g| !g.visible).count();
    let scan_area = pg
        .images
        .iter()
        .map(|r| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0))
        .fold(0.0f32, f32::max);
    if invisible * 3 > pg.glyphs.len() * 2 && scan_area >= 0.7 * w * h {
        let mut seen = pg.clone();
        for g in &mut seen.glyphs {
            g.visible = true;
        }
        // odt-agent: a scanned book is often stored as tiles (one picture per
        // text column or table box). A tile densely covered by OCR text is
        // text, not a figure: its lines must not become untranslated
        // `figure_text` (a whole table was left in English).
        seen.images.retain(|r| {
            let area = (r[2] - r[0]).max(1.0) * (r[3] - r[1]).max(1.0);
            let ink: f32 = pg
                .glyphs
                .iter()
                .filter(|g| g.x >= r[0] && g.x <= r[2] && g.y >= r[1] && g.y <= r[3])
                .map(|g| g.adv.max(0.5 * g.size) * g.size)
                .sum();
            ink < 0.08 * area
        });
        let mut l = layout_inner(&seen, true, min_letters, None)?;
        l.images = pg.images.clone();
        return Some(l);
    }
    layout_inner(pg, false, min_letters, prof)
}

fn layout_inner(pg: &PageGlyphs, ocr: bool, min_letters: usize, prof: Option<&Profile>) -> Option<PageLayout> {
    let (w, h) = (pg.width.max(1.0), pg.height.max(1.0));
    let invisible = pg.glyphs.iter().filter(|g| !g.visible).count();
    let letters: usize = pg
        .glyphs
        .iter()
        .filter(|g| g.visible)
        .map(|g| g.text.chars().filter(|c| c.is_alphabetic()).count())
        .sum();
    let all: usize = pg.glyphs.iter().map(|g| g.text.chars().count()).sum();
    if letters < min_letters || invisible * 3 > pg.glyphs.len() {
        return None;
    }
    // Text without letters (broken encodings show as symbols or private-use codes).
    let odd: usize = pg
        .glyphs
        .iter()
        .flat_map(|g| g.text.chars())
        .filter(|c| ('\u{e000}'..='\u{f8ff}').contains(c) || *c == '\u{fffd}' || c.is_control())
        .count();
    if odd * 10 > all {
        return None;
    }
    let mut sizes: Vec<f32> = pg.glyphs.iter().map(|g| g.size).collect();
    let em = median(&mut sizes);
    let spans: Vec<(f32, f32, f32)> = pg
        .glyphs
        .iter()
        .filter(|g| !g.text.trim().is_empty())
        .map(|g| (g.x, glyph_x1(g), g.y))
        .collect();
    let mut gutters = find_gutters(&spans, em);
    if gutters.is_empty() {
        gutters = body_gutters(&pg.glyphs, em);
    }
    // odt-agent: size of running text for `gutter_bands` and `mark_cells`:
    // the book's body size; without a profile, the sizes with the most letters
    // on the page (on a page of table that is the table's size, so a column of
    // cells would pass for a column of prose: the profile is better).
    let body_sizes: Vec<f32> = if let Some(b) = prof.map(|p| p.body_size).filter(|s| *s > 0.5) {
        vec![b]
    } else {
        let mut by: HashMap<i32, usize> = HashMap::new();
        for g in &pg.glyphs {
            let n = g.text.chars().filter(|c| c.is_alphabetic()).count();
            if n > 0 && g.size > 0.5 {
                *by.entry((g.size * 4.0).round() as i32).or_default() += n;
            }
        }
        // As `body_gutters`: the sizes with most letters (at most three, each
        // with a fifth of the leader's): a page of caption or figure labels
        // has more small letters than body letters.
        let mut sizes: Vec<(i32, usize)> = by.into_iter().collect();
        sizes.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
        let lead = sizes.first().map(|s| s.1).unwrap_or(0);
        sizes.iter().take(3).take_while(|s| s.1 * 5 >= lead).map(|s| s.0 as f32 / 4.0).collect()
    };
    // odt-agent: the book's own column pattern, when this page's running
    // text is set in it somewhere (a short column beside a figure, prose
    // beside a table above a table across the page).
    if gutters.is_empty() {
        if let Some(p) = prof.filter(|p| p.body_size > 0.5) {
            for c in &p.columns {
                let bands = gutter_bands(&pg.glyphs, &c.gutters, &[p.body_size]);
                if !c.gutters.is_empty() && c.gutters.iter().all(|g| bands.iter().any(|b| b.gutters.contains(g))) {
                    gutters = c.gutters.clone();
                    break;
                }
            }
        }
    }
    if gutters.is_empty() && !ocr {
        gutters.extend(side_column(&pg.glyphs, body_sizes.iter().copied().fold(0.0, f32::max)));
    }
    let bands = gutter_bands(&pg.glyphs, &gutters, &body_sizes);
    if std::env::var_os("ODT_DEBUG_BANDS").is_some() {
        eprintln!("bands {bands:?} body {body_sizes:?}");
    }
    let mut lines = make_lines_gap(&pg.glyphs, &gutters, if ocr { 3.0 } else { 1.6 });
    // Column of a line: between which of its band's gutters it lies (ids
    // unique on the page); across one = spanning.
    let lband: Vec<usize> = lines.iter().map(|l| band_of(&bands, l.base)).collect();
    let band_col = |l: &TLine, b: usize| match line_col(l, &bands[b].gutters) {
        usize::MAX => usize::MAX,
        c => bands[b].base + c,
    };
    let mut lc: Vec<usize> = lines.iter().zip(&lband).map(|(l, &b)| band_col(l, b)).collect();
    mark_cells(&mut lines, &lc, &body_sizes);
    if lines.len() < 2 {
        return None;
    }
    // Body size: the size carrying the most letters.
    let mut by_size: HashMap<i32, usize> = HashMap::new();
    for l in &lines {
        *by_size.entry((l.size * 4.0).round() as i32).or_default() += l.text.len();
    }
    let body = by_size
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(s, _)| *s as f32 / 4.0)
        .unwrap_or(em);
    // odt-agent: on a page that is mostly figure the labels carry the most
    // letters; a few lines in the book's body style say what the body is.
    let prof_body = prof
        .filter(|p| {
            p.body_size > 0.0
                && lines
                    .iter()
                    .filter(|l| (l.font == p.body_font || p.body_font == 0) && (l.size - p.body_size).abs() <= 0.3)
                    .count()
                    >= 3
        })
        .map(|p| p.body_size);
    let body = prof_body.unwrap_or(body);
    // odt-agent: the short last line of a paragraph across the columns (a
    // wide caption ending "Lancet. 2013;382:1329–1340.)") lies inside one
    // column: it stays with the line right above it, same size, same left
    // edge, one line step down, nothing of its column in between.
    if !gutters.is_empty() {
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by(|&a, &b| lines[a].base.total_cmp(&lines[b].base));
        for &i in &order {
            if lc[i] == usize::MAX || bands[lband[i]].gutters.is_empty() {
                continue;
            }
            let l = &lines[i];
            let edge = bands[lband[i]].gutters.iter().map(|g| g.0).find(|&g| g > l.x0).unwrap_or(f32::MAX);
            if l.x1 > edge - 2.0 * l.size {
                continue;
            }
            let above = (0..lines.len()).find(|&j| {
                let p = &lines[j];
                lc[j] == usize::MAX
                    && lband[j] == lband[i]
                    && (p.size / l.size - 1.0).abs() <= 0.08
                    && (p.x0 - l.x0).abs() < 1.5
                    && l.base - p.base > 0.8 * l.size
                    && l.base - p.base < 1.5 * l.size
            });
            let Some(j) = above else { continue };
            let pb = lines[j].base;
            let between = (0..lines.len()).any(|k| {
                k != i
                    && lc[k] == lc[i]
                    && lines[k].base > pb - 0.3 * l.size
                    && lines[k].base < l.base - 0.3 * l.size
                    && lines[k].x0 < l.x1
                    && lines[k].x1 > l.x0
            });
            if !between {
                lc[i] = usize::MAX;
            }
        }
    }
    let in_image = |l: &TLine| {
        let (cx, cy) = ((l.x0 + l.x1) / 2.0, l.base);
        pg.images.iter().any(|r| {
            let area = (r[2] - r[0]) * (r[3] - r[1]);
            // Not the scan of the whole page (OCR text lies on it).
            area > 0.02 * w * h
                && area < 0.6 * w * h
                && cx > r[0]
                && cx < r[2]
                && cy > r[1]
                && cy < r[3]
        })
    };
    // Lines across the columns are grouped band by band.
    let mut cols: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for i in 0..lines.len() {
        cols.entry((if lc[i] == usize::MAX { lband[i] } else { 0 }, lc[i])).or_default().push(i);
    }
    let mut cols: Vec<((usize, usize), Vec<usize>)> = cols.into_iter().collect();
    cols.sort_by_key(|(k, _)| *k);
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    for &((_, c), ref idx) in &cols {
        let mut idx = idx.clone();
        idx.sort_by(|&a, &b| {
            lines[a]
                .base
                .total_cmp(&lines[b].base)
                .then(lines[a].x0.total_cmp(&lines[b].x0))
        });
        // Right edge of the column's text (justified lines reach it).
        let mut rights: Vec<f32> = idx.iter().map(|&i| lines[i].x1).collect();
        rights.sort_by(f32::total_cmp);
        let col_right = rights[(rights.len() * 9 / 10).min(rights.len() - 1)];
        let mut lefts: Vec<f32> = idx.iter().map(|&i| lines[i].x0).collect();
        lefts.sort_by(f32::total_cmp);
        let col_left = lefts[lefts.len() / 10];
        // odt-agent: table cells and labels on a picture are grouped apart
        // from the running text: sorted by baseline they fell between two
        // lines of a caption and cut it into pieces.
        let (text_idx, side_idx): (Vec<usize>, Vec<usize>) =
            idx.iter().partition(|&&i| !(lines[i].cell || in_image(&lines[i])));
        for idx in [text_idx, side_idx] {
            let mut cur: Vec<usize> = Vec::new();
            for (pos, &i) in idx.iter().enumerate() {
                let l = &lines[i];
                let new_block = match cur.last() {
                    None => false,
                    Some(&p) => {
                        let pl = &lines[p];
                        let first = &lines[cur[0]];
                        let step = l.base - pl.base;
                        let lead = if cur.len() >= 2 {
                            lines[cur[1]].base - first.base
                        } else {
                            1.25 * pl.size
                        };
                        let size_change = (l.size / pl.size - 1.0).abs() > 0.08;
                        let style_change = l.bold != pl.bold && (l.bold || pl.bold);
                        let gap = step > lead + 0.45 * pl.size
                            || step > 2.2 * pl.size
                            || step < 0.3 * pl.size;
                        // Not under the block (a cell or label to the side).
                        let apart = l.x0 > pl.x1 + 0.5 * l.size || l.x1 < first.x0 - 0.5 * l.size;
                        let item = starts_item(&l.text) && (cur.len() > 1 || starts_item(&first.text))
                            || has_bullet(&l.text)
                            // odt-agent: back at the bullet's edge after lines
                            // hanging beside it: the item is over.
                            || (has_bullet(&first.text)
                                && cur.len() > 1
                                && pl.x0 > first.x0 + 0.5 * l.size
                                && l.x0 < pl.x0 - 0.5 * l.size);
                        // The previous line stopped short: the paragraph ended there.
                        // odt-agent: measured on the block once it has two lines
                    // (a caption beside a figure is narrower than its column).
                    let right = if cur.len() >= 2 {
                        cur.iter().map(|&k| lines[k].x1).fold(f32::MIN, f32::max)
                    } else {
                        col_right
                    };
                    // odt-agent: a bracket goes on with the sentence ("… (TABLE 2-2)"
                    // / "(CASE 2-1).").
                    let short = pl.x1 < right - 2.0 * pl.size && ends_sentence(&pl.text) && !opens_aside(&l.text);
                        // odt-agent: hanging indent (a reference list): the first
                        // line is full and the next ones are indented. Not a new
                        // paragraph when the line does not end a sentence, the
                        // indented line goes on in lower case or digits, or the
                        // line after it keeps the indent.
                        let hanging = cur.len() == 1 && pl.x1 >= col_right - 1.5 * pl.size && {
                            let next = idx.get(pos + 1).map(|&j| &lines[j]).filter(|n| {
                                n.base - l.base > 0.3 * l.size && n.base - l.base < 1.6 * l.size
                            });
                            let goes_on = l
                                .text
                                .trim_start()
                                .chars()
                                .next()
                                .is_some_and(|c| c.is_lowercase() || c.is_ascii_digit());
                            !ends_sentence(&pl.text)
                                || goes_on
                                || next.is_some_and(|n| (n.x0 - l.x0).abs() < 1.5)
                        };
                        // First-line indent of a new paragraph (not a hanging indent).
                        let indent = l.x0 > col_left + 0.8 * l.size
                            && l.x0 > pl.x0 + 0.8 * l.size
                            && !hanging
                            && !(cur.len() == 1 && starts_item(&first.text));
                        // Table cells stand alone.
                        let cell = l.cell || pl.cell;
                        size_change || style_change || gap || apart || item || short || indent || cell
                    }
                };
                if new_block {
                    groups.push((c, std::mem::take(&mut cur)));
                }
                cur.push(i);
            }
            if !cur.is_empty() {
                groups.push((c, cur));
            }
        }
    }
    // Body size again, now from whole blocks: the size of most running text,
    // reference lists and lists left out (a page of references is mostly 9 pt).
    let body = {
        let mut m: HashMap<i32, usize> = HashMap::new();
        for (_, idx) in &groups {
            let first = &lines[idx[0]];
            if idx.len() >= 2 && !starts_item(&first.text) {
                for &i in idx {
                    *m.entry((lines[i].size * 4.0).round() as i32).or_default() +=
                        lines[i].text.len();
                }
            }
        }
        m.iter()
            .max_by_key(|(_, n)| **n)
            .map(|(s, _)| *s as f32 / 4.0)
            .unwrap_or(body)
    };
    let body = prof_body.unwrap_or(body);
    let groups = split_hard_breaks(join_bands(join_cells(groups, &lines), &lines, &lband), &lines);
    let gband: Vec<usize> = groups.iter().map(|(_, idx)| lband[idx[0]]).collect();
    // odt-agent: blocks made heading only by the soft size rule (see below).
    let mut soft_marks: Vec<bool> = Vec::new();
    // odt-agent: short small lines taken for labels (see `text_labels`).
    let mut label_marks: Vec<bool> = Vec::new();
    let mut blocks: Vec<SrcBlock> = groups
        .into_iter()
        .map(|(c, idx)| {
            let ls: Vec<&TLine> = idx.iter().map(|&i| &lines[i]).collect();
            let x0 = ls.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
            let x1 = ls.iter().map(|l| l.x1).fold(f32::MIN, f32::max);
            let top = ls.iter().map(|l| l.top()).fold(f32::MAX, f32::min);
            let bot = ls.iter().map(|l| l.bot()).fold(f32::MIN, f32::max);
            let mut sz: Vec<f32> = ls.iter().map(|l| l.size).collect();
            let size = median(&mut sz);
            let leading = if ls.len() >= 2 {
                (ls[ls.len() - 1].base - ls[0].base) / (ls.len() - 1) as f32
            } else {
                0.0
            };
            let text = join_lines(&ls);
            let bold = ls.iter().filter(|l| l.bold).count() * 2 > ls.len();
            let italic = ls.iter().filter(|l| l.italic).count() * 2 > ls.len();
            // Alignment from the line edges.
            let align = if ls.len() >= 2 {
                let head: Vec<&&TLine> = ls[..ls.len() - 1].iter().collect();
                let r_spread = head.iter().map(|l| l.x1).fold(f32::MIN, f32::max)
                    - head.iter().map(|l| l.x1).fold(f32::MAX, f32::min);
                let l_spread = ls.iter().map(|l| l.x0).fold(f32::MIN, f32::max)
                    - ls.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
                let centers: Vec<f32> = ls.iter().map(|l| (l.x0 + l.x1) / 2.0).collect();
                let c_spread = centers.iter().copied().fold(f32::MIN, f32::max)
                    - centers.iter().copied().fold(f32::MAX, f32::min);
                if r_spread < 0.6 * size && l_spread < 2.5 * size {
                    "justify"
                } else if c_spread < 0.8 * size
                    && l_spread > 1.5 * size
                    && ls.iter().map(|l| l.x1).fold(f32::MIN, f32::max)
                        - ls.iter().map(|l| l.x1).fold(f32::MAX, f32::min)
                        > 1.5 * size
                {
                    // Centred: both edges ragged, the middles in a line.
                    "center"
                } else if l_spread > 1.5 * size && r_spread < 0.6 * size {
                    "right"
                } else {
                    "left"
                }
            } else {
                "left"
            };
            let figure = ls.iter().all(|l| in_image(l));
            let cell = ls.iter().all(|l| l.cell);
            let near_edge = bot < 0.07 * h || top > 0.93 * h;
            // odt-agent: the role of the style most of the block is set in,
            // from the book's profile ("" = the profile has no opinion).
            let role = prof.and_then(|p| {
                let mut w: HashMap<(u32, u32, i32), usize> = HashMap::new();
                for l in &ls {
                    *w.entry((l.font, l.color, (l.size * 2.0).round() as i32)).or_default() += l.text.len();
                }
                let (k, _) = w.into_iter().max_by_key(|&(k, n)| (n, k))?;
                p.style_of(k.0, k.1, k.2 as f32 / 2.0).map(|s| s.role.as_str())
            });
            let n_chars = text.chars().count();
            let caption_like = ["figure ", "fig. ", "table ", "box ", "hình ", "bảng "]
                .iter()
                .any(|p| text.to_lowercase().starts_with(p));
            // A 12 pt subhead over 10.5 pt body (1.14×): a little bigger,
            // short, not a sentence. Only when the profile knows nothing of
            // the style (it knows the book better than one page).
            let soft = size >= 1.08 * body
                && ls.len() <= 2
                && n_chars < 100
                && !text.trim_end().ends_with(['.', ',', ';', ':'])
                && role.is_none_or(str::is_empty);
            let strong = (size >= 1.15 * body && ls.len() <= 3 && n_chars < 200)
                || (bold && ls.len() <= 3 && n_chars < 150)
                || (role == Some("heading") && ls.len() <= 3 && n_chars < 200 && !caption_like);
            let mut by_soft = false;
            let mut label = false;
            let kind = if figure {
                "figure_text"
            } else if near_edge && ls.len() == 1 && n_chars < 120 {
                // odt-agent: before table_cell, a running head cut off at a
                // wide gap ("… Considerations   2247") is flagged as a cell.
                "header_footer"
            } else if cell {
                "table_cell"
            } else if strong || soft {
                by_soft = !strong;
                "heading"
            } else if ["Figure ", "Fig. ", "Table ", "Box ", "Hình ", "Bảng ", "FIGURE ", "TABLE ", "BOX "]
                .iter()
                .any(|p| text.starts_with(p))
            {
                "caption"
            } else if starts_item(&text) {
                "list_item"
            } else if size < 0.9 * body && ls.len() == 1 && text.chars().count() < 30 {
                label = true;
                "figure_text"
            } else if size < 0.9 * body {
                "footnote"
            } else {
                "paragraph"
            };
            soft_marks.push(by_soft);
            label_marks.push(label);
            // A hanging item: its later lines start under its text.
            let (hang, bullet_color) = match ls[0].bullet {
                Some((x, c)) if x - x0 < 4.0 * size && ls[1..].iter().all(|l| (l.x0 - x).abs() < 0.6 * size) => {
                    ((x - x0).max(0.0), c)
                }
                _ => (0.0, 0),
            };
            let translate = ocr || !jumbled(&text, x1 - x0, ls.len(), size);
            SrcBlock {
                id: 0,
                kind: kind.into(),
                text,
                rect: [x0, top, x1, bot],
                size,
                leading,
                lines: ls.len() as u32,
                bold,
                italic,
                align: align.into(),
                col: c,
                translate,
                cont: false,
                rot: 0,
                sans: None,
                hang,
                bullet_color,
            }
        })
        .collect();
    // odt-agent: headings found only by the soft rule (a little bigger, not
    // bold) are a list when a page has many of them (names of contributors).
    if soft_marks.iter().filter(|&&m| m).count() > 6 {
        for (b, _) in blocks.iter_mut().zip(&soft_marks).filter(|(_, &m)| m) {
            b.kind = "paragraph".into();
        }
    }
    text_labels(&mut blocks, &label_marks);
    // Reading order: band by band from the top (odt-agent); in a band, what
    // spans the columns above them, the columns left to right, what spans
    // them below.
    let mut cols_top = vec![f32::MAX; bands.len()];
    for (b, &k) in blocks.iter().zip(&gband) {
        if b.col != usize::MAX {
            cols_top[k] = cols_top[k].min(b.rect[1]);
        }
    }
    let mut keyed: Vec<(usize, SrcBlock)> = gband.into_iter().zip(blocks).collect();
    keyed.sort_by(|(ka, a), (kb, b)| {
        let band = |k: usize, x: &SrcBlock| {
            if x.col != usize::MAX {
                (k, 1, x.col)
            } else if x.rect[1] <= cols_top[k] {
                (k, 0, 0)
            } else {
                (k, 2, 0)
            }
        };
        band(*ka, a).cmp(&band(*kb, b)).then(a.rect[1].total_cmp(&b.rect[1]))
    });
    let mut blocks: Vec<SrcBlock> = keyed.into_iter().map(|(_, b)| b).collect();
    // A running header/footer stands apart; a line at the top of a column that
    // touches the text under it is the column's text.
    let rects: Vec<([f32; 4], f32)> = blocks.iter().map(|b| (b.rect, b.size)).collect();
    for (i, b) in blocks.iter_mut().enumerate() {
        if b.kind != "header_footer" {
            continue;
        }
        let close = rects.iter().enumerate().any(|(j, (r, _))| {
            j != i
                && r[0] < b.rect[2]
                && r[2] > b.rect[0]
                && (r[1] - b.rect[3]).max(b.rect[1] - r[3]) < 0.8 * b.size
        });
        if close {
            b.kind = if b.size < 0.9 * body {
                "footnote"
            } else {
                "paragraph"
            }
            .into();
        }
    }
    for i in 1..blocks.len() {
        let (prev, cur) = (&blocks[i - 1], &blocks[i]);
        let flows = matches!(prev.kind.as_str(), "paragraph" | "list_item" | "footnote");
        if flows
            && cur.kind == prev.kind
            && cur.text.chars().next().is_some_and(char::is_lowercase)
            && !ends_sentence(&prev.text)
            && (cur.col != prev.col || cur.rect[1] < prev.rect[1])
        {
            blocks[i].cont = true;
        }
    }
    for (i, b) in blocks.iter_mut().enumerate() {
        // OCR text has no weight: headings of books are bold.
        if ocr && b.kind == "heading" {
            b.bold = true;
        }
        b.id = i + 1;
        // Page numbers and pure numbers/symbols stay as printed.
        if !b.text.chars().any(char::is_alphabetic) {
            b.translate = false;
        }
    }
    Some(PageLayout {
        width: w,
        height: h,
        columns: gutters.len() + 1,
        gutters,
        blocks,
        body_size: body,
        ocr,
        images: pg.images.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(x: f32, y: f32, s: &str, size: f32) -> Vec<Glyph> {
        let mut out = Vec::new();
        let mut cx = x;
        for ch in s.chars() {
            out.push(Glyph {
                x: cx,
                y,
                adv: 0.5 * size,
                size,
                text: ch.to_string(),
                bold: false,
                italic: false,
                visible: true,
                rot: 0,
                font: 0,
                color: 0,
            });
            cx += 0.5 * size;
        }
        out
    }

    /// odt-agent: a figure page set in two columns. A small caption across the
    /// page, labels over the gutter and a footer watermark cross the gutter in
    /// more rows than `find_gutters` allows; the body-size pass still finds
    /// it, and no body line joins its neighbour across the gutter.
    fn two_columns_under_figure(body_lines: usize, caption_lines: usize) -> PageLayout {
        let mut g = Vec::new();
        let line = "abcdefghij abcdefghij abcdefghij abcdefg";
        for k in 0..caption_lines {
            let y = 40.0 + 10.0 * k as f32;
            // Real lines break words at different places: shift each line.
            let text = "Figure caption text running across the whole width of the page here and more.";
            g.extend(word(60.0, y, &text[(k * 3) % 11..], 8.0));
        }
        let top = 50.0 + 10.0 * caption_lines as f32;
        g.extend(word(230.0, top, "Angioblast", 8.0));
        g.extend(word(230.0, top + 9.0, "precursors", 8.0));
        for k in 0..body_lines {
            let y = top + 30.0 + 12.0 * k as f32;
            let t = &format!("{}{}", &line[(k * 4) % 9..], &line[..(k * 4) % 9]);
            g.extend(word(44.0, y, t, 10.0));
            g.extend(word(256.0, y, t, 10.0));
        }
        g.extend(word(236.0, 700.0, "thank you", 7.0));
        let pg = PageGlyphs { width: 504.0, height: 720.0, glyphs: g, images: Vec::new() };
        layout(&pg).expect("text page")
    }

    #[test]
    fn two_columns_found_despite_figure_text() {
        for (body, caption) in [(10, 3), (4, 12)] {
            let l = two_columns_under_figure(body, caption);
            assert_eq!(l.columns, 2, "body {body}, caption {caption}: {:?}", l.gutters);
            for b in l.blocks.iter().filter(|b| b.size == 10.0) {
                assert!(b.rect[2] < 250.0 || b.rect[0] > 250.0, "across the gutter: {:?}", b.rect);
                assert_eq!(b.lines as usize, body, "one block per column: {}", b.text);
            }
        }
    }

    /// Two justified columns 12 pt apart; a heading; a reference list with
    /// hanging indents; a superscript citation. Every block stays in its column,
    /// paragraphs split at the first-line indent, each reference is one block.
    #[test]
    fn two_columns_paragraphs_and_references() {
        let mut g = Vec::new();
        g.extend(word(44.0, 60.0, "Conclusion", 14.0));
        // Left column: two paragraphs (second starts indented), 40 chars per line → 200 pt.
        let line = "abcdefghij abcdefghij abcdefghij abcdefg";
        for k in 0..6 {
            let y = 90.0 + 12.0 * k as f32;
            let (x, t) = if k == 3 {
                (54.0, &line[2..])
            } else {
                (44.0, line)
            };
            let t = if k == 2 {
                "abcdefghij abcdefghij end."
            } else {
                t
            };
            g.extend(word(x, y, t, 10.0));
        }
        // Superscript citation at the end of the first line.
        g.extend(word(244.0, 86.0, "12", 6.0));
        // Right column: three references, hanging indent.
        let mut y = 90.0;
        for n in 4..7 {
            g.extend(word(
                256.0,
                y,
                &format!("{n}. Author AB. A title of a paper"),
                10.0,
            ));
            g.extend(word(
                266.0,
                y + 12.0,
                "on surgery. J Thorac 2005;3:10.",
                10.0,
            ));
            y += 24.0;
        }
        let pg = PageGlyphs {
            width: 504.0,
            height: 720.0,
            glyphs: g,
            images: Vec::new(),
        };
        let l = layout(&pg).expect("text page");
        assert_eq!(l.columns, 2, "{:?}", l.gutters);
        let texts: Vec<(&str, &str)> = l
            .blocks
            .iter()
            .map(|b| (b.kind.as_str(), b.text.as_str()))
            .collect();
        assert!(
            l.blocks
                .iter()
                .all(|b| b.rect[2] <= 250.0 || b.rect[0] >= 250.0),
            "{texts:?}"
        );
        let paras = l.blocks.iter().filter(|b| b.kind == "paragraph").count();
        let refs = l.blocks.iter().filter(|b| b.kind == "list_item").count();
        assert_eq!((paras, refs), (2, 3), "{texts:?}");
        assert_eq!(l.blocks[0].kind, "heading");
        assert!(
            l.blocks.iter().any(|b| b.text.contains("abcdefg¹²")),
            "{texts:?}"
        );
        // Reading order: left column before right column.
        let first_ref = l.blocks.iter().position(|b| b.kind == "list_item").unwrap();
        assert!(l.blocks[..first_ref]
            .iter()
            .all(|b| b.col == 0 || b.col == usize::MAX));
    }

    fn page(g: Vec<Glyph>) -> PageGlyphs {
        PageGlyphs { width: 504.0, height: 720.0, glyphs: g, images: Vec::new() }
    }

    /// Two columns of prose (10 pt) on top of the page.
    fn prose_two_columns(g: &mut Vec<Glyph>, rows: usize) {
        let line = "abcdefghij abcdefghij abcdefghij abcdefg";
        for k in 0..rows {
            let y = 60.0 + 12.0 * k as f32;
            let t = format!("{}{}", &line[(k * 4) % 9..], &line[..(k * 4) % 9]);
            g.extend(word(44.0, y, &t, 10.0));
            g.extend(word(256.0, y, &t, 10.0));
        }
    }

    /// odt-agent: the gutter of two columns of prose holds only where the
    /// prose is. A table across the page under it keeps its cells whole (a
    /// cell crossing the gutter was cut there, or its halves joined to the
    /// cells beside it), and each column of prose is still one block.
    #[test]
    fn table_across_page_under_two_columns() {
        let mut g = Vec::new();
        prose_two_columns(&mut g, 12);
        for r in 0..4 {
            let y = 250.0 + 24.0 * r as f32;
            g.extend(word(44.0, y, &format!("Drug {r}"), 8.0));
            g.extend(word(240.0, y, "Start with 150 mg daily", 8.0));
            g.extend(word(246.0, y + 10.0, "for three days", 8.0));
            g.extend(word(380.0, y, "Seizures, insomnia", 8.0));
        }
        let l = layout(&page(g)).expect("text page");
        assert_eq!(l.columns, 2, "{:?}", l.gutters);
        for b in l.blocks.iter().filter(|b| b.size == 10.0) {
            assert!(b.rect[2] < 250.0 || b.rect[0] > 250.0, "prose across the gutter: {:?}", b.rect);
            assert_eq!(b.lines, 12, "one block per column: {}", b.text);
        }
        let cells: Vec<&SrcBlock> = l.blocks.iter().filter(|b| b.text.contains("Start with")).collect();
        assert_eq!(cells.len(), 4, "{:?}", l.blocks.iter().map(|b| &b.text).collect::<Vec<_>>());
        for b in cells {
            assert_eq!(b.text, "Start with 150 mg daily for three days");
        }
    }

    /// odt-agent: a line of prose a third digits ("£20,000 to £30,000
    /// ($28,400…") beside a table in the other column stays in its paragraph.
    #[test]
    fn numbers_in_prose_beside_a_table() {
        let mut g = Vec::new();
        let line = "abcdefghij abcdefghij abcdefghij abcdefg";
        for k in 0..8 {
            let y = 60.0 + 12.0 * k as f32;
            let t = if k == 3 { "range of 20,000 to 30,000 (28,400 to 42," } else { line };
            g.extend(word(44.0, y, t, 10.0));
        }
        for k in 0..8 {
            let y = 60.0 + 12.0 * k as f32;
            g.extend(word(256.0, y, &format!("{k}a"), 8.0));
            g.extend(word(300.0, y, "Reviews", 8.0));
            g.extend(word(380.0, y, &format!("{}", 10 + k), 8.0));
        }
        // More prose in the right column below the table: the gutter is real.
        for k in 0..8 {
            g.extend(word(256.0, 180.0 + 12.0 * k as f32, line, 10.0));
        }
        let l = layout(&page(g)).expect("text page");
        let b = l.blocks.iter().find(|b| b.text.contains("20,000")).expect("the line");
        assert_eq!(b.lines, 8, "cut out of its paragraph: {}", b.text);
    }

    /// odt-agent: "L" (drop cap) + "ewy body…": one paragraph, and the text of
    /// the other column is not drawn into it.
    #[test]
    fn drop_cap_joins_its_paragraph() {
        let mut g = Vec::new();
        for k in 0..20 {
            g.extend(word(54.0, 100.0 + 9.5 * k as f32, "narrow column text ab", 7.5));
        }
        g.extend(word(169.0, 171.0, "L", 90.0));
        for k in 0..14 {
            let (x, t) = match k {
                0 => (222.0, "ewy body dementia is the second most common one of all it"),
                1..=4 => (222.0, "Parkinson disease dementia and both of them are relatedit"),
                _ => (178.0, "neurites composed of misfolded protein and the term has been used"),
            };
            g.extend(word(x, 105.0 + 13.0 * k as f32, t, 10.5));
        }
        let l = layout(&PageGlyphs { width: 585.0, height: 783.0, glyphs: g, images: Vec::new() }).unwrap();
        assert!(l.blocks.iter().all(|b| b.size < 20.0), "{:?}", l.blocks);
        let b = l.blocks.iter().find(|b| b.text.starts_with("Lewy body")).expect("drop cap joined");
        assert_eq!(b.lines, 14, "{}", b.text);
        assert!((b.rect[0] - 178.0).abs() < 1.0);
        assert!(!b.text.contains("narrow"));
    }

    #[test]
    fn a_superscript_still_joins_its_line() {
        let mut g = word(50.0, 100.0, "CO", 20.0);
        g.extend(word(70.5, 103.0, "2", 9.0));
        assert_eq!(make_lines(&g, &[])[0].text, "CO₂");
    }

    #[test]
    fn jumbled_text_is_not_sent() {
        assert!(jumbled(&"abcdefghij".repeat(30), 478.0, 1, 90.0));
        assert!(!jumbled("Dementia With Lewy Bodies and more words here", 500.0, 1, 24.0));
        assert!(!jumbled(&"abcdefghi ".repeat(8), 350.0, 1, 10.0));
    }

    /// odt-agent: a table in small type: subheads and one-word items are text,
    /// a wrapped item is one block that hangs beside its bullet.
    #[test]
    fn small_bullet_list_is_whole() {
        let mut g = Vec::new();
        for k in 0..6 {
            g.extend(word(60.0, 60.0 + 13.0 * k as f32, "running text of the page set in the body size, line after line", 10.5));
        }
        g.extend(word(60.0, 200.0, "Required features", 8.5));
        let mut item = |y: f32, t: &str| {
            g.extend(word(60.0, y, "◆", 8.5));
            g.extend(word(70.0, y, t, 8.5));
        };
        item(216.0, "Impairment in one or more cognitive domains, executive");
        item(242.0, "Fluctuations");
        g.extend(word(70.0, 226.4, "function, and visual processing", 8.5));
        g.extend(word(400.0, 500.0, "Axis label", 8.5));
        let l = layout(&PageGlyphs { width: 585.0, height: 783.0, glyphs: g, images: Vec::new() }).unwrap();
        let of = |t: &str| l.blocks.iter().find(|b| b.text.starts_with(t)).unwrap_or_else(|| panic!("{t}: {:?}", l.blocks));
        assert_eq!(of("Required").kind, "footnote");
        let it = of("◆ Impairment");
        assert_eq!((it.kind.as_str(), it.lines, it.hang), ("list_item", 2, 10.0));
        assert_eq!(of("◆ Fluct").kind, "list_item");
        assert_eq!(of("Axis").kind, "figure_text");
    }

    #[test]
    fn a_lettered_item_is_no_aside() {
        assert!(opens_aside("(CASE 2-1). The next"));
        assert!(!opens_aside("(B) RSR pattern"));
        assert!(!opens_aside("(iii) small Q waves"));
        assert!(!opens_aside("RSR pattern"));
    }

    #[test]
    fn sidebar_is_a_column() {
        let mut g = Vec::new();
        for k in 0..30 {
            g.extend(word(54.0, 80.0 + 13.0 * k as f32, "Studies suggest survival of approximately five years after onset ab", 10.5));
        }
        for k in 0..7 {
            g.extend(word(422.0, 85.0 + 10.6 * k as f32, "used to treat it in the", 8.5));
        }
        let l = layout(&PageGlyphs { width: 585.0, height: 783.0, glyphs: g, images: Vec::new() }).unwrap();
        assert_eq!(l.columns, 2);
        assert_eq!(l.blocks.iter().map(|b| b.lines).max(), Some(30));
    }
}
