//! Strict schema for model output. The model is untrusted and the result is cached for all users:
//! unknown fields are dropped, strings are capped and stripped of control characters, enums must match,
//! and sources must be http(s) URLs the agent actually saw (search hit or fetched page).
use crate::{Acceptance, CardAcceptance, PaymentData, ResearchError, Source};
use serde_json::Value;
use std::collections::HashSet;

pub const MAX_TEXT: usize = 1000;
pub const MAX_TITLE: usize = 200;
pub const MAX_URL: usize = 2048;
pub const MAX_SOURCES: usize = 10;

fn bad<T>(m: impl Into<String>) -> Result<T, ResearchError> {
    Err(ResearchError::Invalid(m.into()))
}

/// Remove control characters (keep `\n`), trim, cap at `max` chars. None when empty.
pub fn clean(s: &str, max: usize) -> Option<String> {
    let t: String = s
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    let t: String = t.trim().chars().take(max).collect();
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Cap `s` at `max` chars without leaving a cut-off sentence: keep whole sentences up to the last
/// sentence end below the cap. shortcut: with no sentence end in range, cut at the last space (or hard
/// cut for text without spaces) and add "…"; upgrade if a real sentence splitter is needed.
pub fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: Vec<char> = s.chars().take(max).collect();
    let next = s.chars().nth(max);
    let is_end = |c: char| matches!(c, '.' | '!' | '?' | '。' | '！' | '？');
    // A sentence end counts when whitespace follows it, or it is CJK, or it is the last kept char
    // and the next char is whitespace.
    let mut cut = None;
    for i in (0..head.len()).rev() {
        if !is_end(head[i]) {
            continue;
        }
        let after = head.get(i + 1).copied().or(next);
        if after.is_none_or(|c| c.is_whitespace()) || !head[i].is_ascii() {
            cut = Some(i + 1);
            break;
        }
    }
    if let Some(n) = cut {
        return head[..n].iter().collect::<String>().trim().to_string();
    }
    let room = &head[..max.saturating_sub(1)];
    let n = room
        .iter()
        .rposition(|c| c.is_whitespace())
        .unwrap_or(room.len());
    let t: String = room[..n].iter().collect();
    let t = t.trim_end_matches(|c: char| c.is_whitespace() || ",;:-".contains(c));
    format!("{t}…")
}

fn text(v: &Value, key: &str, max: usize) -> Result<Option<String>, ResearchError> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(clean(s, usize::MAX).map(|t| shorten(&t, max))),
        Some(_) => bad(format!("{key} must be a string")),
    }
}

fn acceptance(v: &Value, key: &str) -> Result<Acceptance, ResearchError> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(Acceptance::Unknown),
        Some(Value::String(s)) => match s.trim().to_lowercase().as_str() {
            "widespread" => Ok(Acceptance::Widespread),
            "common" => Ok(Acceptance::Common),
            "limited" => Ok(Acceptance::Limited),
            "rare" => Ok(Acceptance::Rare),
            "unknown" => Ok(Acceptance::Unknown),
            other => bad(format!(
                "{key}: '{}' is not one of widespread|common|limited|rare|unknown",
                other.chars().take(30).collect::<String>()
            )),
        },
        Some(_) => bad(format!("{key} must be a string")),
    }
}

/// The model's `sources` as a list of items (objects or URL strings). Tolerates what models really send:
/// a JSON array, a single object, a JSON-encoded array in a string, or URLs in one string.
/// None when `sources` is absent or of another type.
fn source_items(v: Option<&Value>) -> Option<Vec<Value>> {
    match v? {
        Value::Array(a) => Some(a.clone()),
        Value::Object(_) => Some(vec![v?.clone()]),
        Value::String(t) => match serde_json::from_str::<Value>(t.trim()) {
            Ok(Value::Array(a)) => Some(a),
            Ok(o @ Value::Object(_)) => Some(vec![o]),
            _ => Some(
                t.split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|x| !x.is_empty())
                    .map(|x| Value::String(x.to_string()))
                    .collect(),
            ),
        },
        _ => None,
    }
}

/// Short reason code for logs, from a validation message. No secrets, no model text.
pub fn reason_code(msg: &str) -> &'static str {
    if msg.starts_with("sources must be") {
        "sources_missing"
    } else if msg.starts_with("at least one source") {
        "sources_not_seen"
    } else if msg.contains("is not one of") {
        "bad_enum"
    } else if msg.starts_with("no holiday data") {
        "no_data"
    } else if msg.starts_with("no content") {
        "no_content"
    } else if msg.contains("must be a string") || msg.contains("must be an object") {
        "bad_type"
    } else if msg.contains("cut off") {
        "cut_off"
    } else {
        "other"
    }
}

/// Canonical form used to compare source URLs with observed URLs.
pub fn norm_url(u: &str) -> Option<String> {
    let p = url::Url::parse(u).ok()?;
    if !matches!(p.scheme(), "http" | "https") {
        return None;
    }
    // Same page whether the model (or a redirect) wrote http or https, with or without www, a fragment or a final slash.
    let host = p.host_str()?.trim_start_matches("www.").to_string();
    let port = p.port().map(|p| format!(":{p}")).unwrap_or_default();
    // An empty query (`page.pdf?`, seen in AgentCore hits) is the same page as no query.
    let q = p
        .query()
        .filter(|q| !q.is_empty())
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    Some(
        format!("{host}{port}{}{q}", p.path())
            .trim_end_matches('/')
            .to_string(),
    )
}

/// The `sources` of a result: URLs the agent saw (search hit or fetched page), at most 10, deduplicated.
pub fn sources(v: &Value, observed: &HashSet<String>) -> Result<Vec<Source>, ResearchError> {
    let Some(raw) = source_items(v.get("sources")) else {
        return bad("sources must be an array with at least one URL");
    };
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for s in &raw {
        let (u, title_v) = match s {
            Value::String(u) => (u.as_str(), None),
            Value::Object(_) => {
                let Some(u) = ["url", "uri", "link", "href"]
                    .iter()
                    .find_map(|k| s.get(*k).and_then(Value::as_str))
                else {
                    continue;
                };
                (u, s.get("title").and_then(Value::as_str))
            }
            _ => continue,
        };
        if u.len() > MAX_URL {
            continue;
        }
        let Some(n) = norm_url(u) else { continue };
        if !observed.contains(&n) || !seen.insert(n) {
            continue;
        }
        let title = title_v.and_then(|t| clean(t, MAX_TITLE));
        sources.push(Source {
            url: u.to_string(),
            title,
        });
        if sources.len() == MAX_SOURCES {
            break;
        }
    }
    if sources.is_empty() {
        return bad("at least one source URL that you found with search or fetch is required");
    }
    Ok(sources)
}

/// `observed`: normalized URLs from search results and fetched pages.
pub fn validate(v: &Value, observed: &HashSet<String>) -> Result<PaymentData, ResearchError> {
    if !v.is_object() {
        return bad("result must be an object");
    }
    let cash_usage = text(v, "cashUsage", MAX_TEXT)?;
    let tips = text(v, "tips", MAX_TEXT)?;
    let empty = Value::Null;
    let cards = v.get("cardAcceptance").unwrap_or(&empty);
    if !cards.is_null() && !cards.is_object() {
        return bad("cardAcceptance must be an object");
    }
    let card_acceptance = CardAcceptance {
        visa: acceptance(cards, "visa")?,
        mastercard: acceptance(cards, "mastercard")?,
        amex: acceptance(cards, "amex")?,
        notes: if cards.is_object() {
            text(cards, "notes", MAX_TEXT)?
        } else {
            None
        },
    };
    let sources = sources(v, observed)?;
    if cash_usage.is_none() && tips.is_none() && card_acceptance.notes.is_none() {
        return bad("no content: fill cashUsage, tips or cardAcceptance.notes");
    }
    Ok(PaymentData {
        cash_usage,
        card_acceptance,
        tips,
        sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn seen(urls: &[&str]) -> HashSet<String> {
        urls.iter().filter_map(|u| norm_url(u)).collect()
    }

    #[test]
    fn accepts_good_output_and_drops_unknown_fields() {
        let v = json!({"cashUsage":"Cash is common.","cardAcceptance":{"visa":"widespread","amex":"limited","evil":"x"},
            "tips":"No tipping.","isAdmin":true,"sources":[{"url":"https://a.example/x","title":"A","extra":1}]});
        let d = validate(&v, &seen(&["https://a.example/x"])).unwrap();
        assert_eq!(d.card_acceptance.mastercard, Acceptance::Unknown);
        assert_eq!(d.card_acceptance.amex, Acceptance::Limited);
        let out = serde_json::to_value(&d).unwrap();
        assert!(out.get("isAdmin").is_none() && out["cardAcceptance"].get("evil").is_none());
        assert!(out["sources"][0].get("extra").is_none());
    }

    #[test]
    fn accepts_the_source_shapes_models_send() {
        let obs = seen(&["https://a.example/p", "https://b.example/q"]);
        let mk = |s: Value| json!({"cashUsage":"x","sources":s});
        for s in [
            json!(["https://a.example/p"]),
            json!({"url":"https://a.example/p"}),
            json!("https://a.example/p"),
            json!("https://a.example/p, https://b.example/q"),
            json!("[{\"url\":\"https://a.example/p\",\"title\":\"A\"}]"),
            json!([{"link":"https://a.example/p"}]),
        ] {
            assert!(validate(&mk(s.clone()), &obs).is_ok(), "{s}");
        }
        assert!(validate(&mk(json!(5)), &obs).is_err());
        assert!(validate(&mk(json!([])), &obs).is_err());
    }

    #[test]
    fn card_levels_ignore_case_and_spaces() {
        let v = json!({"cashUsage":"x","cardAcceptance":{"visa":" Limited ","amex":"RARE"},"sources":["https://a.example"]});
        let d = validate(&v, &seen(&["https://a.example"])).unwrap();
        assert_eq!(d.card_acceptance.visa, Acceptance::Limited);
        assert_eq!(d.card_acceptance.amex, Acceptance::Rare);
    }

    #[test]
    fn reason_codes() {
        assert_eq!(
            reason_code("sources must be an array with at least one URL"),
            "sources_missing"
        );
        assert_eq!(
            reason_code("at least one source URL that you found"),
            "sources_not_seen"
        );
        assert_eq!(reason_code("visa: 'x' is not one of a|b"), "bad_enum");
    }

    #[test]
    fn rejects_bad_enum() {
        let v = json!({"cashUsage":"x","cardAcceptance":{"visa":"everywhere"},"sources":[{"url":"https://a.example"}]});
        assert!(validate(&v, &seen(&["https://a.example"])).is_err());
    }

    #[test]
    fn requires_an_observed_http_source() {
        let mk = |u: &str| json!({"cashUsage":"x","sources":[{"url":u}]});
        let obs = seen(&["https://a.example/p"]);
        assert!(validate(&mk("https://a.example/p#frag"), &obs).is_ok());
        assert!(validate(&mk("https://evil.example/"), &obs).is_err()); // not seen by the agent
        assert!(validate(&mk("javascript:alert(1)"), &obs).is_err());
        assert!(validate(&json!({"cashUsage":"x"}), &obs).is_err());
        assert!(validate(&json!({"cashUsage":"x","sources":[]}), &obs).is_err());
    }

    #[test]
    fn caps_lengths_and_strips_control_chars() {
        let long = "a".repeat(5000);
        let v = json!({"cashUsage":format!("hi\u{0007}{long}"),"tips":"t","sources":[{"url":"https://a.example","title":long}]});
        let d = validate(&v, &seen(&["https://a.example"])).unwrap();
        let c = d.cash_usage.unwrap();
        assert!(c.chars().count() <= MAX_TEXT && c.ends_with('…'));
        assert!(!c.contains('\u{7}'));
        assert_eq!(
            d.sources[0].title.as_ref().unwrap().chars().count(),
            MAX_TITLE
        );
    }

    #[test]
    fn shortens_at_sentence_boundary() {
        let t = "Cash is common. ".repeat(100);
        let o = shorten(&t, 1000);
        assert!(o.chars().count() <= 1000 && o.ends_with("common."));
        // exact boundary: cap falls right after a period
        assert_eq!(shorten("Aaa. Bbb. Ccc.", 9), "Aaa. Bbb.");
        // short text untouched
        assert_eq!(shorten("Fine.", 1000), "Fine.");
    }

    #[test]
    fn shortens_without_sentence_end_at_word() {
        let t = "word ".repeat(400);
        let o = shorten(&t, 1000);
        assert!(o.chars().count() <= 1000 && o.ends_with("word…"));
        // abbreviations/decimals are not sentence ends
        let o = shorten(&format!("Costs 3.5 yen {}", "x".repeat(30)), 20);
        assert_eq!(o, "Costs 3.5 yen…");
    }

    #[test]
    fn shortens_unicode_safely() {
        let t = "現金はよく使われます。".repeat(200);
        let o = shorten(&t, 1000);
        assert!(o.chars().count() <= 1000 && o.ends_with('。'));
        let nospace = "あ".repeat(2000);
        let o = shorten(&nospace, 1000);
        assert_eq!(o.chars().count(), 1000);
        assert!(o.ends_with('…'));
        let e = format!("{}é😀", "a ".repeat(600));
        assert!(shorten(&e, 1000).chars().count() <= 1000);
    }

    #[test]
    fn caps_sources_at_ten_and_dedupes() {
        let urls: Vec<String> = (0..15).map(|i| format!("https://a.example/{i}")).collect();
        let obs: HashSet<String> = urls.iter().filter_map(|u| norm_url(u)).collect();
        let mut src: Vec<Value> = urls.iter().map(|u| json!({"url":u})).collect();
        src.push(json!({"url":urls[0]}));
        let d = validate(&json!({"tips":"t","sources":src}), &obs).unwrap();
        assert_eq!(d.sources.len(), 10);
    }

    #[test]
    fn rejects_non_object_and_empty_content() {
        assert!(validate(&json!("x"), &HashSet::new()).is_err());
        let obs = seen(&["https://a.example"]);
        assert!(validate(&json!({"sources":[{"url":"https://a.example"}]}), &obs).is_err());
    }
}
