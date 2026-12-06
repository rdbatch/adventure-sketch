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

fn text(v: &Value, key: &str, max: usize) -> Result<Option<String>, ResearchError> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(clean(s, max)),
        Some(_) => bad(format!("{key} must be a string")),
    }
}

fn acceptance(v: &Value, key: &str) -> Result<Acceptance, ResearchError> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(Acceptance::Unknown),
        Some(Value::String(s)) => match s.as_str() {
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

/// Canonical form used to compare source URLs with observed URLs.
pub fn norm_url(u: &str) -> Option<String> {
    let p = url::Url::parse(u).ok()?;
    if !matches!(p.scheme(), "http" | "https") {
        return None;
    }
    let mut p = p;
    p.set_fragment(None);
    Some(p.as_str().trim_end_matches('/').to_string())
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
    let raw = match v.get("sources") {
        Some(Value::Array(a)) => a,
        _ => return bad("sources must be an array with at least one URL"),
    };
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for s in raw {
        let Some(u) = s.get("url").and_then(Value::as_str) else {
            continue;
        };
        if u.len() > MAX_URL {
            continue;
        }
        let Some(n) = norm_url(u) else { continue };
        if !observed.contains(&n) || !seen.insert(n) {
            continue;
        }
        let title = s
            .get("title")
            .and_then(Value::as_str)
            .and_then(|t| clean(t, MAX_TITLE));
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
        assert_eq!(d.cash_usage.as_ref().unwrap().chars().count(), MAX_TEXT);
        assert!(!d.cash_usage.unwrap().contains('\u{7}'));
        assert_eq!(
            d.sources[0].title.as_ref().unwrap().chars().count(),
            MAX_TITLE
        );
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
