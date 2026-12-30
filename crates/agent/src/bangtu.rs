//! Term table (`bang-tu.tsv`), one per genre and target language, made on this
//! machine from what the AIs already translated — no AI call.
//!
//! ```text
//! vi ⇥ nguồn ⇥ ghi chú ⇥ chuyên khoa ⇥ AI đã dịch ⇥ số đoạn
//! ```
//!
//! The user edits column 1. A row whose column 1 is no longer what the AI
//! wrote (or whose note is `x`) is *active*: every passage holding the source
//! term gets the AI's wording replaced when the book is built, and later AI
//! calls are told the user's wording. The AI's own translations stay as they
//! are, so a row can be edited again and again. `-` in column 1 hides a row.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};
use odt_base::glossary::{Entry, Glossary};

/// Rows a book may add.
const PER_BOOK: usize = 300;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub vi: String,
    pub sources: Vec<String>,
    pub note: String,
    pub domain: String,
    /// What the AIs wrote for it, the usual wording first.
    pub ai: Vec<String>,
    /// Passages it was seen in (the most of one book).
    pub seen: usize,
}

impl Row {
    fn hidden(&self) -> bool {
        self.vi == "-"
    }
    pub fn active(&self) -> bool {
        !self.vi.is_empty() && !self.hidden() && (self.confirmed() || self.ai.first().is_none_or(|a| low(a) != low(&self.vi)))
    }
    fn confirmed(&self) -> bool {
        self.note.eq_ignore_ascii_case("x")
    }
}

pub fn file_name(lang: &str) -> String {
    if lang == "vi" { "bang-tu.tsv".into() } else { format!("bang-tu.{lang}.tsv") }
}

/// Any language's table: not an ordinary glossary file.
pub fn is_table(p: &Path) -> bool {
    p.file_name().is_some_and(|n| {
        let n = n.to_string_lossy().to_lowercase();
        n.starts_with("bang-tu.") && n.ends_with(".tsv")
    })
}

/// Ligatures of a PDF font as plain letters ("ﬁbrillation").
fn plain(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ﬀ' => o.push_str("ff"),
            'ﬁ' => o.push_str("fi"),
            'ﬂ' => o.push_str("fl"),
            'ﬃ' => o.push_str("ffi"),
            'ﬄ' => o.push_str("ffl"),
            _ => o.push(c),
        }
    }
    o
}

fn low(s: &str) -> String {
    plain(s).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn split(s: &str) -> Vec<String> {
    s.split('|').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

/// Excel saves "Unicode text" as UTF-16; Notepad as UTF-8.
fn decode(b: &[u8]) -> Result<String> {
    let utf16 = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    Ok(match b {
        [0xff, 0xfe, ..] => utf16(u16::from_le_bytes),
        [0xfe, 0xff, ..] => utf16(u16::from_be_bytes),
        _ => match std::str::from_utf8(b) {
            Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
            Err(_) => bail!("file không phải UTF-8 — lưu lại dạng \"Unicode Text\" (Excel) hoặc UTF-8 (Notepad)"),
        },
    })
}

pub fn load(path: &Path) -> Result<Vec<Row>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("đọc {}", path.display())),
    };
    let text = decode(&bytes).with_context(|| format!("đọc {}", path.display()))?;
    let mut out = Vec::new();
    for line in text.lines() {
        // Excel puts quotes around cells holding a comma or a quote.
        let f: Vec<String> = line
            .split('\t')
            .map(|c| {
                let c = c.trim();
                match c.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
                    Some(x) => x.replace("\"\"", "\"").trim().to_string(),
                    None => c.to_string(),
                }
            })
            .collect();
        let at = |i: usize| f.get(i).cloned().unwrap_or_default();
        if at(0).starts_with('#') || at(1).is_empty() || at(1) == "nguồn" {
            continue;
        }
        out.push(Row { vi: at(0), sources: split(&at(1)), note: at(2), domain: at(3), ai: split(&at(4)), seen: at(5).parse().unwrap_or(0) });
    }
    Ok(out)
}

fn save(path: &Path, lang: &str, rows: &[Row]) -> Result<()> {
    let mut s = String::from(
        "\u{feff}# BẢNG TỪ: máy tự rút từ các bản dịch (không gọi AI). Chỉ sửa CỘT 1 (cách dịch bạn muốn), giữ các dấu Tab, rồi lưu.\n\
         # Sau đó chọn \"Cập nhật sách theo bảng từ\" (tab 5 Mở nhanh, hoặc phím t ở menu sau khi dịch): thay chữ và dựng lại sách, không gọi AI.\n\
         # Cột 1 ghi \"-\" = ẩn dòng này. Ghi chú \"x\" = duyệt cột 1: mọi cách dịch ở cột 5 đều đổi về cột 1. Thêm dòng mới được: điền cột 1, 2 và 5.\n",
    );
    s.push_str(&format!("{lang}\tnguồn\tghi chú\tchuyên khoa\tAI đã dịch\tsố đoạn\n"));
    for r in rows {
        s.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\n", r.vi, r.sources.join(" | "), r.note, r.domain, r.ai.join(" | "), r.seen));
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, s)?;
    std::fs::rename(&tmp, path).with_context(|| format!("ghi {} (đang mở trong Excel?)", path.display()))
}

/// The active rows, for the AI prompt.
pub fn as_glossary(rows: &[Row]) -> Glossary {
    let entries = rows.iter().filter(|r| r.active()).map(|r| Entry {
        target: r.vi.clone(),
        sources: r.sources.clone(),
        note: if r.confirmed() { String::new() } else { r.note.clone() },
        domain: r.domain.clone(),
    });
    Glossary { target_lang: "vi".into(), entries: entries.collect() }
}

/// Add what one book taught; rows of the user are never changed in column 1.
/// Returns (new rows, rows in the table).
pub fn learn(path: &Path, lang: &str, found: Vec<Row>) -> Result<(usize, usize)> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows = load(path)?;
    let old = rows.clone();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        for s in &r.sources {
            at.entry(low(s)).or_insert(i);
        }
    }
    let mut new = 0;
    for f in found {
        match f.sources.iter().find_map(|s| at.get(&low(s))) {
            Some(&i) => {
                let r = &mut rows[i];
                for a in f.ai {
                    if low(&a) != low(&r.vi) && !r.ai.iter().any(|x| low(x) == low(&a)) {
                        r.ai.push(a);
                    }
                }
                r.seen = r.seen.max(f.seen);
            }
            None => {
                new += 1;
                for s in &f.sources {
                    at.insert(low(s), rows.len());
                }
                rows.push(f);
            }
        }
    }
    if rows != old {
        save(path, lang, &rows)?;
    }
    Ok((new, rows.len()))
}

// ---------- replace ----------

/// The active rows, ready to run over many passages.
pub struct Rules(Vec<Rule>);

struct Rule {
    sources: Vec<String>,
    /// (AI's wording, lower case) longest first.
    old: Vec<Vec<char>>,
    new: String,
    new_low: Vec<char>,
}

fn lower_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn low_chars(s: &str) -> Vec<char> {
    plain(s).split_whitespace().collect::<Vec<_>>().join(" ").chars().map(lower_char).collect()
}

/// End of `pat` matched at `i` (any white space for a space, whole words).
fn match_at(t: &[char], i: usize, pat: &[char]) -> Option<usize> {
    if pat.is_empty() || (i > 0 && t[i - 1].is_alphanumeric() && pat[0].is_alphanumeric()) {
        return None;
    }
    let mut k = i;
    for &p in pat {
        if p == ' ' {
            let from = k;
            while k < t.len() && t[k].is_whitespace() {
                k += 1;
            }
            if k == from {
                return None;
            }
        } else if k < t.len() && lower_char(t[k]) == p {
            k += 1;
        } else {
            return None;
        }
    }
    (k == t.len() || !t[k].is_alphanumeric() || !pat[pat.len() - 1].is_alphanumeric()).then_some(k)
}

/// `new` written the way `old` was: CAPITALS, or a capital first letter.
fn in_case(old: &[char], new: &str) -> String {
    let letters: Vec<char> = old.iter().copied().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        return new.to_uppercase();
    }
    let mut c = new.chars();
    match c.next() {
        Some(f) if letters.first().is_some_and(|c| c.is_uppercase()) => f.to_uppercase().chain(c).collect(),
        _ => new.to_string(),
    }
}

impl Rules {
    pub fn new(rows: &[Row]) -> Self {
        Rules(
            rows.iter()
                .filter(|r| r.active())
                .filter_map(|r| {
                    let mut old: Vec<Vec<char>> = r.ai.iter().filter(|a| low(a) != low(&r.vi)).map(|a| low_chars(a)).collect();
                    old.sort_by_key(|o| std::cmp::Reverse(o.len()));
                    (!old.is_empty()).then(|| Rule { sources: r.sources.iter().map(|s| low(s)).collect(), old, new: r.vi.clone(), new_low: low_chars(&r.vi) })
                })
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The translation `vi` of `src` with the user's wording, and how many places changed.
    pub fn apply(&self, src: &str, vi: &str) -> Option<(String, usize)> {
        if self.0.is_empty() {
            return None;
        }
        let src: Vec<char> = low_chars(src);
        let has = |s: &str| {
            let p: Vec<char> = s.chars().collect();
            (0..src.len()).any(|i| match_at(&src, i, &p).or_else(|| plural_at(&src, i, &p)).is_some())
        };
        let rules: Vec<&Rule> = self.0.iter().filter(|r| r.sources.iter().any(|s| has(s))).collect();
        if rules.is_empty() {
            return None;
        }
        let t: Vec<char> = vi.chars().collect();
        let (mut out, mut i, mut n) = (String::with_capacity(vi.len()), 0, 0);
        while i < t.len() {
            // Already the user's wording ("phình" → "phình mạch"): left alone.
            let done = rules.iter().filter_map(|r| match_at(&t, i, &r.new_low)).max();
            let hit = rules.iter().flat_map(|r| r.old.iter().filter_map(|o| match_at(&t, i, o).map(|e| (e, *r)))).max_by_key(|(e, _)| *e);
            match (done, hit) {
                (Some(d), h) if h.is_none_or(|(e, _)| d >= e) => {
                    out.extend(&t[i..d]);
                    i = d;
                }
                (_, Some((e, r))) => {
                    out.push_str(&in_case(&t[i..e], &r.new));
                    n += 1;
                    i = e;
                }
                _ => {
                    out.push(t[i]);
                    i += 1;
                }
            }
        }
        (n > 0).then_some((out, n))
    }
}

/// "embolism" in "embolisms".
fn plural_at(t: &[char], i: usize, p: &[char]) -> Option<usize> {
    ["s", "es"].iter().find_map(|e| {
        let mut q = p.to_vec();
        q.extend(e.chars());
        match_at(t, i, &q)
    })
}

// ---------- mine ----------

/// Words that neither begin nor end a source term.
const EN_STOP: &str = "a an the of in on at to for from by with without within and or but nor as is are was were be been being have has had do does did not no \
this that these those it its their his her our your my we they he she you i who whom which what when where why how than then so if while \
can could may might must shall should will would also only very more most less least such some any all both each every other another same \
between among into onto over under after before during since until about above below through per via vs versus et al eg ie etc \
there here however therefore thus because although whether either neither one two three four five six seven eight nine ten first second third \
new many few much several own up out off down again further once used using use based due including include included etc figure fig table section see";

/// Everyday words: no term when alone.
const EN_COMMON: &str = "able across additional almost along already although analysis approach appropriate approximately area article associated available \
average basis better case cases category certain change changes class clear close column common compared comparison complete condition conditions consider \
considered contain containing contrast current currently daily data date days decrease decreased defined definition described description design detail details \
determine determined develop developed difference differences different difficult direct directly display early effect effective effects either enough \
especially evaluated even evidence example examples except existing expected factor factors final finally find findings follow followed following form forms \
found full function general generally given good great greater group groups help high higher highest hours identified identify important improve improved \
increase increased increases individual information initial instead item items journal just keep kind known large larger largest later leads learn least length \
level levels like likely limited list little long longer lower lowest main major make makes making many mean means measure measured measures method methods \
minor model models months multiple necessary need needed never next normal note number numbers observed obtained occur occurs often open option options order \
original others overall page pages paper part particular patient performed period place point points poor possible potential present presented previous previously \
primary problem problems procedure process produce provide provided provides purpose quality question questions range rate rates rather reason recent recently \
reduce reduced relatively remain report reported required requires research respectively result results review right role sample several severe short show showed \
shown shows significant significantly similar simple single size small smaller source space specific standard start state step steps still strong studies study \
subject success suggest suggested support system systems task tasks term terms test tested text themselves therefore time times today together total toward type \
types typically unable understand unit units until upper user users usual usually value values variable various version view volume week weeks well whole wide \
word words work working world year years yes";

/// Syllables that neither begin nor end a Vietnamese term.
const VI_STOP: &str = "của và là các những được trong với cho một này đó khi để từ ở theo trên như hoặc thì mà bởi do tại đến về vào ra nhưng nếu vì sẽ đã đang \
cũng rất hơn nhất mỗi mọi nào ai gì đây kia ấy bị rằng nên phải có thể còn chỉ lại sau trước giữa qua bằng so cả hay";
/// … at the end only ("có ý nghĩa", "không xâm lấn" begin with one).
const VI_STOP_END: &str = "không có sự việc cách tính độ số";
const VI_STOP_START: &str = "sự việc";

/// Words of a text with their case, cut into runs at punctuation.
fn runs(s: &str) -> Vec<Vec<&str>> {
    let mut out: Vec<Vec<&str>> = vec![Vec::new()];
    let mut from: Option<usize> = None;
    let mut tag = false;
    let bytes: Vec<(usize, char)> = s.char_indices().collect();
    for (k, &(i, c)) in bytes.iter().enumerate() {
        let next = bytes.get(k + 1).map(|x| x.1);
        // `<1>`: a mark of `tep` / `word`.
        tag = tag || (c == '<' && next.is_some_and(|n| n.is_ascii_digit() || n == '/'));
        let inside = c.is_alphanumeric() || (from.is_some() && matches!(c, '-' | '\'' | '’') && next.is_some_and(char::is_alphanumeric));
        if inside && !tag {
            from.get_or_insert(i);
            continue;
        }
        if let Some(f) = from.take() {
            out.last_mut().unwrap().push(&s[f..i]);
        }
        if !c.is_whitespace() {
            out.push(Vec::new());
        }
        tag = tag && c != '>';
    }
    if let Some(f) = from {
        out.last_mut().unwrap().push(&s[f..]);
    }
    out.retain(|r| !r.is_empty());
    out
}

fn grams(s: &str, max: usize, ok: &dyn Fn(&[&str]) -> bool, each: &mut dyn FnMut(&[&str])) {
    let s = s.to_lowercase();
    for r in runs(&s) {
        for i in 0..r.len() {
            for n in 1..=max.min(r.len() - i) {
                if ok(&r[i..i + n]) {
                    each(&r[i..i + n]);
                }
            }
        }
    }
}

/// The wordings found in two passages or more, by number (a long book has
/// millions that are seen once: those are only ever counted by hash).
#[derive(Default)]
struct Grams {
    names: Vec<String>,
    id: HashMap<String, u32>,
    /// Per passage; and per wording, how many passages.
    of: Vec<Vec<u32>>,
    df: Vec<u32>,
}

impl Grams {
    fn new<'a>(texts: impl Iterator<Item = &'a str> + Clone, max: usize, ok: &dyn Fn(&[&str]) -> bool) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let hash = |g: &[&str]| {
            let mut h = DefaultHasher::new();
            g.hash(&mut h);
            h.finish()
        };
        // hash → (last passage + 1, seen twice)
        let mut met: HashMap<u64, (u32, bool)> = HashMap::new();
        for (k, t) in texts.clone().enumerate() {
            grams(t, max, ok, &mut |g| {
                let e = met.entry(hash(g)).or_insert((k as u32, false));
                e.1 |= e.0 != k as u32;
            });
        }
        let mut out = Grams::default();
        for t in texts {
            let mut mine = Vec::new();
            grams(t, max, ok, &mut |g| {
                if met[&hash(g)].1 {
                    let name = g.join(" ");
                    let id = *out.id.entry(name).or_insert_with_key(|n| {
                        out.names.push(n.clone());
                        out.names.len() as u32 - 1
                    });
                    mine.push(id);
                }
            });
            mine.sort_unstable();
            mine.dedup();
            out.df.resize(out.names.len(), 0);
            mine.iter().for_each(|&i| out.df[i as usize] += 1);
            out.of.push(mine);
        }
        out
    }

    fn count(&self, g: &str) -> Option<u32> {
        self.id.get(g).map(|&i| self.df[i as usize])
    }
}

/// Terms of one book from its (source, translation) passages.
pub fn mine(pairs: &[(String, String)]) -> Vec<Row> {
    let set = |s: &'static str| s.split_whitespace().collect::<HashSet<&str>>();
    let (en_stop, en_common, vi_stop, vi_end, vi_start) = (set(EN_STOP), set(EN_COMMON), set(VI_STOP), set(VI_STOP_END), set(VI_STOP_START));
    let wordy = |w: &str| w.chars().any(char::is_alphabetic) && !w.chars().any(|c| c.is_ascii_digit());
    let src_ok = |g: &[&str]| {
        let (a, b) = (g[0], g[g.len() - 1]);
        g.iter().all(|w| wordy(w)) && g.windows(2).all(|w| w[0] != w[1]) && !en_stop.contains(a) && !en_stop.contains(b) && a.chars().count() > 1 && b.chars().count() > 1
            && (g.len() > 1 || (a.chars().count() >= 5 && !en_common.contains(a)))
            && !g.iter().all(|w| en_common.contains(w))
            && !g.iter().any(|w| matches!(*w, "and" | "or" | "the" | "is" | "are" | "was" | "were" | "that" | "which"))
    };
    let vi_ok = |g: &[&str]| {
        let (a, b) = (g[0], g[g.len() - 1]);
        g.iter().all(|w| wordy(w)) && !vi_stop.contains(a) && !vi_stop.contains(b) && !vi_end.contains(b) && !vi_start.contains(a)
    };
    // The same passage many times (running heads) teaches once.
    let mut met = HashSet::new();
    let pairs: Vec<(String, String)> =
        pairs.iter().filter(|(s, v)| low(s) != low(v) && met.insert(low(s))).map(|(s, v)| (plain(s), v.clone())).collect();
    let src = Grams::new(pairs.iter().map(|p| p.0.as_str()), 4, &src_ok);
    let mut by_src: HashMap<&str, Vec<u32>> = HashMap::new();
    for (i, g) in src.of.iter().enumerate() {
        for &s in g {
            by_src.entry(&src.names[s as usize]).or_default().push(i as u32);
        }
    }
    let vi = Grams::new(pairs.iter().map(|p| p.1.as_str()), 7, &vi_ok);
    let words = |s: &str| s.split(' ').count();
    let mut found: Vec<(f32, Row)> = Vec::new();

    // "intensive care unit (ICU)" ↔ "đơn vị hồi sức tích cực (ICU)".
    let mut short_forms: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for (s, v) in &pairs {
        for (long, abbr) in spelled_out(s) {
            let Some(at) = v.find(&format!("({abbr}")) else { continue };
            let before = v[..at].to_lowercase();
            let Some(run) = runs(&before).pop() else { continue };
            if !v[..at].trim_end().ends_with(|c: char| c.is_alphanumeric()) {
                continue;
            }
            // The most used ending of what stands before the bracket; the
            // longest one when it is written only here.
            let from = run.iter().rposition(|w| vi_stop.contains(w)).map_or(0, |i| i + 1).max(run.len().saturating_sub(9));
            let best = (from..run.len())
                .map(|i| run[i..].join(" "))
                .filter(|g| words(g) >= words(&long).max(2))
                .max_by_key(|g| (vi.count(g).unwrap_or(1).min(3), words(g)));
            if let Some(b) = best {
                *short_forms.entry(long.to_lowercase()).or_default().entry(b).or_default() += 1;
            }
        }
    }
    for (long, ways) in short_forms {
        let Some((v, _)) = ways.into_iter().max_by_key(|(g, n)| (*n, g.len())) else { continue };
        let seen = by_src.get(long.as_str()).map_or(1, Vec::len);
        found.push((2.0, row(&long, &v, seen)));
    }

    // Short passages that are a term themselves (headings, table cells).
    let mut whole: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for (s, v) in &pairs {
        let (a, b) = (low(s.trim_end_matches([':', '.'])), low(v.trim_end_matches([':', '.'])));
        if by_src.contains_key(a.as_str()) && words(&a) <= 4 && words(&b) <= 9 {
            *whole.entry(a).or_default().entry(b).or_default() += 1;
        }
    }
    let mut order: Vec<(&str, &Vec<u32>)> = by_src.iter().map(|(s, l)| (*s, l)).filter(|(_, l)| l.len() >= 2).collect();
    order.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    order.truncate(20_000);
    for (s, l) in order {
        // Many passages say no more than some hundreds.
        let step = l.len().div_ceil(300);
        let some: Vec<u32> = l.iter().copied().step_by(step).collect();
        let mut co: HashMap<u32, u32> = HashMap::new();
        for &i in &some {
            for &g in &vi.of[i as usize] {
                *co.entry(g).or_default() += 1;
            }
        }
        let known = whole.get(s).and_then(|w| w.iter().max_by_key(|(g, n)| (**n, g.len())).map(|(g, _)| g.as_str()));
        if let Some(k) = known.filter(|k| vi.id.get(*k).and_then(|i| co.get(i)).is_some_and(|c| *c as usize * 2 >= some.len())) {
            found.push((1.5, row(s, k, l.len())));
            continue;
        }
        if some.len() < 3 {
            continue;
        }
        let dice = |g: u32, c: u32| 2.0 * (c as usize * step) as f32 / (l.len() as f32 + vi.df[g as usize] as f32);
        let Some(top) = co.iter().map(|(&g, &c)| dice(g, c)).max_by(f32::total_cmp) else { continue };
        // The longest wording about as good as the best one.
        let best = co
            .iter()
            .map(|(&g, &c)| (vi.names[g as usize].as_str(), dice(g, c)))
            .filter(|(g, d)| *d >= top * 0.93 && words(g) <= 3 * words(s) + 1)
            .max_by(|a, b| words(a.0).cmp(&words(b.0)).then(a.1.total_cmp(&b.1)).then(b.0.cmp(a.0)));
        // Seen a few times or a single word: chance alone lines words up.
        let need = if l.len() < 5 { 0.85 } else { 0.7 } + if words(s) == 1 { 0.08 } else { 0.0 };
        if let Some((g, d)) = best.filter(|(g, d)| *g != s && *d >= need && (words(s) > 1 || l.len() >= 4)) {
            found.push((d.min(1.0), row(s, g, l.len())));
        }
    }
    // One wording belongs to one term, the one it goes with best: the others
    // merely stand in the same sentences.
    // Of two that go as well ("atrial", "atrial fibrillation") the fuller one.
    let fit = |x: &(f32, Row)| x.0 * (0.9 + 0.1 * words(&x.1.sources[0]).min(4) as f32);
    found.sort_by(|a, b| fit(b).total_cmp(&fit(a)).then(b.1.seen.cmp(&a.1.seen)).then(a.1.sources.cmp(&b.1.sources)));
    let mut owner: HashMap<String, String> = HashMap::new();
    found.retain(|(_, r)| {
        let s = &r.sources[0];
        let o = owner.entry(r.vi.clone()).or_insert_with(|| s.clone());
        o == s || o.trim_end_matches('s') == s.trim_end_matches('s')
    });
    // A piece of a longer term ("intensive care" of "intensive care unit").
    let longer: Vec<(String, usize)> = found.iter().map(|(_, r)| (format!(" {} ", r.sources[0]), r.seen)).collect();
    found.retain(|(_, r)| {
        let me = format!(" {} ", r.sources[0]);
        !longer.iter().any(|(l, n)| l.len() > me.len() && l.contains(&me) && *n * 10 >= r.seen * 7)
    });
    found.sort_by(|a, b| {
        let w = |x: &(f32, Row)| x.0 * (1.0 + (x.1.seen as f32).ln()) * if words(&x.1.sources[0]) > 1 { 1.5 } else { 1.0 };
        w(b).total_cmp(&w(a)).then(a.1.sources.cmp(&b.1.sources))
    });
    // The same term found two ways; "aneurysm" and "aneurysms".
    let mut taken: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Row> = Vec::new();
    for (_, r) in found {
        let s = r.sources[0].clone();
        let one = s.strip_suffix('s').unwrap_or(&s).to_string();
        match taken.get(&one) {
            Some(&i) => {
                if out[i].vi == r.vi && !out[i].sources.contains(&s) {
                    out[i].sources.push(s);
                }
            }
            None => {
                taken.insert(one, out.len());
                out.push(r);
            }
        }
    }
    out.truncate(PER_BOOK);
    let near = Neighbours::new(&pairs);
    out.retain_mut(|r| {
        let Some(v) = near.complete(&r.vi, &vi_ok) else { return false };
        r.ai = vec![v.clone()];
        r.vi = v;
        true
    });
    out.retain(|r| words(&r.vi) <= 2 * words(&r.sources[0]) + 2 && low(&r.vi) != r.sources[0]);
    out
}

/// What stands right before and after each wording, to tell a whole term from
/// a cut one: "mô hình dự" is always followed by "đoán" or "báo".
struct Neighbours {
    runs: Vec<Vec<String>>,
    /// Word → where it stands (run, place).
    at: HashMap<String, Vec<(u32, u32)>>,
}

impl Neighbours {
    fn new(pairs: &[(String, String)]) -> Self {
        let mut n = Neighbours { runs: Vec::new(), at: HashMap::new() };
        for (_, v) in pairs {
            for r in runs(&v.to_lowercase()) {
                for (i, w) in r.iter().enumerate() {
                    n.at.entry(w.to_string()).or_default().push((n.runs.len() as u32, i as u32));
                }
                n.runs.push(r.into_iter().map(String::from).collect());
            }
        }
        n
    }

    fn complete(&self, g: &str, ok: &dyn Fn(&[&str]) -> bool) -> Option<String> {
        let mut g: Vec<String> = g.split(' ').map(String::from).collect();
        for _ in 0..3 {
            let (mut before, mut after): (HashMap<&str, usize>, HashMap<&str, usize>) = Default::default();
            let mut n = 0;
            for &(r, i) in self.at.get(&g[0]).into_iter().flatten() {
                let (r, i) = (&self.runs[r as usize], i as usize);
                if r[i..].starts_with(&g) {
                    n += 1;
                    *before.entry(if i > 0 { &r[i - 1] } else { "" }).or_default() += 1;
                    *after.entry(r.get(i + g.len()).map_or("", String::as_str)).or_default() += 1;
                }
            }
            // Nearly always the same one or two words there: they belong to it.
            // Two about as often ("tỉ" số / lệ): cut, and no telling how.
            let glued = |m: &HashMap<&str, usize>| {
                let mut v: Vec<(&str, usize)> = m.iter().map(|(w, n)| (*w, *n)).collect();
                v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                let two: usize = v.iter().take(2).filter(|(w, _)| !w.is_empty()).map(|x| x.1).sum();
                (n >= 3 && two * 10 >= n * 9).then(|| (v[0].0.to_string(), v[0].1 * 2 > n && !v[0].0.is_empty()))
            };
            let mut longer = g.clone();
            for (w, front) in [(glued(&before), true), (glued(&after), false)] {
                match w {
                    Some((w, true)) => longer.insert(if front { 0 } else { longer.len() }, w),
                    Some((_, false)) => return None,
                    None => {}
                }
            }
            if longer.len() == g.len() || !ok(&longer.iter().map(String::as_str).collect::<Vec<_>>()) {
                break;
            }
            g = longer;
        }
        Some(g.join(" "))
    }
}

fn row(s: &str, v: &str, seen: usize) -> Row {
    Row { vi: v.into(), sources: vec![s.into()], ai: vec![v.into()], seen, ..Default::default() }
}

/// "long form (LF)" pairs whose first letters agree.
fn spelled_out(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (at, _) in s.match_indices('(') {
        let abbr: String = s[at + 1..].chars().take_while(|c| c.is_alphanumeric() || *c == '-').collect();
        let caps: Vec<char> = abbr.chars().filter(|c| c.is_uppercase()).map(lower_char).collect();
        if caps.len() < 2 || caps.len() > 6 {
            continue;
        }
        let Some(run) = runs(&s[..at]).pop() else { continue };
        if !s[..at].trim_end().ends_with(|c: char| c.is_alphanumeric()) {
            continue;
        }
        let first = |w: &str| w.chars().next().map(lower_char);
        // As many words as letters, or one or two more ("of", "and").
        let hit = (caps.len()..=caps.len() + 2).filter(|n| *n <= run.len()).find_map(|n| {
            let w = &run[run.len() - n..];
            let mut c = caps.iter().peekable();
            for x in w {
                if first(x) == c.peek().map(|c| **c) {
                    c.next();
                }
            }
            (c.next().is_none() && first(w[0]) == Some(caps[0])).then(|| w.join(" "))
        });
        if let Some(h) = hit {
            out.push((h, abbr));
        }
    }
    out
}

pub fn path_in(genre: &str, lang: &str) -> PathBuf {
    crate::theloai::glossary_dir(genre).join(file_name(lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn terms_are_mined_edited_and_applied() {
        let pairs = vec![
            p("Patients in the intensive care unit (ICU) were screened.", "Bệnh nhân tại đơn vị hồi sức tích cực (ICU) được sàng lọc."),
            p("Postoperative delirium is frequent.", "Sảng sau mổ thường gặp."),
            p("We predicted postoperative delirium early.", "Chúng tôi dự đoán sảng sau mổ từ sớm."),
            p("Risk of postoperative delirium after surgery", "Nguy cơ sảng sau mổ sau phẫu thuật"),
            p("Age raised postoperative delirium.", "Tuổi làm tăng sảng sau mổ."),
            p("The cohort was small.", "Đoàn hệ này nhỏ."),
        ];
        let rows = mine(&pairs);
        let get = |s: &str| rows.iter().find(|r| r.sources[0] == s).map(|r| r.vi.as_str());
        assert_eq!(get("intensive care unit"), Some("đơn vị hồi sức tích cực"), "{rows:?}");
        assert_eq!(get("postoperative delirium"), Some("sảng sau mổ"), "{rows:?}");

        let dir = std::env::temp_dir().join(format!("pdf2pdf-bangtu-{}", std::process::id()));
        let file = dir.join("bang-tu.tsv");
        let n = learn(&file, "vi", rows).unwrap().1;
        let mut t = load(&file).unwrap();
        assert_eq!(t.len(), n);
        assert!(Rules::new(&t).is_empty(), "nothing edited: nothing changes");
        let i = t.iter().position(|r| r.sources[0] == "postoperative delirium").unwrap();
        t[i].vi = "sảng sau phẫu thuật".into();
        save(&file, "vi", &t).unwrap();
        // The next book keeps the edit and does not take the new wording for another.
        learn(&file, "vi", vec![row("postoperative delirium", "mê sảng hậu phẫu", 9), row("postoperative delirium", "sảng sau phẫu thuật", 2)]).unwrap();
        let t = load(&file).unwrap();
        assert_eq!((t[i].vi.as_str(), t[i].ai.join("|").as_str(), t[i].seen), ("sảng sau phẫu thuật", "sảng sau mổ|mê sảng hậu phẫu", 9));
        assert_eq!(as_glossary(&t).entries.len(), 1);
        let r = Rules::new(&t);
        assert_eq!(r.apply(&pairs[1].0, "Sảng sau\nmổ thường gặp, SẢNG SAU MỔ, sảng sau mổng."), Some(("Sảng sau phẫu thuật thường gặp, SẢNG SAU PHẪU THUẬT, sảng sau mổng.".into(), 2)));
        assert_eq!(r.apply("Delirium only", "Sảng sau mổ"), None, "the source term must be there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wording_already_right_stays() {
        let rows = vec![Row { vi: "phình mạch".into(), sources: vec!["aneurysm".into()], ai: vec!["phình".into()], ..Default::default() }];
        let r = Rules::new(&rows);
        assert_eq!(r.apply("Aneurysms", "Phình mạch và phình to"), Some(("Phình mạch và phình mạch to".into(), 1)));
        assert_eq!(r.apply("aneurysm", "phình mạch"), None);
    }

    #[test]
    fn excel_text_is_read() {
        let s = "vi\tnguồn\tghi chú\tchuyên khoa\tAI đã dịch\tsố đoạn\r\n\"sảng, cấp\"\tdelirium\tx\t\tsảng\t3\r\n";
        let mut b = vec![0xff, 0xfe];
        b.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        let f = std::env::temp_dir().join(format!("pdf2pdf-bangtu-{}.tsv", std::process::id()));
        std::fs::write(&f, b).unwrap();
        let t = load(&f).unwrap();
        let _ = std::fs::remove_file(&f);
        assert_eq!((t.len(), t[0].vi.as_str(), t[0].active()), (1, "sảng, cấp", true));
    }
}
