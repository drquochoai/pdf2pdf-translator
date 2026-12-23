//! Scanned pages (no text layer). The page picture goes to the AI, which reads
//! every block of text with its place on the page and translates it in the
//! same answer. Each block gets an id `page.sN` like the text pages: its
//! source (box, kind, size, original text) is kept in `nguon-scan.json`, its
//! translation in `ban-dich.json`. The page is then built again from nothing:
//! a white page, the book's own pictures cut out of the scan, and the
//! translation as real text (see `odt_base::scanpage`).

use crate::claude::{Agent, CallError};
use anyhow::{Context, Result};
use odt_base::page::{Block, PageResult};
use odt_base::render;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// One block read from a scan. `bbox` is [x0, y0, x1, y1] in thousandths of
/// the page width / height, top-left origin.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ScanBlock {
    pub id: String,
    pub bbox: [f32; 4],
    pub kind: String,
    pub align: String,
    #[serde(default)]
    pub bold: bool,
    /// Type size in points (the model's estimate).
    pub size: f32,
    pub lines: u32,
    pub text: String,
    /// Sans-serif type (None = the book's usual face).
    #[serde(default)]
    pub sans: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ScanPage {
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<ScanBlock>,
}

/// `nguon-scan.json`: 1-based page → what the AI read on it.
pub type ScanSource = BTreeMap<usize, ScanPage>;

pub fn load(path: &Path) -> ScanSource {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

const KINDS: [&str; 9] = [
    "heading",
    "paragraph",
    "list_item",
    "caption",
    "figure_text",
    "table_cell",
    "footnote",
    "header_footer",
    "reference",
];

pub fn system_prompt(lang: &str) -> String {
    format!(
        "Bạn nhận ảnh một trang sách y khoa được scan. Đọc MỌI khối chữ trên trang và dịch sang ngôn ngữ \"{lang}\".\n\
Trả về đúng một JSON, không giải thích:\n\
{{\"blocks\":[{{\"bbox\":[x0,y0,x1,y1],\"kind\":\"paragraph\",\"align\":\"justify\",\"bold\":false,\"sans\":false,\"size\":10,\"lines\":3,\"src\":\"chữ gốc\",\"dich\":\"bản dịch\"}}]}}\n\
Quy tắc:\n\
- bbox: khung bao SÁT phần chữ của khối, tính bằng phần nghìn chiều rộng (x) và chiều cao (y) của ảnh, gốc ở góc trên bên trái (0-1000).\n\
- kind: một trong {kinds}.\n\
- align: left, right, center hoặc justify. bold: chữ đậm. sans: true nếu chữ không chân (kiểu Arial/Helvetica), false nếu có chân (kiểu Times). size: cỡ chữ ước tính bằng point (trang thật có kích thước ghi trong yêu cầu). lines: số dòng của khối trong ảnh.\n\
- Một đoạn văn là một khối; dòng cuối của đoạn thuộc đoạn đó. Không gộp hai cột, không gộp tiêu đề với đoạn văn. Mỗi ô bảng là một khối table_cell.\n\
- Chữ nằm trong ảnh chụp hoặc hình vẽ: chỉ đọc nhãn rõ ràng (kind figure_text). Không đọc vết bẩn, số trang lặp, chữ bị cắt.\n\
- Giữ nguyên mọi số liệu, đơn vị, liều, tên thuốc, tên riêng, trích dẫn [1], ký hiệu.\n\
- Bản dịch tự nhiên, thuật ngữ y khoa chuẩn, dài gần bằng bản gốc.",
        kinds = KINDS.join(", ")
    )
}

/// Parse the model's answer into blocks with ids `page.s1`, `page.s2`… and
/// their translations. Boxes are clamped and sorted top to bottom.
pub fn parse_answer(
    page: usize,
    map: &serde_json::Map<String, Value>,
) -> (Vec<ScanBlock>, Vec<(String, String)>) {
    let mut raw: Vec<(ScanBlock, String)> = Vec::new();
    for b in map
        .get("blocks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let text = b["src"].as_str().unwrap_or("").trim().to_string();
        let vi = b["dich"].as_str().unwrap_or("").trim().to_string();
        let Some(bb) = b["bbox"].as_array() else {
            continue;
        };
        if bb.len() != 4 || text.is_empty() {
            continue;
        }
        let v: Vec<f32> = bb
            .iter()
            .map(|x| x.as_f64().unwrap_or(0.0) as f32)
            .collect();
        let (x0, x1) = (
            v[0].min(v[2]).clamp(0.0, 1000.0),
            v[0].max(v[2]).clamp(0.0, 1000.0),
        );
        let (y0, y1) = (
            v[1].min(v[3]).clamp(0.0, 1000.0),
            v[1].max(v[3]).clamp(0.0, 1000.0),
        );
        if x1 - x0 < 2.0 || y1 - y0 < 2.0 {
            continue;
        }
        let kind = b["kind"].as_str().unwrap_or("paragraph");
        let kind = if KINDS.contains(&kind) {
            kind
        } else {
            "paragraph"
        };
        let align = match b["align"].as_str().unwrap_or("left") {
            a @ ("left" | "right" | "center" | "justify") => a,
            _ => "left",
        };
        raw.push((
            ScanBlock {
                id: String::new(),
                bbox: [x0, y0, x1, y1],
                kind: kind.to_string(),
                align: align.to_string(),
                bold: b["bold"].as_bool().unwrap_or(false),
                size: (b["size"].as_f64().unwrap_or(10.0) as f32).clamp(4.0, 40.0),
                lines: (b["lines"].as_u64().unwrap_or(1) as u32).clamp(1, 80),
                text,
                sans: b["sans"].as_bool(),
            },
            vi,
        ));
    }
    raw.sort_by(|a, b| {
        a.0.bbox[1]
            .total_cmp(&b.0.bbox[1])
            .then(a.0.bbox[0].total_cmp(&b.0.bbox[0]))
    });
    let mut blocks = Vec::new();
    let mut tr = Vec::new();
    for (n, (mut b, vi)) in raw.into_iter().enumerate() {
        b.id = format!("{page}.s{}", n + 1);
        if !vi.is_empty() {
            tr.push((b.id.clone(), vi));
        }
        blocks.push(b);
    }
    (blocks, tr)
}

/// Render the given 1-based pages to PNG files in `dir` (150 dpi, long side
/// at most 2000 px: enough to read 8 pt type, small enough for any CLI).
pub fn render_pngs(
    bytes: Arc<Vec<u8>>,
    pages: &[usize],
    dir: &Path,
) -> Result<BTreeMap<usize, (std::path::PathBuf, f32, f32)>> {
    std::fs::create_dir_all(dir).with_context(|| format!("tạo {}", dir.display()))?;
    let idx: Vec<usize> = pages.iter().map(|p| p - 1).collect();
    let mut out = BTreeMap::new();
    let mut err = None;
    render::render_pages_shared(bytes, &idx, 150.0, 2000, |rp| {
        match rp {
            Ok(rp) => {
                let f = dir.join(format!("trang-{:04}.png", rp.index + 1));
                match rp.image.save(&f) {
                    Ok(()) => {
                        out.insert(rp.index + 1, (f, rp.width_pt, rp.height_pt));
                    }
                    Err(e) => err = Some(anyhow::anyhow!("ghi {}: {e}", f.display())),
                }
            }
            Err(e) => err = Some(e),
        }
        true
    })?;
    if let Some(e) = err {
        return Err(e);
    }
    Ok(out)
}

/// What one page gave: blocks, (id, translation) pairs, the raw reply.
pub type PageRead = (ScanPage, Vec<(String, String)>, crate::claude::Reply);

/// Ask the AI about one page. Returns the raw answer too (kept for checking).
pub fn read_page(
    agent: &Agent,
    lang: &str,
    page: usize,
    png: &Path,
    w: f32,
    h: f32,
) -> Result<PageRead, CallError> {
    let user = format!(
        "Trang {page} của sách, kích thước thật {w:.0} × {h:.0} pt. Đọc và dịch mọi khối chữ trong ảnh đính kèm, trả JSON như đã dặn."
    );
    let schema = json!({"type": "object", "properties": {"blocks": {"type": "array"}}, "required": ["blocks"]});
    let r = agent.ask(&system_prompt(lang), &user, &schema, &[png.to_path_buf()])?;
    let (blocks, tr) = parse_answer(page, &r.map);
    Ok((
        ScanPage {
            width: w,
            height: h,
            blocks,
        },
        tr,
        r,
    ))
}

/// The page as a layout result: one block per translated scan block.
pub fn page_result(
    sp: &ScanPage,
    tr: &dyn Fn(&ScanBlock) -> Option<(String, String)>,
) -> PageResult {
    let mut blocks = Vec::new();
    let mut model = String::new();
    for b in &sp.blocks {
        let Some((t, m)) = tr(b) else { continue };
        model = m;
        blocks.push(Block {
            bbox: [b.bbox[1], b.bbox[0], b.bbox[3], b.bbox[2]],
            kind: b.kind.clone(),
            text: t,
            bold: b.bold || b.kind == "heading",
            align: if b.kind == "heading" && b.align == "justify" {
                "left".into()
            } else {
                b.align.clone()
            },
            lines: b.lines,
            bg: [255, 255, 255],
            fg: [20, 20, 20],
            src_chars: b.text.chars().count() as u32,
            terms: Vec::new(),
            src_size: b.size,
            skip: false,
            room_x1: 0.0,
            rot: 0,
            sans: b.sans,
        });
    }
    widen(&mut blocks);
    PageResult {
        width_pt: sp.width,
        height_pt: sp.height,
        blocks,
        model,
        shortened: 0,
        coverage: 1.0,
        from_text: false,
        obstacles: Vec::new(),
    }
}

/// A one-line block (title, label) may use the free space beside it: a
/// right-aligned line grows to the left, a centred one both ways, any other
/// to the right (`room_x1`). Boxes are [y0, x0, y1, x1] in thousandths.
fn widen(blocks: &mut [Block]) {
    let boxes: Vec<[f32; 4]> = blocks.iter().map(|b| b.bbox).collect();
    for (i, b) in blocks.iter_mut().enumerate() {
        if b.lines > 1 || b.kind == "table_cell" {
            continue;
        }
        let [y0, x0, y1, x1] = b.bbox;
        let (mut left, mut right) = (60.0f32, 940.0f32);
        for (j, o) in boxes.iter().enumerate() {
            if j == i || o[2] <= y0 || o[0] >= y1 {
                continue;
            }
            if o[3] <= x0 {
                left = left.max(o[3] + 12.0);
            } else if o[1] >= x1 {
                right = right.min(o[1] - 12.0);
            }
        }
        match b.align.as_str() {
            "right" => b.bbox[1] = left.min(x0),
            "center" => {
                let d = (x0 - left).min(right - x1).max(0.0);
                b.bbox[1] = x0 - d;
                b.bbox[3] = x1 + d;
            }
            _ => b.room_x1 = right.max(x1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_becomes_ordered_blocks_with_ids() {
        let v: Value = serde_json::from_str(
            r#"{"blocks":[
              {"bbox":[100,500,900,600],"kind":"paragraph","align":"justify","size":10,"lines":5,"src":"Body text","dich":"Thân bài"},
              {"bbox":[100,80,600,110],"kind":"heading","align":"left","bold":true,"size":16,"lines":1,"src":"Title","dich":"Tiêu đề"},
              {"bbox":[1,1,1,1],"kind":"paragraph","src":"dot"},
              {"bbox":[100,700,900,720],"kind":"weird","align":"x","src":"Note","dich":""}
            ]}"#,
        )
        .unwrap();
        let (b, tr) = parse_answer(12, v.as_object().unwrap());
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].id, "12.s1");
        assert_eq!(b[0].text, "Title");
        assert_eq!(b[2].kind, "paragraph");
        assert_eq!(b[2].align, "left");
        assert_eq!(
            tr,
            vec![
                ("12.s1".to_string(), "Tiêu đề".to_string()),
                ("12.s2".to_string(), "Thân bài".to_string())
            ]
        );
    }
}
