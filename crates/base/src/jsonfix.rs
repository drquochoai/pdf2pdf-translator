//! Reading JSON from models that do not write perfect JSON.
//!
//! Big models with a JSON mode return clean JSON. Small open models (Gemma,
//! 8B–30B models on Ollama/OpenRouter) often wrap it in markdown, add a
//! sentence around it, leave trailing commas, write raw line breaks inside
//! strings, use Python's True/None, or stop in the middle of the last block
//! when the answer is long. Every one of these is repaired here instead of
//! throwing the whole page away (and paying for another request).
//!
//! Also: [`skeleton`] turns a response schema into a short example of the
//! exact shape, which small models follow far better than a JSON Schema.

use serde_json::{json, Map, Value};

/// Parse a model's text answer as JSON, repairing what can be repaired.
/// A bare array is returned as `{"blocks": [...]}`.
pub fn parse_lenient(text: &str) -> Result<Value, String> {
    let body = cut_out(text);
    if body.is_empty() {
        return Err("không có JSON trong câu trả lời".into());
    }
    let first_err = match serde_json::from_str::<Value>(body) {
        Ok(v) => return Ok(wrap(v)),
        Err(e) => e.to_string(),
    };
    let fixed = repair(body);
    if let Ok(v) = serde_json::from_str::<Value>(&fixed) {
        return Ok(wrap(v));
    }
    // Cut short: keep every finished object, drop the unfinished last one (a
    // half-written sentence must not reach the book), close what is open.
    let mut end = fixed.len();
    for _ in 0..200 {
        let Some(i) = fixed[..end].rfind('}') else {
            break;
        };
        let closed = close_open(&fixed[..=i]);
        if let Ok(v) = serde_json::from_str::<Value>(&closed) {
            return Ok(wrap(v));
        }
        end = i;
    }
    Err(first_err)
}

fn wrap(v: Value) -> Value {
    match v {
        Value::Array(a) => json!({ "blocks": a }),
        other => other,
    }
}

/// The JSON part of an answer: inside a ```json fence if there is one, from
/// the first `{` or `[` to its matching end (or to the end when cut short).
fn cut_out(text: &str) -> &str {
    let mut t = text.trim().trim_start_matches('\u{feff}');
    if let Some(i) = t.find("```") {
        let after = &t[i + 3..];
        let after = after
            .strip_prefix("json")
            .or_else(|| after.strip_prefix("JSON"))
            .unwrap_or(after);
        t = match after.find("```") {
            Some(j) => &after[..j],
            None => after,
        };
    }
    let start = match (t.find('{'), t.find('[')) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        _ => return "",
    };
    let t = &t[start..];
    // Matching end, aware of strings.
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, c) in t.char_indices() {
        if in_str {
            match c {
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return &t[..=i];
                }
            }
            _ => {}
        }
    }
    t
}

/// Fix what small models get wrong, outside and inside strings.
fn repair(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let (mut in_str, mut esc) = (false, false);
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            match c {
                _ if esc => {
                    esc = false;
                    out.push(c);
                }
                '\\' => {
                    esc = true;
                    out.push(c);
                }
                '"' | '\u{201d}' => {
                    // A quote inside the text that was not escaped: the string goes on
                    // if what follows is not `,` `}` `]` `:` (after spaces).
                    let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                    if matches!(next, Some(',' | '}' | ']' | ':') | None) {
                        in_str = false;
                        out.push('"');
                    } else if c == '"' {
                        out.push_str("\\\"");
                    } else {
                        out.push(c);
                    }
                }
                '\n' => out.push_str("\\n"),
                '\r' => {}
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {}
                _ => out.push(c),
            }
            i += 1;
            continue;
        }
        match c {
            '"' | '\u{201c}' | '\u{201d}' => {
                in_str = true;
                out.push('"');
            }
            ',' => {
                // Trailing comma before a closing bracket.
                let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                if !matches!(next, Some('}' | ']')) {
                    out.push(',');
                }
            }
            c if c.is_ascii_alphabetic() => {
                let word: String = chars[i..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
                    .collect();
                let n = word.chars().count();
                out.push_str(match word.as_str() {
                    "True" => "true",
                    "False" => "false",
                    "None" | "undefined" | "NaN" => "null",
                    w => w,
                });
                i += n;
                continue;
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// Close an answer that stopped in the middle: end the open string, drop a
/// dangling key or comma, then close every open `[` and `{`.
fn close_open(s: &str) -> String {
    let mut stack = Vec::new();
    let (mut in_str, mut esc) = (false, false);
    for c in s.chars() {
        if in_str {
            match c {
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' => {
                stack.pop();
            }
            _ => {}
        }
    }
    let mut out = s.to_string();
    if in_str {
        out.push('"');
    }
    let trimmed = out.trim_end().trim_end_matches([',', ':']).to_string();
    let mut out = trimmed;
    while let Some(c) = stack.pop() {
        out.push(c);
    }
    out
}

/// A short example of the exact JSON shape a schema asks for (placeholders as
/// values). Small models copy an example far more reliably than they read a
/// JSON Schema.
pub fn skeleton(schema: &Value) -> Value {
    skel(schema, "")
}

fn skel(s: &Value, name: &str) -> Value {
    let ty = s["type"].as_str().unwrap_or("").to_uppercase();
    match ty.as_str() {
        "OBJECT" => {
            let mut m = Map::new();
            let order: Vec<String> = s["propertyOrdering"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_else(|| {
                    s["properties"]
                        .as_object()
                        .map(|o| o.keys().cloned().collect())
                        .unwrap_or_default()
                });
            for k in order {
                if let Some(p) = s["properties"].get(&k) {
                    m.insert(k.clone(), skel(p, &k));
                }
            }
            Value::Object(m)
        }
        "ARRAY" => {
            if name == "box_2d" {
                json!([120, 80, 168, 492])
            } else {
                json!([skel(&s["items"], name)])
            }
        }
        "STRING" => match s["enum"].as_array() {
            Some(e) => Value::String(
                e.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join("|"),
            ),
            None => Value::String(match name {
                "text" => "…".into(),
                "vi" => "thuật ngữ đích".into(),
                "src" => "source term".into(),
                _ => "…".into(),
            }),
        },
        "INTEGER" | "NUMBER" => json!(match name {
            "lines" => 2,
            "src_chars" => 140,
            "page" => 1,
            "id" => 0,
            _ => 0,
        }),
        "BOOLEAN" => json!(false),
        _ => Value::Null,
    }
}

/// The format rules every model gets when it has no JSON mode.
pub fn format_rules(schema: &Value) -> String {
    format!(
        "OUTPUT FORMAT (strict, a program reads it):\n\
- Reply with ONE JSON object only: no markdown fences, no words before or after it.\n\
- Double quotes around every key and every string. Inside a string write a double quote as \\\" and a line break as \\n.\n\
- No trailing commas, no comments. Use exactly the keys of the example, in that order; every item has all of them.\n\
- Where the example shows a|b|c, write ONE of those words.\n\
Example of the exact shape (the values are placeholders, replace them):\n{}",
        skeleton(schema)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_what_small_models_write() {
        // Markdown fence, chatter, trailing comma, Python booleans, raw newline.
        let t = "Sure! Here is the JSON:\n```json\n{\"blocks\": [{\"text\": \"Dòng 1\nDòng 2\", \"bold\": True,},]}\n```\nHope it helps.";
        let v = parse_lenient(t).unwrap();
        assert_eq!(v["blocks"][0]["text"], "Dòng 1\nDòng 2");
        assert_eq!(v["blocks"][0]["bold"], true);
        // An unescaped quote inside the text.
        let v = parse_lenient(
            r#"{"blocks":[{"text":"gọi là "lòng thật" của mạch","kind":"paragraph"}]}"#,
        )
        .unwrap();
        assert_eq!(v["blocks"][0]["text"], "gọi là \"lòng thật\" của mạch");
        // A bare array.
        let v = parse_lenient(r#"[{"text":"a"}]"#).unwrap();
        assert_eq!(v["blocks"][0]["text"], "a");
        // Smart quotes from a chat model.
        let v = parse_lenient("{\u{201c}a\u{201d}: 1}").unwrap();
        assert_eq!(v["a"], 1);
    }

    #[test]
    fn keeps_the_finished_blocks_of_a_cut_answer() {
        let t = r#"{"blocks":[{"box_2d":[1,2,3,4],"text":"một"},{"box_2d":[5,6,7,8],"text":"hai"},{"box_2d":[9,10"#;
        let v = parse_lenient(t).unwrap();
        let b = v["blocks"].as_array().unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b[1]["text"], "hai");
        let t = r#"{"blocks":[{"box_2d":[1,2,3,4],"text":"một"},{"box_2d":[5,6,7,8],"text":"đang viết dở"#;
        let v = parse_lenient(t).unwrap();
        let b = v["blocks"].as_array().unwrap();
        assert_eq!(b.len(), 1, "the half-written block is dropped");
        assert_eq!(b[0]["text"], "một");
    }

    #[test]
    fn nothing_to_read_is_an_error() {
        assert!(parse_lenient("I cannot help with that.").is_err());
    }

    #[test]
    fn skeleton_shows_the_shape() {
        let s = skeleton(&crate::page::response_schema());
        let b = &s["blocks"][0];
        assert_eq!(b["box_2d"].as_array().unwrap().len(), 4);
        assert!(b["kind"].as_str().unwrap().contains("paragraph|"));
        assert_eq!(b["terms"][0]["src"], "source term");
        let keys: Vec<&String> = b.as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "box_2d", "order kept");
    }
}
