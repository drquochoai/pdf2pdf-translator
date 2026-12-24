//! The book profile ("hồ sơ sách", `ho-so-sach.json`): built once per book
//! from a sample of pages and the bookmarks (no AI, about a second), then —
//! when the settings allow it (default) and an AI is at hand — checked by the
//! AI on a few sample pages: it sees the page pictures and the styles found,
//! and only corrects roles style by style. Saved and fixed: the blocks of a
//! page depend on it, so it is not built again unless the program's
//! statistics change (`PROFILE_VERSION`).

use crate::pool::{Pool, Step};
use crate::{scan, write_atomic, Log};
use anyhow::Result;
use odt_base::profile::{self, AiCheck, Profile};
use odt_base::{outline, pdftext};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const FILE: &str = "ho-so-sach.json";

/// The saved profile of this book, or a new one (statistics + bookmarks).
/// The second value: the profile was built now (its page lines are there for
/// the AI check).
pub fn load_or_build(bytes: &[u8], dir: &Path, doc: &str, total: usize) -> Result<(Profile, bool)> {
    let path = dir.join(FILE);
    if let Some(p) = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Profile>(&b).ok())
        .filter(|p| p.v == profile::PROFILE_VERSION && p.doc == doc)
    {
        return Ok((p, false));
    }
    eprintln!("Lập hồ sơ sách (kiểu chữ, tiêu đề, cột)…");
    let marks = outline::read(bytes);
    let mut by_page: HashMap<usize, Vec<(String, u8)>> = HashMap::new();
    for m in &marks {
        by_page.entry(m.page).or_default().push((m.title.clone(), m.level.min(255) as u8));
    }
    let mut marked: Vec<usize> = by_page.keys().copied().collect();
    marked.sort_unstable();
    let pages = profile::sample_pages(total, &marked, 240, 160);
    let mut b = profile::Builder::default();
    let mut it = pages.iter().copied();
    pdftext::read_each(bytes, || it.next(), |p, g| {
        if let Some(g) = g {
            let s = profile::sample_page(p + 1, &g);
            b.add(&s, by_page.get(&p).map(Vec::as_slice).unwrap_or(&[]));
        }
    });
    let p = b.finish(doc);
    save(&p, dir)?;
    Ok((p, true))
}

pub fn save(p: &Profile, dir: &Path) -> Result<()> {
    write_atomic(&dir.join(FILE), &serde_json::to_vec_pretty(p)?)
}

/// Styles worth asking about: headings found, captions, and styles at least
/// as big as the body on enough pages that the statistics left open.
fn interesting(p: &Profile) -> Vec<&profile::Style> {
    let n = p.sampled.len().max(1) as u32;
    p.styles
        .iter()
        .filter(|s| {
            s.role == "heading"
                || (s.role.is_empty() && s.size >= p.body_size - 0.05 && s.pages >= 3.max(n / 100))
        })
        .take(14)
        .collect()
}

/// Sample pages for the AI: each adds the most styles not yet shown (and a
/// column count not yet shown); the front matter (little body text) is left out.
fn pick_pages(p: &Profile, want: usize) -> Vec<usize> {
    let ids: HashSet<&str> = interesting(p).iter().map(|s| s.id.as_str()).collect();
    let body_id = p.styles.first().map(|s| s.id.as_str()).unwrap_or("");
    let mut covered: HashSet<String> = HashSet::new();
    let mut cols_seen: HashSet<usize> = HashSet::new();
    let mut out = Vec::new();
    let candidates: Vec<(&usize, &Vec<(String, f32, String)>)> = p
        .page_lines
        .iter()
        .filter(|(_, ls)| ls.iter().filter(|l| l.0 == body_id).count() >= 10)
        .collect();
    while out.len() < want {
        let best = candidates
            .iter()
            .filter(|(pg, _)| !out.contains(*pg))
            .map(|(pg, ls)| {
                let new: HashSet<&str> = ls
                    .iter()
                    .map(|l| l.0.as_str())
                    .filter(|id| ids.contains(id) && !covered.contains(*id))
                    .collect();
                let cols = p.page_cols.get(*pg).copied().unwrap_or(0);
                let score = new.len() * 2 + (!cols_seen.contains(&cols)) as usize;
                (score, std::cmp::Reverse(**pg), **pg)
            })
            .max();
        let Some((score, _, pg)) = best else { break };
        if score == 0 && !out.is_empty() {
            break;
        }
        for l in &p.page_lines[&pg] {
            covered.insert(l.0.clone());
        }
        cols_seen.insert(p.page_cols.get(&pg).copied().unwrap_or(0));
        out.push(pg);
    }
    out.sort_unstable();
    out
}

const SYSTEM: &str = "You check how a program reads the layout of a printed book. \
You get pictures of a few sample pages and, for each page, its text lines with the id of the \
style (typeface + size + colour) each line is set in, plus the role the program gave each style. \
Look at the pictures and say, style by style, what the lines set in it really are: \
\"heading\" (a section or chapter title, give its level: 1 = biggest/chapter, 2, 3…), \
\"body\" (running text), \"caption\" (figure/table title or legend), \"table\" (text inside a table), \
\"figure\" (labels inside a picture), \"header_footer\" (running head, page number), or \"other\". \
A style used for different things: give the role of most of its lines. \
Also give the number of text columns of the running text on each page. \
Answer with one JSON object only, no explanation: \
{\"styles\":[{\"id\":\"S3\",\"role\":\"heading\",\"level\":2}],\"pages\":[{\"page\":12,\"columns\":2}],\"notes\":\"short remark\"}";

fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

fn user_message(p: &Profile, pages: &[usize]) -> String {
    let ids: HashSet<&str> = interesting(p).iter().map(|s| s.id.as_str()).collect();
    let body_id = p.styles.first().map(|s| s.id.clone()).unwrap_or_default();
    let mut m = String::from("Styles (id, size, colour, role given by the program):\n");
    for s in p.styles.iter().filter(|s| ids.contains(s.id.as_str()) || s.id == body_id) {
        let role = if s.role == "heading" { format!("heading {}", s.level) } else if s.role.is_empty() { "unknown".into() } else { s.role.clone() };
        m += &format!("{} {:.1}pt {} → {role}\n", s.id, s.size, hex(s.color));
    }
    for (i, pg) in pages.iter().enumerate() {
        m += &format!("\nPage {pg} (picture {}), lines top to bottom:\n", i + 1);
        let mut body_shown = 0;
        for (id, size, text) in p.page_lines.get(pg).into_iter().flatten() {
            let show = ids.contains(id.as_str()) || (*id == body_id && body_shown < 2);
            if show {
                body_shown += (*id == body_id) as usize;
                m += &format!("{id} {size:.1}pt | {text}\n");
            }
        }
    }
    m
}

/// Let the AI check the profile on a few sample pages; change roles where it
/// disagrees (bookmark evidence is kept over the AI's). Never fails the
/// translation: a failed check is noted and not tried again.
pub fn ai_check(p: &mut Profile, bytes: Arc<Vec<u8>>, dir: &Path, pool: &Pool, n_pages: usize, log: &Log) {
    let pages = pick_pages(p, n_pages.clamp(1, 8));
    if pages.is_empty() || interesting(p).is_empty() {
        p.ai = Some(AiCheck { ok: true, notes: "không có kiểu chữ nào cần hỏi".into(), ..Default::default() });
        return;
    }
    eprintln!("AI xem {} trang mẫu để kiểm hồ sơ sách: {pages:?}…", pages.len());
    let pngs = match scan::render_pngs(bytes, &pages, &dir.join("ho-so-anh")) {
        Ok(v) => v,
        Err(e) => {
            p.ai = Some(AiCheck { ok: false, notes: format!("không vẽ được ảnh trang: {e}"), ..Default::default() });
            return;
        }
    };
    let images: Vec<std::path::PathBuf> = pages.iter().filter_map(|pg| pngs.get(pg).map(|x| x.0.clone())).collect();
    let user = user_message(p, &pages);
    let schema = json!({"type": "object", "properties": {"styles": {"type": "array"}, "pages": {"type": "array"}, "notes": {"type": "string"}}, "required": ["styles"]});
    let answer: Mutex<Option<(serde_json::Map<String, Value>, String)>> = Mutex::new(None);
    let last_err: Mutex<String> = Mutex::new(String::new());
    let work = |lane: &crate::pool::Lane, tries: u32| -> Step<u32> {
        match lane.agent.ask(SYSTEM, &user, &schema, &images) {
            Ok(r) => {
                lane.used(r.input_tokens + r.cache_read + r.cache_write, r.output_tokens);
                log.ev("ho_so_ai", json!({"ai": lane.name, "trang": pages, "in": r.input_tokens, "out": r.output_tokens, "ms": r.ms}));
                *answer.lock().unwrap() = Some((r.map, lane.agent.label()));
                Step::Ok(vec![])
            }
            Err(e) => {
                *last_err.lock().unwrap() = e.to_string();
                log.ev("loi", json!({"ai": lane.name, "ho_so": true, "loi": e.to_string()}));
                Step::from_err(e, tries, (tries < 1).then_some(tries + 1))
            }
        }
    };
    pool.run(vec![0u32], true, &work);
    let Some((map, model)) = answer.into_inner().unwrap() else {
        p.ai = Some(AiCheck { ok: false, pages, notes: last_err.into_inner().unwrap(), ..Default::default() });
        return;
    };
    let _ = std::fs::write(dir.join("ho-so-ai.json"), serde_json::to_vec_pretty(&map).unwrap_or_default());
    let changed = apply(p, &map);
    let mut notes = map.get("notes").and_then(Value::as_str).unwrap_or("").to_string();
    // Column counts: noted where the AI sees another count than the program.
    let mut differ = Vec::new();
    for e in map.get("pages").and_then(Value::as_array).into_iter().flatten() {
        let (Some(pg), Some(c)) = (e.get("page").and_then(Value::as_u64), e.get("columns").and_then(Value::as_u64)) else { continue };
        let ours = p.page_cols.get(&(pg as usize)).map(|g| g + 1);
        if ours.is_some_and(|o| o as u64 != c) {
            differ.push(format!("trang {pg}: AI thấy {c} cột, chương trình {}", ours.unwrap()));
        }
    }
    if !differ.is_empty() {
        notes = format!("{notes} | {}", differ.join("; "));
    }
    log.ev("ho_so_ai_ket_qua", json!({"sua": changed, "ghi_chu": notes}));
    p.ai = Some(AiCheck { ok: true, model, pages, changed, notes });
}

/// The AI's roles into the profile. Returns what changed ("S7: heading 2").
fn apply(p: &mut Profile, map: &serde_json::Map<String, Value>) -> Vec<String> {
    let asked: HashSet<String> = interesting(p).iter().map(|s| s.id.clone()).collect();
    let mut said: BTreeMap<String, (String, u8)> = BTreeMap::new();
    for e in map.get("styles").and_then(Value::as_array).into_iter().flatten() {
        let (Some(id), Some(role)) = (e.get("id").and_then(Value::as_str), e.get("role").and_then(Value::as_str)) else { continue };
        let level = e.get("level").and_then(Value::as_u64).unwrap_or(0).min(6) as u8;
        said.insert(id.to_string(), (role.to_string(), level));
    }
    let mut changed = Vec::new();
    for s in p.styles.iter_mut().filter(|s| asked.contains(&s.id)) {
        let Some((role, level)) = said.get(&s.id) else { continue };
        if role == "heading" {
            let lv = if *level >= 1 { *level } else { s.level.max(1) };
            if s.role != "heading" || (s.by != "muc-luc" && s.level != lv) {
                changed.push(format!("{}: tiêu đề cấp {lv}", s.id));
                s.role = "heading".into();
                s.level = lv;
                s.by = "ai".into();
            }
        } else if s.role == "heading" && s.by != "muc-luc" {
            // A style can carry headings and notes alike (one 12 pt face for
            // "Popliteal Entrapment" and "Based on a previous edition…"): the
            // AI saw a few lines of it, so it takes away the profile's word,
            // and each page decides by its own rules.
            changed.push(format!("{}: không chắc là tiêu đề ({role}), để từng trang tự xét", s.id));
            s.role = String::new();
            s.level = 0;
            s.by = "ai".into();
        } else if s.role.is_empty() {
            s.role = "other".into();
            s.by = "ai".into();
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(id: &str, role: &str, by: &str) -> profile::Style {
        profile::Style { id: id.into(), size: 12.0, pages: 50, role: role.into(), by: by.into(), level: 2, ..Default::default() }
    }

    #[test]
    fn ai_roles_change_statistics_not_bookmarks() {
        let mut p = Profile { body_size: 10.5, sampled: (0..100).collect(), ..Default::default() };
        p.styles = vec![
            profile::Style { id: "S1".into(), size: 10.5, role: "body".into(), ..Default::default() },
            style("S2", "heading", "thong-ke"),
            style("S3", "heading", "muc-luc"),
            style("S4", "", ""),
        ];
        let map = json!({"styles": [
            {"id": "S2", "role": "caption"},
            {"id": "S3", "role": "caption"},
            {"id": "S4", "role": "heading", "level": 3}
        ]});
        let changed = apply(&mut p, map.as_object().unwrap());
        assert_eq!(p.styles[1].role, "");
        assert_eq!(p.styles[2].role, "heading");
        assert_eq!((p.styles[3].role.as_str(), p.styles[3].level), ("heading", 3));
        assert_eq!(changed.len(), 2);
    }
}
