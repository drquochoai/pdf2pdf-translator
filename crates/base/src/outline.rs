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
use std::collections::HashMap;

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
fn headings(results: &HashMap<usize, PageResult>) -> Vec<(usize, f32, f32, String)> {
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
            v.push((p, b.bbox[0] / 1000.0 * r.height_pt, est_size(r, b), t));
        }
    }
    v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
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
    for (page, y, size, text) in hs {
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
