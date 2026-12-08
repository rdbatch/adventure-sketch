//! City typeahead for `GET /meta/cities`.
//! Data: GeoNames cities15000 (CC BY 4.0, https://www.geonames.org), reduced to name, ascii name,
//! country, IANA time zone, population and GeoNames id, and to countries in the country table.
//! Regenerate with `scripts/gen_cities.py`.
//! The file `cities.tsv` is embedded in the binary (about 0.8 MB, sorted by population) and parsed once.
//! shortcut: matching is by prefix of the name, the ascii name or a folded name, no fuzzy or word-start
//! matching; upgrade to a trie or word index if that is not enough.
use crate::models::CitySuggestion;
use std::sync::OnceLock;

const DATA: &str = include_str!("cities.tsv");

struct City {
    name: &'static str,
    ascii: &'static str, // empty when equal to `name`
    country: &'static str,
    tz: &'static str,
    pop: u64,
    id: u32,
    admin1: &'static str, // empty when unknown
    /// Lowercase, accent-free forms of `name` and `ascii`, used for matching.
    keys: [String; 2],
}

fn table() -> &'static Vec<City> {
    static T: OnceLock<Vec<City>> = OnceLock::new();
    T.get_or_init(|| {
        let mut lines = DATA.lines();
        let tzs: Vec<&'static str> = lines
            .next()
            .and_then(|l| l.strip_prefix('#'))
            .map(|l| l.split(',').collect())
            .unwrap_or_default();
        lines
            .filter_map(|l| {
                let mut p = l.split('|');
                let name = p.next()?;
                let ascii = p.next()?;
                let country = p.next()?;
                let tz = *tzs.get(p.next()?.parse::<usize>().ok()?)?;
                let pop = p.next()?.parse().ok()?;
                let id = p.next()?.parse().ok()?;
                let admin1 = p.next().unwrap_or("");
                Some(City {
                    name,
                    ascii,
                    country,
                    tz,
                    pop,
                    id,
                    admin1,
                    keys: [
                        fold(name),
                        fold(if ascii.is_empty() { name } else { ascii }),
                    ],
                })
            })
            .collect()
    })
}

fn fold_char(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ţ' | 'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        _ => return None,
    })
}

/// Lowercase and strip accents; other characters stay as they are.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match fold_char(c) {
            Some(r) => out.push_str(r),
            None => out.push(c),
        }
    }
    out
}

/// Up to `limit` (1..=20) cities whose name starts with `q` (case and accent insensitive), biggest first.
pub fn search(q: &str, limit: usize) -> Vec<CitySuggestion> {
    let q = fold(q.trim());
    let limit = limit.clamp(1, 20);
    if q.chars().count() < 2 {
        return vec![];
    }
    // The table is sorted by population, so the first `limit` hits are the biggest.
    table()
        .iter()
        .filter(|c| c.keys.iter().any(|k| k.starts_with(&q)))
        .take(limit)
        .map(|c| CitySuggestion {
            name: c.name.to_string(),
            ascii_name: (!c.ascii.is_empty()).then(|| c.ascii.to_string()),
            country: c.country.to_string(),
            country_name: crate::countries::get(c.country)
                .map(|m| m.name)
                .unwrap_or_default(),
            timezone: c.tz.to_string(),
            population: c.pop,
            city_id: city_id(c),
            state_or_province: (!c.admin1.is_empty()).then(|| c.admin1.to_string()),
        })
        .collect()
}

fn city_id(c: &City) -> String {
    format!("{}-{}", c.country, c.id)
}

/// A city of the table, found by id.
#[derive(Debug, Clone, PartialEq)]
pub struct CityRef {
    pub city_id: String,
    pub name: &'static str,
    pub country: &'static str,
    pub timezone: &'static str,
    /// State or province (GeoNames admin1), empty when unknown.
    pub admin1: &'static str,
}

/// `<ISO2>-<geonameId>` to the city, `None` when unknown or the country part does not match.
pub fn by_id(city_id: &str) -> Option<CityRef> {
    let (cc, id) = city_id.split_once('-')?;
    let id: u32 = id.parse().ok()?;
    table()
        .iter()
        .find(|c| c.id == id && c.country == cc)
        .map(|c| CityRef {
            city_id: city_id.to_string(),
            name: c.name,
            country: c.country,
            timezone: c.tz,
            admin1: c.admin1,
        })
}

/// The city id when exactly one city of `country` has this name (folded, name or ascii name). Used to
/// backfill `cityId` on stops typed as free text before the typeahead had ids.
pub fn unique_match(name: &str, country: &str) -> Option<String> {
    let key = fold(name.trim());
    if key.is_empty() {
        return None;
    }
    let mut hits = table()
        .iter()
        .filter(|c| c.country == country && c.keys.contains(&key));
    let first = hits.next()?;
    hits.next().is_none().then(|| city_id(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_ranked_by_population() {
        let r = search("par", 8);
        assert_eq!(r[0].name, "Paris");
        assert_eq!(r[0].country, "FR");
        assert_eq!(r[0].timezone, "Europe/Paris");
        assert_eq!(r[0].country_name, "France");
        assert!(r.windows(2).all(|w| w[0].population >= w[1].population));
        assert!(r.iter().all(|c| fold(&c.name).starts_with("par")
            || c.ascii_name
                .as_deref()
                .is_some_and(|a| fold(a).starts_with("par"))));
    }

    #[test]
    fn accents_and_case_fold_both_ways() {
        assert!(search("ZURICH", 5).iter().any(|c| c.name == "Zürich"));
        assert!(search("zür", 5).iter().any(|c| c.name == "Zürich"));
        assert!(search("sao pa", 5).iter().any(|c| c.country == "BR"));
    }

    #[test]
    fn limit_and_short_queries() {
        assert_eq!(search("san", 3).len(), 3);
        assert!(search("san", 0).len() == 1);
        assert!(search("san", 500).len() <= 20);
        assert!(search("p", 8).is_empty());
        assert!(search("  ", 8).is_empty());
        assert!(search("qqqqzzzz", 8).is_empty());
    }

    #[test]
    fn ids_resolve_and_backfill_needs_a_unique_name() {
        let tokyo = search("tokyo", 1).remove(0);
        assert_eq!(tokyo.city_id, "JP-1850147");
        let c = by_id("JP-1850147").unwrap();
        assert_eq!(
            (c.name, c.timezone, c.admin1),
            ("Tokyo", "Asia/Tokyo", "Tokyo")
        );
        assert_eq!(by_id("FR-2988507").unwrap().admin1, "Île-de-France");
        assert_eq!(
            search("springfield", 3)[0].state_or_province.as_deref(),
            Some("Missouri")
        );
        assert!(by_id("FR-1850147").is_none());
        assert!(by_id("JP-x").is_none());
        assert_eq!(unique_match("tokyo", "JP").as_deref(), Some("JP-1850147"));
        assert_eq!(
            unique_match("Sao Paulo", "BR").as_deref(),
            Some("BR-3448439")
        );
        assert!(unique_match("Tokyo", "FR").is_none());
        // two US cities named Springfield: no guess
        assert!(unique_match("Springfield", "US").is_none());
    }

    #[test]
    fn every_city_is_valid_for_a_stop() {
        for c in table() {
            assert!(crate::countries::is_valid(c.country), "{}", c.country);
            assert!(c.tz.parse::<chrono_tz::Tz>().is_ok(), "{}", c.tz);
        }
    }
}
