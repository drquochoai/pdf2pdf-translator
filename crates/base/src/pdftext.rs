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
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::Pdf;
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
        let mut style: Option<(bool, bool)> = None;
        for g in run.glyphs() {
            let t = match g.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => continue,
            };
            let (bold, italic) = *style.get_or_insert_with(|| match &**g {
                HGlyph::Outline(o) => o
                    .font_data()
                    .map(|d| {
                        let name = d.postscript_name.unwrap_or_default().to_ascii_lowercase();
                        let bold = d.weight.is_some_and(|w| w >= 600)
                            || ["bold", "demi", "semibold", "black", "heavy"]
                                .iter()
                                .any(|w| name.contains(w));
                        let italic =
                            d.is_italic || name.contains("italic") || name.contains("oblique");
                        (bold, italic)
                    })
                    .unwrap_or((false, false)),
                HGlyph::Type3(_) => (false, false),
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
    if typical < 5.0 {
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
            let (ga, gb) = (x0 + start as f32, x0 + k as f32);
            let right = total - left - gap;
            if gb - ga >= 0.5 * em
                && gb - ga <= 8.0 * em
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
    let starts: Vec<(f32, f32, f32)> = lines.iter().map(|l| (l.x0, l.base, l.x1 - l.x0)).collect();
    let mut cut: Vec<L> = Vec::new();
    for l in &mut lines {
        l.g.sort_by(|&a, &b| glyphs[a].x.total_cmp(&glyphs[b].x));
        let line_x1 = l.x1;
        let at = (1..l.g.len()).find(|&k| {
            let (p, g) = (&glyphs[l.g[k - 1]], &glyphs[l.g[k]]);
            let (Some(a), Some(b)) = (p.text.chars().last(), g.text.chars().next()) else {
                return false;
            };
            // Word boundary without a space: "VeinNo", "Depth0.5".
            let boundary = (a.is_lowercase() && b.is_uppercase()) || (a.is_alphabetic() && b.is_ascii_digit());
            let cell = 8.0 * g.size;
            boundary
                && g.x - glyph_x1(p) < 0.15 * g.size
                && line_x1 - g.x < cell
                && starts
                    .iter()
                    .filter(|&&(x0, base, w)| {
                        (x0 - g.x).abs() < 0.8
                            && w < cell
                            && (base - l.base).abs() > 0.5 * l.size
                            && (base - l.base).abs() < 80.0
                    })
                    .count()
                    >= 2
        });
        if let Some(k) = at {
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
    lines.extend(cut);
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
    lines
        .into_iter()
        .map(|mut l| {
            l.g.sort_by(|&a, &b| glyphs[a].x.total_cmp(&glyphs[b].x));
            let mut text = String::new();
            let mut prev_end: Option<f32> = None;
            let (mut nb, mut ni, mut nv) = (0usize, 0usize, 0usize);
            for &i in &l.g {
                let g = &glyphs[i];
                if let Some(end) = prev_end {
                    if g.x - end > 0.2 * l.size && !text.ends_with(' ') && !g.text.starts_with(' ')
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
                nb += g.bold as usize;
                ni += g.italic as usize;
                nv += g.visible as usize;
            }
            let n = l.g.len().max(1);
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
            }
        })
        .filter(|l| !l.text.is_empty())
        .collect()
}

/// Table cells: a row with three or more separate pieces of short text (or
/// numbers) is a table row; short pieces in rows next to it (a wrapped cell,
/// an "Average" row) belong to the table too. Three columns of running text
/// have long pieces and are not a table.
fn mark_cells(lines: &mut [TLine]) {
    let n = lines.len();
    let short = |l: &TLine| {
        let t = l.text.trim();
        t.chars().count() <= 28 || t.chars().filter(|c| c.is_ascii_digit()).count() * 3 >= t.len()
    };
    let same_row = |a: &TLine, b: &TLine| (a.base - b.base).abs() <= 0.3 * a.size.max(b.size);
    let apart = |a: &TLine, b: &TLine| {
        let s = a.size.max(b.size);
        b.x0 > a.x1 + 0.8 * s || a.x0 > b.x1 + 0.8 * s
    };
    let mut cell = vec![false; n];
    for i in 0..n {
        let row: Vec<usize> = (0..n)
            .filter(|&j| same_row(&lines[i], &lines[j]) && (j == i || apart(&lines[i], &lines[j])))
            .collect();
        let shorts = row.iter().filter(|&&j| short(&lines[j])).count();
        if row.len() >= 3 && shorts * 3 >= row.len() * 2 {
            cell[i] = true;
        }
    }
    // Grow the table to short lines right above / below a cell, under its column.
    for _ in 0..3 {
        let snapshot = cell.clone();
        for i in 0..n {
            if cell[i] || !short(&lines[i]) {
                continue;
            }
            let l = &lines[i];
            let near = (0..n).any(|j| {
                snapshot[j]
                    && (l.base - lines[j].base).abs() <= 1.6 * l.size.max(lines[j].size)
                    && l.x0 < lines[j].x1 + 0.5 * l.size
                    && l.x1 > lines[j].x0 - 0.5 * l.size
            });
            if near {
                cell[i] = true;
            }
        }
    }
    for (l, c) in lines.iter_mut().zip(cell) {
        l.cell = c;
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

/// Split the page into blocks. `None`: no usable text layer (scanned page,
/// invisible OCR text, or glyphs without readable letters).
pub fn layout(pg: &PageGlyphs) -> Option<PageLayout> {
    let letters = |r: u16| {
        pg.glyphs
            .iter()
            .filter(|g| g.rot == r)
            .map(|g| g.text.chars().filter(|c| c.is_alphabetic()).count())
            .sum::<usize>()
    };
    let counts = [(0u16, letters(0)), (90, letters(90)), (270, letters(270))];
    if counts[1].1 + counts[2].1 == 0 {
        return layout_upright(pg, 40);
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
        let Some(mut l) = layout_upright(&frame, min) else {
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

fn layout_upright(pg: &PageGlyphs, min_letters: usize) -> Option<PageLayout> {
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
        let mut l = layout_inner(&seen, true, min_letters)?;
        l.images = pg.images.clone();
        return Some(l);
    }
    layout_inner(pg, false, min_letters)
}

fn layout_inner(pg: &PageGlyphs, ocr: bool, min_letters: usize) -> Option<PageLayout> {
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
    let gutters = find_gutters(&spans, em);
    let mut lines = make_lines_gap(&pg.glyphs, &gutters, if ocr { 3.0 } else { 1.6 });
    mark_cells(&mut lines);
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
    // Column of a line: between which gutters it lies; across one = spanning.
    let col_of = |l: &TLine| -> usize {
        let mut c = 0;
        for g in &gutters {
            if l.x0 < g.0 + 1.0 && l.x1 > g.1 - 1.0 {
                return usize::MAX;
            }
            if l.x0 >= g.1 - 1.0 {
                c += 1;
            }
        }
        c
    };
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
    let mut cols: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        cols.entry(col_of(l)).or_default().push(i);
    }
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    for (&c, idx) in &cols {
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
        let mut cur: Vec<usize> = Vec::new();
        for &i in &idx {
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
                    let item = starts_item(&l.text) && (cur.len() > 1 || starts_item(&first.text));
                    // The previous line stopped short: the paragraph ended there.
                    let short = pl.x1 < col_right - 2.0 * pl.size && ends_sentence(&pl.text);
                    // First-line indent of a new paragraph (not a hanging indent).
                    let indent = l.x0 > col_left + 0.8 * l.size
                        && l.x0 > pl.x0 + 0.8 * l.size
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
    let groups = split_hard_breaks(groups, &lines);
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
            let kind = if figure {
                "figure_text"
            } else if cell {
                "table_cell"
            } else if near_edge && ls.len() == 1 && text.chars().count() < 80 {
                "header_footer"
            } else if (size >= 1.15 * body && ls.len() <= 3 && text.chars().count() < 200)
                || (bold && ls.len() <= 3 && text.chars().count() < 150)
            {
                "heading"
            } else if ["Figure ", "Fig. ", "Table ", "Box ", "Hình ", "Bảng "]
                .iter()
                .any(|p| text.starts_with(p))
            {
                "caption"
            } else if starts_item(&text) {
                "list_item"
            } else if size < 0.9 * body && ls.len() == 1 && text.chars().count() < 30 {
                "figure_text"
            } else if size < 0.9 * body {
                "footnote"
            } else {
                "paragraph"
            };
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
                translate: true,
                cont: false,
                rot: 0,
                sans: None,
            }
        })
        .collect();
    // Reading order: what spans the columns above them, the columns left to
    // right, what spans them below.
    let cols_top = blocks
        .iter()
        .filter(|b| b.col != usize::MAX)
        .map(|b| b.rect[1])
        .fold(f32::MAX, f32::min);
    blocks.sort_by(|a, b| {
        let band = |x: &SrcBlock| {
            if x.col != usize::MAX {
                (1, x.col)
            } else if x.rect[1] <= cols_top {
                (0, 0)
            } else {
                (2, 0)
            }
        };
        band(a).cmp(&band(b)).then(a.rect[1].total_cmp(&b.rect[1]))
    });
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
            });
            cx += 0.5 * size;
        }
        out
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
}
