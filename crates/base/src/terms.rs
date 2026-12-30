//! Glossary enforcement after the model answers, and the per-book terminology
//! suggestion file (TSV) the user reviews and merges into their dictionary.

use std::collections::{BTreeSet, HashMap};

use crate::glossary::{Glossary, GlossaryIndex};
use crate::page::PageResult;

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Make the page follow the glossary for every term the model reported. A wrong
/// rendering found on a reported term is fixed everywhere on the page.
/// Returns (number of corrections, glossary entries seen on the page).
pub fn enforce(result: &mut PageResult, g: &Glossary, idx: &GlossaryIndex) -> (usize, Vec<usize>) {
    enforce_inner(result, g, idx, true)
}

fn enforce_inner(
    result: &mut PageResult,
    g: &Glossary,
    idx: &GlossaryIndex,
    mark: bool,
) -> (usize, Vec<usize>) {
    let mut seen = Vec::new();
    // wrong rendering (lower-case) → glossary target
    let mut fixes_map: Vec<(String, String)> = Vec::new();
    for b in &mut result.blocks {
        for t in &mut b.terms {
            let Some(i) = idx.lookup(&t.src) else {
                continue;
            };
            if !seen.contains(&i) {
                seen.push(i);
            }
            if mark {
                t.from_glossary = true;
                t.sure = true;
            }
            let target = &g.entries[i].target;
            if !norm(&t.vi).is_empty()
                && norm(&t.vi) != norm(target)
                && !fixes_map.iter().any(|(w, _)| *w == norm(&t.vi))
            {
                fixes_map.push((norm(&t.vi), target.clone()));
            }
        }
    }
    let mut fixes = 0;
    for b in &mut result.blocks {
        for (wrong, target) in &fixes_map {
            // Replace every occurrence, keeping a leading capital letter. Scan forward
            // only: the target may contain the wrong form ("mạch máu" → "mạch máu
            // ngoại vi"), and re-scanning replaced text would never end.
            let lower = b.text.to_lowercase();
            if lower.len() != b.text.len() {
                continue; // case mapping changed byte lengths: offsets unsafe
            }
            let target_l = target.to_lowercase();
            let mut out = String::with_capacity(b.text.len() + 16);
            let mut at = 0;
            let mut changed = false;
            while let Some(rel) = lower[at..].find(wrong.as_str()) {
                let pos = at + rel;
                out.push_str(&b.text[at..pos]);
                // Already the right form here (target starts with the wrong one).
                if lower[pos..].starts_with(&target_l) {
                    let end = pos + target_l.len();
                    out.push_str(&b.text[pos..end]);
                    at = end;
                    continue;
                }
                let orig = &b.text[pos..pos + wrong.len()];
                let mut want = target.clone();
                if orig.chars().next().is_some_and(char::is_uppercase) {
                    let mut c = want.chars();
                    if let Some(f) = c.next() {
                        want = f.to_uppercase().collect::<String>() + c.as_str();
                    }
                }
                if want != orig {
                    fixes += 1;
                    changed = true;
                }
                out.push_str(&want);
                at = pos + wrong.len();
            }
            if changed {
                out.push_str(&b.text[at..]);
                b.text = out;
                for t in &mut b.terms {
                    if norm(&t.vi) == *wrong {
                        t.vi = target.clone();
                    }
                }
            }
        }
    }
    (fixes, seen)
}

/// What `enforce` would change on a page, without changing it: (source term,
/// the model's rendering, the dictionary's).
pub fn planned_fixes(
    r: &PageResult,
    idx: &GlossaryIndex,
    g: &Glossary,
) -> Vec<(String, String, String)> {
    // The same pairs `enforce` builds (every reported term of the page), kept
    // when the wrong form really is in the page's text.
    let mut v: Vec<(String, String, String)> = Vec::new();
    for b in &r.blocks {
        for t in &b.terms {
            let Some(i) = idx.lookup(&t.src) else {
                continue;
            };
            let target = &g.entries[i].target;
            if !norm(&t.vi).is_empty()
                && norm(&t.vi) != norm(target)
                && !v.iter().any(|x| norm(&x.1) == norm(&t.vi))
            {
                v.push((
                    t.src.trim().to_string(),
                    t.vi.trim().to_string(),
                    target.clone(),
                ));
            }
        }
    }
    v.retain(|(_, wrong, _)| {
        r.blocks
            .iter()
            .any(|b| b.text.to_lowercase().contains(&norm(wrong)))
    });
    v
}

/// The terms this book has used so far: for every source term, how often each
/// rendering was chosen. Pages translated later (by any model or provider) are
/// told the majority choice, and at the end every page is aligned to it.
/// Renderings of one source term: lower-case rendering → (count, first seen, as written).
type Forms = HashMap<String, (u32, u64, String)>;

#[derive(Debug, Default)]
pub struct BookTerms {
    /// lower-case source → (source as printed, rendering lower-case → (count, first seen, as written))
    by_src: HashMap<String, (String, Forms)>,
    tick: u64,
}

impl BookTerms {
    /// Record the terms of a page. Terms the user's dictionary decides are skipped.
    pub fn add(&mut self, r: &PageResult, user: &GlossaryIndex) {
        for b in &r.blocks {
            for t in &b.terms {
                let (src, vi) = (t.src.trim(), t.vi.trim());
                if src.is_empty() || vi.is_empty() || t.from_glossary || user.lookup(src).is_some()
                {
                    continue;
                }
                self.tick += 1;
                let e = self
                    .by_src
                    .entry(norm(src))
                    .or_insert_with(|| (src.to_string(), HashMap::new()));
                let v =
                    e.1.entry(norm(vi))
                        .or_insert((0, self.tick, vi.to_string()));
                v.0 += 1;
            }
        }
    }

    /// (source, chosen rendering, times seen, number of different renderings)
    pub fn winners(&self) -> Vec<(String, String, u32, usize)> {
        let mut v: Vec<_> = self
            .by_src
            .values()
            .filter_map(|(src, forms)| {
                let total: u32 = forms.values().map(|f| f.0).sum();
                forms
                    .values()
                    .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))
                    .map(|w| (src.clone(), w.2.clone(), total, forms.len()))
            })
            .collect();
        v.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        v
    }

    pub fn len(&self) -> usize {
        self.by_src.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_src.is_empty()
    }

    /// Prompt lines for a page: the book's choices for terms printed on it
    /// (`page_text` = its text layer), or the most frequent ones for a scanned page.
    pub fn prompt_block(&self, page_text: &str, cap: usize) -> String {
        let lower = page_text.to_lowercase().replace('\n', " ");
        let lines: Vec<String> = self
            .winners()
            .into_iter()
            .filter(|(src, ..)| lower.is_empty() || lower.contains(&norm(src)))
            .take(cap)
            .map(|(src, vi, ..)| format!("- {src} → {vi}"))
            .collect();
        if lines.is_empty() {
            return String::new();
        }
        format!(
            "BOOK TERMS (already used on other pages of this book; use the same {} terms):\n{}",
            "target",
            lines.join("\n")
        )
    }

    /// Dictionary of majority choices for terms written more than one way.
    fn harmonizer(&self) -> Glossary {
        let entries = self
            .winners()
            .into_iter()
            .filter(|(_, _, total, forms)| *forms > 1 && *total >= 2)
            .map(|(src, vi, ..)| crate::glossary::Entry {
                target: vi,
                sources: vec![src],
                note: String::new(),
                domain: String::new(),
            })
            .collect();
        Glossary {
            entries,
            ..Default::default()
        }
    }
}

/// Make the whole book use one rendering per term (the most frequent one), so
/// pages written by different models or providers read alike. Local and free.
/// Returns the number of replacements.
pub fn harmonize<'a>(
    results: impl IntoIterator<Item = &'a mut PageResult>,
    user: &GlossaryIndex,
) -> usize {
    let mut pages: Vec<&mut PageResult> = results.into_iter().collect();
    let mut book = BookTerms::default();
    for r in &pages {
        book.add(r, user);
    }
    let g = book.harmonizer();
    if g.entries.is_empty() {
        return 0;
    }
    let idx = g.index();
    pages
        .iter_mut()
        .map(|r| enforce_inner(r, &g, &idx, false).0)
        .sum()
}

#[derive(Default)]
struct Agg {
    forms: HashMap<String, usize>,
    sources: Vec<String>,
    count: usize,
    pages: BTreeSet<usize>,
    unsure: bool,
    in_glossary: bool,
    glossary_form: Option<String>,
    differs: bool,
}

/// TSV of every term found in the book, worst first, in the same format as the
/// glossary (columns 1–4) plus status, count and pages. Edit it, then merge it.
pub fn suggestions(
    results: &HashMap<usize, PageResult>,
    g: &Glossary,
    idx: &GlossaryIndex,
    title: &str,
) -> String {
    let mut map: HashMap<String, Agg> = HashMap::new();
    let mut pages: Vec<_> = results.iter().collect();
    pages.sort_by_key(|(p, _)| **p);
    for (p, r) in pages {
        for b in &r.blocks {
            for t in &b.terms {
                let a = map.entry(norm(&t.vi)).or_default();
                *a.forms.entry(t.vi.clone()).or_default() += 1;
                if !a.sources.iter().any(|s| norm(s) == norm(&t.src)) {
                    a.sources.push(t.src.clone());
                }
                a.count += 1;
                a.pages.insert(p + 1);
                a.unsure |= !t.sure;
                match idx.lookup(&t.src) {
                    Some(i) if norm(&g.entries[i].target) == norm(&t.vi) => {
                        a.in_glossary = true;
                        a.glossary_form = Some(g.entries[i].target.clone());
                    }
                    Some(_) => a.differs = true,
                    None => {}
                }
            }
        }
    }
    let mut rows: Vec<(u8, usize, String)> = map
        .into_values()
        .map(|a| {
            // Prefer a lower-case form (headings capitalise the first letter).
            let mut forms: Vec<_> = a.forms.into_iter().collect();
            forms.sort_by_key(|(f, n)| {
                (
                    f.chars().next().is_some_and(char::is_uppercase),
                    usize::MAX - n,
                )
            });
            let vi = a
                .glossary_form
                .clone()
                .unwrap_or_else(|| forms[0].0.clone());
            let (rank, status) = if a.differs {
                (0, "khác từ điển")
            } else if a.unsure && !a.in_glossary {
                (1, "cần kiểm tra")
            } else if !a.in_glossary {
                (2, "AI chắc chắn")
            } else {
                (3, "đúng từ điển")
            };
            let pg: Vec<String> = a.pages.iter().take(12).map(|p| p.to_string()).collect();
            let more = if a.pages.len() > 12 { ", …" } else { "" };
            let line = format!(
                "{vi}\t{}\t\t\t{status}\t{}\t{}{more}",
                a.sources.join(" | "),
                a.count,
                pg.join(", ")
            );
            (rank, a.count, line)
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    let lang = if g.target_lang.is_empty() {
        "vi"
    } else {
        &g.target_lang
    };
    let mut out = format!(
        "# Gợi ý thuật ngữ từ: {title}\n\
         # Sửa cột 1 (thuật ngữ đích) nếu cần, xóa dòng không muốn giữ, rồi bấm \"Gộp vào từ điển\".\n\
         # Trạng thái: khác từ điển > cần kiểm tra > AI chắc chắn > đúng từ điển. Cột 5–7 chỉ để tham khảo.\n\
         {lang}\tnguồn\tghi chú\tchuyên khoa\ttrạng thái\tsố lần\ttrang\n"
    );
    for (_, _, line) in rows {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    /// Regression (0.7–0.9 hang at "Đang dựng ảnh trang để gửi"): the chosen form
    /// contains the other form ("mạch máu" → "mạch máu ngoại vi"); replacing must not
    /// loop forever nor double a phrase that is already right.
    #[test]
    fn replacement_containing_the_wrong_form_terminates() {
        let mk = |text: &str, vi: &str| PageResult {
            width_pt: 100.0,
            height_pt: 100.0,
            blocks: vec![Block {
                bbox: [0.0, 0.0, 100.0, 100.0],
                kind: "paragraph".into(),
                text: text.into(),
                bold: false,
                align: "justify".into(),
                lines: 1,
                bg: [255, 255, 255],
                fg: [0, 0, 0],
                src_chars: 10,
                src_size: 0.0,
                skip: false,
                room_x1: 0.0,
                sans: None,
                hang: 0.0,
                bullet_fg: None,
                rot: 0,
                terms: vec![Term {
                    vi: vi.into(),
                    src: "peripheral vessel".into(),
                    sure: false,
                    from_glossary: false,
                }],
            }],
            model: "m".into(),
            shortened: 0,
            coverage: -1.0,
            from_text: false,
            obstacles: Vec::new(),
        };
        let mut pages = vec![
            mk("Mạch máu ngoại vi, 12", "mạch máu ngoại vi"),
            mk("Mạch máu ngoại vi, 30", "mạch máu ngoại vi"),
            mk("Mạch máu, 41; mạch máu ngoại vi, 42", "mạch máu"),
        ];
        let none = Glossary::default().index();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let n = harmonize(pages.iter_mut(), &none);
            let _ = tx.send((n, pages));
        });
        let (n, pages) = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("harmonize must finish (was an endless loop)");
        assert_eq!(n, 1);
        assert_eq!(
            pages[2].blocks[0].text,
            "Mạch máu ngoại vi, 41; mạch máu ngoại vi, 42"
        );
    }

    #[test]
    fn harmonize_aligns_pages_written_by_different_models() {
        let page = |vi: &str| PageResult {
            width_pt: 100.0,
            height_pt: 100.0,
            blocks: vec![Block {
                bbox: [0.0, 0.0, 100.0, 100.0],
                kind: "paragraph".into(),
                text: format!("Biến chứng là {vi} chi."),
                bold: false,
                align: "justify".into(),
                lines: 1,
                bg: [255, 255, 255],
                fg: [0, 0, 0],
                src_chars: 10,
                src_size: 0.0,
                skip: false,
                room_x1: 0.0,
                sans: None,
                hang: 0.0,
                bullet_fg: None,
                rot: 0,
                terms: vec![crate::page::Term {
                    vi: vi.into(),
                    src: "malperfusion".into(),
                    sure: false,
                    from_glossary: false,
                }],
            }],
            model: "m".into(),
            shortened: 0,
            coverage: -1.0,
            from_text: false,
            obstacles: Vec::new(),
        };
        let mut pages = vec![
            page("thiếu tưới máu"),
            page("giảm tưới máu"),
            page("thiếu tưới máu"),
        ];
        let none = Glossary::default().index();
        let mut book = BookTerms::default();
        for p in &pages {
            book.add(p, &none);
        }
        assert!(book
            .prompt_block("Malperfusion of the limbs", 50)
            .contains("malperfusion → thiếu tưới máu"));
        assert!(book.prompt_block("Nothing here", 50).is_empty());
        assert_eq!(harmonize(pages.iter_mut(), &none), 1);
        assert!(pages
            .iter()
            .all(|p| p.blocks[0].text == "Biến chứng là thiếu tưới máu chi."));
        assert!(
            !pages[1].blocks[0].terms[0].from_glossary,
            "not marked as dictionary"
        );
    }

    use super::*;
    use crate::page::{Block, Term};

    fn block(text: &str, terms: &[(&str, &str, bool)]) -> Block {
        Block {
            bbox: [0.0, 0.0, 10.0, 10.0],
            kind: "paragraph".into(),
            text: text.into(),
            bold: false,
            align: "left".into(),
            lines: 1,
            bg: [255; 3],
            fg: [0; 3],
            src_chars: 0,
            src_size: 0.0,
            skip: false,
            room_x1: 0.0,
            sans: None,
            hang: 0.0,
            bullet_fg: None,
            rot: 0,
            terms: terms
                .iter()
                .map(|(vi, src, sure)| Term {
                    vi: vi.to_string(),
                    src: src.to_string(),
                    sure: *sure,
                    from_glossary: false,
                })
                .collect(),
        }
    }

    #[test]
    fn rebuild_plan_lists_what_the_dictionary_changes() {
        let g = Glossary::parse("lòng giả\tfalse lumen\n");
        let idx = g.index();
        let mut r = PageResult {
            width_pt: 600.0,
            height_pt: 800.0,
            model: "m".into(),
            shortened: 0,
            coverage: -1.0,
            from_text: false,
            obstacles: Vec::new(),
            blocks: vec![block(
                "Ống giả lan dọc.",
                &[("Ống giả", "false lumen", false)],
            )],
        };
        let plan = planned_fixes(&r, &idx, &g);
        assert_eq!(
            plan,
            vec![("false lumen".into(), "Ống giả".into(), "lòng giả".into())]
        );
        // The plan matches what the rebuild does, and nothing is left after it.
        assert_eq!(enforce(&mut r, &g, &idx).0, 1);
        assert_eq!(r.blocks[0].text, "Lòng giả lan dọc.");
        assert!(planned_fixes(&r, &idx, &g).is_empty());
    }

    #[test]
    fn glossary_corrects_model_terms_and_suggestions_rank_them() {
        let g = Glossary::parse("lòng giả\tfalse lumen\n");
        let idx = g.index();
        let mut r = PageResult {
            width_pt: 600.0,
            height_pt: 800.0,
            model: "m".into(),
            shortened: 0,
            coverage: -1.0,
            from_text: false,
            obstacles: Vec::new(),
            blocks: vec![
                block(
                    "Ống giả lan dọc theo động mạch.",
                    &[("Ống giả", "false lumen", true)],
                ),
                block(
                    "Bệnh nhân bị xẹp phổi và tắc mạch.",
                    &[
                        ("xẹp phổi", "atelectasis", true),
                        ("tắc mạch", "embolism", false),
                    ],
                ),
            ],
        };
        let (fixes, seen) = enforce(&mut r, &g, &idx);
        assert_eq!(fixes, 1);
        assert_eq!(seen, vec![0]);
        assert_eq!(r.blocks[0].text, "Lòng giả lan dọc theo động mạch.");
        assert!(r.blocks[0].terms[0].from_glossary);

        let mut all = HashMap::new();
        all.insert(4, r);
        let tsv = suggestions(&all, &g, &idx, "sach.pdf");
        let rows: Vec<&str> = tsv
            .lines()
            .filter(|l| !l.starts_with('#'))
            .skip(1)
            .collect();
        assert!(
            rows[0].starts_with("tắc mạch\tembolism\t\t\tcần kiểm tra\t1\t5"),
            "{tsv}"
        );
        assert!(rows[1].contains("AI chắc chắn"));
        assert!(
            rows[2].starts_with("lòng giả\tfalse lumen") && rows[2].contains("đúng từ điển"),
            "{tsv}"
        );
        // The suggestion file is itself a valid glossary.
        assert_eq!(Glossary::parse(&tsv).entries.len(), 3);
    }
}
