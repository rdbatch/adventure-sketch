//! Input validation at the trust boundary. Limits mirror `maxLength` in docs/openapi.yaml.
use crate::countries;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use chrono::NaiveDate;

pub const MAX_STOPS: usize = 50;
pub const MAX_ENTRIES_PER_DAY: usize = 100;
pub const MAX_COMPANIONS: usize = 25;
pub const MAX_MEMBERS: usize = 100;
pub const MAX_SHARE_LINKS: usize = 20;

pub fn len(field: &str, v: &Option<String>, max: usize) -> ApiResult<()> {
    match v {
        Some(x) if x.chars().count() > max => Err(ApiError::bad(format!(
            "{field} is longer than {max} characters"
        ))),
        _ => Ok(()),
    }
}

fn name(field: &str, v: &str, max: usize) -> ApiResult<()> {
    if v.trim().is_empty() {
        return Err(ApiError::bad(format!("{field} is required")));
    }
    len(field, &Some(v.to_string()), max)
}

pub fn parse_date(v: &str) -> Option<NaiveDate> {
    if v.len() != 10 {
        return None;
    }
    NaiveDate::parse_from_str(v, "%Y-%m-%d").ok()
}

pub(crate) fn date(field: &str, v: &Option<String>) -> ApiResult<()> {
    match v {
        Some(x) if parse_date(x).is_none() => {
            Err(ApiError::bad(format!("{field} must be YYYY-MM-DD")))
        }
        _ => Ok(()),
    }
}

pub(crate) fn time(field: &str, v: &Option<String>) -> ApiResult<()> {
    match v {
        Some(x) if chrono::NaiveTime::parse_from_str(x, "%H:%M").is_err() || x.len() != 5 => {
            Err(ApiError::bad(format!("{field} must be HH:MM")))
        }
        _ => Ok(()),
    }
}

pub(crate) fn url(field: &str, v: &Option<String>) -> ApiResult<()> {
    len(field, v, 2048)?;
    match v {
        Some(x)
            if !(x.starts_with("https://") || x.starts_with("http://"))
                || x.contains(char::is_whitespace) =>
        {
            Err(ApiError::bad(format!("{field} must be an http(s) URL")))
        }
        _ => Ok(()),
    }
}

fn tz(field: &str, v: &Option<String>) -> ApiResult<()> {
    match v {
        Some(x) if x.len() > 64 || x.parse::<chrono_tz::Tz>().is_err() => {
            Err(ApiError::bad(format!("{field} must be an IANA timezone")))
        }
        _ => Ok(()),
    }
}

fn rank(v: &Option<String>) -> ApiResult<()> {
    match v {
        Some(x)
            if x.is_empty()
                || x.len() > 64
                || !x
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) =>
        {
            Err(ApiError::bad(
                "rank must match ^[a-z0-9]+$ and be at most 64 characters",
            ))
        }
        _ => Ok(()),
    }
}

pub fn country(field: &str, v: &Option<String>) -> ApiResult<()> {
    match v {
        Some(x) if !countries::is_valid(x) => Err(ApiError::bad(format!(
            "{field} is not a known country code"
        ))),
        _ => Ok(()),
    }
}

pub fn currency(v: &Option<String>) -> ApiResult<()> {
    match v {
        Some(x) if x.len() != 3 || !x.bytes().all(|b| b.is_ascii_uppercase()) => {
            Err(ApiError::bad("homeCurrency must be a 3-letter code"))
        }
        _ => Ok(()),
    }
}

fn order(a: &Option<String>, b: &Option<String>, what: &str) -> ApiResult<()> {
    if let (Some(x), Some(y)) = (
        a.as_deref().and_then(parse_date),
        b.as_deref().and_then(parse_date),
    ) {
        if x > y {
            return Err(ApiError::bad(format!("{what}: end is before start")));
        }
    }
    Ok(())
}

/// Cover colours: one or two "#rrggbb" values.
pub fn cover_colors(v: &Option<Vec<String>>) -> ApiResult<()> {
    let Some(c) = v else { return Ok(()) };
    let hex = |s: &String| {
        s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
    };
    if c.is_empty() || c.len() > 2 || !c.iter().all(hex) {
        return Err(ApiError::bad(
            "coverColors must be one or two #rrggbb colours",
        ));
    }
    Ok(())
}

pub fn trip(name_: &str, start: &Option<String>, end: &Option<String>) -> ApiResult<()> {
    name("name", name_, 200)?;
    date("startDate", start)?;
    date("endDate", end)?;
    order(start, end, "trip dates")
}

/// Also checks `cityId` against the city table and fills an unset country and timezone from it.
pub fn stop(s: &mut Stop) -> ApiResult<()> {
    name("name", &s.name, 200)?;
    if let Some(id) = &s.city_id {
        let c = crate::cities::by_id(id).ok_or_else(|| ApiError::bad("cityId: unknown city"))?;
        match s.country.as_deref() {
            None => s.country = Some(c.country.to_string()),
            Some(x) if x != c.country => {
                return Err(ApiError::bad("cityId: city is not in the stop country"))
            }
            _ => {}
        }
        if s.timezone.is_none() {
            s.timezone = Some(c.timezone.to_string());
        }
    }
    country("country", &s.country)?;
    tz("timezone", &s.timezone)?;
    date("arrivalDate", &s.arrival_date)?;
    date("departureDate", &s.departure_date)?;
    order(&s.arrival_date, &s.departure_date, "stop dates")?;
    rank(&s.rank)?;
    len("notes", &s.notes, 5000)
}

pub fn item(i: &Item) -> ApiResult<()> {
    name("title", &i.title, 200)?;
    len("notes", &i.notes, 5000)?;
    url("url", &i.url)?;
    len("address", &i.address, 300)?;
    len("skipReason", &i.skip_reason, 300)?;
    len("parentId", &i.parent_id, 64)?;
    rank(&i.rank)
}

pub fn lodging(l: &Lodging) -> ApiResult<()> {
    name("name", &l.name, 200)?;
    len("address", &l.address, 300)?;
    date("checkInDate", &l.check_in_date)?;
    date("checkOutDate", &l.check_out_date)?;
    order(&l.check_in_date, &l.check_out_date, "lodging dates")?;
    time("checkInTime", &l.check_in_time)?;
    time("checkOutTime", &l.check_out_time)?;
    len("confirmation", &l.confirmation, 100)?;
    url("url", &l.url)?;
    len("notes", &l.notes, 5000)
}

fn local_dt(field: &str, v: &Option<String>) -> ApiResult<()> {
    match v {
        // A bare date is allowed: the leg has a day but no time yet.
        Some(x)
            if !(x.len() == 10 && chrono::NaiveDate::parse_from_str(x, "%Y-%m-%d").is_ok()
                || x.len() == 16
                    && chrono::NaiveDateTime::parse_from_str(x, "%Y-%m-%dT%H:%M").is_ok()) =>
        {
            Err(ApiError::bad(format!(
                "{field} must be YYYY-MM-DD or YYYY-MM-DDTHH:MM"
            )))
        }
        _ => Ok(()),
    }
}

fn place(field: &str, p: &Option<Place>) -> ApiResult<()> {
    let Some(p) = p else { return Ok(()) };
    if p.name.trim().is_empty() || p.name.chars().count() > 100 {
        return Err(ApiError::bad(format!(
            "{field}.name must be 1 to 100 characters"
        )));
    }
    if p.city_id
        .as_deref()
        .is_some_and(|c| crate::cities::by_id(c).is_none())
    {
        return Err(ApiError::bad(format!("{field}.cityId is not a known city")));
    }
    Ok(())
}

pub fn leg(l: &Leg) -> ApiResult<()> {
    place("from", &l.from)?;
    place("to", &l.to)?;
    len("fromName", &l.from_name, 100)?;
    len("toName", &l.to_name, 100)?;
    local_dt("departAt", &l.depart_at)?;
    local_dt("arriveAt", &l.arrive_at)?;
    tz("departTz", &l.depart_tz)?;
    tz("arriveTz", &l.arrive_tz)?;
    len("carrier", &l.carrier, 100)?;
    len("number", &l.number, 20)?;
    len("confirmation", &l.confirmation, 100)?;
    len("notes", &l.notes, 5000)
}

pub fn entry(e: &DayEntry) -> ApiResult<()> {
    name("title", &e.title, 200)?;
    time("time", &e.time)?;
    if e.duration_min.is_some_and(|d| d > 1440) {
        return Err(ApiError::bad("durationMin must be at most 1440"));
    }
    len("notes", &e.notes, 2000)?;
    url("url", &e.url)?;
    rank(&e.rank)
}

pub fn day_text(title: &Option<String>, note: &Option<String>) -> ApiResult<()> {
    len("title", title, 200)?;
    len("note", note, 5000)
}

pub fn display_name(v: &Option<String>) -> ApiResult<()> {
    len("displayName", v, 100)
}

/// A profile picture: `data:image/jpeg;base64,` followed by a JPEG of at most 100 KB.
pub fn picture(v: &str) -> ApiResult<()> {
    use base64::Engine;
    let b64 = v
        .strip_prefix("data:image/jpeg;base64,")
        .ok_or_else(|| ApiError::bad("image must be a data:image/jpeg;base64 URL"))?;
    if b64.len() > 140_000 {
        return Err(ApiError::bad("image is larger than 100 KB"));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| ApiError::bad("image is not valid base64"))?;
    if bytes.len() > 100 * 1024 || !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(ApiError::bad("image must be a JPEG of at most 100 KB"));
    }
    Ok(())
}

/// Lower-cases and checks an email address (shape only).
pub fn email(v: &str) -> ApiResult<String> {
    let e = v.trim().to_lowercase();
    let ok = e.len() <= 254
        && e.matches('@').count() == 1
        && !e.starts_with('@')
        && !e.ends_with('@')
        && e.rsplit('@')
            .next()
            .is_some_and(|d| d.contains('.') && !d.starts_with('.') && !d.ends_with('.'))
        && !e.contains(char::is_whitespace);
    if ok {
        Ok(e)
    } else {
        Err(ApiError::bad("invalid email"))
    }
}
