//! HTML pages and the chapters of an EPUB, on top of `word.rs` (`Para`): text
//! standing together between block tags is one passage, whatever the tag
//! (`<p>`, `<li>`, a cell, bare text in a `<div>`). Everything not translated
//! is written back byte for byte, unclosed tags included.

use super::*;

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
/// Content that is not markup.
const RAW: &[&str] = &["script", "style", "textarea", "xmp"];
/// Never translated (whole block).
const SKIP: &[&str] = &["script", "style", "textarea", "pre", "template", "svg", "math", "xmp"];
/// Inside a sentence; every other tag is a block.
const INLINE: &[&str] = &[
    "a", "abbr", "acronym", "b", "bdi", "bdo", "big", "cite", "data", "del", "dfn", "em", "font", "i", "ins", "mark", "nobr", "q", "rb", "rp", "rt", "ruby",
    "s", "small", "span", "strike", "strong", "sub", "sup", "time", "tt", "u", "var",
];
/// Inside a sentence, one thing (`<1>`).
const ATOM: &[&str] =
    &["audio", "br", "canvas", "code", "embed", "iframe", "img", "input", "kbd", "map", "math", "object", "picture", "samp", "select", "svg", "video", "wbr"];
/// Start tags that end an open `<p>`.
const ENDS_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "details", "div", "dl", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4",
    "h5", "h6", "header", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul",
];

fn is(set: &[&str], name: &str) -> bool {
    set.contains(&name)
}

/// The tree of a page as browsers forgive it: tags left open, `<br>`, `<` in
/// the text. An end tag that is not written has an empty `close`.
pub fn parse_page(s: &str) -> Vec<Node> {
    // XHTML (every EPUB) as XML first: there `<a id="x"/>` is a whole element.
    if s.trim_start_matches('\u{feff}').trim_start().starts_with("<?xml") || s.contains("http://www.w3.org/1999/xhtml") {
        if let Ok(n) = parse(s) {
            return n;
        }
    }
    let mut stack: Vec<El> = vec![El { name: String::new(), open: String::new(), kids: Vec::new(), close: String::new() }];
    let shut = |stack: &mut Vec<El>, down_to: usize| {
        while stack.len() > down_to {
            let e = stack.pop().unwrap();
            stack.last_mut().unwrap().kids.push(Node::El(e));
        }
    };
    let mut i = 0;
    while i < s.len() {
        let r = &s[i..];
        let next = r.strip_prefix('<').and_then(|t| t.strip_prefix('/').unwrap_or(t).chars().next());
        let raw = if r.starts_with("<!--") {
            r.find("-->").map_or(r.len(), |e| e + 3)
        } else if r.starts_with("<!") || r.starts_with("<?") {
            r.find('>').map_or(r.len(), |e| e + 1)
        } else if r.starts_with('<') && next.is_some_and(|c| c.is_ascii_alphabetic()) {
            0
        } else {
            // Text up to the next '<' (a '<' that opens nothing is text too).
            r.char_indices().skip(1).find(|(_, c)| *c == '<').map_or(r.len(), |(e, _)| e)
        };
        if raw > 0 {
            stack.last_mut().unwrap().kids.push(Node::Raw(r[..raw].to_string()));
            i += raw;
            continue;
        }
        let mut quote = 0u8;
        let mut eq = false;
        let end = r.bytes().position(|c| {
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
                return false;
            }
            if (c == b'"' || c == b'\'') && eq {
                quote = c;
            }
            eq = c == b'=' || (eq && c.is_ascii_whitespace());
            c == b'>'
        });
        let n = end.map_or(r.len(), |e| e + 1);
        let tag = &r[..n];
        i += n;
        let closing = tag.starts_with("</");
        let name = tag[1 + closing as usize..].split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().unwrap_or("").to_lowercase();
        if closing {
            match stack.iter().rposition(|e| e.name == name && !name.is_empty()) {
                // A stray `</p>` in a cell does not end what is around the table.
                Some(k) if k > 0 && (name == "table" || !stack[k + 1..].iter().any(|e| e.name == "table")) => {
                    shut(&mut stack, k + 1);
                    let mut e = stack.pop().unwrap();
                    e.close = tag.to_string();
                    stack.last_mut().unwrap().kids.push(Node::El(e));
                }
                _ => stack.last_mut().unwrap().kids.push(Node::Raw(tag.to_string())),
            }
            continue;
        }
        // Tags whose end may be left out.
        let (ends, within): (&[&str], &[&str]) = match name.as_str() {
            "li" => (&["li"], &["ul", "ol", "menu"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            "tr" => (&["tr"], &["table"]),
            "tbody" | "tfoot" | "thead" => (&["tbody", "thead", "tfoot"], &["table"]),
            "option" => (&["option"], &["select"]),
            x if is(ENDS_P, x) => (&["p"], &["td", "th", "table", "li", "dd", "button", "object", "body"]),
            "body" => (&["head"], &["html"]),
            _ => (&[], &[]),
        };
        if !ends.is_empty() {
            let from = stack.iter().rposition(|e| is(within, &e.name)).map_or(1, |k| k + 1);
            if let Some(k) = stack[from..].iter().position(|e| is(ends, &e.name)) {
                shut(&mut stack, from + k);
            }
        }
        let foreign = stack.iter().any(|e| matches!(e.name.as_str(), "svg" | "math")) || matches!(name.as_str(), "svg" | "math");
        let mut e = El { name, open: tag.to_string(), kids: Vec::new(), close: String::new() };
        if is(VOID, &e.name) || (foreign && tag.ends_with("/>")) {
            stack.last_mut().unwrap().kids.push(Node::El(e));
        } else if is(RAW, &e.name) {
            let low = s[i..].to_ascii_lowercase();
            let len = low.find(&format!("</{}", e.name)).unwrap_or(low.len());
            e.kids.push(Node::Raw(s[i..i + len].to_string()));
            i += len;
            stack.push(e);
        } else {
            stack.push(e);
        }
    }
    shut(&mut stack, 1);
    stack.pop().unwrap().kids
}

/// Named characters of HTML that books and pages use.
const NAMED: &str = "nbsp\u{a0} ensp\u{2002} emsp\u{2003} thinsp\u{2009} shy\u{ad} ndash– mdash— lsquo‘ rsquo’ sbquo‚ ldquo“ rdquo” bdquo„ laquo« raquo» \
lsaquo‹ rsaquo› hellip… bull• middot· copy© reg® trade™ deg° plusmn± times× divide÷ micro\u{b5} sect§ para¶ dagger† Dagger‡ permil‰ euro€ pound£ yen¥ cent¢ \
frac12½ frac14¼ frac34¾ sup1¹ sup2² sup3³ ordm\u{ba} ordf\u{aa} iexcl¡ iquest¿ prime′ Prime″ minus− infin∞ asymp≈ ne≠ le≤ ge≥ larr← uarr↑ rarr→ darr↓ harr↔ \
sum∑ prod∏ radic√ int∫ part∂ isin∈ \
alphaα betaβ gammaγ deltaδ epsilonε zetaζ etaη thetaθ iotaι kappaκ lambdaλ muμ nuν xiξ piπ rhoρ sigmaσ tauτ upsilonυ phiφ chiχ psiψ omegaω \
GammaΓ DeltaΔ ThetaΘ LambdaΛ PiΠ SigmaΣ PhiΦ PsiΨ OmegaΩ \
Agraveà Aacuteá agraveà aacuteá acircâ atildeã aumlä aringå aeligæ ccedilç egraveè eacuteé ecircê eumlë igraveì iacuteí icircî iumlï ntildeñ ograveò oacuteó ocircô \
otildeõ oumlö oslashø ugraveù uacuteú ucircû uumlü yacuteý szligß AumlÄ OumlÖ UumlÜ EacuteÉ CcedilÇ oeligœ OEligŒ";

fn named(n: &str) -> Option<char> {
    if n == "Agrave" || n == "Aacute" {
        return Some(if n == "Agrave" { 'À' } else { 'Á' });
    }
    NAMED.split(' ').find_map(|e| {
        let c = e.chars().last()?;
        (e.strip_suffix(c)? == n).then_some(c)
    })
}

/// Text of a page; `Err(raw)`: a character name unknown here, kept as written.
fn pieces(s: &str) -> Vec<std::result::Result<String, String>> {
    let mut out = vec![Ok(String::new())];
    let mut put = |r: std::result::Result<String, String>| match (r, out.last_mut()) {
        (Ok(t), Some(Ok(o))) => o.push_str(&t),
        (r, _) => out.push(r),
    };
    let mut r = s;
    while let Some(a) = r.find('&') {
        put(Ok(r[..a].to_string()));
        r = &r[a..];
        let n = r[1..].bytes().take_while(|c| c.is_ascii_alphanumeric() || *c == b'#').count();
        if n == 0 || !r[n + 1..].starts_with(';') {
            put(Ok("&".into()));
            r = &r[1..];
            continue;
        }
        let (e, name) = (&r[..n + 2], &r[1..n + 1]);
        put(match named(name) {
            Some(c) => Ok(c.to_string()),
            None => {
                let t = unescape(e);
                if t == e { Err(t) } else { Ok(t) }
            }
        });
        r = &r[n + 2..];
    }
    put(Ok(r.to_string()));
    out
}

fn kept(e: &El) -> bool {
    e.attr("translate") == Some("no") || e.attr("class").is_some_and(|c| c.split_whitespace().any(|c| c == "notranslate"))
}

/// Part of a sentence (nothing in it is a block).
fn inline(n: &Node) -> bool {
    match n {
        Node::Raw(s) => !(s.starts_with("<!") || s.starts_with("<?")) || s.starts_with("<!--"),
        Node::El(e) => is(ATOM, &e.name) || (is(INLINE, &e.name) && e.kids.iter().all(inline)),
    }
}

/// ` name="…"` out of a tag.
fn drop_attr(open: &str, name: &str) -> String {
    let Some(a) = open.find(&format!(" {name}=")) else { return open.to_string() };
    let v = a + name.len() + 2;
    let end = match open[v..].chars().next() {
        Some(q @ ('"' | '\'')) => open[v + 1..].find(q).map(|e| v + 1 + e + 1),
        _ => open[v..].find([' ', '>']).map(|e| v + e),
    };
    end.map_or_else(|| open.to_string(), |e| format!("{}{}", &open[..a], &open[e..]))
}

struct Around {
    open: String,
    close: String,
    used: bool,
}

/// A run's format here: the tags around it (`MARK open MARK close`).
pub const MARK: char = '\u{1}';

fn format(tags: &mut [Around]) -> (String, String) {
    let sig: String = tags.iter().map(|t| drop_attr(&t.open, "id")).collect();
    // An id is written once, where the element begins.
    let open: String = tags.iter_mut().map(|t| if std::mem::replace(&mut t.used, true) { drop_attr(&t.open, "id") } else { t.open.clone() }).collect();
    let close: String = tags.iter().rev().map(|t| t.close.as_str()).collect();
    (format!("{MARK}{open}{MARK}{close}"), sig)
}

/// `raw` inside the tags of `rpr`; `None`: not a format of a page.
pub fn wrapped(rpr: &str, raw: &str) -> Option<String> {
    let (open, close) = rpr.strip_prefix(MARK)?.split_once(MARK)?;
    Some(format!("{open}{raw}{close}"))
}

impl Para {
    fn page(kids: &[Node]) -> Para {
        let mut a = Para::default();
        a.collect_page(kids, &mut Vec::new());
        // The big first letter of a chapter belongs to its word.
        for i in 1..a.items.len() {
            let next = match &a.items[i].what {
                What::Text { rpr, sig, text } if text.starts_with(char::is_alphabetic) => (rpr.clone(), sig.clone()),
                _ => continue,
            };
            if let What::Text { rpr, sig, text } = &mut a.items[i - 1].what {
                if text.chars().count() == 1 && letters(text) && !sig.contains(" href") {
                    (*rpr, *sig) = next;
                }
            }
        }
        a.tidy();
        a
    }

    fn collect_page(&mut self, kids: &[Node], tags: &mut Vec<Around>) {
        for n in kids {
            let e = match n {
                Node::Raw(s) if s.starts_with("<!") || s.starts_with("</") => {
                    self.back.push_str(s);
                    continue;
                }
                Node::Raw(s) => {
                    for p in pieces(s) {
                        match p {
                            Ok(t) if t.is_empty() => {}
                            Ok(t) => {
                                let mut text = String::new();
                                for c in t.chars() {
                                    match c {
                                        ' ' | '\n' | '\t' | '\r' if text.ends_with(' ') => {}
                                        ' ' | '\n' | '\t' | '\r' => text.push(' '),
                                        '\u{ad}' => {}
                                        c => text.push(c),
                                    }
                                }
                                let (rpr, sig) = format(tags);
                                // A link that is only a number or a sign: a note mark.
                                if sig.contains(" href") && !letters(&text) && !text.trim().is_empty() {
                                    self.push(What::Atom(text_run(&rpr, &text)), None);
                                } else {
                                    self.push(What::Text { rpr, sig, text }, None);
                                }
                            }
                            Err(raw) => self.push(What::Atom(wrapped(&format(tags).0, &raw).unwrap()), None),
                        }
                    }
                    continue;
                }
                Node::El(e) => e,
            };
            if is(ATOM, &e.name) || kept(e) {
                self.push(What::Atom(wrapped(&format(tags).0, &e.raw()).unwrap()), None);
            } else if matches!(e.name.as_str(), "rt" | "rp") {
                // The reading of the original letters.
            } else if e.kids.is_empty() && e.attr("id").is_some() && e.attr("href").is_none() {
                // The target of a link, a page mark of the printed book.
                self.front.push_str(&e.raw());
            } else if e.kids.is_empty() {
                self.push(What::Atom(wrapped(&format(tags).0, &e.raw()).unwrap()), None);
            } else {
                let close = if e.close.is_empty() { format!("</{}>", e.name) } else { e.close.clone() };
                tags.push(Around { open: e.open.clone(), close, used: false });
                self.collect_page(&e.kids, tags);
                tags.pop();
            }
        }
    }
}

/// The page with every sentence group that `tr` translates replaced.
pub fn walk_page(nodes: &[Node], tr: Tr, bilingual: bool) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len());
    let blank = |n: &Node| matches!(n, Node::Raw(s) if s.trim().is_empty() || s.starts_with("<!--"));
    let mut i = 0;
    while i < nodes.len() {
        if !inline(&nodes[i]) || blank(&nodes[i]) {
            match &nodes[i] {
                Node::El(e) if !is(SKIP, &e.name) && !kept(e) => {
                    let both = bilingual && !matches!(e.name.as_str(), "title" | "option" | "text" | "nav" | "head");
                    let kids = walk_page(&e.kids, tr, both);
                    out.push(Node::El(El { name: e.name.clone(), open: e.open.clone(), kids, close: e.close.clone() }));
                }
                n => out.push(n.clone()),
            }
            i += 1;
            continue;
        }
        let mut end = i + nodes[i..].iter().take_while(|n| inline(n)).count();
        while blank(&nodes[end - 1]) {
            end -= 1;
        }
        let group = &nodes[i..end];
        i = end;
        let para = Para::page(group);
        let Some((p, t)) = para.passage().and_then(|p| tr(&p.text).map(|t| (p, t))) else {
            out.extend_from_slice(group);
            continue;
        };
        let none = El { name: String::new(), open: String::new(), kids: Vec::new(), close: String::new() };
        if bilingual {
            out.extend_from_slice(group);
            out.push(Node::Raw("<br/>".into()));
        }
        out.push(Node::El(para.build(&none, &p, &t, bilingual)));
    }
    out
}

/// The language of the page, for hyphens, fonts and reading aloud.
pub fn mark_language(nodes: &mut [Node], lang: &str) {
    for n in nodes {
        let Node::El(e) = n else { continue };
        if e.name == "html" {
            let had_xml = e.attr("xml:lang").is_some();
            let open = drop_attr(&drop_attr(&e.open, "lang"), "xml:lang");
            let xml = if had_xml { format!(" xml:lang=\"{lang}\"") } else { String::new() };
            e.open = format!("{} lang=\"{lang}\"{xml}{}", &open[..5], &open[5..]);
        }
    }
}

/// Texts of an EPUB in reading order: the chapters as the book lists them,
/// other pages (contents), then the old table of contents (.ncx).
pub fn epub_parts(entries: &[Entry]) -> Result<Vec<usize>> {
    let at = |n: &str| entries.iter().position(|e| e.name == n);
    let page = |n: &str| [".xhtml", ".html", ".htm"].iter().any(|x| n.to_lowercase().ends_with(x));
    fn all<'a>(ns: &'a [Node], name: &str, out: &mut Vec<&'a El>) {
        for n in ns {
            if let Node::El(e) = n {
                if e.name.rsplit(':').next() == Some(name) {
                    out.push(e);
                }
                all(&e.kids, name, out);
            }
        }
    }
    let opf = at("META-INF/container.xml").and_then(|i| entries[i].text().ok()).and_then(|t| {
        let t = parse(&t).ok()?;
        let mut v = Vec::new();
        all(&t, "rootfile", &mut v);
        at(&unescape(v.first()?.attr("full-path")?))
    });
    let mut order: Vec<usize> = Vec::new();
    if let Some(o) = opf {
        let dir = entries[o].name.rsplit_once('/').map_or(String::new(), |x| format!("{}/", x.0));
        if let Ok(t) = entries[o].text().and_then(|t| parse(&t)) {
            let (mut items, mut refs) = (Vec::new(), Vec::new());
            all(&t, "item", &mut items);
            all(&t, "itemref", &mut refs);
            for r in refs {
                let hit = items.iter().find(|i| i.attr("id").is_some() && i.attr("id") == r.attr("idref")).and_then(|i| i.attr("href"));
                order.extend(hit.and_then(|h| at(&join_path(&dir, &unescape(h)))));
            }
        }
    }
    order.retain(|&i| page(&entries[i].name));
    let mut seen = std::collections::HashSet::new();
    order.retain(|i| seen.insert(*i));
    for ext_ok in [&page as &dyn Fn(&str) -> bool, &|n: &str| n.to_lowercase().ends_with(".ncx")] {
        let mut rest: Vec<usize> = (0..entries.len()).filter(|&i| ext_ok(&entries[i].name) && !order.contains(&i)).collect();
        rest.sort_by(|a, b| entries[*a].name.cmp(&entries[*b].name));
        order.extend(rest);
    }
    if order.is_empty() {
        bail!("không phải file EPUB (không thấy chương nào)");
    }
    if at("META-INF/encryption.xml").is_some() && order.iter().any(|&i| !entries[i].text().is_ok_and(|t| t.contains('<'))) {
        bail!("EPUB có khóa bản quyền (DRM) — không đọc được chữ bên trong");
    }
    Ok(order)
}

/// `../Text/a%20b.xhtml` from the folder of the list.
fn join_path(dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let mut bytes = Vec::new();
    let h = href.as_bytes();
    let mut i = 0;
    while i < h.len() {
        let hex = (h[i] == b'%').then(|| href.get(i + 1..i + 3).and_then(|x| u8::from_str_radix(x, 16).ok())).flatten();
        bytes.push(hex.unwrap_or(h[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let mut out: Vec<String> = Vec::new();
    for p in format!("{dir}{}", String::from_utf8_lossy(&bytes)).split('/') {
        match p {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p.to_string()),
        }
    }
    out.join("/")
}

/// `<dc:language>` of the book.
pub fn book_language(opf: &str, lang: &str) -> String {
    let Some(a) = opf.find("<dc:language").and_then(|a| Some(a + opf[a..].find('>')? + 1)) else { return opf.to_string() };
    match opf[a..].find("</dc:language>") {
        Some(e) if !opf[..a].ends_with("/>") => format!("{}{lang}{}", &opf[..a], &opf[a + e..]),
        _ => opf.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "<!DOCTYPE html>\n<html lang=en class=a><head><meta charset=\"utf-8\"><title>Chest tubes</title><style>p > a {color:red}</style>\n<body>\n\
<h1 id=\"h\"><span class=\"big\">C</span>hest &amp; tube</h1>\n<p>Give <b id=\"k\">lido<i>caine</i></b> 10&nbsp;mL&mdash;see <a href='g.html'>the guide</a><sup><a href=\"#n1\">1</a></sup>.\n\
<p>If a < b then<br>stop &foo; now\n<ul><li>One item<li>Two <code>x = 1</code> items<ul><li>Deep</ul></ul>\n<pre>keep this</pre><script>if (a < b) { \"</p>\" }</script>\n\
<div>Loose words<p>In block</p>12.5</div><table><tr><td>Dose<td>5 mg</table><p class=\"notranslate\">Brand</p></body></html>\n";

    fn text(ns: &[Node]) -> String {
        let mut s = String::new();
        write_nodes(ns, &mut s);
        s
    }

    #[test]
    fn a_page_is_read_as_browsers_do_and_kept_byte_for_byte() {
        let n = parse_page(PAGE);
        assert_eq!(text(&n), PAGE);
        let mut v = Vec::new();
        let same = walk_page(&n, &mut |t| { v.push(t.to_string()); None }, false);
        assert_eq!(text(&same), PAGE);
        assert_eq!(
            v,
            [
                "Chest tubes", "Chest & tube", "Give <1>lido</1><2>caine</2> 10 mL—see <3>the guide</3><4>.", "If a < b then<1>stop <2> now", "One item",
                "Two <1> items", "Deep", "Loose words", "In block", "Dose", "5 mg"
            ]
        );
        for bad in ["", "<", "<p", "a<b>c</i></b", "<p><table></p><td>x", "é<ü>", "<a href=\"x>y"] {
            assert_eq!(text(&parse_page(bad)), bad);
        }
    }

    #[test]
    fn the_translation_goes_back_into_the_page() {
        let w = Word::page(PAGE);
        let vi = |t: &str| match t {
            "Chest tubes" => Some("Dẫn lưu".to_string()),
            t if t.starts_with("Give") => Some("Xem <3>hướng dẫn</3><4>, tiêm <1>lido</1><2>cain</2> 10 mL <tối đa>.".into()),
            "Deep" => Some("Sâu & rộng".into()),
            _ => None,
        };
        let all = w.passages();
        let s = String::from_utf8(w.join(&|i, _| vi(&all[i]), false, "vi").unwrap().unwrap()).unwrap();
        assert!(s.contains("<html lang=\"vi\" class=a>") && s.contains("<title>Dẫn lưu</title>"), "{s}");
        assert!(s.contains("<p>Xem <a href='g.html'>hướng dẫn</a><sup><a href=\"#n1\">1</a></sup>, tiêm <b id=\"k\">lido</b><b><i>cain</i></b> 10 mL &lt;tối đa&gt;."), "{s}");
        assert!(s.contains("<li>Sâu &amp; rộng</ul></ul>") && s.contains("If a < b then<br>stop &foo; now") && s.contains("{ \"</p>\" }"));
        let s = String::from_utf8(Word::page("<p>One <img src=a> two</p>").join(&|_, _| Some("Một <1> hai".into()), true, "vi").unwrap().unwrap()).unwrap();
        assert_eq!(s, "<p>One <img src=a> two<br/>Một  hai</p>");
    }

    #[test]
    fn an_epub_is_read_in_the_order_of_the_book() {
        let mk = super::super::tests::entry;
        let x = |b: &str| format!("<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"en\"><body>{b}</body></html>");
        let mut first = mk("mimetype", "");
        (first.method, first.data) = (0, b"application/epub+zip".to_vec());
        let b = zip(&[
            first,
            mk("META-INF/container.xml", "<container><rootfiles><rootfile full-path=\"OEBPS/c.opf\"/></rootfiles></container>"),
            mk("OEBPS/c.opf", "<package><dc:language>en</dc:language><manifest><item id=\"b\" href=\"t/b%201.xhtml\"/><item id=\"a\" href=\"t/a.xhtml\"/></manifest><spine><itemref idref=\"b\"/><itemref idref=\"a\"/></spine></package>"),
            mk("OEBPS/t/a.xhtml", &x("<p>Second<a id=\"p2\"/> chapter</p>")),
            mk("OEBPS/t/b 1.xhtml", &x("<p>First chapter</p>")),
            mk("OEBPS/toc.ncx", "<ncx><navLabel><text>First chapter</text></navLabel></ncx>"),
        ]);
        let w = Word::open(&b, Kind::Epub).unwrap();
        assert_eq!(w.passages(), ["First chapter", "Second chapter", "First chapter"]);
        let out = w.join(&|i, _| Some(format!("Chương {i}")), false, "vi").unwrap().unwrap();
        assert_eq!(&out[30..58], b"mimetypeapplication/epub+zip");
        let e = unzip(&out).unwrap();
        let t: Vec<String> = e[2..].iter().map(|e| e.text().unwrap()).collect();
        assert!(t[0].contains("<dc:language>vi</dc:language>"));
        assert!(t[1].contains("<p><a id=\"p2\"/>Chương 1</p>") && t[1].contains("xml:lang=\"vi\"") && t[2].contains("Chương 0") && t[3].contains("<text>Chương 2</text>"), "{t:?}");
    }
}
