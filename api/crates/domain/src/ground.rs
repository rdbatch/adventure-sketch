//! Grounding: a value the vision model returns is kept only when the text it came from is printed in the image.
//! The printed text comes from OCR (a reader that only transcribes, it cannot invent), so a model value that is
//! not on the page, such as a guessed web address, is dropped. A field left empty is better than a made-up one.
use crate::extract::{FieldKind, FormSchema};
use serde_json::Value;
use std::collections::HashSet;

/// The text OCR read from one image, prepared for the checks below.
pub struct Seen {
    /// Words: runs of letters and digits, lower case, accents removed.
    words: HashSet<String>,
    /// Every run of digits, as a number (leading zeros dropped).
    numbers: HashSet<u64>,
    /// The whole text, lower case, with all white space removed (a web address split over two lines joins up).
    joined: String,
}

fn fold(s: &str) -> String {
    // Lower case and drop combining accents, so "São" matches "Sao".
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !is_combining(*c))
        .collect()
}

fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// Decomposes the common Latin letters with accents so `fold` can drop the accent.
fn decompose(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => {
                'a'
            }
            'ç' | 'Ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
            'ñ' | 'Ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => {
                'o'
            }
            'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
            'ý' | 'ÿ' | 'Ý' => 'y',
            c => c,
        })
        .collect()
}

fn norm(s: &str) -> String {
    fold(&decompose(s))
}

fn words_of(s: &str) -> Vec<String> {
    norm(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn numbers_of(s: &str) -> Vec<u64> {
    s.split(|c: char| !c.is_ascii_digit())
        .filter(|d| !d.is_empty() && d.len() <= 18)
        .filter_map(|d| d.parse().ok())
        .collect()
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

impl Seen {
    pub fn new(text: &str) -> Self {
        Self {
            words: words_of(text).into_iter().collect(),
            numbers: numbers_of(text).into_iter().collect(),
            joined: norm(text).chars().filter(|c| !c.is_whitespace()).collect(),
        }
    }

    /// Every word of the value is printed somewhere in the image.
    fn has_words(&self, v: &str) -> bool {
        let w = words_of(v);
        !w.is_empty() && w.iter().all(|x| self.words.contains(x))
    }

    /// The address itself (without `https://` and a leading `www.`, and without a trailing `/`) is printed.
    fn has_url(&self, v: &str) -> bool {
        let v = norm(v);
        let v = v
            .strip_prefix("https://")
            .or_else(|| v.strip_prefix("http://"))
            .unwrap_or(&v);
        let v = v.strip_prefix("www.").unwrap_or(v).trim_end_matches('/');
        v.contains('.') && self.joined.contains(v)
    }

    /// The month is printed as a number, a name or a three-letter short name (English).
    fn has_month(&self, m: u32) -> bool {
        let name = MONTHS[(m - 1) as usize];
        self.numbers.contains(&u64::from(m))
            || self
                .words
                .iter()
                .any(|w| w.len() >= 3 && name.starts_with(w.as_str()))
    }

    /// `YYYY-MM-DD` or `--MM-DD`, optionally followed by a weekday (the model's format, see `extract`): the day and
    /// the month are printed, and so is the year when the model gave one (four digits or the last two).
    fn has_date(&self, v: &str) -> bool {
        let d = v.split_whitespace().next().unwrap_or("");
        let (year, md) = match d.strip_prefix("--") {
            Some(md) => (None, md),
            None => match d.split_once('-') {
                Some((y, md)) => (y.parse::<u64>().ok(), md),
                None => return false,
            },
        };
        let Some((m, day)) = md.split_once('-') else {
            return false;
        };
        let (Ok(m), Ok(day)) = (m.parse::<u32>(), day.parse::<u64>()) else {
            return false;
        };
        (1..=12).contains(&m)
            && self.numbers.contains(&day)
            && self.has_month(m)
            && year.is_none_or(|y| self.numbers.contains(&y) || self.numbers.contains(&(y % 100)))
    }

    /// `HH:MM`: the minutes are printed, and the hour as written or on a 12-hour clock.
    fn has_time(&self, v: &str) -> bool {
        let Some((h, m)) = v.split_once(':') else {
            return false;
        };
        let (Ok(h), Ok(m)) = (h.parse::<u64>(), m.parse::<u64>()) else {
            return false;
        };
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        // On the hour, many pages print only the hour ("3 PM", "15時").
        (m == 0 || self.numbers.contains(&m))
            && (self.numbers.contains(&h) || self.numbers.contains(&h12))
    }

    fn has(&self, kind: &FieldKind, v: &str) -> bool {
        match kind {
            FieldKind::Text { .. } | FieldKind::Enum(_) => self.has_words(v),
            FieldKind::Url => self.has_url(v),
            FieldKind::Date { .. } => self.has_date(v),
            FieldKind::Time => self.has_time(v),
        }
    }
}

/// The model's raw answer with every schema field removed whose value is not printed in the image. Keys that
/// are not strings are left for `sanitize` to drop; anything else passes through unchanged.
pub fn ground(schema: &FormSchema, raw: &Value, seen: &Seen) -> Value {
    let Value::Object(o) = raw else {
        return raw.clone();
    };
    let mut out = o.clone();
    for fd in &schema.fields {
        if let Some(Value::String(v)) = o.get(fd.key) {
            if !seen.has(&fd.kind, v.trim()) {
                out.remove(fd.key);
            }
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::form_schema;
    use serde_json::json;

    // What OCR read from a real booking confirmation (the confirmation number changed).
    const PAGE: &str = "Confirmation number: 3100000006\nWe sent the details to R\n@EXAMPLE.NET.\nHilton\n\
Hilton Taipei Sinban\n1\nMAR\n-\nMON\n6\nMAR\nSAT\n1 room for 2 adults\nCancellation policy\nHotel details\n\
No.88 Minquan Rd,\nVisit website\n+886 2 2958 3000\nBanqiao District\nNew Taipei City,\n22050 Taiwan";

    fn keep(raw: Value, text: &str) -> Value {
        ground(&form_schema("lodging").unwrap(), &raw, &Seen::new(text))
    }

    #[test]
    fn a_web_address_that_is_not_printed_is_dropped() {
        let raw = json!({
            "name": "Hilton Taipei Sinban",
            "address": "No.88 Minquan Rd., Banqiao District New Taipei City, 22050 Taiwan",
            "checkInDate": "--03-01 Mon", "checkOutDate": "--03-06 Sat",
            "confirmation": "3100000006", "notes": "1 room for 2 adults",
            "url": "https://www.hilton.com/tw/en/hotels/xyz/",
        });
        let got = keep(raw.clone(), PAGE);
        let mut want = raw;
        want.as_object_mut().unwrap().remove("url");
        assert_eq!(got, want);
        for url in [
            "https://www.hilton.com",
            "https://www.hilton.com.tw",
            "http://hilton.com/",
        ] {
            assert!(
                keep(json!({"url": url}), PAGE).get("url").is_none(),
                "{url}"
            );
        }
    }

    #[test]
    fn a_printed_web_address_is_kept_even_split_over_lines() {
        let page = "Manage your stay at www.example-hotel.com/\nbooking/AB12";
        let got = keep(
            json!({"url": "https://example-hotel.com/booking/AB12/"}),
            page,
        );
        assert_eq!(got["url"], "https://example-hotel.com/booking/AB12/");
    }

    #[test]
    fn text_needs_every_word_printed() {
        assert!(keep(json!({"name": "Hilton Taipei Sinban"}), PAGE)
            .get("name")
            .is_some());
        // a word the page does not have: the whole value goes
        assert!(keep(json!({"name": "Hilton Taipei Sinban Resort"}), PAGE)
            .get("name")
            .is_none());
        assert!(keep(json!({"notes": "Breakfast included"}), PAGE)
            .get("notes")
            .is_none());
        assert!(keep(json!({"confirmation": "3100000007"}), PAGE)
            .get("confirmation")
            .is_none());
        // case, punctuation and accents do not matter
        assert!(keep(
            json!({"address": "Av. Paulista, São Paulo"}),
            "AV PAULISTA SAO PAULO"
        )
        .get("address")
        .is_some());
    }

    #[test]
    fn dates_need_their_day_month_and_printed_year() {
        let ok = |v: &str, page: &str| {
            keep(json!({"checkInDate": v}), page)
                .get("checkInDate")
                .is_some()
        };
        assert!(ok("--03-01 Mon", PAGE));
        assert!(ok("--03-06", PAGE));
        assert!(!ok("--04-01", PAGE)); // April is not on the page
        assert!(!ok("--03-09", PAGE)); // nor the 9th
        assert!(!ok("2027-03-01", PAGE)); // a year the page does not show
        assert!(ok("2027-03-01", "Check-in 01/03/2027"));
        assert!(ok("2026-04-03", "Fri, 3 April '26"));
        assert!(ok("2026-04-03", "2026年4月3日"));
    }

    #[test]
    fn times_need_their_hour_and_minutes() {
        let ok = |v: &str, page: &str| {
            keep(json!({"checkInTime": v}), page)
                .get("checkInTime")
                .is_some()
        };
        assert!(ok("15:00", "Check-in from 3:00 PM"));
        assert!(ok("15:00", "Check-in from 3 PM"));
        assert!(ok("11:30", "Check-out by 11:30"));
        assert!(!ok("11:30", "Check-out by 11 AM"));
        assert!(!ok("15:00", PAGE));
    }

    #[test]
    fn nothing_is_kept_when_the_page_has_no_text() {
        let raw = json!({"name": "Hotel", "checkInTime": "15:00", "url": "https://a.example"});
        assert_eq!(keep(raw, ""), json!({}));
    }

    #[test]
    fn non_strings_and_unknown_keys_are_left_for_sanitize() {
        let got = keep(json!({"name": 5, "stopId": "x"}), "");
        assert_eq!(got, json!({"name": 5, "stopId": "x"}));
    }
}
