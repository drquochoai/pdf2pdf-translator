//! One multilingual terminology file, controlled by the user.
//!
//! Format (TSV, UTF-8), one line per *target* term:
//!
//! ```text
//! vi  ⇥  nguồn  ⇥  ghi chú  ⇥  chuyên khoa
//! lòng thật  ⇥  true lumen | luz verdadera | ช่องจริง  ⇥    ⇥  mạch máu
//! đau cách hồi  ⇥  intermittent claudication | claudication  ⇥  giữ thuật ngữ gốc khi cần  ⇥  mạch máu
//! ```
//!
//! - Column 1: the term in the target language (header cell = language code, default `vi`).
//! - Column 2: every source-language spelling that must become column 1, any language,
//!   separated by `|` (or `;`). One Vietnamese term can have many English, Thai, Malay… terms.
//! - Column 3: note/rule for the model (optional). Column 4: specialty (optional).
//!   Extra columns (status, count, pages from a suggestion file) are ignored.
//!
//! Old CSV files (`term,translation,rule,domain`) are still read.
//!
//! Token use: the glossary is never sent whole. For each page only the entries whose
//! source terms occur on that page are sent (Aho-Corasick over the page text layer),
//! so a 10 000-entry glossary costs the same as a 20-entry one.

use std::collections::HashMap;

use aho_corasick::{AhoCorasick, MatchKind};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub target: String,
    pub sources: Vec<String>,
    pub note: String,
    pub domain: String,
}

#[derive(Debug, Clone, Default)]
pub struct Glossary {
    pub target_lang: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct MergeStats {
    pub added: usize,
    pub synonyms_added: usize,
    pub updated_notes: usize,
    /// (source term, old target, new target): the incoming file wins.
    pub conflicts: Vec<(String, String, String)>,
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

fn split_sources(s: &str) -> Vec<String> {
    s.split(['|', ';'])
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|s| s.trim().to_string()).collect()
}

const HEADER_WORDS: &[&str] = &[
    "nguồn",
    "nguon",
    "source",
    "sources",
    "en",
    "gốc",
    "goc",
    "term",
    "từ gốc",
];

impl Glossary {
    /// Read TSV (preferred) or legacy CSV.
    pub fn parse(text: &str) -> Self {
        let text = text.trim_start_matches('\u{feff}');
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .collect();
        if lines.iter().any(|l| l.contains('\t')) {
            Self::parse_tsv(&lines)
        } else {
            Self::parse_csv(text)
        }
    }

    fn parse_tsv(lines: &[&str]) -> Self {
        let mut g = Glossary {
            target_lang: "vi".into(),
            entries: Vec::new(),
        };
        for (i, line) in lines.iter().enumerate() {
            let f: Vec<&str> = line.split('\t').map(str::trim).collect();
            if i == 0
                && f.get(1)
                    .is_some_and(|h| HEADER_WORDS.contains(&h.to_lowercase().as_str()))
            {
                let lang = f[0].to_lowercase();
                if lang.len() <= 5 && lang.chars().all(|c| c.is_ascii_alphabetic() || c == '-') {
                    g.target_lang = lang;
                }
                continue;
            }
            let target = f.first().copied().unwrap_or("").to_string();
            let sources = split_sources(f.get(1).copied().unwrap_or(""));
            if target.is_empty() || sources.is_empty() {
                continue;
            }
            g.add(Entry {
                target,
                sources,
                note: f.get(2).copied().unwrap_or("").to_string(),
                domain: f.get(3).copied().unwrap_or("").to_string(),
            });
        }
        g
    }

    /// Legacy CSV: `term,translation,rule,domain`.
    pub fn parse_csv(text: &str) -> Self {
        let mut g = Glossary {
            target_lang: "vi".into(),
            entries: Vec::new(),
        };
        for (i, line) in text.lines().enumerate() {
            let line = line.trim_start_matches('\u{feff}');
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let f = split_csv_line(line);
            if i <= 3 && f.first().is_some_and(|h| h.eq_ignore_ascii_case("term")) {
                continue;
            }
            if f.len() < 2 || f[0].is_empty() || f[1].is_empty() {
                continue;
            }
            g.add(Entry {
                target: f[1].clone(),
                sources: split_sources(&f[0]),
                note: f.get(2).cloned().unwrap_or_default(),
                domain: f.get(3).cloned().unwrap_or_default(),
            });
        }
        g
    }

    /// Add an entry, folding it into an existing one with the same target.
    fn add(&mut self, e: Entry) {
        if let Some(x) = self
            .entries
            .iter_mut()
            .find(|x| norm(&x.target) == norm(&e.target))
        {
            for s in e.sources {
                if !x.sources.iter().any(|y| norm(y) == norm(&s)) {
                    x.sources.push(s);
                }
            }
            if x.note.is_empty() {
                x.note = e.note;
            }
            if x.domain.is_empty() {
                x.domain = e.domain;
            }
        } else {
            self.entries.push(e);
        }
    }

    /// `#` comment lines at the top of a file (status line, instructions), so a
    /// rewrite of the file can keep them.
    pub fn header_comments(text: &str) -> String {
        let mut out = String::new();
        for l in text.trim_start_matches('\u{feff}').lines() {
            if l.trim_start().starts_with('#') {
                out.push_str(l);
                out.push('\n');
            } else if !l.trim().is_empty() {
                break;
            }
        }
        out
    }

    pub fn source_count(&self) -> usize {
        self.entries.iter().map(|e| e.sources.len()).sum()
    }

    pub fn to_tsv(&self) -> String {
        let lang = if self.target_lang.is_empty() {
            "vi"
        } else {
            &self.target_lang
        };
        let mut s = format!("{lang}\tnguồn\tghi chú\tchuyên khoa\n");
        for e in &self.entries {
            s.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                e.target,
                e.sources.join(" | "),
                e.note,
                e.domain
            ));
        }
        s
    }

    /// Merge `other` into `self`. The incoming file wins when a source term was
    /// mapped to a different target (it is assumed to be the newer, reviewed one).
    pub fn merge(&mut self, other: Glossary) -> MergeStats {
        let mut st = MergeStats::default();
        for e in other.entries {
            // Detach sources that now belong to a different target.
            for s in &e.sources {
                for x in self.entries.iter_mut() {
                    if norm(&x.target) != norm(&e.target)
                        && x.sources.iter().any(|y| norm(y) == norm(s))
                    {
                        st.conflicts
                            .push((s.clone(), x.target.clone(), e.target.clone()));
                        x.sources.retain(|y| norm(y) != norm(s));
                    }
                }
            }
            if let Some(x) = self
                .entries
                .iter_mut()
                .find(|x| norm(&x.target) == norm(&e.target))
            {
                for s in e.sources {
                    if !x.sources.iter().any(|y| norm(y) == norm(&s)) {
                        x.sources.push(s);
                        st.synonyms_added += 1;
                    }
                }
                if !e.note.is_empty() && e.note != x.note {
                    x.note = e.note;
                    st.updated_notes += 1;
                }
                if !e.domain.is_empty() {
                    x.domain = e.domain;
                }
            } else {
                st.added += 1;
                self.entries.push(e);
            }
        }
        self.entries.retain(|x| !x.sources.is_empty());
        st
    }

    /// Stable fingerprint, part of every cache key.
    pub fn version(&self) -> String {
        let mut h = blake3::Hasher::new();
        for e in &self.entries {
            h.update(e.target.as_bytes());
            h.update(b"\x1f");
            for s in &e.sources {
                h.update(s.as_bytes());
                h.update(b"\x1d");
            }
            h.update(e.note.as_bytes());
            h.update(b"\x1e");
        }
        h.finalize().to_hex()[..12].to_string()
    }

    /// Build the fast matcher used for every page of a job.
    pub fn index(&self) -> GlossaryIndex {
        let mut patterns = Vec::new();
        let mut owners = Vec::new();
        let mut by_source = HashMap::new();
        for (i, e) in self.entries.iter().enumerate() {
            for s in &e.sources {
                let n = norm(s);
                if n.is_empty() {
                    continue;
                }
                by_source.insert(n.clone(), i);
                patterns.push(n);
                owners.push(i);
            }
        }
        let ac = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(&patterns)
            .ok();
        GlossaryIndex {
            ac,
            patterns,
            owners,
            by_source,
        }
    }
}

pub struct GlossaryIndex {
    ac: Option<AhoCorasick>,
    patterns: Vec<String>,
    owners: Vec<usize>,
    by_source: HashMap<String, usize>,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

impl GlossaryIndex {
    /// Indices of entries whose source terms occur in `text`, in order of first
    /// appearance. Short Latin terms (≤ 4 chars, e.g. "AF") must stand alone as a
    /// word; longer terms and scripts without spaces (Thai, Chinese) match anywhere.
    pub fn find_in(&self, text: &str) -> Vec<usize> {
        let Some(ac) = &self.ac else {
            return Vec::new();
        };
        let lower = text.to_lowercase();
        // Line breaks are spaces; also try words re-joined across "-" line breaks.
        let spaced = lower.replace('\n', " ");
        let joined = lower.replace("-\n", "").replace('\n', " ");
        let mut seen = Vec::new();
        for hay in [spaced, joined] {
            self.scan(ac, &hay, &mut seen);
        }
        seen
    }

    fn scan(&self, ac: &AhoCorasick, hay: &str, seen: &mut Vec<usize>) {
        for m in ac.find_iter(hay) {
            let pat = &self.patterns[m.pattern().as_usize()];
            if pat.chars().count() <= 4 && pat.is_ascii() {
                let before = hay[..m.start()].chars().next_back();
                let after = hay[m.end()..].chars().next();
                if before.is_some_and(is_word_char) || after.is_some_and(is_word_char) {
                    continue;
                }
            }
            let owner = self.owners[m.pattern().as_usize()];
            if !seen.contains(&owner) {
                seen.push(owner);
            }
        }
    }

    /// Entry for one source term (case-insensitive), if any.
    pub fn lookup(&self, source: &str) -> Option<usize> {
        self.by_source.get(&norm(source)).copied()
    }
}

/// Compact prompt lines: `source | synonym → target (note)`. Capped.
pub fn prompt_block(g: &Glossary, idx: &[usize], cap: usize) -> String {
    if idx.is_empty() {
        return String::new();
    }
    let mut s = String::from(
        "REQUIRED TERMINOLOGY for this page (source term(s) → the exact term to write):\n",
    );
    for &i in idx.iter().take(cap) {
        let e = &g.entries[i];
        s.push_str(&format!("- {} → {}", e.sources.join(" | "), e.target));
        if !e.note.is_empty() {
            s.push_str(&format!(" ({})", e.note));
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tsv_with_many_sources_and_languages() {
        let g = Glossary::parse(
            "vi\tnguồn\tghi chú\tchuyên khoa\nlòng thật\ttrue lumen | luz verdadera | ช่องจริง\t\tmạch máu\nđau cách hồi\tintermittent claudication; claudication\n",
        );
        assert_eq!(g.target_lang, "vi");
        assert_eq!(g.entries.len(), 2);
        assert_eq!(g.entries[0].sources.len(), 3);
        let idx = g.index();
        assert_eq!(idx.find_in("La luz verdadera está comprimida"), vec![0]);
        assert_eq!(idx.find_in("พบช่องจริงถูกกด"), vec![0]);
        assert_eq!(
            idx.find_in("Intermittent CLAUDICATION of the calf"),
            vec![1]
        );
        assert_eq!(idx.lookup("Claudication"), Some(1));
    }

    #[test]
    fn reads_legacy_csv() {
        let g = Glossary::parse(
            "term,translation,rule,domain\ntrue lumen,lòng thật,,mạch máu\n\"stent graft\",\"stent graft (ống ghép có stent)\",kèm tiếng Anh,mạch máu\n",
        );
        assert_eq!(g.entries.len(), 2);
        assert_eq!(g.entries[1].target, "stent graft (ống ghép có stent)");
        assert_eq!(g.entries[1].sources, vec!["stent graft"]);
    }

    #[test]
    fn matches_across_line_breaks_and_hyphenation() {
        let g = Glossary::parse("lòng giả\tfalse lumen\nnội mạch\tendovascular\n");
        let idx = g.index();
        assert_eq!(idx.find_in("creating a false\nlumen that"), vec![0]);
        assert_eq!(idx.find_in("thoracic endo-\nvascular repair"), vec![1]);
    }

    #[test]
    fn short_terms_need_word_boundaries() {
        let g = Glossary::parse("rung nhĩ\tAF | atrial fibrillation\n");
        let idx = g.index();
        assert!(idx.find_in("after the AFTER party").is_empty());
        assert_eq!(idx.find_in("new-onset AF, rate control"), vec![0]);
    }

    #[test]
    fn merge_adds_synonyms_and_resolves_conflicts() {
        let mut a = Glossary::parse("lòng thật\ttrue lumen\nphình mạch\taneurysm\n");
        let b = Glossary::parse(
            "lòng thật\tluz verdadera\nphình động mạch\taneurysm\nxẹp phổi\tatelectasis\n",
        );
        let st = a.merge(b);
        assert_eq!(st.added, 2);
        assert_eq!(st.synonyms_added, 1);
        assert_eq!(st.conflicts.len(), 1);
        // "phình mạch" lost its only source and disappeared.
        assert!(a.entries.iter().all(|e| e.target != "phình mạch"));
        let idx = a.index();
        assert_eq!(
            a.entries[idx.lookup("aneurysm").unwrap()].target,
            "phình động mạch"
        );
        // Round trip.
        let again = Glossary::parse(&a.to_tsv());
        assert_eq!(again.entries, a.entries);
    }

    #[test]
    fn big_glossary_sends_only_what_is_on_the_page() {
        let mut tsv = String::from("vi\tnguồn\n");
        for i in 0..10_000 {
            tsv.push_str(&format!("thuật ngữ {i}\tsyntheticterm{i}x\n"));
        }
        tsv.push_str("lòng giả\tfalse lumen\n");
        let g = Glossary::parse(&tsv);
        let idx = g.index();
        let hits = idx.find_in("The false lumen propagates distally.");
        assert_eq!(hits.len(), 1);
        let block = prompt_block(&g, &hits, 300);
        assert!(block.lines().count() <= 2, "{block}");
    }

    #[test]
    fn bundled_packs_parse() {
        let g = Glossary::parse(include_str!("../../../glossary/mach-mau-can-thiep.tsv"));
        assert!(g.entries.len() >= 20);
        assert!(g.entries.iter().all(|e| !e.sources.is_empty()));
    }

    #[test]
    fn version_changes_with_content() {
        let a = Glossary::parse("y\tx\n");
        let b = Glossary::parse("z\tx\n");
        assert_ne!(a.version(), b.version());
    }
}
