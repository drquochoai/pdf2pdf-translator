//! Read the text layer of a PDF page (when it has one) with hayro, so the glossary
//! can be filtered to the terms that actually occur on that page.
//!
//! Scanned pages have no text layer: `page_text` returns an empty string for them.

use std::collections::HashSet;

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::kurbo::{Affine, BezPath, Rect};
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::Pdf;

struct Collector {
    /// (x, y, advance, text) per glyph, in page space (advance 0 = unknown).
    glyphs: Vec<(f64, f64, f64, String)>,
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
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for g in run.glyphs() {
            let t = match g.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => continue,
            };
            let tr = props.transform * g.transform();
            let p = tr.translation();
            let adv = match &**g {
                Glyph::Outline(o) => o.advance_width().unwrap_or(0.0) as f64,
                Glyph::Type3(t3) => t3.advance_width().unwrap_or(0.0) as f64,
            };
            let [a, b, ..] = tr.as_coeffs();
            self.glyphs
                .push((p.x, p.y, adv * (a * a + b * b).sqrt(), t));
        }
    }
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Rebuild readable text from positioned glyphs using their advance widths:
/// a space where the gap after a glyph is wider than ~0.15 em, a new line when
/// the baseline moves.
fn assemble(glyphs: &[(f64, f64, f64, String)]) -> String {
    let mut advs: Vec<f64> = glyphs.iter().map(|g| g.2).filter(|a| *a > 0.0).collect();
    advs.sort_by(|a, b| a.total_cmp(b));
    let typical = advs.get(advs.len() / 2).copied().unwrap_or(5.0).max(0.3);
    let mut out = String::new();
    let mut prev: Option<(f64, f64, f64)> = None;
    for (x, y, adv, t) in glyphs {
        if let Some((px, py, padv)) = prev {
            let end = px + if padv > 0.0 { padv } else { typical };
            if (y - py).abs() > typical * 0.9 {
                if !out.ends_with(['\n', ' ']) {
                    out.push('\n');
                }
            } else if x - end > typical * 0.3 && !out.ends_with(' ') && !t.starts_with(' ') {
                out.push(' ');
            }
        }
        out.push_str(t);
        prev = Some((*x, *y, *adv));
    }
    out
}

/// Text of every page (index = page number - 1). Empty string = no text layer.
pub fn all_pages_text(bytes: &[u8]) -> Vec<String> {
    pages_text(bytes, None)
}

/// Preserve the PDF page indices while extracting only the requested pages.
pub fn selected_pages_text(bytes: &[u8], pages: &[usize]) -> Vec<String> {
    let selected = pages.iter().copied().collect();
    pages_text(bytes, Some(&selected))
}

fn pages_text(bytes: &[u8], selected: Option<&HashSet<usize>>) -> Vec<String> {
    let Ok(pdf) = Pdf::new(bytes.to_vec()) else {
        return Vec::new();
    };
    let cache = InterpreterCache::new();
    pdf.pages()
        .iter()
        .enumerate()
        .map(|(index, page)| {
            if selected.is_some_and(|pages| !pages.contains(&index)) {
                return String::new();
            }
            let mut c = Collector { glyphs: Vec::new() };
            let mut ctx = Context::new(
                Affine::IDENTITY,
                Rect::new(0.0, 0.0, 1.0, 1.0),
                &cache,
                pdf.xref(),
                InterpreterSettings::default(),
            );
            interpret_page(page, &mut ctx, &mut c);
            let text = assemble(&c.glyphs);
            // A handful of stray glyphs (page number, a logo) is not a text layer.
            if text.chars().filter(|c| c.is_alphanumeric()).count() < 30 {
                String::new()
            } else {
                text
            }
        })
        .collect()
}
