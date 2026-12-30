//! odt-agent: the book's own style sheet ("hồ sơ sách").
//!
//! A book sets every heading level, the body, captions… in a few fixed styles
//! (typeface, size, colour) and its pages in a few column patterns. Measured
//! once over a sample of pages, they tell `pdftext::layout` what one page
//! alone cannot: a 12 pt subhead over 10.5 pt body is a heading in this book;
//! a page with four lines of prose beside a figure still has the book's two
//! columns. Three sources, cheapest first: statistics of the sample (always),
//! the PDF bookmarks (when the book has them: a style its titles are set in is
//! a heading, at their level), and an AI looking at a few sample pages
//! (optional, see the agent: it only corrects roles style by style).
//! Saved once per book and fixed: running again gives the same blocks.

use crate::pdftext::{self, PageGlyphs, TLine};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Bump when the statistics or what `finish` decides change.
pub const PROFILE_VERSION: u32 = 2;

/// One style of the book: lines set in one typeface, size and colour.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Style {
    /// "S1", "S2"… by letters, most first (S1 is usually the body).
    pub id: String,
    pub size: f32,
    pub font: u32,
    pub color: u32,
    pub chars: u64,
    pub lines: u32,
    pub pages: u32,
    /// Lines that do not fill their column (under 85% of it).
    pub short: u32,
    /// Lines in a run of at most two lines of this style (a heading stands alone).
    pub alone: u32,
    /// Lines starting with a capital letter or a digit.
    pub cap: u32,
    /// Lines matching a bookmark title on their page.
    pub outline: u32,
    /// Lines starting "Table", "Figure", "Box"… (a caption style).
    #[serde(default)]
    pub caption: u32,
    pub samples: Vec<String>,
    /// "body", "heading", "other" (known not a heading), "" (no opinion).
    pub role: String,
    /// Heading level 1 (biggest) … 6.
    pub level: u8,
    /// Who decided the role: "thong-ke", "muc-luc", "ai".
    pub by: String,
}

/// Gutters (x ranges, points) that a share of the pages has.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ColPattern {
    pub gutters: Vec<(f32, f32)>,
    pub pages: u32,
}

/// What the AI said when it checked the profile on sample pages.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AiCheck {
    pub ok: bool,
    pub model: String,
    pub pages: Vec<usize>,
    /// Style ids whose role the AI changed, "S7: heading 2" …
    pub changed: Vec<String>,
    pub notes: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub v: u32,
    pub doc: String,
    /// Pages measured (1-based).
    pub sampled: Vec<usize>,
    pub body_size: f32,
    pub body_font: u32,
    pub body_color: u32,
    pub styles: Vec<Style>,
    pub columns: Vec<ColPattern>,
    /// Pages of the sample read as one column.
    pub one_column: u32,
    #[serde(default)]
    pub ai: Option<AiCheck>,
    /// Lines of the sample pages by page (for the AI check; not saved).
    #[serde(skip)]
    pub page_lines: BTreeMap<usize, Vec<(String, f32, String)>>,
    /// Gutters found on each sample page (not saved).
    #[serde(skip)]
    pub page_cols: BTreeMap<usize, usize>,
}

fn size_key(size: f32) -> i32 {
    (size * 2.0).round() as i32
}

impl Profile {
    /// The style of a run of text (typeface, colour, size within 0.3 pt).
    pub fn style_of(&self, font: u32, color: u32, size: f32) -> Option<&Style> {
        self.styles
            .iter()
            .filter(|s| (s.font == font || s.font == 0) && s.color == color && (s.size - size).abs() <= 0.3)
            .min_by(|a, b| (a.size - size).abs().total_cmp(&(b.size - size).abs()))
    }

    /// What decides the blocks: changes when a role, a level or a column
    /// pattern changes (the pages are then read again), not when only the
    /// counts or the AI note do.
    pub fn key(&self) -> String {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut eat = |s: &str| {
            for b in s.bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        };
        eat(&format!("v{} b{:.1}", self.v, self.body_size));
        for s in &self.styles {
            if !s.role.is_empty() {
                eat(&format!("{}:{:.1}:{}:{}:{}:{};", s.id, s.size, s.font, s.color, s.role, s.level));
            }
        }
        for c in &self.columns {
            eat(&format!("{:?};", c.gutters));
        }
        format!("{h:016x}")
    }

    /// One line per decision, for the person running the program.
    pub fn describe(&self) -> String {
        let mut out = format!(
            "Hồ sơ sách: {} trang mẫu, chữ thường {:.1}pt",
            self.sampled.len(),
            self.body_size
        );
        let mut heads: Vec<&Style> = self.styles.iter().filter(|s| s.role == "heading").collect();
        heads.sort_by_key(|s| s.level);
        for s in heads {
            let by = match s.by.as_str() {
                "muc-luc" => "mục lục",
                "ai" => "AI",
                _ => "thống kê",
            };
            out += &format!(
                "\n  tiêu đề cấp {}: {:.1}pt ({}, {} trang, theo {by}) — vd. \"{}\"",
                s.level,
                s.size,
                s.id,
                s.pages,
                s.samples.first().map(String::as_str).unwrap_or("")
            );
        }
        let total = self.sampled.len().max(1) as f32;
        for c in &self.columns {
            out += &format!(
                "\n  {} cột: {:.0}% trang mẫu (khe {:?})",
                c.gutters.len() + 1,
                100.0 * c.pages as f32 / total,
                c.gutters.iter().map(|g| (g.0.round() as i32, g.1.round() as i32)).collect::<Vec<_>>()
            );
        }
        out += &format!("\n  1 cột: {:.0}% trang mẫu", 100.0 * self.one_column as f32 / total);
        if let Some(a) = &self.ai {
            if a.ok {
                out += &format!(
                    "\n  AI ({}) đã xem trang {:?}: {}",
                    a.model,
                    a.pages,
                    if a.changed.is_empty() { "đồng ý".to_string() } else { format!("sửa {}", a.changed.join(", ")) }
                );
            } else {
                out += &format!("\n  AI chưa xem được: {}", a.notes);
            }
        }
        out
    }
}

#[derive(Default)]
struct Acc {
    size_sum: f64,
    chars: u64,
    lines: u32,
    pages: HashSet<usize>,
    short: u32,
    alone: u32,
    cap: u32,
    outline: u32,
    caption: u32,
    levels: HashMap<u8, u32>,
    samples: Vec<String>,
}

/// What one sample page gives (made in the reading threads).
pub struct PageSample {
    pub page: usize,
    pub lines: Vec<TLine>,
    pub gutters: Vec<(f32, f32)>,
    pub height: f32,
    pub images: Vec<[f32; 4]>,
}

/// Lines and gutters of one page, as `layout` would find them first.
pub fn sample_page(page: usize, pg: &PageGlyphs) -> PageSample {
    let glyphs: Vec<pdftext::Glyph> = pg.glyphs.iter().filter(|g| g.visible && g.rot == 0).cloned().collect();
    let mut sizes: Vec<f32> = glyphs.iter().map(|g| g.size).collect();
    sizes.sort_by(f32::total_cmp);
    let em = sizes.get(sizes.len() / 2).copied().unwrap_or(10.0);
    let gutters = pdftext::body_gutters(&glyphs, em);
    let lines = pdftext::make_lines(&glyphs, &gutters);
    PageSample { page, lines, gutters, height: pg.height, images: pg.images.clone() }
}

fn norm(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Collects sample pages, then decides.
#[derive(Default)]
pub struct Builder {
    acc: HashMap<(u32, u32, i32), Acc>,
    cols: HashMap<Vec<i32>, (u32, Vec<Vec<(f32, f32)>>)>,
    one: u32,
    pages: Vec<usize>,
    page_lines: BTreeMap<usize, Vec<((u32, u32, i32), String)>>,
    page_cols: BTreeMap<usize, usize>,
}

impl Builder {
    /// `marks`: bookmark titles pointing at this page, with their level.
    pub fn add(&mut self, s: &PageSample, marks: &[(String, u8)]) {
        let h = s.height.max(1.0);
        let in_image = |l: &TLine| {
            s.images.iter().any(|r| l.x0 >= r[0] - 1.0 && l.x1 <= r[2] + 1.0 && l.base >= r[1] && l.base <= r[3] + 1.0)
        };
        // Running header / footer and text inside pictures say nothing of the styles.
        let keep: Vec<&TLine> = s
            .lines
            .iter()
            .filter(|l| {
                l.base > 0.07 * h
                    && l.base < 0.93 * h
                    && l.text.chars().filter(|c| c.is_alphanumeric()).count() >= 2
                    && !in_image(l)
            })
            .collect();
        if keep.is_empty() {
            return;
        }
        self.pages.push(s.page);
        let col_of = |l: &TLine| {
            let mut c = 0usize;
            for g in &s.gutters {
                if l.x0 < g.0 + 1.0 && l.x1 > g.1 - 1.0 {
                    return usize::MAX;
                }
                if l.x0 >= g.1 - 1.0 {
                    c += 1;
                }
            }
            c
        };
        // Width of each column: the extent of its lines.
        let mut extent: HashMap<usize, (f32, f32)> = HashMap::new();
        for l in &keep {
            let e = extent.entry(col_of(l)).or_insert((f32::MAX, f32::MIN));
            e.0 = e.0.min(l.x0);
            e.1 = e.1.max(l.x1);
        }
        let key = |l: &TLine| (l.font, l.color, size_key(l.size));
        // Runs of one style in one column, top to bottom.
        let mut by_col: HashMap<usize, Vec<&TLine>> = HashMap::new();
        for l in &keep {
            by_col.entry(col_of(l)).or_default().push(l);
        }
        let mut run_len: HashMap<*const TLine, usize> = HashMap::new();
        for ls in by_col.values_mut() {
            ls.sort_by(|a, b| a.base.total_cmp(&b.base));
            let mut i = 0;
            while i < ls.len() {
                let mut j = i + 1;
                while j < ls.len() && key(ls[j]) == key(ls[i]) && ls[j].base - ls[j - 1].base < 2.0 * ls[i].size {
                    j += 1;
                }
                for l in &ls[i..j] {
                    run_len.insert(*l as *const TLine, j - i);
                }
                i = j;
            }
        }
        let titles: Vec<(String, u8)> = marks.iter().map(|(t, lv)| (norm(t), *lv)).filter(|t| t.0.len() >= 4).collect();
        let mut listed = Vec::new();
        for l in &keep {
            let k = key(l);
            let a = self.acc.entry(k).or_default();
            let n = l.text.chars().filter(|c| c.is_alphanumeric()).count() as u64;
            a.size_sum += l.size as f64 * n as f64;
            a.chars += n;
            a.lines += 1;
            a.pages.insert(s.page);
            let (c0, c1) = extent[&col_of(l)];
            a.short += ((l.x1 - l.x0) < 0.85 * (c1 - c0)) as u32;
            a.alone += (run_len.get(&(*l as *const TLine)).copied().unwrap_or(1) <= 2) as u32;
            a.cap += l.text.chars().next().is_some_and(|c| c.is_uppercase() || c.is_ascii_digit()) as u32;
            let low = l.text.to_lowercase();
            a.caption += ["table ", "figure ", "fig. ", "box ", "chart ", "bảng ", "hình "].iter().any(|p| low.starts_with(p)) as u32;
            let t = norm(&l.text);
            if t.len() >= 4 {
                if let Some((_, lv)) = titles.iter().find(|(m, _)| m.starts_with(&t) || t.starts_with(m.as_str())) {
                    a.outline += 1;
                    *a.levels.entry(*lv).or_default() += 1;
                }
            }
            // Samples that differ in their first words (not three "Based on a
            // previous edition chapter by …").
            let head = |t: &str| t.split_whitespace().take(3).collect::<Vec<_>>().join(" ").to_lowercase();
            if a.samples.len() < 3 && l.text.chars().count() <= 70 && !a.samples.iter().any(|t| head(t) == head(&l.text)) {
                a.samples.push(l.text.clone());
            }
            listed.push((k, l.text.chars().take(90).collect::<String>()));
        }
        self.page_lines.insert(s.page, listed);
        self.page_cols.insert(s.page, s.gutters.len());
        if s.gutters.is_empty() {
            self.one += 1;
        } else {
            let k: Vec<i32> = s.gutters.iter().map(|g| (((g.0 + g.1) / 2.0) / 8.0).round() as i32).collect();
            let e = self.cols.entry(k).or_default();
            e.0 += 1;
            e.1.push(s.gutters.clone());
        }
    }

    /// A book made of separately typeset chapters (fonts without a name
    /// tell apart only by their program) gives each chapter its own font id,
    /// so the body text splits into many small styles. Then style means
    /// colour + size: font ids are folded to 0 (= any font).
    fn merge_split_fonts(&mut self) {
        let mut group: HashMap<(u32, i32), (u64, u64, usize)> = HashMap::new(); // chars, max, fonts
        for (k, a) in &self.acc {
            let g = group.entry((k.1, k.2)).or_default();
            g.0 += a.chars;
            g.1 = g.1.max(a.chars);
            g.2 += 1;
        }
        let Some(&(total, top, fonts)) = group.values().max_by_key(|g| g.0) else { return };
        if fonts < 4 || top * 2 >= total {
            return;
        }
        let old = std::mem::take(&mut self.acc);
        let mut map: HashMap<(u32, u32, i32), (u32, u32, i32)> = HashMap::new();
        for (k, a) in old {
            let nk = (0, k.1, k.2);
            map.insert(k, nk);
            let m = self.acc.entry(nk).or_default();
            m.size_sum += a.size_sum;
            m.chars += a.chars;
            m.lines += a.lines;
            m.pages.extend(a.pages);
            m.short += a.short;
            m.alone += a.alone;
            m.cap += a.cap;
            m.outline += a.outline;
            m.caption += a.caption;
            for (lv, n) in a.levels {
                *m.levels.entry(lv).or_default() += n;
            }
            for t in a.samples {
                if m.samples.len() < 3 && !m.samples.contains(&t) {
                    m.samples.push(t);
                }
            }
        }
        for ls in self.page_lines.values_mut() {
            for (k, _) in ls.iter_mut() {
                *k = map.get(k).copied().unwrap_or((0, k.1, k.2));
            }
        }
    }

    pub fn finish(mut self, doc: &str) -> Profile {
        self.merge_split_fonts();
        let mut styles: Vec<((u32, u32, i32), Acc)> = self.acc.into_iter().collect();
        styles.sort_by(|a, b| b.1.chars.cmp(&a.1.chars).then(a.0.cmp(&b.0)));
        let n_pages = self.pages.len().max(1) as u32;
        let mut out: Vec<Style> = styles
            .iter()
            .enumerate()
            .map(|(i, (k, a))| Style {
                id: format!("S{}", i + 1),
                size: ((a.size_sum / a.chars.max(1) as f64) * 10.0).round() as f32 / 10.0,
                font: k.0,
                color: k.1,
                chars: a.chars,
                lines: a.lines,
                pages: a.pages.len() as u32,
                short: a.short,
                alone: a.alone,
                cap: a.cap,
                outline: a.outline,
                caption: a.caption,
                samples: a.samples.clone(),
                ..Default::default()
            })
            .collect();
        let Some(body) = out.first().cloned() else {
            return Profile { v: PROFILE_VERSION, doc: doc.into(), ..Default::default() };
        };
        let levels_of: HashMap<String, u8> = styles
            .iter()
            .enumerate()
            .filter_map(|(i, (_, a))| a.levels.iter().max_by_key(|(lv, n)| (**n, std::cmp::Reverse(**lv))).map(|(lv, _)| (format!("S{}", i + 1), *lv)))
            .collect();
        for s in out.iter_mut() {
            if s.id == body.id {
                s.role = "body".into();
                s.by = "thong-ke".into();
                continue;
            }
            let lines = s.lines.max(1) as f32;
            let bigger = s.size >= body.size - 0.05;
            let distinct = s.size >= 1.05 * body.size || s.font != body.font || s.color != body.color;
            let sparse = s.lines as f32 / s.pages.max(1) as f32 <= 4.0;
            let enough = s.pages >= 3.max(n_pages / 100);
            // Headings rarely fill the column; a chapter note set in the same
            // style does, so not all of them need to be short.
            let looks = s.short as f32 >= 0.4 * lines
                && s.alone as f32 >= 0.8 * lines
                && s.cap as f32 >= 0.8 * lines
                && (s.chars as f32 / lines) <= 70.0;
            if s.caption as f32 >= 0.3 * lines {
                s.role = "other".into();
                s.by = "thong-ke".into();
            } else if s.outline >= 2 && s.outline as f32 >= 0.2 * lines && bigger {
                s.role = "heading".into();
                s.by = "muc-luc".into();
                s.level = levels_of.get(&s.id).copied().unwrap_or(0).clamp(1, 6);
            } else if bigger && distinct && sparse && enough && looks {
                s.role = "heading".into();
                s.by = "thong-ke".into();
            }
        }
        // Levels of the headings the bookmarks do not place: by size rank.
        let mut sizes: Vec<i32> = out.iter().filter(|s| s.role == "heading").map(|s| size_key(s.size)).collect();
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        sizes.dedup();
        for s in out.iter_mut().filter(|s| s.role == "heading" && s.level == 0) {
            let rank = sizes.iter().position(|&k| k == size_key(s.size)).unwrap_or(0);
            s.level = (rank as u8 + 1).clamp(1, 6);
        }
        // Column patterns that a share of the pages has.
        let mut columns: Vec<ColPattern> = self
            .cols
            .into_values()
            .filter(|(n, _)| *n >= 3.max(n_pages * 3 / 100))
            .map(|(n, all)| {
                let k = all[0].len();
                let gutters = (0..k)
                    .map(|j| {
                        let mut a: Vec<f32> = all.iter().map(|g| g[j].0).collect();
                        let mut b: Vec<f32> = all.iter().map(|g| g[j].1).collect();
                        a.sort_by(f32::total_cmp);
                        b.sort_by(f32::total_cmp);
                        (a[a.len() / 2], b[b.len() / 2])
                    })
                    .collect();
                ColPattern { gutters, pages: n }
            })
            .collect();
        columns.sort_by(|a, b| b.pages.cmp(&a.pages).then(a.gutters.len().cmp(&b.gutters.len())));
        let ids: HashMap<(u32, u32, i32), String> =
            styles.iter().enumerate().map(|(i, (k, _))| (*k, format!("S{}", i + 1))).collect();
        let page_lines = self
            .page_lines
            .into_iter()
            .map(|(p, ls)| {
                let v = ls
                    .into_iter()
                    .map(|(k, t)| (ids.get(&k).cloned().unwrap_or_default(), k.2 as f32 / 2.0, t))
                    .collect();
                (p, v)
            })
            .collect();
        let mut sampled = self.pages;
        sampled.sort_unstable();
        Profile {
            v: PROFILE_VERSION,
            doc: doc.into(),
            sampled,
            body_size: body.size,
            body_font: body.font,
            body_color: body.color,
            styles: out,
            columns,
            one_column: self.one,
            ai: None,
            page_lines,
            page_cols: self.page_cols,
        }
    }
}

/// Pages to measure (0-based): spread over the book, plus the pages the
/// bookmarks point at (their titles place the heading styles).
pub fn sample_pages(total: usize, marked: &[usize], spread: usize, max_marked: usize) -> Vec<usize> {
    let step = (total / spread.max(1)).max(1);
    let mut v: Vec<usize> = (0..total).step_by(step).collect();
    let every = (marked.len() / max_marked.max(1)).max(1);
    v.extend(marked.iter().step_by(every).copied().filter(|&p| p < total));
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x0: f32, x1: f32, base: f32, size: f32, font: u32) -> TLine {
        TLine {
            x0,
            x1,
            base,
            size,
            text: text.into(),
            bold: false,
            italic: false,
            visible: true,
            cell: false,
            bullet: None,
            font,
            color: 0,
        }
    }

    /// Body 10.5 pt in font 1; a 12 pt subhead in font 2 above a paragraph on
    /// every page: the subhead style is a heading, the body is the body.
    #[test]
    fn subhead_style_is_heading() {
        let mut b = Builder::default();
        for p in 0..10 {
            let mut lines = vec![line("Popliteal artery entrapment", 40.0, 200.0, 100.0, 12.0, 2)];
            for k in 0..20 {
                lines.push(line("the body of the text runs on and on across the column", 40.0, 300.0, 116.0 + 12.0 * k as f32, 10.5, 1));
            }
            b.add(&PageSample { page: p, lines, gutters: vec![], height: 800.0, images: vec![] }, &[]);
        }
        let pr = b.finish("x");
        assert_eq!(pr.body_size, 10.5);
        let head = pr.style_of(2, 0, 12.0).unwrap();
        assert_eq!(head.role, "heading");
        assert_eq!(head.level, 1);
        assert_eq!(pr.style_of(1, 0, 10.5).unwrap().role, "body");
    }

    /// A style that the bookmark titles are set in is a heading at their level.
    #[test]
    fn outline_places_level() {
        let mut b = Builder::default();
        for p in 0..6 {
            let mut lines = vec![line("Venous Anatomy", 40.0, 160.0, 100.0, 13.0, 3)];
            for k in 0..20 {
                lines.push(line("the body of the text runs on and on across the column", 40.0, 300.0, 116.0 + 12.0 * k as f32, 10.5, 1));
            }
            b.add(&PageSample { page: p, lines, gutters: vec![], height: 800.0, images: vec![] }, &[("Venous Anatomy".into(), 2)]);
        }
        let pr = b.finish("x");
        let s = pr.style_of(3, 0, 13.0).unwrap();
        assert_eq!((s.role.as_str(), s.level, s.by.as_str()), ("heading", 2, "muc-luc"));
    }
}
