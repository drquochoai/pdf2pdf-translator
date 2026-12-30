//! Scanned pages rebuilt clean.
//!
//! A scanned page is one picture of the whole page: the old way kept that
//! picture and laid white boxes with the translation over the text, so grey
//! paper, patches, stray letters and fuzzy text stayed. Here the page is built
//! again from nothing: a white page, the real pictures of the book (photos,
//! drawings, charts) cut out of the scan and put back at the same place and
//! size, and the translated text as real text in its boxes.
//!
//! How pictures are found, without asking any model:
//! 1. the paper colour is the light end of the page's pixels;
//! 2. "ink" = pixels clearly darker than the paper, or clearly coloured;
//! 3. ink under the text boxes (with a margin) is text, not picture;
//! 4. what ink is left is grouped into regions (parts closer than ~6 pt join);
//! 5. regions big enough are pictures; thin strips on the page edge are the
//!    scanner's shadow and are dropped.
//!
//! A picture is cut from a high-resolution render, its paper made pure white,
//! and any translated label inside it covered, so the translation sits on it.

use image::{Rgb, RgbImage};
use std::io::Cursor;

use crate::page::PageResult;
use crate::strip::Run;

/// One picture of the page: where it goes (points, top-left origin) and its pixels.
#[derive(Debug, Clone)]
pub struct Picture {
    pub rect: [f32; 4],
    pub jpeg: Vec<u8>,
}

/// A page whose text is only a picture (no visible letters in the file; an
/// invisible OCR layer counts as no text).
pub fn is_scan(runs: Option<&Vec<Run>>) -> bool {
    let visible: u32 = runs
        .map(|rs| rs.iter().filter(|r| r.visible).map(|r| r.chars).sum())
        .unwrap_or(0);
    visible < 40
}

fn lum(p: &Rgb<u8>) -> i32 {
    (p[0] as i32 * 30 + p[1] as i32 * 59 + p[2] as i32 * 11) / 100
}

fn sat(p: &Rgb<u8>) -> i32 {
    let mx = p.0.iter().copied().max().unwrap_or(0) as i32;
    let mn = p.0.iter().copied().min().unwrap_or(0) as i32;
    mx - mn
}

/// The model's boxes on a scan are approximate (a missed first line, a box a
/// little short). Each text box is moved to the ink it stands on: grown up and
/// down over the text lines that touch it, shrunk to its first and last line.
pub fn refine_boxes(img: &RgbImage, r: &mut PageResult) {
    let (w, h) = img.dimensions();
    if w < 50 || h < 50 {
        return;
    }
    let mut ls: Vec<i32> = img.pixels().step_by(7).map(lum).collect();
    ls.sort_unstable();
    let paper = ls[ls.len() * 9 / 10];
    if paper < 140 {
        return;
    }
    let px = |b: &[f32; 4]| -> [i64; 4] {
        [
            (b[1] / 1000.0 * w as f32) as i64,
            (b[0] / 1000.0 * h as f32) as i64,
            (b[3] / 1000.0 * w as f32) as i64,
            (b[2] / 1000.0 * h as f32) as i64,
        ]
    };
    let boxes: Vec<[i64; 4]> = r.blocks.iter().map(|b| px(&b.bbox)).collect();
    for (i, blk) in r.blocks.iter_mut().enumerate() {
        if blk.skip || blk.kind == "figure_text" {
            continue;
        }
        let [x0, y0, x1, y1] = boxes[i];
        let (x0, x1) = (x0.clamp(0, w as i64 - 1), x1.clamp(0, w as i64 - 1));
        if x1 <= x0 + 4 || y1 <= y0 + 2 {
            continue;
        }
        let lh = ((y1 - y0) as f32 / blk.lines.max(1) as f32).max(4.0);
        let row_ink = |y: i64| -> bool {
            if y < 0 || y >= h as i64 {
                return false;
            }
            let mut n = 0;
            let mut x = x0;
            while x <= x1 {
                if lum(img.get_pixel(x as u32, y as u32)) < paper - 70 {
                    n += 1;
                }
                x += 2;
            }
            n * 100 >= ((x1 - x0) / 2).max(1) // ≥ 1 % of the row
        };
        // Another block's box on these columns: never grow into it.
        let taken = |y: i64| {
            boxes
                .iter()
                .enumerate()
                .any(|(j, b)| j != i && y >= b[1] && y <= b[3] && b[0] < x1 - 2 && b[2] > x0 + 2)
        };
        let reach = (1.6 * lh) as i64;
        let gap_max = (0.7 * lh) as i64;
        let (mut top, mut bot) = (y0, y1);
        let (mut y, mut gap) = (y0 - 1, 0);
        while y >= (y0 - reach).max(0) && !taken(y) {
            if row_ink(y) {
                top = y;
                gap = 0;
            } else {
                gap += 1;
                if gap > gap_max {
                    break;
                }
            }
            y -= 1;
        }
        let (mut y, mut gap) = (y1 + 1, 0);
        while y < (y1 + reach).min(h as i64) && !taken(y) {
            if row_ink(y) {
                bot = y;
                gap = 0;
            } else {
                gap += 1;
                if gap > gap_max {
                    break;
                }
            }
            y += 1;
        }
        // Shrink to the first and last inked row.
        let first = (top..=bot).find(|&y| row_ink(y));
        let last = (top..=bot).rev().find(|&y| row_ink(y));
        let (Some(t), Some(b)) = (first, last) else {
            continue;
        };
        let (t, b) = ((t - 1).max(0), (b + 1).min(h as i64 - 1));
        if b - t < 3 {
            continue;
        }
        let lines = (((b - t) as f32 + 0.25 * lh) / lh).round().max(1.0) as u32;
        blk.bbox[0] = t as f32 / h as f32 * 1000.0;
        blk.bbox[2] = b as f32 / h as f32 * 1000.0;
        blk.lines = lines;
    }
}

/// Pictures of a scanned page. `img` is the page rendered at `scale` pixels per
/// point. `None`: the page does not look like printed paper (a full-page
/// photo, a very dark scan): keep the old way for it.
pub fn pictures(
    img: &RgbImage,
    scale: f32,
    r: &PageResult,
    translate_figure_text: bool,
) -> Option<Vec<Picture>> {
    let (w, h) = img.dimensions();
    if w < 50 || h < 50 || scale <= 0.0 {
        return None;
    }
    // 1. Paper: the 90th percentile of brightness.
    let mut ls: Vec<i32> = img.pixels().step_by(7).map(lum).collect();
    ls.sort_unstable();
    let paper = ls[ls.len() * 9 / 10];
    if paper < 140 {
        return None;
    }
    // Paper colour: the average of the pixels as bright as the paper.
    let paper_rgb = {
        let (mut n, mut acc) = (0u64, [0u64; 3]);
        for p in img.pixels().step_by(7) {
            if (lum(p) - paper).abs() <= 6 {
                n += 1;
                for c in 0..3 {
                    acc[c] += p[c] as u64;
                }
            }
        }
        let n = n.max(1);
        [acc[0] / n, acc[1] / n, acc[2] / n].map(|v| v as i32)
    };
    // Ink: dark, or a colour (even light: the tint of a figure) unlike the paper.
    let is_ink = |p: &Rgb<u8>| {
        let l = lum(p);
        let d: i32 = (0..3).map(|c| (p[c] as i32 - paper_rgb[c]).abs()).sum();
        l < paper - 60 || d > 42
    };
    // 3. Text boxes, in pixels: the blocks drawn as text (a figure label left in
    // the original stays part of its picture).
    let text_boxes: Vec<([f32; 4], usize)> = r
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.skip && (b.kind != "figure_text" || translate_figure_text))
        .map(|(i, b)| {
            let px = |v: f32, dim: f32| v / 1000.0 * dim;
            (
                [
                    px(b.bbox[1], w as f32),
                    px(b.bbox[0], h as f32),
                    px(b.bbox[3], w as f32),
                    px(b.bbox[2], h as f32),
                ],
                i,
            )
        })
        .collect();
    // Margin around text: a third of a line (the model's boxes are approximate).
    let masked: Vec<[f32; 4]> = text_boxes
        .iter()
        .map(|(b, i)| {
            let lines = r.blocks[*i].lines.max(1) as f32;
            let m = ((b[3] - b[1]) / lines * 0.35).max(2.0 * scale);
            [b[0] - m, b[1] - m, b[2] + m, b[3] + m]
        })
        .collect();
    // 2+4. Ink on a grid of ~3 pt cells.
    let cell = (3.0 * scale).round().max(2.0) as u32;
    let (gw, gh) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut grid = vec![false; (gw * gh) as usize];
    for gy in 0..gh {
        for gx in 0..gw {
            let (x0, y0) = (gx * cell, gy * cell);
            let (cx, cy) = ((x0 + cell / 2) as f32, (y0 + cell / 2) as f32);
            if masked
                .iter()
                .any(|b| cx >= b[0] && cx <= b[2] && cy >= b[1] && cy <= b[3])
            {
                continue;
            }
            let mut n = 0u32;
            let mut tot = 0u32;
            for y in y0..(y0 + cell).min(h) {
                for x in x0..(x0 + cell).min(w) {
                    tot += 1;
                    n += is_ink(img.get_pixel(x, y)) as u32;
                }
            }
            grid[(gy * gw + gx) as usize] = n * 25 >= tot.max(1); // ≥ 4 % of the cell
        }
    }
    // Join parts closer than ~6 pt (each grows one cell), label, measure on the
    // real ink. Parts further apart stay separate pictures, each at its place.
    let reach = 1i64;
    let mut grown = vec![false; grid.len()];
    for gy in 0..gh as i64 {
        for gx in 0..gw as i64 {
            if !grid[(gy * gw as i64 + gx) as usize] {
                continue;
            }
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (x, y) = (gx + dx, gy + dy);
                    if x >= 0 && y >= 0 && x < gw as i64 && y < gh as i64 {
                        grown[(y * gw as i64 + x) as usize] = true;
                    }
                }
            }
        }
    }
    let mut label = vec![0u32; grid.len()];
    let mut boxes: Vec<[u32; 4]> = Vec::new(); // in cells, from real ink only
    let mut next = 0u32;
    for start in 0..grid.len() {
        if !grown[start] || label[start] != 0 {
            continue;
        }
        next += 1;
        let mut stack = vec![start];
        label[start] = next;
        let mut bb = [u32::MAX, u32::MAX, 0, 0];
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as u32) % gw, (i as u32) / gw);
            if grid[i] {
                bb = [bb[0].min(x), bb[1].min(y), bb[2].max(x), bb[3].max(y)];
            }
            for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= gw as i64 || ny >= gh as i64 {
                    continue;
                }
                let j = (ny as u32 * gw + nx as u32) as usize;
                if grown[j] && label[j] == 0 {
                    label[j] = next;
                    stack.push(j);
                }
            }
        }
        if bb[0] != u32::MAX {
            boxes.push(bb);
        }
    }
    // 5. Big enough, not the scanner's edge shadow.
    let (pw, ph) = (w as f32 / scale, h as f32 / scale);
    let mut out = Vec::new();
    for bb in boxes {
        let x0 = (bb[0] * cell) as f32 / scale;
        let y0 = (bb[1] * cell) as f32 / scale;
        let x1 = (((bb[2] + 1) * cell).min(w)) as f32 / scale;
        let y1 = (((bb[3] + 1) * cell).min(h)) as f32 / scale;
        let (bw, bh) = (x1 - x0, y1 - y0);
        if bw < 24.0 || bh < 18.0 || bw * bh < 0.006 * pw * ph {
            continue;
        }
        let at_edge = x0 < 0.02 * pw || y0 < 0.02 * ph || x1 > 0.98 * pw || y1 > 0.98 * ph;
        if at_edge && (bw < 0.06 * pw || bh < 0.06 * ph) {
            continue;
        }
        if bw * bh > 0.9 * pw * ph {
            // The whole page is one dark area: not printed paper.
            return None;
        }
        if std::env::var_os("ODT_DEBUG_SCAN").is_some() {
            eprintln!("picture {x0:.0},{y0:.0} – {x1:.0},{y1:.0}");
        }
        out.push([x0, y0, x1, y1]);
    }
    // Cut each picture out of the scan.
    let mut pics = Vec::new();
    for rect in out {
        let (cx0, cy0) = ((rect[0] * scale) as u32, (rect[1] * scale) as u32);
        let (cx1, cy1) = (
            ((rect[2] * scale) as u32).min(w),
            ((rect[3] * scale) as u32).min(h),
        );
        if cx1 <= cx0 + 2 || cy1 <= cy0 + 2 {
            continue;
        }
        let mut crop = image::imageops::crop_imm(img, cx0, cy0, cx1 - cx0, cy1 - cy0).to_image();
        // Paper → pure white (the new page is white).
        for p in crop.pixels_mut() {
            if lum(p) >= paper - 14 && sat(p) < 24 {
                *p = Rgb([255, 255, 255]);
            }
        }
        // Translated labels inside the picture: their original is covered with
        // the colour around it; the translation is drawn on top.
        for (b, i) in &text_boxes {
            let blk = &r.blocks[*i];
            let (bx0, by0) = (
                (b[0] - cx0 as f32 - scale).max(0.0) as u32,
                (b[1] - cy0 as f32 - scale).max(0.0) as u32,
            );
            let (bx1, by1) = (
                ((b[2] - cx0 as f32 + scale).max(0.0) as u32).min(crop.width()),
                ((b[3] - cy0 as f32 + scale).max(0.0) as u32).min(crop.height()),
            );
            if bx1 <= bx0 || by1 <= by0 {
                continue;
            }
            let bg = Rgb(blk.bg);
            let fill = if lum(&bg) >= paper - 14 && sat(&bg) < 24 {
                Rgb([255, 255, 255])
            } else {
                bg
            };
            for y in by0..by1 {
                for x in bx0..bx1 {
                    crop.put_pixel(x, y, fill);
                }
            }
        }
        let mut jpeg = Vec::new();
        if image::codecs::jpeg::JpegEncoder::new_with_quality(Cursor::new(&mut jpeg), 90)
            .encode_image(&crop)
            .is_ok()
        {
            pics.push(Picture { rect, jpeg });
        }
    }
    Some(pics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Block;

    fn block(bbox: [f32; 4], kind: &str) -> Block {
        Block {
            bbox,
            kind: kind.into(),
            text: "x".into(),
            bold: false,
            align: "left".into(),
            lines: 3,
            bg: [240, 236, 228],
            fg: [40, 40, 40],
            src_chars: 1,
            terms: Vec::new(),
            src_size: 0.0,
            skip: false,
            room_x1: 0.0,
            sans: None,
            hang: 0.0,
            bullet_fg: None,
            rot: 0,
        }
    }

    /// Grey paper with a text paragraph, a photo-like square and a dark scanner
    /// edge: only the square comes out as a picture, at its place.
    #[test]
    fn finds_the_picture_not_the_text_or_the_edge() {
        let scale = 2.0; // 144 dpi
        let (pw, ph) = (300.0f32, 400.0f32);
        let mut img = RgbImage::from_pixel(
            (pw * scale) as u32,
            (ph * scale) as u32,
            Rgb([238, 234, 226]),
        );
        // "Text": rows of dark dashes in 40..260 × 40..100 pt.
        for row in 0..5 {
            let y = ((48.0 + row as f32 * 12.0) * scale) as u32;
            for x in (80..520).step_by(9) {
                for dy in 0..10 {
                    for dx in 0..6 {
                        img.put_pixel(x + dx, y + dy, Rgb([30, 30, 30]));
                    }
                }
            }
        }
        // Photo: 100..220 × 150..260 pt, mid tones.
        for y in 300..520 {
            for x in 200..440 {
                img.put_pixel(x, y, Rgb([120 + (x % 50) as u8, 90, 80]));
            }
        }
        // Scanner shadow along the left edge.
        for y in 0..(ph * scale) as u32 {
            for x in 0..8 {
                img.put_pixel(x, y, Rgb([20, 20, 20]));
            }
        }
        let r = PageResult {
            width_pt: pw,
            height_pt: ph,
            blocks: vec![block([100.0, 130.0, 265.0, 870.0], "paragraph")],
            model: String::new(),
            shortened: 0,
            coverage: 1.0,
            from_text: false,
            obstacles: Vec::new(),
        };
        let pics = pictures(&img, scale, &r, false).unwrap();
        assert_eq!(
            pics.len(),
            1,
            "{:?}",
            pics.iter().map(|p| p.rect).collect::<Vec<_>>()
        );
        let rc = pics[0].rect;
        assert!(
            (rc[0] - 100.0).abs() < 4.0 && (rc[1] - 150.0).abs() < 4.0,
            "{rc:?}"
        );
        assert!(
            (rc[2] - 220.0).abs() < 4.0 && (rc[3] - 260.0).abs() < 4.0,
            "{rc:?}"
        );
    }

    /// The model's box missed the first of five text lines: it is grown onto it,
    /// and stops at the next block.
    #[test]
    fn box_grows_onto_the_missed_line() {
        let mut img = RgbImage::from_pixel(600, 800, Rgb([236, 232, 224]));
        for row in 0..5 {
            let y = 100 + row * 24;
            for x in (60..540).step_by(9) {
                for dy in 0..14 {
                    for dx in 0..6 {
                        img.put_pixel(x + dx, y + dy, Rgb([30, 30, 30]));
                    }
                }
            }
        }
        let mut r = PageResult {
            width_pt: 300.0,
            height_pt: 400.0,
            // Lines are at y 100–210 px (125–263 of 1000); the box starts at line 2.
            blocks: vec![
                block([155.0, 95.0, 270.0, 905.0], "paragraph"),
                block([300.0, 95.0, 340.0, 905.0], "paragraph"),
            ],
            model: String::new(),
            shortened: 0,
            coverage: 1.0,
            from_text: false,
            obstacles: Vec::new(),
        };
        r.blocks[0].lines = 4;
        refine_boxes(&img, &mut r);
        let b = &r.blocks[0];
        assert!((b.bbox[0] - 123.75).abs() < 3.0, "{:?}", b.bbox);
        assert!((b.bbox[2] - 263.0).abs() < 2.0, "{:?}", b.bbox);
        assert_eq!(b.lines, 5);
    }
}
