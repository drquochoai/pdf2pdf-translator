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

/// Numbers the translation lost or invented (sorted multisets compared).
pub fn number_diff(src: &str, dst: &str) -> Option<String> {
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
    Some(format!("thiếu {missing:?}, thừa {extra:?}"))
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
    fn sentence_end_dot_is_not_a_decimal() {
        assert_eq!(numbers("Figure 3. Next"), vec!["3"]);
    }
}
