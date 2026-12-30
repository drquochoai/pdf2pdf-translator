//! What the vision model returns for one page, and the prompts that ask for it.
//!
//! One call per page: the model reads the page image and returns every text block
//! with its box and the *finished target-language text*, written as a professional
//! medical textbook author would write it. Asking for the final text directly
//! (instead of an English transcription first) halves the number of requests and
//! avoids the RECITATION block Gemini can raise when echoing published text.
//!
//! Length control: the model reports the character count of each original block
//! (`src_chars`) and must keep its text within ±N % of it, so the text fits the
//! original box. Blocks that still overflow get a cheap text-only "shorten" call.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Bump when the prompt or schema changes: old cache entries are then ignored.
pub const PROMPT_VERSION: &str = "p6";

/// Older prompt versions whose cached pages are still reused (default house style).
pub const OLD_PROMPT_VERSIONS: &[&str] = &["p5"];

/// House style for Vietnamese: the same rules go to every model, so pages done by
/// different models read like one book. Users can edit it (tab "Cách viết").
pub const DEFAULT_STYLE_VI: &str = "\
1. Giọng sách giáo khoa y khoa Việt Nam: trang trọng, khách quan, mạch lạc. Viết như người Việt viết sách, không bám cấu trúc câu tiếng Anh: câu dài thì tách, mỗi câu một ý; ưu tiên câu chủ động; hạn chế \"được… bởi…\", \"được thực hiện\", \"nó\", \"một\", \"các\" khi không cần.
2. Gọi \"người bệnh\" (không dùng \"bệnh nhân\"); \"phẫu thuật viên\", \"bác sĩ\". Ca lâm sàng: \"Người bệnh nam, 45 tuổi, vào viện vì…\".
3. Thuật ngữ chuẩn của giáo trình các trường y Việt Nam và văn bản Bộ Y tế. Giữ nguyên viết tắt quốc tế (CT, MRI, ECG, ICU, EVAR…), tên thuốc INN, tên riêng, tên thương mại, tên người trong thuật ngữ (thủ thuật Hartmann, dấu hiệu Murphy). Viết tắt xuất hiện lần đầu trên trang: tên tiếng Việt rồi viết tắt trong ngoặc, ví dụ \"đơn vị hồi sức tích cực (ICU)\".
4. Mức độ chắc chắn dịch đúng sắc thái: must → phải; should / is recommended → nên / được khuyến cáo; may / can → có thể; suggest → gợi ý; is associated with → liên quan đến (không phải \"gây ra\").
5. Thống kê: có ý nghĩa thống kê, khoảng tin cậy 95% (KTC 95%), tỉ số nguy cơ (HR), tỉ số chênh (OR), nghiên cứu hồi cứu / tiến cứu, thử nghiệm ngẫu nhiên có đối chứng (RCT), phân tích gộp.
6. Số, đơn vị, liều, khoảng giá trị, dấu ≥ ≤ ±, chỉ số trên/dưới (10⁵, CO₂): giữ đúng như bản gốc, kể cả dấu thập phân.
7. Tiêu đề: viết hoa chữ cái đầu như câu thường; bản gốc in hoa toàn bộ thì in hoa toàn bộ. Figure/Table/Chapter/Box/Section → Hình/Bảng/Chương/Khung/Mục, giữ số. \"et al.\" giữ nguyên.
8. Danh sách giữ cấu trúc song song (cùng dạng từ đầu mỗi ý). Một khái niệm dịch một cách thống nhất cả cuốn; không thêm lời người dịch, không giải thích thêm.";

/// Defaults of earlier versions: a style left at one of them follows the new default.
pub const OLD_DEFAULT_STYLES_VI: &[&str] = &["1. Giọng sách giáo khoa y khoa Việt Nam: trang trọng, khách quan, câu rõ chủ ngữ – vị ngữ, ưu tiên câu chủ động; tránh lối dịch bị động \"được… bởi…\" và đại từ \"nó\" khi không cần.\n2. Gọi \"người bệnh\" (không dùng \"bệnh nhân\"); \"phẫu thuật viên\", \"bác sĩ\".\n3. Thuật ngữ chuẩn của giáo trình các trường y Việt Nam. Giữ nguyên viết tắt quốc tế (CT, MRI, ECG, EVAR, TEVAR, PTFE…), tên thuốc INN, tên riêng, tên thương mại. Viết tắt xuất hiện lần đầu trên trang: tên tiếng Việt rồi viết tắt trong ngoặc, ví dụ \"sửa chữa động mạch chủ ngực qua nội mạch (TEVAR)\".\n4. Tiêu đề: viết hoa chữ cái đầu như câu thường; bản gốc in hoa toàn bộ thì in hoa toàn bộ.\n5. Figure/Table/Chapter/Box/Section → Hình/Bảng/Chương/Khung/Mục, giữ nguyên số. \"et al.\" giữ nguyên.\n6. Số, đơn vị, liều, khoảng giá trị: giữ đúng như bản gốc, kể cả dấu thập phân.\n7. Một khái niệm dịch một cách thống nhất; không thêm lời người dịch, không giải thích thêm."];

/// Short examples anchoring tone and length (few-shot works across models).
pub const EXAMPLES_VI: &str = "\
Examples of the expected style (source → text):
- \"BASIC VASCULAR TECHNIQUES\" → \"KỸ THUẬT MẠCH MÁU CƠ BẢN\"
- \"Selection of a graft type is an integral part of any vascular reconstruction.\" → \"Lựa chọn loại mảnh ghép là phần thiết yếu của mọi phẫu thuật tái tạo mạch máu.\"
- \"Patients with uncomplicated type B dissection are managed medically (Table 61.2).\" → \"Người bệnh bóc tách động mạch chủ type B không biến chứng được điều trị nội khoa (Bảng 61.2).\"
- \"A 67-year-old man presented with sudden chest pain radiating to the back.\" → \"Người bệnh nam, 67 tuổi, vào viện vì đau ngực đột ngột lan ra sau lưng.\"
- \"A left colectomy was performed and an end colostomy was created.\" → \"Tiến hành cắt đại tràng trái và làm hậu môn nhân tạo tận.\"
- \"Early surgery may be considered in selected patients.\" → \"Có thể cân nhắc phẫu thuật sớm ở người bệnh được chọn lọc.\"
- \"Figure 3.1 Stanford classification of aortic dissection.\" → \"Hình 3.1 Phân loại Stanford của bóc tách động mạch chủ.\"
";

/// The house style used when the user has not written one.
pub fn default_style(lang: &str) -> &'static str {
    if lang == "vi" {
        DEFAULT_STYLE_VI
    } else {
        ""
    }
}

/// A technical term kept in the original language for learners: hovering the
/// translated phrase shows the original.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Term {
    /// The phrase exactly as it appears in the translated `text`.
    pub vi: String,
    /// The original term as printed on the source page (any language).
    #[serde(alias = "en")]
    pub src: String,
    /// The model is confident `vi` is the standard term.
    #[serde(default = "yes")]
    pub sure: bool,
    /// Set when the glossary forced this rendering.
    #[serde(default)]
    pub from_glossary: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    /// [ymin, xmin, ymax, xmax], normalised 0–1000, top-left origin.
    pub bbox: [f32; 4],
    pub kind: String,
    pub text: String,
    pub bold: bool,
    pub align: String,
    pub lines: u32,
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    /// Characters in the original block, as counted by the model (0 = unknown).
    #[serde(default)]
    pub src_chars: u32,
    #[serde(default)]
    pub terms: Vec<Term>,
    /// True type size of the original text in points, from the PDF text layer
    /// (0 = unknown, e.g. scanned page).
    #[serde(default)]
    pub src_size: f32,
    /// On a page with a text layer, no original line belongs to this block: the
    /// model's box points at nothing. It is not drawn (it would land on other text).
    #[serde(default)]
    pub skip: bool,
    /// Free space to the right of the box (0–1000 of the page width, like bbox):
    /// a short line (table of contents, names) may widen to it instead of wrapping.
    #[serde(default)]
    pub room_x1: f32,
    /// odt-agent: typeface of the original block (Some(true) = sans-serif);
    /// None = the document's family.
    #[serde(default)]
    pub sans: Option<bool>,
    /// odt-agent: list item: distance (points) from its bullet to its text, whose
    /// lines all start there (0 = no hanging indent), and the bullet's colour.
    #[serde(default)]
    pub hang: f32,
    #[serde(default)]
    pub bullet_fg: Option<[u8; 3]>,
    /// Reading direction (0, 90 = up the page, 270 = down the page): the box is
    /// on the page, the text runs along the direction.
    #[serde(default)]
    pub rot: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageResult {
    pub width_pt: f32,
    pub height_pt: f32,
    pub blocks: Vec<Block>,
    /// Model that produced this page.
    #[serde(default)]
    pub model: String,
    /// Blocks shortened by the follow-up call.
    #[serde(default)]
    pub shortened: u32,
    /// Share of the page's original text this translation replaces, measured
    /// when it was made (-1 = made before 1.1.1, not measured).
    #[serde(default = "unmeasured")]
    pub coverage: f32,
    /// Boxes measured from the PDF's own text (exact), not guessed by a model
    /// from the image: they are kept as they are.
    #[serde(default)]
    pub from_text: bool,
    /// Pictures on the page ([x0, y0, x1, y1] points): text must not move onto them.
    #[serde(default)]
    pub obstacles: Vec<[f32; 4]>,
}

fn unmeasured() -> f32 {
    -1.0
}

/// Settings that change what the model is asked for (part of the cache key).
#[derive(Debug, Clone)]
pub struct PromptOptions {
    pub lang: String,
    /// Allowed deviation of translated length from the original, in percent.
    pub length_tolerance_pct: u32,
    /// Ask for original-language terms to show on hover.
    pub term_notes: bool,
    /// House style rules; empty = the default for the language.
    pub style: String,
}

impl Default for PromptOptions {
    fn default() -> Self {
        Self {
            lang: "vi".into(),
            length_tolerance_pct: 5,
            term_notes: true,
            style: String::new(),
        }
    }
}

impl PromptOptions {
    /// The style rules really used (user's, or the default for the language).
    pub fn effective_style(&self) -> &str {
        let s = self.style.trim();
        if s.is_empty() {
            default_style(&self.lang)
        } else {
            s
        }
    }
    /// True when the user's style is the built-in one.
    pub fn default_style_used(&self) -> bool {
        self.style.trim().is_empty() || self.style.trim() == default_style(&self.lang).trim()
    }
    /// Identifies what decides the wording of a page: language, house style, notes.
    pub fn content_fingerprint(&self) -> String {
        let style = if self.default_style_used() {
            "d".to_string()
        } else {
            blake3::hash(self.style.trim().as_bytes()).to_hex()[..10].to_string()
        };
        format!("{}|s{}|n{}", self.lang, style, self.term_notes as u8)
    }
    pub fn fingerprint(&self) -> String {
        if !self.default_style_used() {
            return format!(
                "{}|t{}|n{}|s{}",
                self.lang,
                self.length_tolerance_pct,
                self.term_notes as u8,
                &blake3::hash(self.style.trim().as_bytes()).to_hex()[..10]
            );
        }
        format!(
            "{}|t{}|n{}",
            self.lang, self.length_tolerance_pct, self.term_notes as u8
        )
    }
}

pub const KINDS: &[&str] = &[
    "heading",
    "paragraph",
    "list_item",
    "caption",
    "table_cell",
    "header_footer",
    "footnote",
    "figure_text",
    "other",
];

/// Schema when several pages go in one request: `{"pages": [{"page": n, "blocks": [...]}]}`.
pub fn batch_schema() -> Value {
    let blocks = response_schema()["properties"]["blocks"].clone();
    json!({
        "type": "OBJECT",
        "properties": {
            "pages": {
                "type": "ARRAY",
                "items": {
                    "type": "OBJECT",
                    "properties": { "page": { "type": "INTEGER" }, "blocks": blocks },
                    "required": ["page", "blocks"],
                    "propertyOrdering": ["page", "blocks"]
                }
            }
        },
        "required": ["pages"]
    })
}

/// Instructions for a request that carries several pages: the same rules, page by page.
pub fn batch_system_prompt(opts: &PromptOptions) -> String {
    format!(
        "{}\nSEVERAL PAGES in this request: each page image follows its label \"Page N.\" and its own \
REQUIRED TERMINOLOGY / BOOK TERMS. Treat every page exactly as if it came alone (box_2d relative to \
THAT page's image). Return {{\"pages\": [{{\"page\": N, \"blocks\": [...]}}, ...]}} with one entry per \
page, in the order given, never merging pages.\n",
        system_prompt(opts)
    )
}

pub fn response_schema() -> Value {
    json!({
        "type": "OBJECT",
        "properties": {
            "blocks": {
                "type": "ARRAY",
                "items": {
                    "type": "OBJECT",
                    "properties": {
                        "box_2d": { "type": "ARRAY", "items": { "type": "INTEGER" } },
                        "kind": { "type": "STRING", "enum": KINDS },
                        "lines": { "type": "INTEGER" },
                        "src_chars": { "type": "INTEGER" },
                        "bold": { "type": "BOOLEAN" },
                        "align": { "type": "STRING", "enum": ["left", "center", "right", "justify"] },
                        "text": { "type": "STRING" },
                        "terms": {
                            "type": "ARRAY",
                            "items": {
                                "type": "OBJECT",
                                "properties": {
                                    "vi": { "type": "STRING" },
                                    "src": { "type": "STRING" },
                                    "sure": { "type": "BOOLEAN" }
                                },
                                "required": ["vi", "src", "sure"]
                            }
                        }
                    },
                    "required": ["box_2d", "kind", "lines", "src_chars", "text"],
                    "propertyOrdering": ["box_2d", "kind", "lines", "src_chars", "bold", "align", "text", "terms"]
                }
            }
        },
        "required": ["blocks"]
    })
}

pub fn language_name(code: &str) -> &str {
    match code {
        "vi" => "Vietnamese (tiếng Việt)",
        "en" => "English",
        "fr" => "French",
        "zh" => "Simplified Chinese",
        "ja" => "Japanese",
        "ko" => "Korean",
        "es" => "Spanish",
        "de" => "German",
        "th" => "Thai",
        "id" => "Indonesian",
        other => other,
    }
}

/// The system prompt is identical for every page of a job (no glossary inside), so
/// Gemini's implicit prompt caching can reuse it across requests.
pub fn system_prompt(opts: &PromptOptions) -> String {
    let target = language_name(&opts.lang);
    let tol = opts.length_tolerance_pct;
    let mut s = format!(
        "You are a senior medical author and editor who writes textbooks in {target}. You receive the \
image of ONE page of a medical textbook; its language may be English or any other language (Thai, Malay, \
French, Chinese…). Your job is to produce the {target} edition of this page: the text a professional \
medical publisher would print, not a literal translation.

Return JSON: {{\"blocks\": [...]}} in natural reading order (finish the left column before the right column).
Each block is ONE paragraph, heading, list item, figure caption, table cell, running header/footer line, footnote, \
or label inside a figure. Never merge two columns or two paragraphs into one block.

For each block:
- box_2d: [ymin, xmin, ymax, xmax] tightly around the ORIGINAL text ink, integers normalised to 0-1000 \
of the page height/width, origin top-left.
- lines: the number of text lines the block has in the original image.
- src_chars: the number of characters (letters, digits, spaces, punctuation) of the ORIGINAL text of the block.
- kind: heading | paragraph | list_item | caption | table_cell | header_footer | footnote | figure_text | other.
- bold: true if the original is bold. align: the original alignment (body text in books is usually justify).
- text: the {target} text. Keep list bullets/numbers at the start. Use \\n only where the original has a forced \
line break (e.g. inside a heading); otherwise one flowing paragraph.

Writing standard (most important):
- Write as an experienced {target} medical textbook author: precise, formal academic register, natural sentence \
order of {target}, standard medical terminology used in {target} universities and clinical guidelines. \
Restructure sentences freely so they read as if originally written in {target}; never word-by-word.
- Keep the full medical meaning: every finding, number, condition, recommendation, caveat and level of certainty.
- LENGTH: the text MUST fit the original box. Its length must be within ±{tol}% of src_chars. Achieve this by \
concise, idiomatic textbook phrasing and standard abbreviations, never by dropping medical content.
- Keep EXACTLY: numbers, units, doses, lab values, p-values, drug names (INN), gene names, abbreviations, \
citation markers like [12] or superscript numbers, figure/table references, formulas, URLs.
- Bibliography/reference list entries and author names: copy unchanged, do not translate.
- Page numbers and pure symbols: copy unchanged.
- Do not add explanations or content that is not on the page. Do not skip text.
- Ignore pictures themselves; only text. If the page has no text, return {{\"blocks\": []}}.
"
    );
    if opts.term_notes {
        s.push_str(&format!(
            "
Terms (the book is also used to learn medical vocabulary and to build a terminology dictionary):
- terms: list EVERY specialised medical term of the block (not common words): each item has \
`vi` = the phrase EXACTLY as it appears in your text (same spelling and case, a contiguous substring), \
`src` = the original term exactly as printed on the page, and `sure` = true only if `vi` is the established \
standard term in {target} medical literature (false if you coined it or are unsure). \
Do NOT put the original term in brackets inside the text; the reader sees it on hover.
"
        ));
    } else if opts.lang == "vi" {
        s.push_str(
            "- For rare specialised terms, add the original term in brackets at its first occurrence on the page.\n",
        );
    }
    s.push_str(
        "- When REQUIRED TERMINOLOGY is given with the page, use exactly those target terms.\n",
    );
    let style = opts.effective_style();
    if !style.is_empty() {
        s.push_str(&format!(
            "\nHOUSE STYLE of this book (every page follows it, whichever writer you are; it overrides \
your own habits but never the medical meaning or the length rule):\n{style}\n"
        ));
    }
    if opts.lang == "vi" && opts.default_style_used() {
        s.push('\n');
        s.push_str(EXAMPLES_VI);
    }
    s
}

/// Per-page message: page number plus only the glossary entries found on it.
pub fn user_prompt(page_no: usize, glossary_block: &str) -> String {
    if glossary_block.is_empty() {
        format!("Page {page_no}. Return the JSON for this page.")
    } else {
        format!("Page {page_no}.\n{glossary_block}\nReturn the JSON for this page.")
    }
}

/// The blocks array, wherever a model put it (`blocks`, `result.blocks`,
/// `page.blocks`, the first `pages[]` entry, or any array of objects).
fn blocks_of(v: &Value) -> Option<&Vec<Value>> {
    for k in ["blocks", "Blocks", "items", "paragraphs", "elements"] {
        if let Some(a) = v[k].as_array() {
            return Some(a);
        }
    }
    for k in ["result", "page", "data", "output"] {
        if let Some(a) = blocks_of(&v[k]) {
            return Some(a);
        }
    }
    if let Some(a) = v["pages"][0]
        .as_object()
        .and_then(|_| v["pages"][0]["blocks"].as_array())
    {
        return Some(a);
    }
    v.as_object()?
        .values()
        .filter_map(|x| x.as_array())
        .find(|a| a.first().is_some_and(|f| f.is_object()))
}

fn num(x: &Value) -> f32 {
    x.as_f64()
        .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(-1.0) as f32
}

/// Turn the raw model JSON into blocks; drops malformed boxes. Accepts the
/// usual slips of small models: `bbox`/`box` for `box_2d`, numbers as strings,
/// a box in 0–1 instead of 0–1000, `translation` for `text`.
pub fn parse_blocks(v: &Value) -> Vec<Block> {
    let mut out = Vec::new();
    let Some(arr) = blocks_of(v) else {
        return out;
    };
    for b in arr {
        let bx = ["box_2d", "bbox", "box", "box2d", "bounding_box"]
            .iter()
            .find_map(|k| b[*k].as_array());
        let Some(bx) = bx else {
            continue;
        };
        if bx.len() != 4 {
            continue;
        }
        let mut n: Vec<f32> = bx.iter().map(num).collect();
        if n.iter().all(|x| (0.0..=1.0).contains(x)) && n.iter().any(|x| *x > 0.0) {
            for x in n.iter_mut() {
                *x *= 1000.0;
            }
        }
        let (y0, x0, y1, x1) = (n[0], n[1], n[2], n[3]);
        if !(0.0..=1000.0).contains(&y0)
            || !(0.0..=1000.0).contains(&x0)
            || y1 <= y0
            || x1 <= x0
            || y1 > 1000.5
            || x1 > 1000.5
        {
            continue;
        }
        let text = ["text", "translation", "translated_text", "vi", "content"]
            .iter()
            .find_map(|k| b[*k].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let terms = b["terms"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let vi = t["vi"].as_str()?.trim().to_string();
                        let src = t["src"].as_str().or(t["en"].as_str())?.trim().to_string();
                        (!vi.is_empty() && !src.is_empty() && !vi.eq_ignore_ascii_case(&src))
                            .then_some(Term {
                                vi,
                                src,
                                sure: t["sure"].as_bool().unwrap_or(true),
                                from_glossary: false,
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Block {
            bbox: [y0, x0, y1.min(1000.0), x1.min(1000.0)],
            kind: b["kind"].as_str().unwrap_or("paragraph").to_string(),
            text,
            bold: b["bold"].as_bool().unwrap_or(false),
            align: b["align"].as_str().unwrap_or("left").to_string(),
            lines: (num(&b["lines"]).max(1.0) as u32).clamp(1, 200),
            bg: [255, 255, 255],
            fg: [0, 0, 0],
            src_chars: num(&b["src_chars"]).clamp(0.0, 100_000.0) as u32,
            terms,
            src_size: 0.0,
            skip: false,
            room_x1: 0.0,
            sans: None,
            hang: 0.0,
            bullet_fg: None,
            rot: 0,
        });
    }
    out
}

// ---------- text pages: boxes from the PDF, only the words go to the model ----------

/// One passage of a page whose box the software measured itself.
pub struct TextItem<'a> {
    pub id: usize,
    pub kind: &'a str,
    pub text: &'a str,
    /// Continues the sentence of the previous item (next column or page part).
    pub cont: bool,
}

pub fn text_schema(term_notes: bool) -> Value {
    let mut props = json!({ "id": { "type": "INTEGER" }, "text": { "type": "STRING" } });
    let mut order = vec!["id", "text"];
    if term_notes {
        props["terms"] =
            response_schema()["properties"]["blocks"]["items"]["properties"]["terms"].clone();
        order.push("terms");
    }
    json!({
        "type": "OBJECT",
        "properties": {
            "items": {
                "type": "ARRAY",
                "items": {
                    "type": "OBJECT",
                    "properties": props,
                    "required": ["id", "text"],
                    "propertyOrdering": order
                }
            }
        },
        "required": ["items"]
    })
}

/// Instructions when the page's passages come as text (no image): same writing
/// standard, house style and terms as for an image, but nothing to locate.
pub fn text_system_prompt(opts: &PromptOptions) -> String {
    let target = language_name(&opts.lang);
    let tol = opts.length_tolerance_pct;
    let mut s = format!(
        "You are a senior medical author and editor who writes textbooks in {target}. You receive the passages \
of ONE page of a medical textbook, already cut out of the page in reading order: ITEMS, each with an id, its kind \
(heading, paragraph, list_item, caption, footnote, header_footer, figure_text…), its length in characters and its \
text. Their place on the page is fixed; your text will be printed in the same space.

Return JSON: {{\"items\": [{{\"id\": <same id>, \"text\": \"<{target} text>\"}}, ...]}} with EVERY id, once, in the same order.

Rules:
- One item in, one item out. Never merge items, never split one, never move text between items. An item marked \
\"cont\": true continues the sentence of the previous item (the text runs on in the next column): translate the \
two so that each keeps its own part of the sentence.
- Write as an experienced {target} medical textbook author: precise, formal academic register, natural sentence \
order of {target}, standard medical terminology used in {target} universities and clinical guidelines; never word-by-word.
- Keep the full medical meaning: every finding, number, condition, recommendation, caveat and level of certainty.
- LENGTH: the text must fit the same space: within ±{tol}% of the item's chars, by concise idiomatic phrasing and \
standard abbreviations, never by dropping medical content.
- Keep EXACTLY: numbers, units, doses, lab values, p-values, drug names (INN), gene names, abbreviations, citation \
markers (superscript numbers glued to a word, [12]), figure/table references, formulas, URLs.
- Bibliography/reference entries, author names, page numbers and pure symbols: return the text unchanged.
- Keep list numbers/bullets at the start. No \\n unless the item has a forced line break. No notes, no explanations.
"
    );
    if opts.term_notes {
        s.push_str(&format!(
            "- terms: for each item, list EVERY specialised medical term you translated: `vi` = the phrase EXACTLY as \
it appears in your text, `src` = the original term exactly as in the item, `sure` = true only if `vi` is the \
established standard term in {target} medical literature. Do NOT put the original term in brackets in the text.
"
        ));
    }
    s.push_str(
        "- When REQUIRED TERMINOLOGY is given with the page, use exactly those target terms.\n",
    );
    let style = opts.effective_style();
    if !style.is_empty() {
        s.push_str(&format!(
            "\nHOUSE STYLE of this book (every page follows it; it overrides your own habits but never the medical \
meaning or the length rule):\n{style}\n"
        ));
    }
    if opts.lang == "vi" && opts.default_style_used() {
        s.push('\n');
        s.push_str(EXAMPLES_VI);
    }
    s
}

pub fn text_user_prompt(page_no: usize, glossary_block: &str, items: &[TextItem]) -> String {
    let arr: Vec<Value> = items
        .iter()
        .map(|i| {
            let mut v = json!({ "id": i.id, "kind": i.kind, "chars": i.text.chars().count(), "text": i.text });
            if i.cont {
                v["cont"] = json!(true);
            }
            v
        })
        .collect();
    let mut s = format!("Page {page_no}.\n");
    if !glossary_block.is_empty() {
        s.push_str(glossary_block);
        s.push('\n');
    }
    s.push_str("ITEMS:\n");
    s.push_str(&serde_json::to_string(&arr).unwrap_or_default());
    s.push_str("\nReturn the JSON with every id.");
    s
}

/// A translated item: (id, text, terms). Accepts `items`/`blocks`/any array of
/// objects with an id, or an object keyed by id.
pub fn parse_items(v: &Value) -> Vec<(usize, String, Vec<Term>)> {
    let mut out = Vec::new();
    let terms_of = |t: &Value| -> Vec<Term> {
        t["terms"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let vi = t["vi"].as_str()?.trim().to_string();
                        let src = t["src"].as_str().or(t["en"].as_str())?.trim().to_string();
                        (!vi.is_empty() && !src.is_empty() && !vi.eq_ignore_ascii_case(&src))
                            .then_some(Term {
                                vi,
                                src,
                                sure: t["sure"].as_bool().unwrap_or(true),
                                from_glossary: false,
                            })
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    if let Some(arr) = blocks_of(v) {
        for it in arr {
            let id = num(&it["id"]);
            let text = ["text", "translation", "translated_text", "vi", "content"]
                .iter()
                .find_map(|k| it[*k].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if id >= 1.0 && !text.is_empty() {
                out.push((id as usize, text, terms_of(it)));
            }
        }
    } else if let Some(obj) = v.as_object() {
        for (k, it) in obj {
            if let (Ok(id), Some(t)) = (
                k.trim().parse::<usize>(),
                it.as_str().or(it["text"].as_str()),
            ) {
                if !t.trim().is_empty() {
                    out.push((id, t.trim().to_string(), terms_of(it)));
                }
            }
        }
    }
    out
}

// ---------- shorten pass ----------

pub fn shorten_schema() -> Value {
    json!({
        "type": "OBJECT",
        "properties": {
            "items": {
                "type": "ARRAY",
                "items": {
                    "type": "OBJECT",
                    "properties": { "id": { "type": "INTEGER" }, "text": { "type": "STRING" } },
                    "required": ["id", "text"]
                }
            }
        },
        "required": ["items"]
    })
}

pub fn shorten_system(lang: &str) -> String {
    let target = language_name(lang);
    format!(
        "You are a senior medical textbook editor writing in {target}. Each item is a printed passage that is too \
long for its space on the page. Rewrite it in professional {target} textbook style so it has AT MOST max_chars \
characters. Keep the full medical meaning, every number, unit, dose, drug name, abbreviation and citation marker. \
Keep every phrase listed in keep_phrases exactly as written. Prefer tighter wording and standard abbreviations; \
never drop a medical fact. Return JSON {{\"items\": [{{\"id\", \"text\"}}]}} with the same ids."
    )
}

pub struct ShortenItem<'a> {
    pub id: usize,
    pub text: &'a str,
    pub max_chars: usize,
    pub keep: Vec<&'a str>,
}

pub fn shorten_user(items: &[ShortenItem]) -> String {
    let arr: Vec<Value> = items
        .iter()
        .map(|i| json!({ "id": i.id, "max_chars": i.max_chars, "keep_phrases": i.keep, "text": i.text }))
        .collect();
    json!({ "items": arr }).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn house_style_goes_to_every_model() {
        let d = system_prompt(&PromptOptions::default());
        assert!(
            d.contains("HOUSE STYLE")
                && d.contains("người bệnh")
                && d.contains("KỸ THUẬT MẠCH MÁU CƠ BẢN")
        );
        let mine = PromptOptions {
            style: "Gọi là bệnh nhân.".into(),
            ..Default::default()
        };
        let c = system_prompt(&mine);
        assert!(c.contains("Gọi là bệnh nhân.") && !c.contains("KỸ THUẬT MẠCH MÁU"));
        assert_ne!(mine.fingerprint(), PromptOptions::default().fingerprint());
        // The built-in text sent back unchanged counts as the default.
        let same = PromptOptions {
            style: DEFAULT_STYLE_VI.into(),
            ..Default::default()
        };
        assert_eq!(same.fingerprint(), PromptOptions::default().fingerprint());
    }

    use super::*;

    #[test]
    fn reads_what_small_models_send() {
        let v = json!({"result": {"blocks": [
            {"bbox": ["100", "50", "140", "900"], "kind": "paragraph", "translation": "Đoạn một", "lines": "2"},
            {"box_2d": [0.2, 0.05, 0.25, 0.9], "text": "Đoạn hai"}
        ]}});
        let b = parse_blocks(&v);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].text, "Đoạn một");
        assert_eq!(b[0].lines, 2);
        assert_eq!(b[1].bbox, [200.0, 50.0, 250.0, 900.0]);
    }

    #[test]
    fn drops_bad_boxes_and_bad_terms() {
        let v = json!({"blocks":[
            {"box_2d":[10,10,50,500],"kind":"heading","text":"Chương 1: Xẹp phổi","lines":1,"src_chars":20,
             "terms":[{"vi":"Xẹp phổi","src":"Atelectasis","sure":false},{"vi":"","en":"x"},{"vi":"same","en":"SAME"}]},
            {"box_2d":[60,10,40,500],"kind":"paragraph","text":"sai","lines":1},
            {"box_2d":[60,10,90],"kind":"paragraph","text":"thiếu","lines":1},
            {"box_2d":[100,10,300,480],"kind":"paragraph","text":"","lines":4}
        ]});
        let b = parse_blocks(&v);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].src_chars, 20);
        assert_eq!(
            b[0].terms,
            vec![Term {
                vi: "Xẹp phổi".into(),
                src: "Atelectasis".into(),
                sure: false,
                from_glossary: false
            }]
        );
    }

    #[test]
    fn prompt_mentions_length_and_terms() {
        let p = system_prompt(&PromptOptions {
            length_tolerance_pct: 7,
            ..Default::default()
        });
        assert!(p.contains("±7%"));
        assert!(p.contains("terms"));
        let p = system_prompt(&PromptOptions {
            term_notes: false,
            ..Default::default()
        });
        assert!(!p.contains("Terms (the book"));
    }
}
