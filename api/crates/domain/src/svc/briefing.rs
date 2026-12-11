//! Destination briefing (DESIGN 8a): header facts from datasets plus ten sections from the shared
//! research pool. Reading the briefing also starts research for keys that need it.
use super::app::*;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::pool::*;
use crate::{cities, countries, facts, validate};
use chrono::{Datelike, NaiveDate, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{json, Value};

/// City id of a stop: the stored one, or a unique `(name, country)` match for older free-text stops
/// (derived on read, not written back, so a read never conflicts with an editor's write).
pub fn stop_city_id(st: &Stop) -> Option<String> {
    st.city_id
        .clone()
        .or_else(|| cities::unique_match(&st.name, st.country.as_deref()?))
}

/// The holiday years a stop needs: the years its dates touch (at most 3), else the current year.
pub fn holiday_years(st: &Stop, today: NaiveDate) -> Vec<i32> {
    let (a, d) = stop_range(st);
    match (a, d) {
        (Some(a), Some(d)) => (a.year()..=d.year()).take(3).collect(),
        (Some(a), None) => vec![a.year()],
        _ => vec![today.year()],
    }
}

fn stop_range(st: &Stop) -> (Option<NaiveDate>, Option<NaiveDate>) {
    let p = |s: &Option<String>| s.as_deref().and_then(validate::parse_date);
    let (a, d) = (p(&st.arrival_date), p(&st.departure_date));
    (a.or(d), d.or(a))
}

/// Every pooled key of a stop (plugs are static). `home` is the viewer's home country: money, customs
/// and laws are keyed by it (shared by everyone with the same home), the rest by place only.
pub fn stop_keys(
    st: &Stop,
    city_id: &str,
    today: NaiveDate,
    home: Option<&str>,
) -> Vec<ResearchKey> {
    let Some(country) = st.country.as_deref() else {
        return vec![];
    };
    let mut keys = vec![];
    for s in SectionKey::ALL {
        match s {
            SectionKey::Plugs => {}
            SectionKey::Holidays => {
                for y in holiday_years(st, today) {
                    keys.push(ResearchKey::new(s, country, Some(y)));
                }
            }
            s if s.is_city() => keys.push(ResearchKey::new(s, city_id, None)),
            s => keys.push(ResearchKey::new(s, country, None).with_home(home)),
        }
    }
    keys
}

/// UTC offset difference `tz - home` in hours at noon UTC of `date` (DST-safe, fractional zones).
pub fn hours_between(tz: &str, home: &str, date: NaiveDate) -> Option<f64> {
    let (a, b): (Tz, Tz) = (tz.parse().ok()?, home.parse().ok()?);
    let t = Utc.from_utc_datetime(&date.and_hms_opt(12, 0, 0)?);
    let off = |z: Tz| {
        z.offset_from_utc_datetime(&t.naive_utc())
            .fix()
            .local_minus_utc()
    };
    Some(f64::from(off(a) - off(b)) / 3600.0)
}

fn months_of(st: &Stop) -> Vec<u32> {
    let (Some(a), Some(d)) = stop_range(st) else {
        return vec![];
    };
    let mut out: Vec<u32> = vec![];
    let mut m = NaiveDate::from_ymd_opt(a.year(), a.month(), 1);
    while let Some(x) = m.filter(|x| *x <= d && out.len() < 12) {
        out.push(x.month());
        m = x.checked_add_months(chrono::Months::new(1));
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn section(key: SectionKey) -> BriefingSection {
    BriefingSection {
        status: "pending".into(),
        origin: key.origin().into(),
        check_official_sources: matches!(key, SectionKey::Crime | SectionKey::Laws).then_some(true),
        ..Default::default()
    }
}

fn ts(t: chrono::DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl App {
    /// Starts research for every key that needs it (missing, stale, or failed past the cool-down) and
    /// returns the decisions in key order. Best effort: a failed start leaves the key pending.
    async fn ensure_keys(&self, keys: &[ResearchKey]) -> Vec<(KeyState, Decision)> {
        let states = self.pool.get(keys).await;
        let now = self.now();
        let mut out = Vec::with_capacity(keys.len());
        for (k, st) in keys.iter().zip(states) {
            let d = decide(&st, now);
            if matches!(
                d,
                Decision::Serve { start: true, .. } | Decision::Pending { start: true }
            ) {
                let _ = self.pool.start(k).await;
            }
            out.push((st, d));
        }
        out
    }

    /// Hook for stop writes: research the stop's city and country once for everybody.
    /// `home` is the home country of the user who wrote the stop.
    pub async fn briefing_hook(&self, st: &Stop, home: Option<&str>) {
        if let Some(cid) = stop_city_id(st) {
            let keys = stop_keys(st, &cid, self.now().date_naive(), home);
            self.ensure_keys(&keys).await;
        }
    }

    pub async fn get_briefing(&self, uid: &str, tid: &str, sid: &str) -> ApiResult<CityBriefing> {
        self.need(tid, uid, Role::Viewer).await?;
        let st: Stop = from_row(
            &self
                .store
                .get(&trip_pk(tid), &format!("STOP#{sid}"))
                .await?
                .ok_or(ApiError::NotFound)?,
        )?;
        self.briefing_for(&st, uid, Mode::Full).await
    }

    /// Header facts of every stop, in stop order. Reads no research and starts none.
    pub async fn briefing_headers(&self, uid: &str, tid: &str) -> ApiResult<Vec<CityBriefing>> {
        self.need(tid, uid, Role::Viewer).await?;
        let mut out = vec![];
        for st in self.load_stops(tid).await? {
            out.push(self.briefing_for(&st, uid, Mode::HeaderOnly).await?);
        }
        Ok(out)
    }

    /// Read-only briefing of every stop for a share link: only the sections the link includes, for the stored
    /// results only (a public read never starts research). No header: it holds the owner's home city and currency.
    pub async fn shared_briefing(&self, token: &str) -> ApiResult<Vec<SharedBriefing>> {
        let (tid, sections) = self.resolve_share(token).await?;
        let keys: Vec<&str> = sections.iter().filter_map(|s| s.briefing_key()).collect();
        if keys.is_empty() {
            return Err(ApiError::NotFound);
        }
        let owner = self.trip_meta(&tid).await?.owner_id;
        let mut out = vec![];
        for st in self.load_stops(&tid).await? {
            let cb = self.briefing_for(&st, &owner, Mode::ReadOnly).await?;
            let mut map = std::collections::BTreeMap::new();
            if let Some(Value::Object(all)) = cb.sections.and_then(|s| serde_json::to_value(s).ok())
            {
                for (k, v) in all {
                    if keys.contains(&k.as_str()) {
                        if let Ok(sec) = serde_json::from_value(v) {
                            map.insert(k, sec);
                        }
                    }
                }
            }
            out.push(SharedBriefing {
                stop_id: cb.stop_id,
                needs_city: cb.needs_city,
                sections: map,
            });
        }
        Ok(out)
    }

    async fn briefing_for(&self, st: &Stop, uid: &str, mode: Mode) -> ApiResult<CityBriefing> {
        let st = st.clone();
        let user = self.get_user(uid).await?;
        let (home_country, home_currency) = self.home_of(uid).await?;
        let home_city = user
            .as_ref()
            .and_then(|u| u.home_city_id.as_deref())
            .and_then(cities::by_id);
        let city_id = stop_city_id(&st);
        let city = city_id.as_deref().and_then(cities::by_id);
        let today = self.now().date_naive();

        let header = match st.country.as_deref().and_then(countries::get) {
            None => None,
            Some(cm) => {
                let currency = cm.currencies.first().cloned().unwrap_or_default();
                let fx = match home_currency.as_deref() {
                    Some(h) if h != currency => self.fx.rate(&currency, h).await,
                    _ => None,
                };
                let f = facts::get(&cm.code);
                let tz = city
                    .as_ref()
                    .map(|c| c.timezone.to_string())
                    .or(st.timezone.clone());
                let (a, d) = stop_range(&st);
                let (arr, dep) = (a.unwrap_or(today), d.unwrap_or(today));
                let (h1, h2) = match (tz.as_deref(), home_city.as_ref()) {
                    (Some(tz), Some(h)) => {
                        let h1 = hours_between(tz, h.timezone, arr);
                        let h2 = hours_between(tz, h.timezone, dep).filter(|x| Some(*x) != h1);
                        (h1, h2)
                    }
                    _ => (None, None),
                };
                Some(BriefingHeader {
                    city_id: city.as_ref().map(|c| c.city_id.clone()),
                    city_name: Some(
                        city.as_ref()
                            .map(|c| c.name.to_string())
                            .unwrap_or(st.name.clone()),
                    ),
                    state_or_province: city
                        .as_ref()
                        .filter(|c| !c.admin1.is_empty())
                        .map(|c| c.admin1.to_string()),
                    country: cm.code.clone(),
                    country_name: cm.name.clone(),
                    language: f.as_ref().map(|f| Language {
                        name: f.language.into(),
                        code: f.language_tag.into(),
                    }),
                    currency,
                    fx,
                    timezone: tz,
                    home_timezone: home_city.as_ref().map(|h| h.timezone.to_string()),
                    hours_from_home: h1,
                    hours_from_home_at_departure: h2,
                    flag_emoji: Some(facts::flag_emoji(&cm.code)),
                    flag: crate::flags::get(&cm.code),
                    advisory_url: home_country
                        .as_deref()
                        .and_then(|h| countries::advisory_url(h, &cm.code)),
                })
            }
        };

        let sections = match (&city, st.country.as_deref(), mode) {
            (_, _, Mode::HeaderOnly) => None,
            (Some(c), Some(country), _) => Some(
                self.sections_for(
                    &st,
                    &c.city_id,
                    country,
                    today,
                    home_country.as_deref(),
                    mode == Mode::Full,
                )
                .await,
            ),
            _ => None,
        };
        Ok(CityBriefing {
            stop_id: st.id,
            needs_city: city.is_none(),
            needs_home_city: home_city.is_none(),
            header,
            sections,
        })
    }

    async fn sections_for(
        &self,
        st: &Stop,
        city_id: &str,
        country: &str,
        today: NaiveDate,
        home: Option<&str>,
        trigger: bool,
    ) -> BriefingSections {
        let keys = stop_keys(st, city_id, today, home);
        let res = if trigger {
            self.ensure_keys(&keys).await
        } else {
            let now = self.now();
            self.pool
                .get(&keys)
                .await
                .into_iter()
                .map(|s| {
                    let d = decide(&s, now);
                    (s, d)
                })
                .collect()
        };
        let mut by: std::collections::BTreeMap<SectionKey, BriefingSection> = SectionKey::ALL
            .into_iter()
            .map(|k| (k, section(k)))
            .collect();
        // all keys except holidays map 1:1
        let mut holidays: Vec<(KeyState, Decision)> = vec![];
        for (k, (st_, d)) in keys.iter().zip(res) {
            if k.section == SectionKey::Holidays {
                holidays.push((st_, d));
                continue;
            }
            let s = by.get_mut(&k.section).expect("all sections");
            fill(s, &st_, &d);
        }
        // money: fall back to the old PAY# row until the pool has a result
        if let Some(s) = by.get_mut(&SectionKey::Money) {
            if s.data.is_none() {
                if let Some(p) = self
                    .payments
                    .get(country, self.now())
                    .await
                    .filter(|p| p.status == "ready")
                {
                    s.status = "complete".into();
                    s.researched_at = p.researched_at.clone();
                    s.sources = p.sources.clone().unwrap_or_default();
                    s.failure_reason = None;
                    s.data = Some(json!({
                        "cashUsage": p.cash_usage,
                        "cardAcceptance": p.card_acceptance,
                        "tips": p.tips,
                    }));
                    strip_nulls(s.data.as_mut());
                }
            }
        }
        if let Some(s) = by.get_mut(&SectionKey::Weather) {
            if let Some(Value::Object(m)) = s.data.as_mut() {
                m.insert("tripMonths".into(), json!(months_of(st)));
            }
        }
        if let Some(s) = by.get_mut(&SectionKey::Plugs) {
            match facts::get(country) {
                Some(f) => {
                    s.status = "complete".into();
                    let mut d =
                        json!({"plugTypes": f.plugs, "voltage": f.volts, "frequencyHz": f.hz});
                    if let Some(n) = f.note {
                        d["notes"] = n.into();
                    }
                    s.data = Some(d);
                    s.sources = vec![PaymentSource {
                        url: "https://www.iec.ch/world-plugs".into(),
                        title: Some("IEC World Plugs".into()),
                    }];
                }
                None => {
                    s.status = "failed".into();
                    s.failure_reason = Some("no_data".into());
                }
            }
        }
        if let Some(s) = by.get_mut(&SectionKey::Holidays) {
            *s = merge_holidays(st, holidays, today);
        }
        let mut take = |k| by.remove(&k).expect("all sections");
        BriefingSections {
            money: take(SectionKey::Money),
            transit: take(SectionKey::Transit),
            airport: take(SectionKey::Airport),
            crime: take(SectionKey::Crime),
            plugs: take(SectionKey::Plugs),
            weather: take(SectionKey::Weather),
            customs: take(SectionKey::Customs),
            laws: take(SectionKey::Laws),
            holidays: take(SectionKey::Holidays),
            dish: take(SectionKey::Dish),
        }
    }

    /// Operator: start a job now, even for a fresh result.
    pub async fn operator_refresh(
        &self,
        id: &Identity,
        section: &str,
        scope: &str,
        year: Option<i32>,
    ) -> ApiResult<ResearchJobStatus> {
        let key = self.operator_key(id, section, scope, year)?;
        let out = self
            .pool
            .start(&key)
            .await
            .map_err(|_| ApiError::Internal("research pool".into()))?;
        Ok(ResearchJobStatus {
            section: key.section.as_str().into(),
            scope_key: key.scope,
            status: match out {
                StartOutcome::Queued => "queued",
                StartOutcome::AlreadyRunning => "already_running",
                StartOutcome::Capped => return Err(ApiError::RateLimited),
            }
            .into(),
        })
    }

    /// Operator: stop serving a stored result.
    pub async fn operator_invalidate(
        &self,
        id: &Identity,
        section: &str,
        scope: &str,
        year: Option<i32>,
    ) -> ApiResult<()> {
        let key = self.operator_key(id, section, scope, year)?;
        self.pool
            .invalidate(&key)
            .await
            .map_err(|_| ApiError::Internal("research pool".into()))?;
        Ok(())
    }

    fn operator_key(
        &self,
        id: &Identity,
        section: &str,
        scope: &str,
        year: Option<i32>,
    ) -> ApiResult<ResearchKey> {
        if !id.operator {
            return Err(ApiError::Forbidden);
        }
        ResearchKey::parse(section, scope, year)
            .ok_or_else(|| ApiError::bad("unknown section, scope or year"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// Member read: sections, starting research where needed.
    Full,
    /// Header only, no research read or started.
    HeaderOnly,
    /// Public share read: stored sections only, nothing started.
    ReadOnly,
}

fn strip_nulls(v: Option<&mut Value>) {
    if let Some(Value::Object(m)) = v {
        m.retain(|_, x| !x.is_null());
    }
}

fn fill(s: &mut BriefingSection, st: &KeyState, d: &Decision) {
    match d {
        Decision::Serve { stale, .. } => {
            let r = st.result.as_ref().expect("serve has a result");
            s.status = "complete".into();
            s.stale = stale.then_some(true);
            s.researched_at = Some(ts(r.researched_at));
            s.sources = r.sources.clone();
            s.data = Some(r.data.clone());
        }
        Decision::Pending { .. } => s.status = "pending".into(),
        Decision::Failed { reason } => {
            s.status = "failed".into();
            s.failure_reason = Some(reason.chars().take(64).collect());
        }
    }
}

/// Holidays of all needed years, filtered to the stop dates (or the rest of this year without dates).
fn merge_holidays(
    st: &Stop,
    parts: Vec<(KeyState, Decision)>,
    today: NaiveDate,
) -> BriefingSection {
    let mut s = section(SectionKey::Holidays);
    let years = holiday_years(st, today);
    if let Some((_, Decision::Failed { reason })) = parts
        .iter()
        .find(|(_, d)| matches!(d, Decision::Failed { .. }))
    {
        s.status = "failed".into();
        s.failure_reason = Some(reason.clone());
        return s;
    }
    if parts
        .iter()
        .any(|(_, d)| matches!(d, Decision::Pending { .. }))
        || parts.is_empty()
    {
        return s;
    }
    let (from, to) = match stop_range(st) {
        (Some(a), Some(d)) => (a, d),
        _ => (
            today,
            NaiveDate::from_ymd_opt(today.year(), 12, 31).unwrap_or(today),
        ),
    };
    let mut items: Vec<Value> = vec![];
    let mut oldest: Option<chrono::DateTime<Utc>> = None;
    for (k, d) in &parts {
        let Some(r) = &k.result else { continue };
        if matches!(d, Decision::Serve { stale: true, .. }) {
            s.stale = Some(true);
        }
        oldest = Some(oldest.map_or(r.researched_at, |o| o.min(r.researched_at)));
        for src in &r.sources {
            if !s.sources.contains(src) {
                s.sources.push(src.clone());
            }
        }
        for h in r
            .data
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let in_range = h
                .get("date")
                .and_then(Value::as_str)
                .and_then(validate::parse_date)
                .is_some_and(|x| x >= from && x <= to);
            if in_range && items.len() < 60 {
                items.push(h.clone());
            }
        }
    }
    items.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    s.status = "complete".into();
    s.researched_at = oldest.map(ts);
    s.data = Some(json!({"years": years, "items": items}));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        validate::parse_date(s).unwrap()
    }

    #[test]
    fn offsets_follow_dst_on_the_date() {
        // Sydney vs London: AEDT/GMT in January (+11), AEST/BST in July (+9)
        assert_eq!(
            hours_between("Australia/Sydney", "Europe/London", d("2027-01-15")),
            Some(11.0)
        );
        assert_eq!(
            hours_between("Australia/Sydney", "Europe/London", d("2027-07-15")),
            Some(9.0)
        );
        // half and three-quarter hour zones
        assert_eq!(
            hours_between("Asia/Kolkata", "Etc/UTC", d("2027-03-01")),
            Some(5.5)
        );
        assert_eq!(
            hours_between("Asia/Kathmandu", "Etc/UTC", d("2027-03-01")),
            Some(5.75)
        );
        assert_eq!(
            hours_between("Asia/Tokyo", "America/New_York", d("2027-03-01")),
            Some(14.0)
        );
        assert_eq!(
            hours_between("Asia/Tokyo", "America/New_York", d("2027-03-20")),
            Some(13.0)
        );
        assert!(hours_between("Nope/Zone", "Etc/UTC", d("2027-03-01")).is_none());
    }

    #[test]
    fn holiday_years_and_trip_months() {
        let mut st = Stop {
            id: "s".into(),
            name: "Tokyo".into(),
            country: Some("JP".into()),
            arrival_date: Some("2027-12-28".into()),
            departure_date: Some("2028-01-04".into()),
            ..Default::default()
        };
        assert_eq!(holiday_years(&st, d("2027-01-01")), vec![2027, 2028]);
        assert_eq!(months_of(&st), vec![1, 12]);
        st.arrival_date = None;
        st.departure_date = None;
        assert_eq!(holiday_years(&st, d("2027-05-05")), vec![2027]);
        assert!(months_of(&st).is_empty());
        let keys = stop_keys(&st, "JP-1850147", d("2027-05-05"), None);
        assert_eq!(keys.len(), 9); // plugs are static
                                   // viewers with the same home share keys; money, customs and laws differ by home, the rest do not
        let us = stop_keys(&st, "JP-1850147", d("2027-05-05"), Some("US"));
        let uk = stop_keys(&st, "JP-1850147", d("2027-05-05"), Some("GB"));
        let us2 = stop_keys(&st, "JP-1850147", d("2027-05-05"), Some("US"));
        assert_eq!(us, us2);
        let differ: Vec<_> = us
            .iter()
            .zip(&uk)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| a.section)
            .collect();
        assert_eq!(
            differ,
            [SectionKey::Money, SectionKey::Customs, SectionKey::Laws]
        );
        assert_eq!(
            keys.iter().filter(|k| k.home.is_some()).count(),
            0,
            "no home: neutral variant"
        );
        assert!(keys
            .iter()
            .any(|k| k.object_key() == "research/country/JP/holidays-2027.json"));
        assert!(keys
            .iter()
            .any(|k| k.object_key() == "research/city/JP-1850147/dish.json"));
    }

    #[test]
    fn free_text_stops_get_a_city_only_on_a_unique_match() {
        let mut st = Stop {
            name: "Tokyo".into(),
            country: Some("JP".into()),
            ..Default::default()
        };
        assert_eq!(stop_city_id(&st).as_deref(), Some("JP-1850147"));
        st.name = "Springfield".into();
        st.country = Some("US".into());
        assert!(stop_city_id(&st).is_none());
        st.country = None;
        assert!(stop_city_id(&st).is_none());
    }
}
