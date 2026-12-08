//! Leg endpoints (`from`, `to`). A leg stores `{name, cityId?}` for each end. Rows written before that hold only
//! `fromName`/`toName`/`fromStopId`/`toStopId`; they are mapped on read and the old fields stay in step on write,
//! so old clients keep working and no stored data is lost.
use super::briefing::stop_city_id;
use crate::cities;
use crate::models::*;
use serde_json::{Map, Value};

fn norm(s: &str) -> String {
    cities::fold(s)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// The trip stop a place stands for: same `cityId`, else same normalized name.
fn match_stop<'a>(p: &Place, stops: &'a [Stop]) -> Option<&'a Stop> {
    if let Some(c) = p.city_id.as_deref() {
        if let Some(s) = stops.iter().find(|s| stop_city_id(s).as_deref() == Some(c)) {
            return Some(s);
        }
    }
    let n = norm(&p.name);
    (!n.is_empty())
        .then(|| stops.iter().find(|s| norm(&s.name) == n))
        .flatten()
}

fn resolve_end(
    place: Option<Place>,
    name: Option<String>,
    stop_id: Option<String>,
    stops: &[Stop],
) -> (Option<Place>, Option<String>, Option<String>) {
    let by_id = stop_id
        .as_deref()
        .and_then(|id| stops.iter().find(|s| s.id == id));
    let place = place.or_else(|| match (name, by_id) {
        (Some(n), s) => Some(Place {
            name: n,
            city_id: s.and_then(stop_city_id),
        }),
        (None, Some(s)) => Some(Place {
            name: s.name.clone(),
            city_id: stop_city_id(s),
        }),
        _ => None,
    });
    let stop_id = by_id.map(|s| s.id.clone()).or_else(|| {
        place
            .as_ref()
            .and_then(|p| match_stop(p, stops))
            .map(|s| s.id.clone())
    });
    let name = place.as_ref().map(|p| p.name.clone());
    (place, name, stop_id)
}

/// Fills `from`, `to` and the legacy fields from whatever the leg has.
pub fn resolve_leg(l: &mut Leg, stops: &[Stop]) {
    (l.from, l.from_name, l.from_stop_id) = resolve_end(
        l.from.take(),
        l.from_name.take(),
        l.from_stop_id.take(),
        stops,
    );
    (l.to, l.to_name, l.to_stop_id) =
        resolve_end(l.to.take(), l.to_name.take(), l.to_stop_id.take(), stops);
}

/// Makes a write body consistent before it is merged into the stored row. A body that sets `from` (or `to`) drops the
/// stored legacy name and stop id of that end, so they are derived again. An old client that sets only the legacy
/// fields drops the stored `from`, so it is derived from them.
pub fn prepare_leg_body(body: &Map<String, Value>) -> Map<String, Value> {
    let mut b = body.clone();
    for (end, name, sid) in [
        ("from", "fromName", "fromStopId"),
        ("to", "toName", "toStopId"),
    ] {
        if b.contains_key(end) {
            b.insert(name.into(), Value::Null);
            b.insert(sid.into(), Value::Null);
        } else if b.contains_key(name) || b.contains_key(sid) {
            b.insert(end.into(), Value::Null);
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(id: &str, name: &str, city: Option<&str>) -> Stop {
        Stop {
            id: id.into(),
            name: name.into(),
            city_id: city.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn old_leg_maps_to_places_and_back() {
        let stops = vec![
            stop("s1", "Tokyo", Some("JP-1850147")),
            stop("s2", "Kyoto", None),
        ];
        let mut l = Leg {
            from_stop_id: Some("s1".into()),
            to_name: Some(" kyoto ".into()),
            ..Default::default()
        };
        resolve_leg(&mut l, &stops);
        assert_eq!(l.from.as_ref().unwrap().name, "Tokyo");
        assert_eq!(l.from.unwrap().city_id.as_deref(), Some("JP-1850147"));
        assert_eq!(l.to_stop_id.as_deref(), Some("s2"));
        assert_eq!(l.from_name.as_deref(), Some("Tokyo"));
    }

    #[test]
    fn place_matches_by_city_id_or_folded_name() {
        let stops = vec![
            stop("s1", "São Paulo", None),
            stop("s2", "Tokyo", Some("JP-1850147")),
        ];
        let mut l = Leg {
            from: Some(Place {
                name: "Sao Paulo".into(),
                city_id: None,
            }),
            to: Some(Place {
                name: "Tōkyō metro".into(),
                city_id: Some("JP-1850147".into()),
            }),
            ..Default::default()
        };
        resolve_leg(&mut l, &stops);
        assert_eq!(l.from_stop_id.as_deref(), Some("s1"));
        assert_eq!(l.to_stop_id.as_deref(), Some("s2"));
        let mut out = Leg {
            from: Some(Place {
                name: "Haneda Airport".into(),
                city_id: None,
            }),
            ..Default::default()
        };
        resolve_leg(&mut out, &stops);
        assert!(out.from_stop_id.is_none());
    }
}
