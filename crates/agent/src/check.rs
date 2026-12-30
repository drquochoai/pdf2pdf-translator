//! Local checks of an answer: nothing here asks the AI.

/// Numbers of a text, with decimal and thousands marks removed, so that
/// "0.5" = "0,5" and "1,000" = "1.000" (Vietnamese writes decimals with a comma).
pub fn numbers(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() {
            let mut n = String::new();
            while i < c.len() {
                if c[i].is_ascii_digit() {
                    n.push(c[i]);
                } else if (c[i] == '.' || c[i] == ',')
                    && i + 1 < c.len()
                    && c[i + 1].is_ascii_digit()
                    && !n.is_empty()
                {
                    // separator inside a number: dropped
                } else {
                    break;
                }
                i += 1;
            }
            out.push(n);
        } else {
            i += 1;
        }
    }
    out.sort();
    out
}

/// Digits a PDF prints apart ("[7 4 , 77 ]", "4 . 2 6") put together again.
/// Only single digits: "5 10" stays two numbers.
fn unspaced(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let alone = |i: usize| c[i].is_ascii_digit() && !(i > 0 && c[i - 1].is_ascii_digit()) && !c.get(i + 1).is_some_and(|x| x.is_ascii_digit());
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        out.push(c[i]);
        if alone(i) {
            let mut j = i + 1;
            while j < c.len() && c[j] == ' ' {
                j += 1;
            }
            // "4 . 2": the point is spaced out as well.
            if j > i + 1 && j + 2 < c.len() && matches!(c[j], '.' | ',') && c[j + 1] == ' ' && alone(j + 2) {
                out.push(c[j]);
                j += 2;
            }
            if j > i + 1 && j < c.len() && alone(j) {
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Small numbers written as words, months included ("May 25" → "25/5").
const WORDS: [(&str, &str); 12] = [
    ("1", "one first once january jan một nhất đầu"),
    ("2", "two second twice february feb hai nhì đôi"),
    ("3", "three third march mar ba"),
    ("4", "four fourth april apr bốn tư"),
    ("5", "five fifth may năm"),
    ("6", "six sixth june jun sáu"),
    ("7", "seven seventh july jul bảy"),
    ("8", "eight eighth august aug tám"),
    ("9", "nine ninth september sep sept chín"),
    ("10", "ten tenth october oct mười"),
    ("11", "eleven eleventh november nov"),
    ("12", "twelve twelfth december dec"),
];

/// Takes from `nums` the numbers that `text` says in words (each word once).
fn drop_spelled(nums: &mut Vec<String>, text: &str) {
    let low = text.to_lowercase();
    let mut words: Vec<&str> = low.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    nums.retain(|n| {
        let n = if n.len() == 2 { n.trim_start_matches('0') } else { n.as_str() };
        let Some((_, names)) = WORDS.iter().find(|w| w.0 == n) else { return true };
        match words.iter().position(|w| names.split(' ').any(|x| x == *w)) {
            Some(i) => {
                words.remove(i);
                false
            }
            None => true,
        }
    });
}

/// Numbers the translation lost or invented (sorted multisets compared). The
/// same value written another way (a word, a month, digits printed apart) is
/// no difference: asking the AI again would only cost tokens.
pub fn number_diff(src: &str, dst: &str) -> Option<String> {
    let first = raw_diff(src, dst)?;
    let (mut missing, mut extra) = first.clone();
    if src.contains(' ') && raw_diff(&unspaced(src), &unspaced(dst)).is_none() {
        return None;
    }
    drop_spelled(&mut missing, dst);
    drop_spelled(&mut extra, src);
    if missing.is_empty() && extra.is_empty() {
        return None;
    }
    Some(format!("thiếu {:?}, thừa {:?}", first.0, first.1))
}

fn raw_diff(src: &str, dst: &str) -> Option<(Vec<String>, Vec<String>)> {
    let (a, b) = (numbers(src), numbers(dst));
    if a == b {
        return None;
    }
    let mut missing = a.clone();
    for x in &b {
        if let Some(p) = missing.iter().position(|y| y == x) {
            missing.remove(p);
        }
    }
    let mut extra = b;
    for x in &a {
        if let Some(p) = extra.iter().position(|y| y == x) {
            extra.remove(p);
        }
    }
    Some((missing, extra))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_and_thousands_match_across_languages() {
        assert_eq!(
            number_diff("0.5 mg, 1,000 IU, p < 0.05", "0,5 mg, 1.000 IU, p < 0,05"),
            None
        );
    }

    #[test]
    fn lost_dose_is_reported() {
        assert!(number_diff("Aspirin 81 mg", "Aspirin mỗi ngày").is_some());
    }

    #[test]
    fn the_same_value_written_another_way_is_fine() {
        for (a, b) in [
            ("[7 4, 77 ] 8–10 mm", "[74, 77] 8–10 mm"),
            ("C H A P T E R 4 . 2 6", "CHƯƠNG 4.26"),
            ("May 25, 2010", "25/5/2010"),
            ("at the eighth and ninth vertebrae", "ngang đốt sống 8 và 9"),
            ("half of the 1st dose", "một nửa liều đầu tiên"),
        ] {
            assert_eq!(number_diff(a, b), None, "{a}");
        }
        for (a, b) in [
            ("Give 5 mg twice daily", "Cho 2 mg hai lần mỗi ngày"),
            ("Give 5 mg", "Cho 50 mg"),
            ("5 10 mg tablets", "510 mg"),
            ("in 2 divided doses of 1 g", "chia liều 1 g"),
            ("10 mg once", "1 mg một lần"),
            ("0.5 mg", "5 mg"),
        ] {
            assert!(number_diff(a, b).is_some(), "{a}");
        }
    }

    /// Measure on real books: PAIRS = a JSON list of [source, translation].
    #[test]
    #[ignore]
    fn measure_pairs() {
        let v: Vec<(String, String)> = serde_json::from_slice(&std::fs::read(std::env::var("PAIRS").unwrap()).unwrap()).unwrap();
        println!("{} of {} still differ", v.iter().filter(|x| number_diff(&x.0, &x.1).is_some()).count(), v.len());
    }

    #[test]
    fn sentence_end_dot_is_not_a_decimal() {
        assert_eq!(numbers("Figure 3. Next"), vec!["3"]);
    }
}
