//! Share links and the public, section-filtered views. Shared responses are built from dedicated
//! `Shared*` types, so a field that is not copied here can never reach the JSON.
use super::app::*;
use super::today::{empty_day, legs_on, lodging_for, TodayCalc};
use super::trips::{req_version, Bundle};
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::store::*;
use crate::validate;
use chrono::DateTime;
use serde_json::{json, Map, Value};

fn full_stop(s: &Stop) -> SharedStop {
    SharedStop {
        id: s.id.clone(),
        name: s.name.clone(),
        region: s.region.clone(),
        country: s.country.clone(),
        timezone: s.timezone.clone(),
        arrival_date: s.arrival_date.clone(),
        departure_date: s.departure_date.clone(),
        rank: s.rank.clone(),
        notes: s.notes.clone(),
    }
}

/// Name, country and dates only: enough to label a list or a day.
fn label_stop(s: &Stop) -> SharedStop {
    SharedStop {
        id: s.id.clone(),
        name: s.name.clone(),
        country: s.country.clone(),
        arrival_date: s.arrival_date.clone(),
        departure_date: s.departure_date.clone(),
        ..Default::default()
    }
}

fn shared_lodging(l: &Lodging) -> SharedLodging {
    SharedLodging {
        id: l.id.clone(),
        name: l.name.clone(),
        stop_id: l.stop_id.clone(),
        address: l.address.clone(),
        check_in_date: l.check_in_date.clone(),
        check_in_time: l.check_in_time.clone(),
        check_out_date: l.check_out_date.clone(),
        check_out_time: l.check_out_time.clone(),
        url: l.url.clone(),
        notes: l.notes.clone(),
    }
}

fn shared_leg(l: &Leg) -> SharedLeg {
    SharedLeg {
        id: l.id.clone(),
        mode: l.mode,
        from_name: l.from_name.clone(),
        to_name: l.to_name.clone(),
        from_stop_id: l.from_stop_id.clone(),
        to_stop_id: l.to_stop_id.clone(),
        depart_at: l.depart_at.clone(),
        depart_tz: l.depart_tz.clone(),
        arrive_at: l.arrive_at.clone(),
        arrive_tz: l.arrive_tz.clone(),
        carrier: l.carrier.clone(),
        number: l.number.clone(),
        notes: l.notes.clone(),
    }
}

/// Items a link may show: non-skipped with `lists`, skipped with `skipped`. `skipReason` only on skipped items.
/// `parentId` only when the parent is visible too.
fn visible_items(b: &Bundle, sections: &[Section]) -> Vec<SharedItem> {
    let (lists, skipped) = (
        sections.contains(&Section::Lists),
        sections.contains(&Section::Skipped),
    );
    let keep: Vec<&Item> = b
        .items
        .iter()
        .filter(|i| {
            if i.status == ItemStatus::Skipped {
                skipped
            } else {
                lists
            }
        })
        .collect();
    keep.iter()
        .map(|i| SharedItem {
            id: i.id.clone(),
            stop_id: i.stop_id.clone(),
            title: i.title.clone(),
            category: i.category,
            status: i.status,
            notes: i.notes.clone(),
            url: i.url.clone(),
            address: i.address.clone(),
            skip_reason: if i.status == ItemStatus::Skipped {
                i.skip_reason.clone()
            } else {
                None
            },
            parent_id: i
                .parent_id
                .clone()
                .filter(|p| keep.iter().any(|k| &k.id == p)),
            rank: i.rank.clone(),
        })
        .collect()
}

fn shared_day(
    d: &Day,
    sections: &[Section],
    items: &[SharedItem],
    stops_exposed: &[SharedStop],
) -> SharedDay {
    let legs = sections.contains(&Section::Legs);
    SharedDay {
        date: d.date.clone(),
        title: d.title.clone(),
        note: d.note.clone(),
        stop_id: d
            .stop_id
            .clone()
            .filter(|s| stops_exposed.iter().any(|x| &x.id == s)),
        entries: d
            .entries
            .iter()
            .map(|e| SharedDayEntry {
                id: e.id.clone(),
                title: e.title.clone(),
                time: e.time.clone(),
                duration_min: e.duration_min,
                notes: e.notes.clone(),
                url: e.url.clone(),
                item_id: e
                    .item_id
                    .clone()
                    .filter(|i| items.iter().any(|x| &x.id == i)),
                leg_id: e.leg_id.clone().filter(|_| legs),
            })
            .collect(),
    }
}

/// Stops a link may show. `summary` shares every stop in full. Without it, `lists`, `skipped` and `days` show only the
/// stops that something visible points at (a visible item, a day), reduced to name, country and dates. `extra` is the
/// stop of the day a Today view is about.
fn exposed_stops(
    b: &Bundle,
    sections: &[Section],
    items: &[SharedItem],
    extra: Option<&str>,
) -> Vec<SharedStop> {
    if sections.contains(&Section::Summary) {
        return b.stops.iter().map(full_stop).collect();
    }
    let mut used: Vec<&str> = items.iter().map(|i| i.stop_id.as_str()).collect();
    if sections.contains(&Section::Days) {
        used.extend(b.days.iter().filter_map(|d| d.stop_id.as_deref()));
        used.extend(extra);
    }
    b.stops
        .iter()
        .filter(|s| used.contains(&s.id.as_str()))
        .map(label_stop)
        .collect()
}

/// The `GET /shared/{token}` body for the given sections.
pub fn build_shared_trip(b: &Bundle, sections: &[Section]) -> SharedTrip {
    let has = |s: Section| sections.contains(&s);
    let items = visible_items(b, sections);
    let stops = exposed_stops(b, sections, &items, None);
    SharedTrip {
        name: b.meta.name.clone(),
        start_date: b.meta.start_date.clone().filter(|_| has(Section::Summary)),
        end_date: b.meta.end_date.clone().filter(|_| has(Section::Summary)),
        sections: sections.to_vec(),
        stops: (!stops.is_empty()).then(|| stops.clone()),
        items: (has(Section::Lists) || has(Section::Skipped)).then(|| items.clone()),
        lodgings: has(Section::Lodging).then(|| b.lodgings.iter().map(shared_lodging).collect()),
        legs: has(Section::Legs).then(|| b.legs.iter().map(shared_leg).collect()),
        days: has(Section::Days).then(|| {
            b.days
                .iter()
                .map(|d| shared_day(d, sections, &items, &stops))
                .collect()
        }),
    }
}

/// The `GET /shared/{token}/today` body. Caller has checked that `days` is shared.
pub fn build_shared_today(
    b: &Bundle,
    sections: &[Section],
    c: &TodayCalc,
    destination: Option<DestinationInfo>,
) -> SharedTodayView {
    let has = |s: Section| sections.contains(&s);
    let ds = c.date.format("%Y-%m-%d").to_string();
    let items = visible_items(b, sections);
    let stops = exposed_stops(b, sections, &items, c.stop.as_ref().map(|s| s.id.as_str()));
    let mut day = b
        .days
        .iter()
        .find(|d| d.date == ds)
        .cloned()
        .unwrap_or_else(|| empty_day(&ds));
    day.stop_id = c.stop.as_ref().map(|s| s.id.clone());
    SharedTodayView {
        state: c.state.into(),
        day_number: c.day_number.filter(|_| has(Section::Summary)),
        stop: c
            .stop
            .as_ref()
            .filter(|_| has(Section::Summary))
            .map(full_stop),
        lodging: lodging_for(&b.lodgings, c.date)
            .filter(|_| has(Section::Lodging))
            .map(shared_lodging),
        legs: has(Section::Legs)
            .then(|| legs_on(&b.legs, &ds).into_iter().map(shared_leg).collect()),
        day: shared_day(&day, sections, &items, &stops),
        destination: destination.filter(|_| has(Section::Destinations)),
        date: ds,
    }
}

fn parse_sections(v: &Value) -> ApiResult<Vec<Section>> {
    let secs: Vec<Section> =
        serde_json::from_value(v.clone()).map_err(|_| ApiError::bad("invalid sections"))?;
    let mut uniq = secs.clone();
    uniq.dedup();
    if secs.is_empty()
        || secs.len() > 7
        || secs.iter().enumerate().any(|(i, s)| secs[..i].contains(s))
    {
        return Err(ApiError::bad("sections must be 1 to 7 distinct values"));
    }
    Ok(secs)
}

fn parse_expiry(v: &Value) -> ApiResult<Option<String>> {
    match v {
        Value::Null => Ok(None),
        Value::String(x) => DateTime::parse_from_rfc3339(x)
            .map(|d| {
                Some(
                    d.with_timezone(&chrono::Utc)
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                )
            })
            .map_err(|_| ApiError::bad("expiresAt must be an RFC 3339 timestamp")),
        _ => Err(ApiError::bad("expiresAt must be a string or null")),
    }
}

impl App {
    fn link_view(&self, r: &Row) -> ShareLink {
        ShareLink {
            id: s(r, "id").unwrap_or("").into(),
            hint: s(r, "hint").unwrap_or("").into(),
            label: s(r, "label").map(String::from),
            sections: r
                .get("sections")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
            expires_at: s(r, "expiresAt").map(String::from),
            created_at: s(r, "createdAt").unwrap_or("").into(),
        }
    }

    pub async fn list_share_links(&self, uid: &str, tid: &str) -> ApiResult<Vec<ShareLink>> {
        self.need(tid, uid, Role::Editor).await?;
        Ok(self
            .store
            .query(&trip_pk(tid), Some("SHARE#"))
            .await?
            .iter()
            .map(|r| self.link_view(r))
            .collect())
    }

    pub async fn create_share_link(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<ShareLinkCreated> {
        self.need(tid, uid, Role::Editor).await?;
        let sections = parse_sections(body.get("sections").unwrap_or(&Value::Null))?;
        let label = body
            .get("label")
            .and_then(Value::as_str)
            .filter(|l| !l.is_empty())
            .map(String::from);
        validate::day_text(&label, &None).and_then(|_| {
            if label.as_ref().is_some_and(|l| l.chars().count() > 100) {
                Err(ApiError::bad("label is longer than 100 characters"))
            } else {
                Ok(())
            }
        })?;
        let expires = body
            .get("expiresAt")
            .map(parse_expiry)
            .transpose()?
            .flatten();
        if self.store.query(&trip_pk(tid), Some("SHARE#")).await?.len() >= validate::MAX_SHARE_LINKS
        {
            return Err(ApiError::bad("at most 20 share links per trip"));
        }
        let (id, token) = (new_id(), new_token());
        // The raw token is never stored: only its hash (lookup) and its last 4 characters (hint).
        let hash = sha256_hex(&token);
        let hint: String = {
            let c: Vec<char> = token.chars().collect();
            c[c.len().saturating_sub(4)..].iter().collect()
        };
        let mut r = Row::new();
        for (k, v) in [
            ("PK", json!(trip_pk(tid))),
            ("SK", json!(format!("SHARE#{id}"))),
            ("id", json!(id)),
            ("hint", json!(hint)),
            ("tokenHash", json!(hash)),
            ("sections", json!(sections)),
            ("createdAt", json!(self.now_s())),
            ("GSI2PK", json!(format!("SHARE#{hash}"))),
            ("GSI2SK", json!("SHARE")),
        ] {
            r.insert(k.into(), v);
        }
        if let Some(l) = label {
            r.insert("label".into(), l.into());
        }
        if let Some(e) = expires {
            r.insert("expiresAt".into(), e.into());
        }
        self.store.put(r.clone(), Cond::NotExists).await?;
        let v = self.link_view(&r);
        Ok(ShareLinkCreated {
            url: self
                .web_base_url
                .as_ref()
                .map(|b| format!("{}/s/{token}", b.trim_end_matches('/'))),
            token,
            id: v.id,
            hint: v.hint,
            label: v.label,
            sections: v.sections,
            expires_at: v.expires_at,
            created_at: v.created_at,
        })
    }

    pub async fn update_share_link(
        &self,
        uid: &str,
        tid: &str,
        lid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<ShareLink> {
        self.need(tid, uid, Role::Editor).await?;
        let _ = req_version; // share links carry no version: last write wins
        let mut r = self
            .store
            .get(&trip_pk(tid), &format!("SHARE#{lid}"))
            .await?
            .ok_or(ApiError::NotFound)?;
        if let Some(v) = body.get("sections") {
            r.insert("sections".into(), json!(parse_sections(v)?));
        }
        if let Some(v) = body.get("label") {
            match v.as_str() {
                Some(l) if l.chars().count() > 100 => {
                    return Err(ApiError::bad("label is longer than 100 characters"))
                }
                Some(l) if !l.is_empty() => {
                    r.insert("label".into(), l.into());
                }
                _ => {
                    r.remove("label");
                }
            }
        }
        if let Some(v) = body.get("expiresAt") {
            match parse_expiry(v)? {
                Some(e) => r.insert("expiresAt".into(), e.into()),
                None => r.remove("expiresAt"),
            };
        }
        self.store.put(r.clone(), Cond::Exists).await?;
        Ok(self.link_view(&r))
    }

    pub async fn revoke_share_link(&self, uid: &str, tid: &str, lid: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Editor).await?;
        let key = format!("SHARE#{lid}");
        self.store
            .get(&trip_pk(tid), &key)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.store.delete(&trip_pk(tid), &key).await?;
        Ok(())
    }

    /// Token to (trip id, sections). Unknown, revoked and expired tokens are all 404.
    pub async fn resolve_share(&self, token: &str) -> ApiResult<(String, Vec<Section>)> {
        if token.len() < 32 || token.len() > 128 {
            return Err(ApiError::NotFound);
        }
        let hash = sha256_hex(token);
        let key = self
            .store
            .query_gsi2(&format!("SHARE#{hash}"), None)
            .await?
            .into_iter()
            .next()
            .ok_or(ApiError::NotFound)?;
        let r = self
            .store
            .get(pk(&key), sk(&key))
            .await?
            .ok_or(ApiError::NotFound)?;
        if s(&r, "tokenHash") != Some(hash.as_str())
            || s(&r, "expiresAt").is_some_and(|e| e <= self.now_s().as_str())
        {
            return Err(ApiError::NotFound);
        }
        let sections: Vec<Section> = r
            .get("sections")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        Ok((pk(&r).trim_start_matches("TRIP#").to_string(), sections))
    }

    pub async fn shared_trip(&self, token: &str) -> ApiResult<SharedTrip> {
        let (tid, sections) = self.resolve_share(token).await?;
        let b = self.load_bundle(&tid).await?;
        Ok(build_shared_trip(&b, &sections))
    }

    pub async fn shared_today(
        &self,
        token: &str,
        date: Option<&str>,
        tz: Option<&str>,
    ) -> ApiResult<SharedTodayView> {
        let (tid, sections) = self.resolve_share(token).await?;
        if !sections.contains(&Section::Days) {
            return Err(ApiError::NotFound);
        }
        let b = self.load_bundle(&tid).await?;
        let c = self.calc_today(&b, date, tz)?;
        let destination = match (
            sections.contains(&Section::Destinations),
            c.stop.as_ref().and_then(|s| s.country.clone()),
        ) {
            (true, Some(country)) => {
                let (home, cur) = self.home_of(&b.meta.owner_id).await?;
                self.destination_if_foreign(&country, home.as_deref(), cur.as_deref())
                    .await
            }
            _ => None,
        };
        Ok(build_shared_today(&b, &sections, &c, destination))
    }

    pub async fn shared_destinations(&self, token: &str) -> ApiResult<DestinationList> {
        let (tid, sections) = self.resolve_share(token).await?;
        if !sections.contains(&Section::Destinations) {
            return Err(ApiError::NotFound);
        }
        let b = self.load_bundle(&tid).await?;
        let (home, cur) = self.home_of(&b.meta.owner_id).await?;
        Ok(self
            .destinations_for(&b.stops, home.as_deref(), cur.as_deref())
            .await)
    }
}
