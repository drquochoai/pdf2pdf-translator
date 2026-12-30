//! Page rasterisation with hayro (pure Rust) and colour sampling.

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use image::{ImageBuffer, Rgb, RgbImage};

/// A page rendered for the vision model.
pub struct RenderedPage {
    pub index: usize,
    pub width_pt: f32,
    pub height_pt: f32,
    pub image: RgbImage,
}

pub fn page_count(bytes: &[u8]) -> anyhow::Result<usize> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|e| anyhow::anyhow!("không đọc được PDF: {e:?}"))?;
    Ok(pdf.pages().len())
}

/// Render the given pages one by one, calling `sink` for each.
/// Runs synchronously; call from a blocking thread.
pub fn render_pages(
    bytes: &[u8],
    pages: &[usize],
    dpi: f32,
    max_side_px: u32,
    sink: impl FnMut(anyhow::Result<RenderedPage>) -> bool,
) -> anyhow::Result<()> {
    render_pages_shared(
        std::sync::Arc::new(bytes.to_vec()),
        pages,
        dpi,
        max_side_px,
        sink,
    )
}

/// odt-agent: same, on several threads (at most 8, a third of the machine).
/// `sink` runs on the calling thread; the pages come in no particular order.
pub fn render_pages_par(
    bytes: std::sync::Arc<Vec<u8>>,
    pages: &[usize],
    dpi: f32,
    max_side_px: u32,
    mut sink: impl FnMut(anyhow::Result<RenderedPage>) -> bool,
) -> anyhow::Result<()> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = (cores / 3).clamp(1, 8).min(pages.len() / 4);
    if threads < 2 {
        return render_pages_shared(bytes, pages, dpi, max_side_px, sink);
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        // Bounded: a finished page waits here, not hundreds of them in memory.
        let (tx, rx) = std::sync::mpsc::sync_channel(threads);
        let jobs: Vec<_> = (0..threads)
            .map(|_| {
                let (tx, bytes, next) = (tx.clone(), bytes.clone(), &next);
                s.spawn(move || {
                    // Runs of pages: neighbours share fonts, and each call
                    // keeps its own cache.
                    loop {
                        let i = next.fetch_add(32, std::sync::atomic::Ordering::Relaxed);
                        let Some(part) = pages.get(i..(i + 32).min(pages.len())).filter(|p| !p.is_empty()) else { return anyhow::Ok(()) };
                        let mut open = true;
                        render_pages_shared(bytes.clone(), part, dpi, max_side_px, |r| {
                            open = tx.send(r).is_ok();
                            open
                        })?;
                        if !open {
                            return Ok(());
                        }
                    }
                })
            })
            .collect();
        drop(tx);
        for r in rx.iter() {
            if !sink(r) {
                break;
            }
        }
        drop(rx);
        for j in jobs {
            j.join().unwrap_or_else(|e| std::panic::resume_unwind(e))?;
        }
        Ok(())
    })
}

/// Same as `render_pages`, sharing the book's bytes (no copy per thread).
pub fn render_pages_shared(
    bytes: std::sync::Arc<Vec<u8>>,
    pages: &[usize],
    dpi: f32,
    max_side_px: u32,
    mut sink: impl FnMut(anyhow::Result<RenderedPage>) -> bool,
) -> anyhow::Result<()> {
    let pdf = Pdf::new(bytes).map_err(|e| anyhow::anyhow!("không đọc được PDF: {e:?}"))?;
    let cache = RenderCache::new();
    let interp = InterpreterSettings::default();
    let rs = RenderSettings::default();
    let all = pdf.pages();
    for &idx in pages {
        let result = (|| {
            let page = all
                .get(idx)
                .ok_or_else(|| anyhow::anyhow!("trang {} không tồn tại", idx + 1))?;
            let (w, h) = page.render_dimensions();
            let mut scale = dpi / 72.0;
            let longest = w.max(h) * scale;
            if longest > max_side_px as f32 {
                scale *= max_side_px as f32 / longest;
            }
            let pix = render(
                page,
                &cache,
                &interp,
                &rs,
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: WHITE,
                },
            );
            let (pw, ph) = (pix.width() as u32, pix.height() as u32);
            let rgba = pix.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::Alpha);
            let rgb: Vec<u8> = rgba
                .chunks_exact(4)
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            let img: RgbImage = ImageBuffer::from_raw(pw, ph, rgb)
                .ok_or_else(|| anyhow::anyhow!("ảnh trang lỗi kích thước"))?;
            Ok(RenderedPage {
                index: idx,
                width_pt: w,
                height_pt: h,
                image: img,
            })
        })();
        if !sink(result) {
            break;
        }
    }
    Ok(())
}

fn median(mut v: Vec<u8>) -> u8 {
    if v.is_empty() {
        return 255;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

fn dist(a: [u8; 3], b: [u8; 3]) -> u32 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs())
        .sum()
}

/// Background colour (median of the box border) and text colour (median of the
/// pixels clearly different from the background) for a box given in pixels.
pub fn sample_colors(img: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) -> ([u8; 3], [u8; 3]) {
    let (w, h) = img.dimensions();
    let x0 = x0.min(w.saturating_sub(1));
    let y0 = y0.min(h.saturating_sub(1));
    let x1 = x1.clamp(x0 + 1, w);
    let y1 = y1.clamp(y0 + 1, h);
    let mut border: [Vec<u8>; 3] = Default::default();
    let push = |p: &Rgb<u8>, dst: &mut [Vec<u8>; 3]| {
        for (d, v) in dst.iter_mut().zip(p.0) {
            d.push(v);
        }
    };
    for x in x0..x1 {
        push(img.get_pixel(x, y0), &mut border);
        push(img.get_pixel(x, y1 - 1), &mut border);
    }
    for y in y0..y1 {
        push(img.get_pixel(x0, y), &mut border);
        push(img.get_pixel(x1 - 1, y), &mut border);
    }
    let bg = [
        median(border[0].clone()),
        median(border[1].clone()),
        median(border[2].clone()),
    ];
    let mut ink: [Vec<u8>; 3] = Default::default();
    let step = (((x1 - x0) * (y1 - y0)) / 40_000).max(1);
    let mut i = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            i += 1;
            if !i.is_multiple_of(step) {
                continue;
            }
            let p = img.get_pixel(x, y);
            if dist(p.0, bg) > 160 {
                push(p, &mut ink);
            }
        }
    }
    let fg = if ink[0].len() < 8 {
        if bg.iter().map(|&c| c as u32).sum::<u32>() < 300 {
            [255, 255, 255]
        } else {
            [0, 0, 0]
        }
    } else {
        // Ink is anti-aliased: lean away from the background colour.
        let dark_bg = bg.iter().map(|&c| c as u32).sum::<u32>() < 300;
        let pick = |mut v: Vec<u8>| {
            v.sort_unstable();
            if dark_bg {
                v[v.len() * 7 / 10]
            } else {
                v[v.len() * 3 / 10]
            }
        };
        [
            pick(ink[0].clone()),
            pick(ink[1].clone()),
            pick(ink[2].clone()),
        ]
    };
    // Nearly neutral ink (black/grey text, slightly tinted by scanning) → pure grey.
    let neutral = |c: [u8; 3]| {
        let (mx, mn) = (*c.iter().max().unwrap(), *c.iter().min().unwrap());
        if mx - mn < 48 {
            let l = ((c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000) as u8;
            [l, l, l]
        } else {
            c
        }
    };
    let fg = neutral(fg);
    (bg, fg)
}

/// Size of one page in points (rotation applied).
pub fn page_size(bytes: &[u8], idx: usize) -> anyhow::Result<(f32, f32)> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|e| anyhow::anyhow!("không đọc được PDF: {e:?}"))?;
    let page = pdf
        .pages()
        .get(idx)
        .ok_or_else(|| anyhow::anyhow!("trang {} không tồn tại", idx + 1))?;
    Ok(page.render_dimensions())
}

/// Rasterise one page to PNG at `scale` pixels per point.
pub fn render_png(bytes: &[u8], idx: usize, scale: f32) -> anyhow::Result<Vec<u8>> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|e| anyhow::anyhow!("không đọc được PDF: {e:?}"))?;
    let page = pdf
        .pages()
        .get(idx)
        .ok_or_else(|| anyhow::anyhow!("trang {} không tồn tại", idx + 1))?;
    let pix = render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let (w, h) = (pix.width() as u32, pix.height() as u32);
    let rgba = pix.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::Alpha);
    let img: image::RgbaImage = ImageBuffer::from_raw(w, h, rgba)
        .ok_or_else(|| anyhow::anyhow!("ảnh trang lỗi kích thước"))?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(png)
}
