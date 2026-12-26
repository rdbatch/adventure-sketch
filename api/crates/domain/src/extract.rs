//! Image extraction: the form schemas the server lets a vision model fill, and the sanitizer that
//! decides which model output reaches the client. No model output is trusted: only keys of the schema,
//! only strings, only values that pass the same checks as the matching create/update endpoint.
use crate::validate;
use chrono::{Datelike, NaiveDate, Weekday};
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
    /// `YYYY-MM-DD`. The model may also answer `--MM-DD` when the image shows no year, optionally followed by
    /// a weekday (`--03-01 Mon`); `sanitize` then picks the year (see `resolve_date`). With `after`, a date
    /// without a year is the first one on or after that other date field (a check-out after its check-in).
    Date { after: Option<&'static str> },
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
                f("checkInDate", "Check-in date, the first day of the stay", FieldKind::Date { after: None }),
                f("checkOutDate", "Check-out date, the last day of the stay", FieldKind::Date { after: Some("checkInDate") }),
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
        FieldKind::Date { .. } => validate::date("v", &some).is_ok(),
        FieldKind::Time => validate::time("v", &some).is_ok(),
        FieldKind::Url => validate::url("v", &some).is_ok(),
        FieldKind::Enum(options) => options.contains(&v),
    }
}

/// What the model is told about every date field.
const DATE_FORMAT: &str = "Write YYYY-MM-DD only when the year is printed in the image. When no year is printed, \
write --MM-DD, then a space and the three-letter English weekday if one is shown (for example --03-01 Mon). \
Never guess a year.";

/// A date as the model wrote it: `YYYY-MM-DD` or `--MM-DD`, each optionally followed by a weekday. A full date
/// whose weekday does not match is treated as having no year (the model guessed it). Without a year, the year is
/// chosen so the date matches the weekday (when given) and is the first one on or after `floor` when there is a
/// floor, else the one closest to `near`. Searches 6 years either side. None when nothing fits.
pub fn resolve_date(v: &str, near: NaiveDate, floor: Option<NaiveDate>) -> Option<NaiveDate> {
    let mut parts = v.split_whitespace();
    let d = parts.next()?;
    let weekday = match parts.next() {
        Some(w) => Some(w.get(..3)?.parse::<Weekday>().ok()?),
        None => None,
    };
    if parts.next().is_some() {
        return None;
    }
    let (month, day) = if let Some(md) = d.strip_prefix("--") {
        (
            md.get(0..2)?.parse().ok()?,
            md.get(3..5)
                .filter(|_| md.len() == 5 && &md[2..3] == "-")?
                .parse()
                .ok()?,
        )
    } else {
        let full = validate::parse_date(d)?;
        if weekday.is_none_or(|w| full.weekday() == w) {
            return Some(full);
        }
        (full.month(), full.day())
    };
    let base = floor.unwrap_or(near).year();
    let candidates = (base - 6..=base + 6)
        .filter_map(|y| NaiveDate::from_ymd_opt(y, month, day))
        .filter(|c| weekday.is_none_or(|w| c.weekday() == w));
    match floor {
        Some(f) => candidates.filter(|c| *c >= f).min(),
        None => candidates.min_by_key(|c| (*c - near).num_days().abs()),
    }
}

/// Keeps the schema's keys whose value is a non-empty string that passes its field check. Anything else
/// (unknown keys, non-strings, invalid values) is dropped. Never fails. `near` is the day dates without a year
/// are placed closest to: the caller's hint (such as the trip start) or today.
pub fn sanitize(schema: &FormSchema, raw: &Value, near: NaiveDate) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Value::Object(o) = raw {
        for fd in &schema.fields {
            let Some(Value::String(s)) = o.get(fd.key) else {
                continue;
            };
            let mut s = clean(s);
            if let FieldKind::Date { after } = fd.kind {
                // `after` names an earlier field of the schema, so it is already in `out` when it was valid.
                let floor = after
                    .and_then(|k| out.get(k))
                    .and_then(|v: &String| validate::parse_date(v));
                match resolve_date(&s, near, floor) {
                    Some(d) => s = d.format("%Y-%m-%d").to_string(),
                    None => continue,
                }
            }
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
            FieldKind::Date { .. } => {
                p["description"] = json!(format!("{}. {DATE_FORMAT}", fd.description))
            }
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
        sanitize(&form_schema("lodging").unwrap(), &raw, day("2026-12-26"))
    }

    fn day(s: &str) -> NaiveDate {
        validate::parse_date(s).unwrap()
    }

    #[test]
    fn a_date_without_a_year_gets_the_year_that_fits() {
        let near = day("2026-12-26");
        let r = |v: &str| resolve_date(v, near, None).map(|d| d.to_string());
        // Monday 1 March is 2027; without a weekday, the closest 1 March to the near day
        assert_eq!(r("--03-01 Mon").as_deref(), Some("2027-03-01"));
        assert_eq!(r("--03-01").as_deref(), Some("2027-03-01"));
        assert_eq!(r("--11-30").as_deref(), Some("2026-11-30"));
        // a guessed year that contradicts the weekday is replaced; a matching one is kept
        assert_eq!(r("2023-03-01 Mon").as_deref(), Some("2027-03-01"));
        assert_eq!(r("2023-03-01 Wed").as_deref(), Some("2023-03-01"));
        assert_eq!(r("2023-03-01").as_deref(), Some("2023-03-01"));
        // a floor wins over the near day: the first fitting date on or after it
        assert_eq!(
            resolve_date("--01-03", near, Some(day("2026-12-30")))
                .map(|d| d.to_string())
                .as_deref(),
            Some("2027-01-03")
        );
        // 29 February only in leap years
        assert_eq!(r("--02-29").as_deref(), Some("2028-02-29"));
        for bad in [
            "--13-01",
            "--02-30",
            "--3-1",
            "03-01",
            "--03-01 Funday",
            "--03-01 Mon x",
            "",
        ] {
            assert_eq!(r(bad), None, "{bad}");
        }
    }

    #[test]
    fn lodging_dates_without_a_year() {
        let m = lodging(json!({"checkInDate": "--03-01 Mon", "checkOutDate": "--03-06 Sat"}));
        assert_eq!(m["checkInDate"], "2027-03-01");
        assert_eq!(m["checkOutDate"], "2027-03-06");
        // a stay over New Year: check-out is the first matching day after check-in
        let m = lodging(json!({"checkInDate": "2026-12-30", "checkOutDate": "--01-03"}));
        assert_eq!(m["checkOutDate"], "2027-01-03");
        let d = &to_json_schema(&form_schema("lodging").unwrap())["properties"]["checkInDate"]
            ["description"];
        assert!(d.as_str().unwrap().contains("--MM-DD"));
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
        let near = day("2026-12-26");
        assert_eq!(sanitize(&s, &json!({"kind": "a"}), near)["kind"], "a");
        assert!(sanitize(&s, &json!({"kind": "c"}), near).is_empty());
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
