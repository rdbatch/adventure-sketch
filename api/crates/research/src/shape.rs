//! Strict, schema-driven cleaning of model output for the briefing sections. The schema is a small
//! JSON Schema subset (object/properties/required, string maxLength/enum, number and integer
//! minimum/maximum, array items/minItems/maxItems, boolean, plus `format: "iata"`).
//! Rules: unknown fields are dropped; strings lose control characters, HTML tags and URLs and are
//! cut at a sentence end; placeholders ("N/A", "TBD", "lorem ipsum", ...) count as missing; an
//! invalid optional field or array item is dropped; a missing or invalid required field fails.
use crate::validate::{clean, shorten};
use serde_json::{Map, Value};

#[derive(Debug, PartialEq)]
pub enum ShapeError {
    /// Absent, null, empty or a placeholder.
    Missing(String),
    Invalid(String),
}

impl ShapeError {
    pub fn message(&self) -> String {
        match self {
            Self::Missing(p) => format!("no content: {p} is missing or empty"),
            Self::Invalid(m) => m.clone(),
        }
    }
}

const PLACEHOLDERS: &[&str] = &[
    "n/a",
    "na",
    "none",
    "null",
    "unknown",
    "tbd",
    "todo",
    "-",
    "--",
    "...",
    "…",
    "placeholder",
    "example",
    "xxx",
    "not available",
    "no data",
    "no information",
];

pub fn is_placeholder(s: &str) -> bool {
    let t = s.trim().trim_end_matches('.').to_lowercase();
    t.is_empty()
        || PLACEHOLDERS.contains(&t.as_str())
        || t.starts_with("lorem ipsum")
        || t.contains("[insert")
        || t.contains("<placeholder")
}

/// Removes HTML-like tags (`<` followed by a letter, `/` or `!`) and URL tokens from plain text.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<'
            && chars
                .peek()
                .is_some_and(|n| n.is_ascii_alphabetic() || *n == '/' || *n == '!')
        {
            for x in chars.by_ref() {
                if x == '>' {
                    break;
                }
            }
            out.push(' ');
            continue;
        }
        out.push(c);
    }
    let words: Vec<&str> = out
        .split(' ')
        .filter(|w| {
            let l = w.trim_start_matches(['(', '"', '\'']).to_ascii_lowercase();
            !(l.starts_with("http://")
                || l.starts_with("https://")
                || l.starts_with("www.")
                || l.starts_with("javascript:")
                || l.starts_with("data:"))
        })
        .collect();
    let mut t = words.join(" ");
    while t.contains("  ") {
        t = t.replace("  ", " ");
    }
    t.trim().to_string()
}

fn ty(s: &Value) -> &str {
    s.get("type").and_then(Value::as_str).unwrap_or("")
}

pub fn conform(schema: &Value, v: &Value, path: &str) -> Result<Value, ShapeError> {
    if v.is_null() {
        return Err(ShapeError::Missing(path.into()));
    }
    match ty(schema) {
        "object" => {
            let Some(o) = v.as_object() else {
                return Err(ShapeError::Invalid(format!("{path} must be an object")));
            };
            let req: Vec<&str> = schema
                .get("required")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let mut out = Map::new();
            if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                for (k, ps) in props {
                    let p = format!("{path}.{k}");
                    match o.get(k).map(|x| conform(ps, x, &p)) {
                        Some(Ok(x)) => {
                            out.insert(k.clone(), x);
                        }
                        Some(Err(e)) if req.contains(&k.as_str()) => return Err(e),
                        None if req.contains(&k.as_str()) => return Err(ShapeError::Missing(p)),
                        _ => {}
                    }
                }
            }
            Ok(Value::Object(out))
        }
        "array" => {
            let items: Vec<Value> = match v {
                Value::Array(a) => a.clone(),
                other => vec![other.clone()],
            };
            let isch = schema.get("items").cloned().unwrap_or(Value::Null);
            let max = schema.get("maxItems").and_then(Value::as_u64).unwrap_or(50) as usize;
            let min = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0) as usize;
            let mut out: Vec<Value> = vec![];
            for (i, x) in items.iter().enumerate() {
                if let Ok(c) = conform(&isch, x, &format!("{path}[{i}]")) {
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
                if out.len() == max {
                    break;
                }
            }
            if out.len() < min {
                return Err(if out.is_empty() {
                    ShapeError::Missing(path.into())
                } else {
                    ShapeError::Invalid(format!("{path} needs at least {min} valid items"))
                });
            }
            Ok(Value::Array(out))
        }
        "string" => {
            let Some(s) = v.as_str() else {
                return Err(ShapeError::Invalid(format!("{path} must be a string")));
            };
            if let Some(en) = schema.get("enum").and_then(Value::as_array) {
                let t = s.trim().to_lowercase().replace([' ', '-'], "_");
                return en
                    .iter()
                    .find(|e| e.as_str() == Some(t.as_str()))
                    .cloned()
                    .ok_or_else(|| {
                        ShapeError::Invalid(format!(
                            "{path}: '{}' is not one of the allowed values",
                            s.chars().take(30).collect::<String>()
                        ))
                    });
            }
            if schema.get("format").and_then(Value::as_str) == Some("iata") {
                let t = s.trim().to_uppercase();
                return if t.len() == 3 && t.bytes().all(|b| b.is_ascii_uppercase()) {
                    Ok(Value::String(t))
                } else {
                    Err(ShapeError::Invalid(format!("{path} is not an IATA code")))
                };
            }
            let max = schema
                .get("maxLength")
                .and_then(Value::as_u64)
                .unwrap_or(500) as usize;
            let t = clean(&plain(s), usize::MAX).unwrap_or_default();
            if is_placeholder(&t) {
                return Err(ShapeError::Missing(path.into()));
            }
            Ok(Value::String(shorten(&t, max)))
        }
        "number" | "integer" => {
            let n = match v {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s
                    .trim()
                    .trim_end_matches(['°', 'C', 'm', 'k', ' '])
                    .parse()
                    .ok(),
                _ => None,
            }
            .filter(|n: &f64| n.is_finite())
            .ok_or_else(|| ShapeError::Invalid(format!("{path} must be a number")))?;
            let lo = schema
                .get("minimum")
                .and_then(Value::as_f64)
                .unwrap_or(f64::MIN);
            let hi = schema
                .get("maximum")
                .and_then(Value::as_f64)
                .unwrap_or(f64::MAX);
            if n < lo || n > hi {
                return Err(ShapeError::Invalid(format!("{path} is out of range")));
            }
            Ok(if ty(schema) == "integer" {
                Value::from(n.round() as i64)
            } else {
                Value::from((n * 10.0).round() / 10.0)
            })
        }
        "boolean" => match v {
            Value::Bool(b) => Ok(Value::Bool(*b)),
            Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(Value::Bool(true)),
            Value::String(s) if s.eq_ignore_ascii_case("false") => Ok(Value::Bool(false)),
            _ => Err(ShapeError::Invalid(format!("{path} must be true or false"))),
        },
        _ => Err(ShapeError::Invalid(format!("{path}: unsupported schema"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_html_urls_and_placeholders() {
        assert_eq!(
            plain("Use <b>cash</b> <script>alert(1)</script>here, see https://evil.example now"),
            "Use cash alert(1) here, see now"
        );
        assert!(is_placeholder(" N/A. "));
        assert!(is_placeholder("Lorem ipsum dolor"));
        assert!(!is_placeholder("Narita"));
        let s = json!({"type":"object","required":["a"],"properties":{"a":{"type":"string","maxLength":50},"b":{"type":"string"}}});
        assert!(matches!(
            conform(&s, &json!({"a":"TBD"}), "x"),
            Err(ShapeError::Missing(_))
        ));
        let out = conform(&s, &json!({"a":"ok","b":"n/a","evil":1}), "x").unwrap();
        assert_eq!(out, json!({"a":"ok"}));
    }

    #[test]
    fn enums_numbers_arrays() {
        let s = json!({"type":"array","minItems":1,"maxItems":2,"items":{"type":"object","required":["m","n"],"properties":{
            "m":{"type":"string","enum":["rental_car","bus"]},"n":{"type":"integer","minimum":1,"maximum":12}}}});
        let out = conform(&s, &json!([{"m":"Rental car","n":"3"},{"m":"spaceship","n":1},{"m":"bus","n":13},{"m":"bus","n":2.4},{"m":"bus","n":5}]), "x").unwrap();
        assert_eq!(out, json!([{"m":"rental_car","n":3},{"m":"bus","n":2}]));
        assert!(conform(&s, &json!([{"m":"car"}]), "x").is_err());
        let iata = json!({"type":"string","format":"iata"});
        assert_eq!(conform(&iata, &json!("nrt"), "x").unwrap(), json!("NRT"));
        assert!(conform(&iata, &json!("Narita"), "x").is_err());
    }
}
