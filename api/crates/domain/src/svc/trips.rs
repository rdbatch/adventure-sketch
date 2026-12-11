//! Trips: list, create (with companion auto-add and research hook), read, update, delete, leave.
use super::app::*;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::store::*;
use crate::validate;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Everything stored under one trip, parsed once and reused by detail, shared and today views.
pub struct Bundle {
    pub meta: TripMeta,
    pub member_rows: Vec<Row>,
    pub pending_rows: Vec<Row>,
    pub stops: Vec<Stop>,
    pub items: Vec<Item>,
    pub lodgings: Vec<Lodging>,
    pub legs: Vec<Leg>,
    pub days: Vec<Day>,
}

impl App {
    pub async fn load_bundle(&self, tid: &str) -> ApiResult<Bundle> {
        let rows = self.store.query(&trip_pk(tid), None).await?;
        let mut meta = None;
        let mut b = Bundle {
            meta: TripMeta {
                id: tid.into(),
                name: String::new(),
                start_date: None,
                end_date: None,
                description: None,
                cover_colors: None,
                version: 1,
                private: false,
                owner_id: String::new(),
                created_at: String::new(),
                updated_at: String::new(),
            },
            member_rows: vec![],
            pending_rows: vec![],
            stops: vec![],
            items: vec![],
            lodgings: vec![],
            legs: vec![],
            days: vec![],
        };
        let mut days: BTreeMap<String, Day> = BTreeMap::new();
        for r in &rows {
            let k = sk(r);
            if k == "META" {
                meta = Some(from_row::<TripMeta>(r)?);
            } else if k.starts_with("MEMBER#") {
                b.member_rows.push(r.clone());
            } else if k.starts_with("PENDING#") {
                b.pending_rows.push(r.clone());
            } else if k.starts_with("STOP#") {
                b.stops.push(from_row(r)?);
            } else if k.starts_with("ITEM#") {
                b.items.push(from_row(r)?);
            } else if k.starts_with("LODGING#") {
                b.lodgings.push(from_row(r)?);
            } else if k.starts_with("LEG#") {
                b.legs.push(from_row(r)?);
            } else if let Some(rest) = k.strip_prefix("DAY#") {
                let date = rest.get(..10).unwrap_or(rest).to_string();
                if rest.contains("#ENTRY#") {
                    let e: DayEntry = from_row(r)?;
                    days.entry(date.clone())
                        .or_insert_with(|| Day {
                            date,
                            version: 1,
                            ..Default::default()
                        })
                        .entries
                        .push(e);
                } else {
                    let d: Day = from_row(r)?;
                    let e = days.entry(date).or_insert_with(|| d.clone());
                    e.version = d.version;
                    e.title = d.title;
                    e.note = d.note;
                }
            }
        }
        b.meta = meta.ok_or(ApiError::NotFound)?;
        b.stops.sort_by_key(|x| rank_key(&x.rank, &x.id));
        b.items.sort_by_key(|x| rank_key(&x.rank, &x.id));
        b.lodgings
            .sort_by(|a, b| (&a.check_in_date, &a.id).cmp(&(&b.check_in_date, &b.id)));
        for l in &mut b.legs {
            super::places::resolve_leg(l, &b.stops);
        }
        b.legs
            .sort_by(|a, b| (&a.depart_at, &a.id).cmp(&(&b.depart_at, &b.id)));
        for d in days.values_mut() {
            d.entries.sort_by_key(|x| rank_key(&x.rank, &x.id));
            d.stop_id = super::today::stop_for_date(&b.stops, &d.date).map(|s| s.id.clone());
        }
        b.days = days.into_values().collect();
        Ok(b)
    }

    pub async fn list_trips(
        &self,
        uid: &str,
        limit: Option<usize>,
        cursor: Option<String>,
    ) -> ApiResult<(Vec<TripSummary>, Option<String>)> {
        let limit = limit.unwrap_or(50).clamp(1, 100);
        let page = self
            .store
            .query_gsi1(&user_pk(uid), true, limit, cursor)
            .await?;
        let items = page
            .rows
            .iter()
            .map(|r| TripSummary {
                id: pk(r).trim_start_matches("TRIP#").to_string(),
                name: s(r, "tripName").unwrap_or("").into(),
                start_date: s(r, "startDate").map(String::from),
                end_date: s(r, "endDate").map(String::from),
                role: parse_role(s(r, "role").unwrap_or("viewer")),
                private: r.get("private").and_then(Value::as_bool).unwrap_or(false),
                cities: r
                    .get("cities")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| c.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                cover_colors: r
                    .get("coverColors")
                    .and_then(|v| serde_json::from_value(v.clone()).ok()),
            })
            .collect();
        Ok((items, page.next))
    }

    pub async fn create_trip(&self, uid: &str, body: &Map<String, Value>) -> ApiResult<Trip> {
        let name = body
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let opt = |k: &str| {
            body.get(k)
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(String::from)
        };
        let (start, end) = (opt("startDate"), opt("endDate"));
        let description = opt("description");
        validate::trip(&name, &start, &end)?;
        validate::len("description", &description, 5000)?;
        let cover_colors: Option<Vec<String>> = match body.get("coverColors") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                serde_json::from_value(v.clone())
                    .map_err(|_| ApiError::bad("coverColors must be an array of strings"))?,
            ),
        };
        validate::cover_colors(&cover_colors)?;
        let private = match body.get("private") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            _ => return Err(ApiError::bad("private must be a boolean")),
        };
        let stop_inputs: Vec<Map<String, Value>> = match body.get("stops") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(a)) if a.len() <= validate::MAX_STOPS => a
                .iter()
                .map(|v| {
                    v.as_object()
                        .cloned()
                        .ok_or_else(|| ApiError::bad("stops must be objects"))
                })
                .collect::<ApiResult<_>>()?,
            _ => return Err(ApiError::bad("stops must be an array of at most 50")),
        };
        let now = self.now_s();
        let tid = new_id();
        let mut stops: Vec<Stop> = vec![];
        for inp in &stop_inputs {
            let base = json!({"id": new_id(), "version": 1})
                .as_object()
                .unwrap()
                .clone();
            let mut st: Stop = merge(&base, inp, STOP_FIELDS)?;
            if st.rank.is_none() {
                st.rank = Some(self.next_rank(stops.iter().filter_map(|x| x.rank.as_deref())));
            }
            validate::stop(&mut st)?;
            stops.push(st);
        }
        let meta = TripMeta {
            id: tid.clone(),
            name,
            start_date: start,
            end_date: end,
            description,
            cover_colors,
            version: 1,
            private,
            owner_id: uid.into(),
            created_at: now.clone(),
            updated_at: now,
        };
        let mut sorted = stops.clone();
        sorted.sort_by_key(|x| rank_key(&x.rank, &x.id));
        let cities = cities_of(&sorted);

        let mut ops = vec![
            Op::Put(row_of(&meta, &trip_pk(&tid), "META"), Cond::NotExists),
            Op::Put(
                self.member_row(&meta, uid, Role::Owner, &cities),
                Cond::NotExists,
            ),
        ];
        if !private {
            ops.extend(self.companion_ops(&meta, uid, &cities).await?);
        }
        for st in &stops {
            ops.push(Op::Put(
                row_of(st, &trip_pk(&tid), &format!("STOP#{}", st.id)),
                Cond::NotExists,
            ));
        }
        self.store.transact(ops).await?;

        let (home, _) = self.home_of(uid).await?;
        for c in stops.iter().filter_map(|s| s.country.as_deref()) {
            self.research_hook(home.as_deref(), c).await;
        }
        for st in &stops {
            self.briefing_hook(st, home.as_deref()).await;
        }
        Ok(meta.to_trip(Role::Owner))
    }

    /// Member (or pending member) writes for each companion of `uid`, skipping opt-outs and deleted accounts.
    async fn companion_ops(
        &self,
        meta: &TripMeta,
        uid: &str,
        cities: &[String],
    ) -> ApiResult<Vec<Op>> {
        let owner_email = self.get_user(uid).await?.map(|u| u.email);
        let mut ops = vec![];
        let mut seen = vec![uid.to_string()];
        for c in self.store.query(&user_pk(uid), Some("COMPANION#")).await? {
            let email = s(&c, "email").unwrap_or("").to_string();
            if owner_email.as_deref() == Some(email.as_str()) {
                continue;
            }
            match s(&c, "userId") {
                Some(u) => {
                    if seen.iter().any(|x| x == u)
                        || self.get_user(u).await?.is_none()
                        || self
                            .store
                            .get(&user_pk(u), &format!("OPTOUT#{uid}"))
                            .await?
                            .is_some()
                    {
                        continue;
                    }
                    seen.push(u.to_string());
                    ops.push(Op::Put(
                        self.member_row(meta, u, Role::Editor, cities),
                        Cond::NotExists,
                    ));
                }
                None => ops.push(Op::Put(
                    self.pending_row(&meta.id, &email, Role::Editor).1,
                    Cond::NotExists,
                )),
            }
        }
        Ok(ops)
    }

    /// `(pend_<id>, row)`
    pub fn pending_row(&self, tid: &str, email: &str, role: Role) -> (String, Row) {
        let pid = format!("pend_{}", new_id());
        let mut r = Row::new();
        r.insert("PK".into(), trip_pk(tid).into());
        r.insert("SK".into(), format!("PENDING#{pid}").into());
        r.insert("id".into(), pid.clone().into());
        r.insert("email".into(), email.into());
        r.insert("role".into(), role_str(role).into());
        r.insert("createdAt".into(), self.now_s().into());
        r.insert("GSI2PK".into(), format!("EMAIL#{email}").into());
        r.insert("GSI2SK".into(), trip_pk(tid).into());
        (pid, r)
    }

    /// Best-effort: start research for a foreign country. Never fails the request.
    pub async fn research_hook(&self, home: Option<&str>, country: &str) {
        if home.is_none_or(|h| h == country) || !crate::countries::is_valid(country) {
            return;
        }
        if self.payments.get(country, self.now()).await.is_none() {
            let _ = self.research.enqueue(country, false).await;
        }
    }

    pub async fn get_trip(&self, uid: &str, tid: &str) -> ApiResult<TripDetail> {
        let role = self.role(tid, uid).await?;
        let b = self.load_bundle(tid).await?;
        let members = self.members_view(&b).await?;
        let (home, _) = self.home_of(uid).await?;
        let mut stops = b.stops;
        for s in &mut stops {
            s.advisory_url = match (home.as_deref(), s.country.as_deref()) {
                (Some(h), Some(c)) if h != c => crate::countries::advisory_url(h, c),
                _ => None,
            };
        }
        Ok(TripDetail {
            trip: b.meta.to_trip(role),
            members,
            stops,
            items: b.items,
            lodgings: b.lodgings,
            legs: b.legs,
            days: b.days,
        })
    }

    pub async fn update_trip(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Trip> {
        let role = self.need(tid, uid, Role::Editor).await?;
        let version = req_version(body)?;
        let row = self
            .store
            .get(&trip_pk(tid), "META")
            .await?
            .ok_or(ApiError::NotFound)?;
        let cur: TripMeta = from_row(&row)?;
        if cur.version != version {
            return Err(ApiError::Conflict("version conflict".into()));
        }
        if let Some(p) = body.get("private") {
            if p.as_bool() != Some(cur.private) && role != Role::Owner {
                return Err(ApiError::Forbidden);
            }
        }
        let mut base = row.clone();
        base.insert("version".into(), (version + 1).into());
        base.insert("updatedAt".into(), self.now_s().into());
        let m: TripMeta = merge(
            &base,
            body,
            &[
                "name",
                "startDate",
                "endDate",
                "description",
                "private",
                "coverColors",
            ],
        )?;
        validate::trip(&m.name, &m.start_date, &m.end_date)?;
        validate::cover_colors(&m.cover_colors)?;
        validate::len("description", &m.description, 5000)?;
        self.store
            .put(row_of(&m, &trip_pk(tid), "META"), Cond::Version(version))
            .await?;
        self.refresh_members(tid).await?;
        Ok(m.to_trip(role))
    }

    pub async fn delete_trip(&self, uid: &str, tid: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Owner).await?;
        self.delete_trip_rows(tid).await
    }

    /// SHARE and INVITE rows first, then everything else, META last, so a half-deleted trip serves no links.
    pub async fn delete_trip_rows(&self, tid: &str) -> ApiResult<()> {
        let keys: Vec<(String, String)> = self
            .store
            .query(&trip_pk(tid), None)
            .await?
            .iter()
            .map(|r| (pk(r).to_string(), sk(r).to_string()))
            .collect();
        let (links, rest): (Vec<_>, Vec<_>) = keys
            .into_iter()
            .partition(|(_, k)| k.starts_with("SHARE#") || k.starts_with("INVITE#"));
        let (meta, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(_, k)| k == "META");
        self.store.delete_many(links).await?;
        self.store.delete_many(rest).await?;
        self.store.delete_many(meta).await?;
        Ok(())
    }

    pub async fn leave_trip(&self, uid: &str, tid: &str) -> ApiResult<()> {
        if self.role(tid, uid).await? == Role::Owner {
            return Err(ApiError::Conflict(
                "the owner cannot leave; delete the trip instead".into(),
            ));
        }
        self.store
            .delete(&trip_pk(tid), &format!("MEMBER#{uid}"))
            .await?;
        Ok(())
    }
}

/// `version` is required on every update (400 when missing or not a positive integer).
pub fn req_version(body: &Map<String, Value>) -> ApiResult<u64> {
    body.get("version")
        .and_then(Value::as_u64)
        .filter(|v| *v >= 1)
        .ok_or_else(|| ApiError::bad("version is required"))
}
