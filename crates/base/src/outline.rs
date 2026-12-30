//! Bookmarks (the PDF outline) of the translated book.
//!
//! A book that has bookmarks keeps their tree, with the titles translated: a
//! title is matched to the translated heading it points at (its number, or the
//! heading at the top of its page): that costs nothing. Titles that match no
//! heading are translated by the model in one small text request (cached).
//! A book without bookmarks gets them from its headings: three levels at most
//! (chapter → lesson/article → main section), chosen by type size and numbering.

use serde::{Deserialize, Serialize};

use crate::page::PageResult;
use std::collections::{HashMap, HashSet};

/// One bookmark: 0-based page, how far down the page (points from the top, if
/// known), level 1–3 (deeper levels of an existing outline are kept as they are).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Mark {
    pub title: String,
    pub page: usize,
    pub y: Option<f32>,
    pub level: usize,
}

/// The bookmarks of the original file, in order (empty when it has none).
pub fn read(bytes: &[u8]) -> Vec<Mark> {
    let Ok(doc) = lopdf::Document::load_mem(bytes) else {
        return Vec::new();
    };
    let Ok(toc) = doc.get_toc() else {
        return Vec::new();
    };
    toc.toc
        .into_iter()
        .filter(|t| t.page >= 1 && !t.title.trim().is_empty())
        .map(|t| Mark {
            title: t.title.trim().to_string(),
            page: t.page - 1,
            y: None,
            level: t.level.max(1),
        })
        .collect()
}

fn est_size(r: &PageResult, b: &crate::page::Block) -> f32 {
    if b.src_size > 0.5 {
        return b.src_size;
    }
    let h = (b.bbox[2] - b.bbox[0]) / 1000.0 * r.height_pt;
    let n = b.lines.max(1) as f32;
    h / ((n - 1.0) * 1.18 + 0.95)
}

/// Leading number of a title: "7.3.", "7.3", "12" → [7, 3] / [12].
fn number_of(t: &str) -> Vec<u32> {
    let head: String = t
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    head.split('.').filter_map(|p| p.parse().ok()).collect()
}

/// Headings of the translated pages, as candidate bookmarks: (page, y, size, text).
/// odt-agent: and the bottom of the heading (points), last.
fn headings(results: &HashMap<usize, PageResult>) -> Vec<(usize, f32, f32, String, f32)> {
    let mut v = Vec::new();
    for (&p, r) in results {
        for b in &r.blocks {
            if b.kind != "heading" || b.rot != 0 {
                continue;
            }
            let t = b.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let n = t.chars().count();
            if !(2..=160).contains(&n) {
                continue;
            }
            let low = t.to_lowercase();
            if ["bảng ", "hình ", "table ", "figure ", "fig. "]
                .iter()
                .any(|w| low.starts_with(w))
            {
                continue;
            }
            v.push((p, b.bbox[0] / 1000.0 * r.height_pt, est_size(r, b), t, b.bbox[2] / 1000.0 * r.height_pt));
        }
    }
    // odt-agent: pages in order, blocks in reading order (a sort by height
    // mixed the headings of two columns).
    v.sort_by_key(|h| h.0);
    v
}

/// Bookmarks made from the headings: the three largest heading sizes (seen at
/// least twice in the book, or once for the largest) are the three levels;
/// a number with more dots ("7.3.1") goes deeper.
pub fn from_headings(results: &HashMap<usize, PageResult>) -> Vec<Mark> {
    let hs = headings(results);
    if hs.is_empty() {
        return Vec::new();
    }
    let key = |s: f32| (s * 2.0).round() as i32;
    let mut count: HashMap<i32, usize> = HashMap::new();
    for h in &hs {
        *count.entry(key(h.2)).or_default() += 1;
    }
    let mut sizes: Vec<i32> = count.keys().copied().collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let levels: Vec<i32> = sizes
        .iter()
        .enumerate()
        .filter(|(i, s)| *i == 0 || count[*s] >= 2)
        .map(|(_, s)| *s)
        .take(3)
        .collect();
    let mut out: Vec<Mark> = Vec::new();
    for (page, y, size, text, _) in hs {
        let Some(mut level) = levels.iter().position(|s| *s == key(size)).map(|i| i + 1) else {
            continue;
        };
        let num = number_of(&text);
        if num.len() >= 2 {
            level = level.max(num.len().min(3));
        }
        // The same heading repeated (running title): once.
        if out.last().is_some_and(|m| m.title == text) {
            continue;
        }
        out.push(Mark {
            title: text,
            page,
            y: Some((y - 4.0).max(0.0)),
            level,
        });
    }
    // Levels must step one at a time (a level 3 under a level 1 becomes 2).
    let mut last = 0;
    for m in &mut out {
        if m.level > last + 1 {
            m.level = last + 1;
        }
        last = m.level;
    }
    out
}

/// odt-agent: a title that names a chapter: "12 Vascular Biology",
/// "Chapter 12", "Chương 3", "Part II" does not count (a part holds chapters).
fn chapterish(t: &str) -> bool {
    let low = t.trim_start().to_lowercase();
    !number_of(&low).is_empty()
        || ["chapter ", "chương ", "chap. ", "kapitel ", "chapitre ", "capítulo ", "capitolo "]
            .iter()
            .any(|w| low.starts_with(w))
}

/// A chapter label, not a title: "12", "CHƯƠNG 1", "3 CHƯƠNG", "Chapter IV".
fn is_label(t: &str) -> bool {
    let roman = |w: &str| w.chars().all(|c| "IVXLCivxlc".contains(c));
    let words: Vec<&str> = t
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphabetic) && !roman(w))
        .collect();
    let numbered = t.chars().any(|c| c.is_ascii_digit()) || t.split_whitespace().any(roman);
    words.is_empty() || (words.len() == 1 && numbered) || t.chars().filter(|c| c.is_alphabetic()).count() < 3
}

/// Number prefix of a chapter title: "12 Vascular Biology" → "12",
/// "Chapter 12: …" → "12".
fn chapter_number(t: &str) -> Option<String> {
    let w: Vec<&str> = t.split_whitespace().take(2).collect();
    let pick = |s: &str| {
        let n: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let n = n.trim_end_matches('.').to_string();
        (!n.is_empty()).then_some(n)
    };
    match w.as_slice() {
        [a, ..] if pick(a).is_some() => pick(a),
        [_, b] if chapterish(t) => pick(b),
        _ => None,
    }
}

/// odt-agent: the table of contents of the translated book, three levels:
/// chapter → main heading → sub-heading.
///
/// Chapters come from the original bookmarks (the level whose titles are
/// most often numbered; parts and front matter above it become chapters
/// too), titled by the largest translated heading of their page (the
/// original title when the page has none). Inside the chapters the two
/// largest heading sizes found in many chapters are levels 2 and 3, from the
/// translated headings. A book without bookmarks: [`from_headings`].
pub fn book_toc(orig: &[Mark], results: &HashMap<usize, PageResult>) -> Vec<Mark> {
    let hs = headings(results);
    // 1. The chapter level of the original bookmarks.
    let mut score: HashMap<usize, (usize, usize)> = HashMap::new();
    for m in orig {
        let e = score.entry(m.level).or_default();
        e.0 += chapterish(&m.title) as usize;
        e.1 += 1;
    }
    let Some(level) = score
        .iter()
        .filter(|(_, s)| s.1 >= 2 || orig.len() == 1)
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.0.cmp(a.0)))
        .map(|(l, _)| *l)
    else {
        return from_headings(results);
    };
    // 2. Chapters, titled by the translation: (mark, size of its title).
    let mut chapters: Vec<(Mark, f32)> = Vec::new();
    let sel: Vec<&Mark> = orig.iter().filter(|m| m.level <= level).collect();
    for (i, m) in sel.iter().enumerate() {
        let on_page: Vec<&(usize, f32, f32, String, f32)> = hs.iter().filter(|h| h.0 == m.page).collect();
        let top = on_page.iter().map(|h| h.2).fold(0.0f32, f32::max);
        // The largest heading with words (not a lone "12" or "CHƯƠNG 1").
        let cand = on_page
            .iter()
            .filter(|h| !is_label(&h.3))
            .max_by(|a, b| a.2.total_cmp(&b.2).then(b.1.total_cmp(&a.1)));
        // Far smaller than the label: the title itself is not translated
        // (yet), this is the author line.
        let best = cand.filter(|h| h.2 >= 0.7 * top);
        let (title, y, size) = match best {
            // A part (or front matter) on the page of its first chapter: the
            // heading is the chapter's, the part keeps its own title.
            Some(h) if !sel[i + 1..].iter().any(|n| n.page == m.page) => {
                let mut t = h.3.clone();
                if let Some(n) = chapter_number(&m.title) {
                    if !t.chars().any(|c| c.is_ascii_digit()) {
                        t = format!("{n}. {t}");
                    }
                }
                (t, Some((h.1 - 4.0).max(0.0)), h.2)
            }
            // The original title; what stands on top of the page is not a section.
            _ => (
                m.title.split_whitespace().collect::<Vec<_>>().join(" "),
                m.y,
                cand.filter(|_| !sel[i + 1..].iter().any(|n| n.page == m.page)).map_or(f32::MAX, |h| h.2),
            ),
        };
        chapters.push((Mark { title, page: m.page, y, level: 1 }, size));
    }
    // 3. Heading sizes inside the chapters, by how many chapters use them.
    let key = |s: f32| (s * 2.0).round() as i32;
    let chapter_of = |page: usize| chapters.iter().rposition(|(c, _)| c.page <= page);
    let is_title = |h: &(usize, f32, f32, String, f32), ci: usize| {
        let (c, size) = &chapters[ci];
        // The title, the label above it, and what stands above the title.
        c.page == h.0 && (h.2 >= *size - 0.25 || c.y.is_some_and(|y| h.1 - 4.0 - y < 1.0))
    };
    let mut seen: HashMap<i32, (HashSet<usize>, usize)> = HashMap::new();
    let mut with_any: HashSet<usize> = HashSet::new();
    for h in &hs {
        let Some(ci) = chapter_of(h.0) else { continue };
        // Sizes are told from the pages after the opening page of the
        // chapter: an author line or a summary box there is not a level.
        if h.0 == chapters[ci].0.page || h.2 >= chapters[ci].1 {
            continue;
        }
        let e = seen.entry(key(h.2)).or_default();
        e.0.insert(ci);
        e.1 += 1;
        with_any.insert(ci);
    }
    let need = (with_any.len() as f32 * 0.25).ceil().max(1.0) as usize;
    let mut sizes: Vec<i32> = seen
        .iter()
        .filter(|(_, (cs, n))| cs.len() >= need && *n >= 2)
        .map(|(k, _)| *k)
        .collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes.truncate(2);
    // 4. The tree, in page order.
    let mut out: Vec<Mark> = Vec::new();
    let mut hi = 0;
    for (ci, (c, _)) in chapters.iter().enumerate() {
        out.push(c.clone());
        let end = chapters.get(ci + 1).map(|(n, _)| n.page).unwrap_or(usize::MAX);
        while hi < hs.len() && hs[hi].0 < c.page {
            hi += 1;
        }
        let mut prev: Option<(usize, f32, f32)> = None;
        while hi < hs.len() && hs[hi].0 < end {
            let h = &hs[hi];
            hi += 1;
            if is_title(h, ci) {
                continue;
            }
            let Some(lv) = sizes.iter().position(|s| *s == key(h.2)) else { continue };
            let level = lv + 2;
            let last = out.last_mut().unwrap();
            // A title set on two lines as two blocks: one bookmark.
            if prev.is_some_and(|(p, bottom, s)| p == h.0 && h.1 > bottom - 1.0 && h.1 - bottom < 0.6 * s && s == h.2)
                && last.level == level
            {
                last.title.push(' ');
                last.title.push_str(&h.3);
            } else if last.title != h.3 {
                // Levels step one at a time (a level 3 right under a chapter is 2).
                let level = level.min(last.level + 1);
                out.push(Mark { title: h.3.clone(), page: h.0, y: Some((h.1 - 4.0).max(0.0)), level });
            }
            prev = Some((h.0, h.4, h.2));
        }
        // Chapters on the same page: later ones start again from it.
        if ci + 1 < chapters.len() && chapters[ci + 1].0.page == c.page {
            hi = hs.partition_point(|h| h.0 < c.page);
        }
    }
    out
}

/// The translated heading a bookmark points at, when one can be told apart:
/// same leading number, or the only / first heading of its page.
pub fn match_heading(m: &Mark, results: &HashMap<usize, PageResult>) -> Option<(String, f32)> {
    let num = number_of(&m.title);
    let mut best: Option<(i32, String, f32)> = None;
    for p in [m.page, m.page + 1] {
        let Some(r) = results.get(&p) else { continue };
        let hs: Vec<&crate::page::Block> =
            r.blocks.iter().filter(|b| b.kind == "heading").collect();
        for (i, b) in hs.iter().enumerate() {
            let t = b.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut score = 0;
            if !num.is_empty() && number_of(&t) == num {
                score += 3;
            }
            if p == m.page && i == 0 {
                score += 1;
            }
            if p == m.page && hs.len() == 1 && num.is_empty() {
                score += 1;
            }
            if p != m.page {
                score -= 1;
            }
            if score >= 2 && best.as_ref().is_none_or(|x| score > x.0) {
                best = Some((score, t, b.bbox[0] / 1000.0 * r.height_pt));
            }
        }
    }
    best.map(|(_, t, y)| (t, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Block;

    fn heading(y: f32, size: f32, text: &str) -> Block {
        Block {
            bbox: [y, 100.0, y + 30.0, 900.0],
            kind: "heading".into(),
            text: text.into(),
            bold: true,
            align: "left".into(),
            lines: 1,
            bg: [255; 3],
            fg: [0; 3],
            src_chars: 1,
            terms: Vec::new(),
            src_size: size,
            skip: false,
            room_x1: 0.0,
            sans: None,
            hang: 0.0,
            bullet_fg: None,
            rot: 0,
        }
    }

    fn page(blocks: Vec<Block>) -> PageResult {
        PageResult {
            width_pt: 500.0,
            height_pt: 700.0,
            blocks,
            model: String::new(),
            shortened: 0,
            coverage: 1.0,
            from_text: true,
            obstacles: Vec::new(),
        }
    }

    /// odt-agent: chapters from the bookmarks, two heading levels inside.
    #[test]
    fn table_of_contents_has_chapters_and_two_heading_levels() {
        let mk = |title: &str, page, level| Mark { title: title.into(), page, y: None, level };
        let orig = vec![
            mk("Preface", 0, 1),
            mk("Part I Basics", 1, 1),
            mk("1 Introduction", 1, 2),
            mk("1.1 History", 1, 3),
            mk("2 Lungs", 3, 2),
        ];
        let mut r = HashMap::new();
        r.insert(0, page(vec![heading(80.0, 24.0, "Lời nói đầu")]));
        r.insert(
            1,
            page(vec![
                heading(60.0, 30.0, "CHƯƠNG 1"),
                heading(120.0, 24.0, "Giới thiệu"),
                heading(300.0, 14.0, "Lịch sử"),
                heading(400.0, 11.0, "Thời cổ đại"),
            ]),
        );
        r.insert(2, page(vec![heading(100.0, 14.0, "Sinh lý"), heading(200.0, 11.0, "Tế bào")]));
        r.insert(
            3,
            page(vec![
                heading(100.0, 24.0, "Phổi"),
                heading(300.0, 14.0, "Giải phẫu"),
                heading(400.0, 11.0, "Thùy"),
                heading(500.0, 9.0, "Một tiêu đề nhỏ"),
            ]),
        );
        r.insert(4, page(vec![heading(100.0, 14.0, "Chức năng"), heading(200.0, 11.0, "Thông khí")]));
        let got: Vec<(usize, String)> =
            book_toc(&orig, &r).into_iter().map(|m| (m.level, m.title)).collect();
        let want: Vec<(usize, &str)> = vec![
            (1, "Lời nói đầu"),
            (1, "Part I Basics"),
            (1, "1. Giới thiệu"),
            (2, "Lịch sử"),
            (3, "Thời cổ đại"),
            (2, "Sinh lý"),
            (3, "Tế bào"),
            (1, "2. Phổi"),
            (2, "Giải phẫu"),
            (3, "Thùy"),
            (2, "Chức năng"),
            (3, "Thông khí"),
        ];
        assert_eq!(got, want.into_iter().map(|(l, t)| (l, t.to_string())).collect::<Vec<_>>());
    }

    /// Chapters (largest), lessons, sections: three levels from the headings.
    #[test]
    fn bookmarks_from_headings_have_three_levels() {
        let mut r = HashMap::new();
        r.insert(
            0,
            page(vec![
                heading(100.0, 24.0, "Chương 1. Mở đầu"),
                heading(300.0, 16.0, "Bài 1. Ra quyết định"),
            ]),
        );
        r.insert(
            1,
            page(vec![
                heading(100.0, 12.0, "1.1. Bằng chứng"),
                heading(500.0, 12.0, "1.2. Hướng dẫn"),
            ]),
        );
        r.insert(
            2,
            page(vec![
                heading(80.0, 24.0, "Chương 2. Phổi"),
                heading(200.0, 16.0, "Bài 2. Giai đoạn"),
            ]),
        );
        let m = from_headings(&r);
        let got: Vec<(usize, &str)> = m.iter().map(|m| (m.level, m.title.as_str())).collect();
        assert_eq!(
            got,
            vec![
                (1, "Chương 1. Mở đầu"),
                (2, "Bài 1. Ra quyết định"),
                (3, "1.1. Bằng chứng"),
                (3, "1.2. Hướng dẫn"),
                (1, "Chương 2. Phổi"),
                (2, "Bài 2. Giai đoạn"),
            ]
        );
        // An existing bookmark finds its translated heading by its number.
        let mk = Mark {
            title: "1.2. Guidelines".into(),
            page: 1,
            y: None,
            level: 2,
        };
        assert_eq!(match_heading(&mk, &r).unwrap().0, "1.2. Hướng dẫn");
    }
}
