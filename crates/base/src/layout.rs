//! Fitting translated text into the original box: measure, wrap, shrink, justify.

use unicode_normalization::UnicodeNormalization;

pub static SERIF_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Tinos-Regular.ttf");
pub static SERIF_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Tinos-Bold.ttf");
pub static SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
pub static SANS_BOLD: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Bold.ttf");
/// Symbols the Noto text fonts lack (≥ ≤ → ≈ ∞ √ ∑ …): a subset of DejaVu Sans.
pub static SYMBOLS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Symbols-Regular.ttf");
pub static SYMBOLS_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Symbols-Bold.ttf");

/// odt-agent: LaTeX's maths letters (𝑝 𝑑 𝛼 𝐼, U+1D400…), big brackets and rare
/// operators: a subset of STIX Two Math. Last resort, after the symbols font.
pub static MATH: &[u8] = include_bytes!("../../../assets/fonts/Math-Regular.ttf");

pub fn math() -> &'static Metrics {
    static M: std::sync::OnceLock<Metrics> = std::sync::OnceLock::new();
    M.get_or_init(|| Metrics::plain(MATH))
}

/// Which font draws a piece of a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Text,
    Symbols,
    Math,
}

/// Metrics of the symbols font (regular / bold).
pub fn symbols(bold: bool) -> &'static Metrics {
    static M: std::sync::OnceLock<[Metrics; 2]> = std::sync::OnceLock::new();
    let m = M.get_or_init(|| {
        [
            Metrics::plain(SYMBOLS_REGULAR),
            Metrics::plain(SYMBOLS_BOLD),
        ]
    });
    &m[bold as usize]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Serif,
    Sans,
}

pub fn font_bytes(family: Family, bold: bool) -> &'static [u8] {
    match (family, bold) {
        (Family::Serif, false) => SERIF_REGULAR,
        (Family::Serif, true) => SERIF_BOLD,
        (Family::Sans, false) => SANS_REGULAR,
        (Family::Sans, true) => SANS_BOLD,
    }
}

/// Font metrics needed for layout.
pub struct Metrics {
    face: ttf_parser::Face<'static>,
    upem: f32,
    pub ascender: f32,
    fallback_adv: u16,
    /// Where characters this font lacks come from.
    symbols: Option<&'static Metrics>,
}

impl Metrics {
    /// A text font; characters it lacks are measured (and drawn) from the
    /// symbols font of the same weight.
    pub fn with_symbols(bytes: &'static [u8], bold: bool) -> Self {
        let mut m = Self::plain(bytes);
        m.symbols = Some(symbols(bold));
        m
    }

    pub fn new(bytes: &'static [u8]) -> Self {
        Self::plain(bytes)
    }

    fn plain(bytes: &'static [u8]) -> Self {
        let face = ttf_parser::Face::parse(bytes, 0).expect("font nhúng hỏng");
        let upem = face.units_per_em() as f32;
        let ascender = face.ascender() as f32 / upem;
        let fallback_adv = face
            .glyph_index('?')
            .and_then(|g| face.glyph_hor_advance(g))
            .unwrap_or(500);
        Self {
            face,
            upem,
            ascender,
            fallback_adv,
            symbols: None,
        }
    }

    /// Width of `s` at size 1.0 (multiply by font size).
    pub fn width(&self, s: &str) -> f32 {
        let mut total = 0f32;
        for ch in s.chars() {
            let adv = match self.face.glyph_index(ch) {
                Some(g) => self.face.glyph_hor_advance(g).unwrap_or(0) as f32 / self.upem,
                None if is_combining(ch) => 0.0,
                None => match self.face_of(ch) {
                    Face::Symbols => self.symbols.unwrap().width(ch.encode_utf8(&mut [0; 4])),
                    Face::Math => math().width(ch.encode_utf8(&mut [0; 4])),
                    Face::Text => self.fallback_adv as f32 / self.upem,
                },
            };
            total += adv;
        }
        total
    }

    /// The font has a glyph for `ch`.
    pub fn has(&self, ch: char) -> bool {
        self.face.glyph_index(ch).is_some()
    }

    /// The font `ch` is drawn from.
    fn face_of(&self, ch: char) -> Face {
        match self.symbols {
            Some(_) if self.has(ch) || is_combining(ch) => Face::Text,
            Some(s) if s.has(ch) => Face::Symbols,
            Some(_) if math().has(ch) => Face::Math,
            _ => Face::Text,
        }
    }

    /// `s` with nothing in it that would print as an empty box: a character no
    /// font has becomes its plain form (ligatures, letterlike variants) or, for
    /// private-use icons, goes.
    pub fn drawable(&self, s: &str) -> String {
        let known = |c: char| c.is_whitespace() || is_combining(c) || self.has(c) || self.face_of(c) != Face::Text;
        if s.chars().all(known) {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if known(c) {
                out.push(c);
                continue;
            }
            // U+1D455 is a hole in Unicode's italic letters: its h is ℎ.
            let plain: String = if c == '\u{1d455}' { "\u{210e}".into() } else { c.to_string().nfkc().collect() };
            if plain.chars().all(known) {
                out.push_str(&plain);
            } else if !matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..) {
                out.push(c);
            }
        }
        out
    }

    /// `s` cut into pieces, each with the font that has its characters.
    pub fn runs<'a>(&self, s: &'a str) -> Vec<(&'a str, Face)> {
        let mut out: Vec<(&'a str, Face)> = Vec::new();
        let mut start = 0;
        let mut cur: Option<Face> = None;
        for (i, ch) in s.char_indices() {
            // An accent stays with its letter, in the letter's font.
            let fb = if is_combining(ch) { cur.unwrap_or(Face::Text) } else { self.face_of(ch) };
            if cur.is_some_and(|c| c != fb) {
                out.push((&s[start..i], cur.unwrap()));
                start = i;
            }
            cur = Some(fb);
        }
        if start < s.len() {
            out.push((&s[start..], cur.unwrap_or(Face::Text)));
        }
        out
    }
}

fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF)
}

/// Normalise to NFC (Vietnamese precomposed letters render more reliably).
pub fn nfc(s: &str) -> String {
    s.nfc().collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

impl Align {
    pub fn parse(s: &str) -> Self {
        match s {
            "center" => Align::Center,
            "right" => Align::Right,
            "justify" => Align::Justify,
            _ => Align::Left,
        }
    }
}

/// One word placed at an x offset (relative to box left) on a line.
#[derive(Debug, Clone)]
pub struct PlacedWord {
    pub text: String,
    pub dx: f32,
}

#[derive(Debug, Clone)]
pub struct PlacedLine {
    /// Baseline offset from the box top.
    pub baseline: f32,
    pub words: Vec<PlacedWord>,
}

#[derive(Debug, Clone)]
pub struct Fitted {
    pub size: f32,
    pub lines: Vec<PlacedLine>,
    pub overflow: bool,
}

/// Greedy word wrap at `size`; returns lines of words.
fn wrap(m: &Metrics, paragraphs: &[Vec<&str>], size: f32, width: f32) -> Vec<(Vec<String>, bool)> {
    let space = m.width(" ") * size;
    let mut lines = Vec::new();
    for words in paragraphs {
        let mut cur: Vec<String> = Vec::new();
        let mut cur_w = 0.0;
        for w in words {
            let ww = m.width(w) * size;
            let need = if cur.is_empty() {
                ww
            } else {
                cur_w + space + ww
            };
            if need > width && !cur.is_empty() {
                lines.push((std::mem::take(&mut cur), false));
                cur_w = ww;
                cur.push(w.to_string());
            } else {
                cur_w = need;
                cur.push(w.to_string());
            }
        }
        // Last line of a paragraph is never justified.
        lines.push((cur, true));
    }
    lines
}

/// Fit `text` into a `w`×`h` box.
///
/// `orig_size` is the estimated source font size; we never go above it and
/// shrink down to `min_ratio` of it before accepting overflow.
pub fn fit(
    m: &Metrics,
    text: &str,
    w: f32,
    h: f32,
    orig_size: f32,
    min_ratio: f32,
    align: Align,
) -> Fitted {
    let text = m.drawable(&nfc(text));
    let paragraphs: Vec<Vec<&str>> = text
        .split('\n')
        .map(|p| p.split_whitespace().collect::<Vec<_>>())
        .filter(|p| !p.is_empty())
        .collect();
    let max_size = orig_size.clamp(3.5, 72.0);
    let min_size = (max_size * min_ratio).max(3.5);
    let mut size = max_size;
    loop {
        let lines = wrap(m, &paragraphs, size, w);
        let widest = lines
            .iter()
            .map(|(ws, _)| m.width(&ws.join(" ")) * size)
            .fold(0.0, f32::max);
        // odt-agent: at the original size, tighter leading first (1.2 down to
        // 1.08, still room for stacked Vietnamese diacritics): one size for all
        // paragraphs of a page reads better than a smaller paragraph between
        // two normal ones. Shrinking keeps at least 1.12.
        let leads: &[f32] = if size >= max_size { &[1.2, 1.14, 1.08] } else { &[1.12] };
        let mut last = None;
        for &k in leads {
            let lh = size * k;
            let total = lh * (lines.len().saturating_sub(1)) as f32 + size * 1.05;
            // A hair of slack, never most of a line (it would run into the next block).
            let fits = total <= h + (h * 0.04).min(0.2 * size) && widest <= w * 1.01;
            if fits {
                return Fitted {
                    size,
                    overflow: false,
                    lines: place(m, lines, size, lh, w, align),
                };
            }
            last = Some(lh);
        }
        if size <= min_size {
            return Fitted {
                size,
                overflow: true,
                lines: place(m, lines, size, last.unwrap_or(size * 1.12), w, align),
            };
        }
        size = (size - (max_size * 0.03).max(0.2)).max(min_size);
    }
}

fn place(
    m: &Metrics,
    lines: Vec<(Vec<String>, bool)>,
    size: f32,
    lh: f32,
    w: f32,
    align: Align,
) -> Vec<PlacedLine> {
    let space = m.width(" ") * size;
    let mut out = Vec::new();
    for (i, (words, last)) in lines.into_iter().enumerate() {
        let baseline = m.ascender * size * 0.92 + i as f32 * lh;
        let widths: Vec<f32> = words.iter().map(|x| m.width(x) * size).collect();
        let natural: f32 =
            widths.iter().sum::<f32>() + space * (words.len().saturating_sub(1)) as f32;
        let gaps = words.len().saturating_sub(1) as f32;
        let (start, gap) = match align {
            Align::Center => ((w - natural).max(0.0) / 2.0, space),
            Align::Right => ((w - natural).max(0.0), space),
            Align::Justify if !last && gaps > 0.0 && natural > w * 0.75 => {
                (0.0, space + (w - natural).max(0.0) / gaps)
            }
            _ => (0.0, space),
        };
        let mut x = start;
        let mut placed = Vec::new();
        for (word, ww) in words.into_iter().zip(widths) {
            placed.push(PlacedWord { text: word, dx: x });
            x += ww + gap;
        }
        out.push(PlacedLine {
            baseline,
            words: placed,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_has_glyphs_and_width() {
        let m = Metrics::new(SERIF_REGULAR);
        assert!(m.width("Phẫu thuật động mạch chủ") > 5.0);
    }

    /// Everything LaTeX papers print has a glyph: no empty boxes.
    #[test]
    fn maths_and_greek_are_drawn() {
        for (bytes, bold) in [(SERIF_REGULAR, false), (SANS_BOLD, true)] {
            let m = Metrics::with_symbols(bytes, bold);
            let s = "𝑝 𝑑′ 𝑐 𝛼 𝜌 𝐼² 𝑆𝐷 𝐀 𝔼 ℝ αβγδεζηθικλμνξοπρστυφχψω ΓΔΘΛΞΠΣΦΨΩ ⅠⅡⅢⅣⅤⅩ ⅳ ≤≥≠≈±×÷∓∞∑∏∫√∂∇∈∉⊂∪∩∀∃→←↔⇒⇔ ⎧⎨⎩⎪ ⩽⩾ ₀₁₂ₙ ⁰¹²ⁿ⁻ ‰ ° ℃";
            for (piece, face) in m.runs(s) {
                let ok = |c: char| match face {
                    Face::Text => m.has(c),
                    Face::Symbols => symbols(bold).has(c),
                    Face::Math => math().has(c),
                };
                for c in piece.chars().filter(|c| !c.is_whitespace()) {
                    assert!(ok(c), "{c} U+{:04X}", c as u32);
                }
            }
            assert_eq!(m.drawable("(\u{f02a}) 𝑝 < 0,001"), "() 𝑝 < 0,001");
            assert_eq!(m.drawable("\u{1d455}"), "\u{210e}");
        }
    }

    #[test]
    fn shrinks_to_fit_long_text() {
        let m = Metrics::new(SERIF_REGULAR);
        let text = "Bóc tách động mạch chủ là tình trạng máu đi vào lớp áo giữa của thành động mạch, tạo ra lòng giả song song với lòng thật, kéo dài từ gốc động mạch chủ tới động mạch chậu.";
        let f = fit(&m, text, 200.0, 40.0, 11.0, 0.6, Align::Justify);
        assert!(f.size < 11.0);
        assert!(!f.lines.is_empty());
    }

    #[test]
    fn short_text_keeps_original_size() {
        let m = Metrics::new(SANS_BOLD);
        let f = fit(&m, "Chương 3", 300.0, 30.0, 18.0, 0.6, Align::Center);
        assert_eq!(f.size, 18.0);
        assert!(!f.overflow);
        assert!(f.lines[0].words[0].dx > 0.0);
    }
}
