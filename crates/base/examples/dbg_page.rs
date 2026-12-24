//! Debug: print gutters and blocks of pages. `cargo run --release -p odt-base --example dbg_page -- <pdf> <page1> [page2..]`
use odt_base::pdftext;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let pages: Vec<usize> = a[2..].iter().map(|s| s.parse::<usize>().unwrap() - 1).collect();
    let m = pdftext::read(&bytes, &pages);
    let glyph_dump = std::env::var("GLYPHS").is_ok();
    for p in &pages {
        let g = &m[p];
        if let Ok(r) = std::env::var("RAW") {
            // RAW=y0,y1: every glyph with its x, end and size.
            let v: Vec<f32> = r.split(',').map(|t| t.parse().unwrap()).collect();
            for x in g.glyphs.iter().filter(|x| x.y >= v[0] && x.y <= v[1]) {
                println!("G x{:7.2} x1{:7.2} y{:6.1} s{:4.1} {:?}", x.x, x.x + x.adv, x.y, x.size, x.text);
            }
        }
        let mut sizes: Vec<f32> = g.glyphs.iter().map(|g| g.size).collect();
        sizes.sort_by(f32::total_cmp);
        let em = sizes[sizes.len() / 2];
        let spans: Vec<_> = g.glyphs.iter().filter(|g| !g.text.trim().is_empty()).map(|g| (g.x, g.x + g.adv, g.y)).collect();
        println!("== page {} em {em} find_gutters {:?} body_gutters {:?}", p + 1, pdftext::find_gutters(&spans, em), pdftext::body_gutters(&g.glyphs, em));
        if glyph_dump {
            for l in pdftext::make_lines(&g.glyphs, &[]) {
                println!("  L {:6.1}-{:6.1} y{:6.1} s{:4.1} f{:08x} c{:06x} {}", l.x0, l.x1, l.base, l.size, l.font, l.color, l.text.chars().take(60).collect::<String>());
            }
        }
        let prof: Option<odt_base::profile::Profile> =
            std::env::var("PROFILE").ok().map(|f| serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap());
        let Some(l) = pdftext::layout_with(g, prof.as_ref()) else { println!("no layout"); continue };
        println!("columns {} gutters {:?} body {}", l.columns, l.gutters, l.body_size);
        for b in &l.blocks {
            println!("{:3} {:12} c{:>2} [{:4.0} {:4.0} {:4.0} {:4.0}] s{:4.1} n{} {} {}", b.id, b.kind, if b.col == usize::MAX { 99 } else { b.col }, b.rect[0], b.rect[1], b.rect[2], b.rect[3], b.size, b.lines, b.align, b.text.chars().take(70).collect::<String>());
        }
    }
}
