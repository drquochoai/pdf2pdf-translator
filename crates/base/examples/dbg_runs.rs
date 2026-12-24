//! Debug: content-stream runs of a page in a y range. `dbg_runs <pdf> <page1> <y0> <y1>`
use odt_base::strip;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let p: usize = a[2].parse::<usize>().unwrap() - 1;
    let (y0, y1): (f32, f32) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let an = strip::Analyzer::new(&bytes).unwrap();
    let runs = an.runs_many(&[p], 1);
    for (i, r) in runs[&p].iter().enumerate() {
        if r.y >= y0 && r.y <= y1 {
            println!("{i:4} x{:6.1} y{:6.1} s{:4.1} w{:6.1} vis{} n{}", r.x, r.y, r.size, r.w, r.visible, r.chars);
        }
    }
}
