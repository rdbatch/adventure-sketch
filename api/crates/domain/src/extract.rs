//! Image extraction: the form schemas the server lets a vision model fill, and the sanitizer that
//! decides which model output reaches the client. No model output is trusted: only keys of the schema,
//! only strings, only values that pass the same checks as the matching create/update endpoint.
use crate::validate;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Largest accepted image, in bytes. Bedrock Converse accepts at most 3.75 MB per image.
/// Keep in step with `MAX_UPLOAD` in `web/src/extract/useImageExtraction.ts`, the 4 MiB route limit in
/// `crates/lambda/src/lib.rs` and the "3.5 MB" text in `docs/openapi.yaml` (the test below checks the last one).
pub const MAX_IMAGE_BYTES: usize = 3_500_000;

/// Image formats the vision model accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageType {
    Png,
    Jpeg,
    Webp,
}

impl ImageType {
    /// From a `Content-Type` header value (parameters ignored, case-insensitive).
    pub fn from_content_type(v: &str) -> Option<Self> {
        match v
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "image/png" => Some(Self::Png),
            "image/jpeg" => Some(Self::Jpeg),
            "image/webp" => Some(Self::Webp),
            _ => None,
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    /// True when the leading bytes are the signature of this format.
    pub fn matches(self, b: &[u8]) -> bool {
        match self {
            Self::Png => b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
            Self::Jpeg => b.starts_with(&[0xFF, 0xD8, 0xFF]),
            Self::Webp => b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    /// Free text of at most `max_len` characters.
    Text { max_len: usize },
    /// `YYYY-MM-DD`.
    Date,
    /// `HH:MM`, 24 hour.
    Time,
    /// An http(s) URL of at most 2048 characters.
    Url,
    /// One of the listed values.
    Enum(&'static [&'static str]),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDef {
    pub key: &'static str,
    pub description: &'static str,
    pub kind: FieldKind,
}

#[derive(Debug, Clone)]
pub struct FormSchema {
    pub id: &'static str,
    pub description: &'static str,
    pub fields: Vec<FieldDef>,
    /// Cross-field rule run after the single-field checks. Removes values that contradict each other.
    pub cross_check: Option<fn(&mut BTreeMap<String, String>)>,
}

fn f(key: &'static str, description: &'static str, kind: FieldKind) -> FieldDef {
    FieldDef {
        key,
        description,
        kind,
    }
}

fn text(max_len: usize) -> FieldKind {
    FieldKind::Text { max_len }
}

/// Check-out date before check-in date: drop the check-out date.
fn lodging_dates(m: &mut BTreeMap<String, String>) {
    let day =
        |m: &BTreeMap<String, String>, k: &str| m.get(k).and_then(|v| validate::parse_date(v));
    if let (Some(a), Some(b)) = (day(m, "checkInDate"), day(m, "checkOutDate")) {
        if b < a {
            m.remove("checkOutDate");
        }
    }
}

/// The registry. Adding a form means adding one entry here and its id to the `form` enum in docs/openapi.yaml.
pub fn form_schema(id: &str) -> Option<FormSchema> {
    match id {
        "lodging" => Some(FormSchema {
            id: "lodging",
            description: "A lodging booking: hotel, hostel, apartment or similar, from a confirmation, screenshot or photo.",
            fields: vec![
                f("name", "Name of the property", text(200)),
                f("address", "Street address of the property", text(300)),
                f("checkInDate", "Check-in date as YYYY-MM-DD", FieldKind::Date),
                f("checkOutDate", "Check-out date as YYYY-MM-DD", FieldKind::Date),
                f("checkInTime", "Check-in time as HH:MM, 24 hour", FieldKind::Time),
                f("checkOutTime", "Check-out time as HH:MM, 24 hour", FieldKind::Time),
                f("confirmation", "Booking or confirmation number only (no PIN, password or other codes)", text(100)),
                f("url", "Web address of the booking or property, http or https", FieldKind::Url),
                f("notes", "Other useful details such as room type or guest count", text(5000)),
            ],
            cross_check: Some(lodging_dates),
        }),
        _ => None,
    }
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

fn valid(kind: &FieldKind, v: &str) -> bool {
    let some = Some(v.to_string());
    match kind {
        FieldKind::Text { max_len } => v.chars().count() <= *max_len,
        FieldKind::Date => validate::date("v", &some).is_ok(),
        FieldKind::Time => validate::time("v", &some).is_ok(),
        FieldKind::Url => validate::url("v", &some).is_ok(),
        FieldKind::Enum(options) => options.contains(&v),
    }
}

/// Keeps the schema's keys whose value is a non-empty string that passes its field check. Anything else
/// (unknown keys, non-strings, invalid values) is dropped. Never fails.
pub fn sanitize(schema: &FormSchema, raw: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Value::Object(o) = raw {
        for fd in &schema.fields {
            let Some(Value::String(s)) = o.get(fd.key) else {
                continue;
            };
            let s = clean(s);
            if !s.is_empty() && valid(&fd.kind, &s) {
                out.insert(fd.key.to_string(), s);
            }
        }
    }
    if let Some(check) = schema.cross_check {
        check(&mut out);
    }
    out
}

/// JSON schema of the model's tool input. Every property is optional so the model leaves out what the image lacks.
pub fn to_json_schema(schema: &FormSchema) -> Value {
    let mut props = Map::new();
    for fd in &schema.fields {
        let mut p = json!({"type": "string", "description": fd.description});
        match &fd.kind {
            FieldKind::Text { max_len } => p["maxLength"] = json!(max_len),
            FieldKind::Enum(options) => p["enum"] = json!(options),
            _ => {}
        }
        props.insert(fd.key.to_string(), p);
    }
    json!({"type": "object", "properties": props})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_limit_matches_the_api_contract_text() {
        let spec = include_str!("../../../../docs/openapi.yaml");
        assert_eq!(MAX_IMAGE_BYTES, 3_500_000);
        assert!(spec.contains("at most 3.5 MB"));
    }

    fn lodging(raw: Value) -> BTreeMap<String, String> {
        sanitize(&form_schema("lodging").unwrap(), &raw)
    }

    #[test]
    fn keeps_valid_values() {
        let m = lodging(json!({
            "name": "Hotel", "checkInDate": "2026-04-02", "checkOutDate": "2026-04-06",
            "checkInTime": "15:00", "checkOutTime": "11:00", "url": "https://a.example/x",
        }));
        assert_eq!(m.len(), 6);
        assert_eq!(m["checkOutTime"], "11:00");
    }

    #[test]
    fn drops_what_is_not_valid() {
        let m = lodging(json!({
            "unknown": "x", "stopId": "s1", "name": 5, "address": null,
            "checkInDate": "2026-02-30", "checkOutDate": "04/06/2026",
            "checkInTime": "3pm", "checkOutTime": "24:61",
            "url": "ftp://x.example", "confirmation": "y".repeat(101), "notes": "   ",
        }));
        assert!(m.is_empty(), "{m:?}");
        assert!(lodging(json!("text")).is_empty());
        assert!(lodging(json!([1])).is_empty());
    }

    #[test]
    fn url_must_be_http_without_spaces() {
        assert!(lodging(json!({"url": "http://a.example"})).contains_key("url"));
        assert!(!lodging(json!({"url": "https://a.example/a b"})).contains_key("url"));
        assert!(!lodging(json!({"url": "javascript:alert(1)"})).contains_key("url"));
    }

    #[test]
    fn control_characters_are_stripped_and_text_trimmed() {
        let m = lodging(json!({"name": "\u{1b}[31m Hotel\n\tX\u{0}", "notes": "\u{0}\u{7}"}));
        assert_eq!(m["name"], "[31m Hotel  X");
        assert!(!m.contains_key("notes"));
    }

    #[test]
    fn length_limit_counts_characters() {
        assert!(lodging(json!({"name": "é".repeat(200)})).contains_key("name"));
        assert!(!lodging(json!({"name": "é".repeat(201)})).contains_key("name"));
    }

    #[test]
    fn checkout_before_checkin_is_dropped() {
        let m = lodging(json!({"checkInDate": "2026-04-06", "checkOutDate": "2026-04-02"}));
        assert_eq!(m.len(), 1);
        assert!(m.contains_key("checkInDate"));
        let m = lodging(json!({"checkInDate": "2026-04-06", "checkOutDate": "2026-04-06"}));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn enum_fields_accept_listed_values_only() {
        let s = FormSchema {
            id: "t",
            description: "t",
            fields: vec![f("kind", "k", FieldKind::Enum(&["a", "b"]))],
            cross_check: None,
        };
        assert_eq!(sanitize(&s, &json!({"kind": "a"}))["kind"], "a");
        assert!(sanitize(&s, &json!({"kind": "c"})).is_empty());
        assert_eq!(
            to_json_schema(&s)["properties"]["kind"]["enum"],
            json!(["a", "b"])
        );
    }

    #[test]
    fn json_schema_lists_every_field_and_requires_none() {
        let s = form_schema("lodging").unwrap();
        let j = to_json_schema(&s);
        assert_eq!(j["type"], "object");
        assert!(j.get("required").is_none());
        let props = j["properties"].as_object().unwrap();
        assert_eq!(props.len(), s.fields.len());
        assert!(!props.contains_key("stopId"));
        assert_eq!(props["name"]["type"], "string");
        assert_eq!(props["name"]["maxLength"], 200);
    }

    #[test]
    fn unknown_form_has_no_schema() {
        assert!(form_schema("nope").is_none());
    }

    #[test]
    fn image_signatures() {
        assert_eq!(ImageType::from_content_type("image/gif"), None);
        assert_eq!(
            ImageType::from_content_type("application/octet-stream"),
            None
        );
        assert!(ImageType::Jpeg.matches(&[0xFF, 0xD8, 0xFF]));
        assert!(!ImageType::Webp.matches(b"RIFF\0\0\0\0WAVE"));
        assert!(!ImageType::Png.matches(b""));
    }
}
