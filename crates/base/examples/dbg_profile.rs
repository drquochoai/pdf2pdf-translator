//! Debug: build the book profile. `dbg_profile <pdf> [spread]`
use odt_base::{outline, pdftext, profile};
use std::collections::HashMap;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let spread: usize = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(240);
    let marks = outline::read(&bytes);
    let total = odt_base::render::page_count(&bytes).unwrap();
    let mut by_page: HashMap<usize, Vec<(String, u8)>> = HashMap::new();
    for m in &marks {
        by_page.entry(m.page).or_default().push((m.title.clone(), m.level as u8));
    }
    let mut marked: Vec<usize> = by_page.keys().copied().collect();
    marked.sort_unstable();
    let pages = profile::sample_pages(total, &marked, spread, 160);
    eprintln!("{} marks, {} sample pages", marks.len(), pages.len());
    let t = std::time::Instant::now();
    let mut b = profile::Builder::default();
    let mut it = pages.iter().copied();
    pdftext::read_each(&bytes, || it.next(), |p, g| {
        if let Some(g) = g {
            let s = profile::sample_page(p + 1, &g);
            b.add(&s, by_page.get(&p).map(Vec::as_slice).unwrap_or(&[]));
        }
    });
    let pr = b.finish("x");
    eprintln!("{:?}", t.elapsed());
    println!("{}", pr.describe());
    for s in pr.styles.iter().take(25) {
        println!("{:4} {:5.1} f{:08x} c{:06x} ch{:7} ln{:5} pg{:4} short{:4} alone{:4} cap{:4} ol{:3} {:8} L{} {:?}",
            s.id, s.size, s.font, s.color, s.chars, s.lines, s.pages, s.short, s.alone, s.cap, s.outline, s.role, s.level, s.samples.first());
    }
}
