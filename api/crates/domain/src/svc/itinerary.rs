//! Stops, items, lodgings, legs, days and day entries. Every write is editor+ and, for updates, version-checked.
use super::app::*;
use super::places::{prepare_leg_body, resolve_leg};
use super::trips::req_version;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::store::*;
use crate::validate;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Map, Value};

fn base(id: &str, extra: Value) -> Map<String, Value> {
    let mut m = json!({"id": id, "version": 1}).as_object().unwrap().clone();
    if let Value::Object(e) = extra {
        m.extend(e);
    }
    m
}

impl App {
    /// Loads a row for a merge update: editor check, `version` present and equal to the stored one.
    async fn prepare<T: DeserializeOwned>(
        &self,
        tid: &str,
        uid: &str,
        key: &str,
        body: &Map<String, Value>,
        allowed: &[&str],
    ) -> ApiResult<(T, u64)> {
        self.need(tid, uid, Role::Editor).await?;
        let version = req_version(body)?;
        let row = self
            .store
            .get(&trip_pk(tid), key)
            .await?
            .ok_or(ApiError::NotFound)?;
        let cur = row.get("version").and_then(Value::as_u64).unwrap_or(0);
        if cur != version {
            return Err(ApiError::Conflict("version conflict".into()));
        }
        let mut b = row;
        b.insert("version".into(), (version + 1).into());
        Ok((merge(&b, body, allowed)?, version))
    }

    async fn commit<T: Serialize>(
        &self,
        tid: &str,
        key: &str,
        v: &T,
        old_version: u64,
    ) -> ApiResult<()> {
        self.store
            .put(row_of(v, &trip_pk(tid), key), Cond::Version(old_version))
            .await?;
        Ok(())
    }

    async fn create_row<T: Serialize>(&self, tid: &str, key: &str, v: &T) -> ApiResult<()> {
        self.store
            .put(row_of(v, &trip_pk(tid), key), Cond::NotExists)
            .await?;
        Ok(())
    }

    async fn exists(&self, tid: &str, key: &str) -> ApiResult<bool> {
        Ok(self.store.get(&trip_pk(tid), key).await?.is_some())
    }

    /// Cross-trip reference check: the id must be a row of this trip, else 400.
    async fn check_ref(
        &self,
        tid: &str,
        field: &str,
        id: &Option<String>,
        prefix: &str,
    ) -> ApiResult<()> {
        if let Some(id) = id {
            if !self.exists(tid, &format!("{prefix}{id}")).await? {
                return Err(ApiError::bad(format!(
                    "{field} does not belong to this trip"
                )));
            }
        }
        Ok(())
    }

    async fn check_item_ref(&self, tid: &str, id: &Option<String>) -> ApiResult<()> {
        if let Some(id) = id {
            let suffix = format!("#{id}");
            let rows = self.store.query(&trip_pk(tid), Some("ITEM#")).await?;
            if !rows.iter().any(|r| sk(r).ends_with(&suffix)) {
                return Err(ApiError::bad("itemId does not belong to this trip"));
            }
        }
        Ok(())
    }

    // ---- stops -----------------------------------------------------------------------------

    pub async fn list_stops(&self, uid: &str, tid: &str) -> ApiResult<Vec<Stop>> {
        self.need(tid, uid, Role::Viewer).await?;
        self.load_stops(tid).await
    }

    pub async fn create_stop(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Stop> {
        self.need(tid, uid, Role::Editor).await?;
        let stops = self.load_stops(tid).await?;
        if stops.len() >= validate::MAX_STOPS {
            return Err(ApiError::bad("at most 50 stops per trip"));
        }
        let mut st: Stop = merge(&base(&new_id(), json!({})), body, STOP_FIELDS)?;
        if st.rank.is_none() {
            st.rank = Some(self.next_rank(stops.iter().filter_map(|x| x.rank.as_deref())));
        }
        validate::stop(&mut st)?;
        self.create_row(tid, &format!("STOP#{}", st.id), &st)
            .await?;
        self.refresh_members(tid).await?;
        self.stop_research(uid, &st).await;
        Ok(st)
    }

    async fn stop_research(&self, uid: &str, st: &Stop) {
        let home = self.home_of(uid).await.ok().and_then(|(h, _)| h);
        if let Some(c) = st.country.as_deref() {
            self.research_hook(home.as_deref(), c).await;
        }
        self.briefing_hook(st, home.as_deref()).await;
    }

    pub async fn update_stop(
        &self,
        uid: &str,
        tid: &str,
        sid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Stop> {
        let key = format!("STOP#{sid}");
        let (mut st, v): (Stop, u64) = self.prepare(tid, uid, &key, body, STOP_FIELDS).await?;
        validate::stop(&mut st)?;
        self.commit(tid, &key, &st, v).await?;
        self.refresh_members(tid).await?;
        self.stop_research(uid, &st).await;
        Ok(st)
    }

    pub async fn delete_stop(&self, uid: &str, tid: &str, sid: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Editor).await?;
        let key = format!("STOP#{sid}");
        if !self.exists(tid, &key).await? {
            return Err(ApiError::NotFound);
        }
        let mut keys: Vec<(String, String)> = self
            .store
            .query(&trip_pk(tid), Some(&format!("ITEM#{sid}#")))
            .await?
            .iter()
            .map(|r| (pk(r).into(), sk(r).into()))
            .collect();
        keys.push((trip_pk(tid), key));
        self.store.delete_many(keys).await?;
        self.refresh_members(tid).await
    }

    // ---- items -----------------------------------------------------------------------------

    async fn stop_must_exist(&self, tid: &str, sid: &str) -> ApiResult<()> {
        if self.exists(tid, &format!("STOP#{sid}")).await? {
            Ok(())
        } else {
            Err(ApiError::NotFound)
        }
    }

    async fn items_of(&self, tid: &str, sid: &str) -> ApiResult<Vec<Item>> {
        let mut v: Vec<Item> = self
            .store
            .query(&trip_pk(tid), Some(&format!("ITEM#{sid}#")))
            .await?
            .iter()
            .map(from_row)
            .collect::<ApiResult<_>>()?;
        v.sort_by_key(|x| rank_key(&x.rank, &x.id));
        Ok(v)
    }

    pub async fn list_items(
        &self,
        uid: &str,
        tid: &str,
        sid: &str,
        category: Option<&str>,
        status: Option<&str>,
    ) -> ApiResult<Vec<Item>> {
        self.need(tid, uid, Role::Viewer).await?;
        self.stop_must_exist(tid, sid).await?;
        let parse = |v: Option<&str>| -> ApiResult<Option<Value>> {
            Ok(v.map(|x| Value::String(x.into())))
        };
        let (c, st) = (parse(category)?, parse(status)?);
        Ok(self
            .items_of(tid, sid)
            .await?
            .into_iter()
            .filter(|i| {
                c.as_ref()
                    .is_none_or(|c| serde_json::to_value(i.category).ok().as_ref() == Some(c))
            })
            .filter(|i| {
                st.as_ref()
                    .is_none_or(|s| serde_json::to_value(i.status).ok().as_ref() == Some(s))
            })
            .collect())
    }

    async fn check_parent(&self, tid: &str, it: &Item) -> ApiResult<()> {
        if let Some(p) = &it.parent_id {
            if p == &it.id
                || !self
                    .exists(tid, &format!("ITEM#{}#{p}", it.stop_id))
                    .await?
            {
                return Err(ApiError::bad(
                    "parentId must be another item of the same stop",
                ));
            }
            // Moving an item under one of its own descendants would make a loop that no list can show.
            let all = self.items_of(tid, &it.stop_id).await?;
            let mut cur = Some(p.clone());
            for _ in 0..=all.len() {
                let Some(c) = cur else { break };
                if c == it.id {
                    return Err(ApiError::bad(
                        "parentId cannot be one of the item's own nested items",
                    ));
                }
                cur = all
                    .iter()
                    .find(|x| x.id == c)
                    .and_then(|x| x.parent_id.clone());
            }
        }
        Ok(())
    }

    pub async fn create_item(
        &self,
        uid: &str,
        tid: &str,
        sid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Item> {
        self.need(tid, uid, Role::Editor).await?;
        self.stop_must_exist(tid, sid).await?;
        let siblings = self.items_of(tid, sid).await?;
        let mut it: Item = merge(&base(&new_id(), json!({"stopId": sid})), body, ITEM_FIELDS)?;
        if it.rank.is_none() {
            it.rank = Some(self.next_rank(siblings.iter().filter_map(|x| x.rank.as_deref())));
        }
        validate::item(&it)?;
        self.check_parent(tid, &it).await?;
        self.create_row(tid, &format!("ITEM#{sid}#{}", it.id), &it)
            .await?;
        Ok(it)
    }

    pub async fn update_item(
        &self,
        uid: &str,
        tid: &str,
        sid: &str,
        iid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Item> {
        let key = format!("ITEM#{sid}#{iid}");
        let (it, v): (Item, u64) = self.prepare(tid, uid, &key, body, ITEM_FIELDS).await?;
        validate::item(&it)?;
        self.check_parent(tid, &it).await?;
        self.commit(tid, &key, &it, v).await?;
        Ok(it)
    }

    /// Deletes the item and its nested children.
    pub async fn delete_item(&self, uid: &str, tid: &str, sid: &str, iid: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Editor).await?;
        if !self.exists(tid, &format!("ITEM#{sid}#{iid}")).await? {
            return Err(ApiError::NotFound);
        }
        let all = self.items_of(tid, sid).await?;
        let mut gone = vec![iid.to_string()];
        let mut i = 0;
        while i < gone.len() {
            let cur = gone[i].clone();
            for c in all
                .iter()
                .filter(|x| x.parent_id.as_deref() == Some(cur.as_str()))
            {
                if !gone.contains(&c.id) {
                    gone.push(c.id.clone());
                }
            }
            i += 1;
        }
        self.store
            .delete_many(
                gone.into_iter()
                    .map(|g| (trip_pk(tid), format!("ITEM#{sid}#{g}")))
                    .collect(),
            )
            .await?;
        Ok(())
    }

    // ---- lodgings --------------------------------------------------------------------------

    pub async fn list_lodgings(&self, uid: &str, tid: &str) -> ApiResult<Vec<Lodging>> {
        self.need(tid, uid, Role::Viewer).await?;
        let mut v: Vec<Lodging> = self
            .store
            .query(&trip_pk(tid), Some("LODGING#"))
            .await?
            .iter()
            .map(from_row)
            .collect::<ApiResult<_>>()?;
        v.sort_by(|a, b| (&a.check_in_date, &a.id).cmp(&(&b.check_in_date, &b.id)));
        Ok(v)
    }

    pub async fn create_lodging(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Lodging> {
        self.need(tid, uid, Role::Editor).await?;
        let l: Lodging = merge(&base(&new_id(), json!({})), body, LODGING_FIELDS)?;
        validate::lodging(&l)?;
        self.check_ref(tid, "stopId", &l.stop_id, "STOP#").await?;
        self.create_row(tid, &format!("LODGING#{}", l.id), &l)
            .await?;
        Ok(l)
    }

    pub async fn update_lodging(
        &self,
        uid: &str,
        tid: &str,
        id: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Lodging> {
        let key = format!("LODGING#{id}");
        let (l, v): (Lodging, u64) = self.prepare(tid, uid, &key, body, LODGING_FIELDS).await?;
        validate::lodging(&l)?;
        self.check_ref(tid, "stopId", &l.stop_id, "STOP#").await?;
        self.commit(tid, &key, &l, v).await?;
        Ok(l)
    }

    pub async fn delete_lodging(&self, uid: &str, tid: &str, id: &str) -> ApiResult<()> {
        self.delete_simple(uid, tid, &format!("LODGING#{id}")).await
    }

    async fn delete_simple(&self, uid: &str, tid: &str, key: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Editor).await?;
        if !self.exists(tid, key).await? {
            return Err(ApiError::NotFound);
        }
        self.store.delete(&trip_pk(tid), key).await?;
        Ok(())
    }

    // ---- legs ------------------------------------------------------------------------------

    pub async fn list_legs(&self, uid: &str, tid: &str) -> ApiResult<Vec<Leg>> {
        self.need(tid, uid, Role::Viewer).await?;
        let mut v: Vec<Leg> = self
            .store
            .query(&trip_pk(tid), Some("LEG#"))
            .await?
            .iter()
            .map(from_row)
            .collect::<ApiResult<_>>()?;
        let stops = self.load_stops(tid).await?;
        for l in &mut v {
            resolve_leg(l, &stops);
        }
        v.sort_by(|a, b| (&a.depart_at, &a.id).cmp(&(&b.depart_at, &b.id)));
        Ok(v)
    }

    async fn leg_refs(&self, tid: &str, l: &Leg) -> ApiResult<()> {
        self.check_ref(tid, "fromStopId", &l.from_stop_id, "STOP#")
            .await?;
        self.check_ref(tid, "toStopId", &l.to_stop_id, "STOP#")
            .await
    }

    pub async fn create_leg(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Leg> {
        self.need(tid, uid, Role::Editor).await?;
        let mut l: Leg = merge(
            &base(&new_id(), json!({})),
            &prepare_leg_body(body),
            LEG_FIELDS,
        )?;
        validate::leg(&l)?;
        self.leg_refs(tid, &l).await?;
        resolve_leg(&mut l, &self.load_stops(tid).await?);
        self.create_row(tid, &format!("LEG#{}", l.id), &l).await?;
        Ok(l)
    }

    pub async fn update_leg(
        &self,
        uid: &str,
        tid: &str,
        id: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Leg> {
        let key = format!("LEG#{id}");
        let (mut l, v): (Leg, u64) = self
            .prepare(tid, uid, &key, &prepare_leg_body(body), LEG_FIELDS)
            .await?;
        validate::leg(&l)?;
        self.leg_refs(tid, &l).await?;
        resolve_leg(&mut l, &self.load_stops(tid).await?);
        self.commit(tid, &key, &l, v).await?;
        Ok(l)
    }

    pub async fn delete_leg(&self, uid: &str, tid: &str, id: &str) -> ApiResult<()> {
        self.delete_simple(uid, tid, &format!("LEG#{id}")).await
    }

    // ---- days ------------------------------------------------------------------------------

    pub async fn list_days(&self, uid: &str, tid: &str) -> ApiResult<Vec<Day>> {
        self.need(tid, uid, Role::Viewer).await?;
        Ok(self.load_bundle(tid).await?.days)
    }

    fn day_date(date: &str) -> ApiResult<()> {
        validate::parse_date(date)
            .map(|_| ())
            .ok_or_else(|| ApiError::bad("date must be YYYY-MM-DD"))
    }

    pub async fn put_day(
        &self,
        uid: &str,
        tid: &str,
        date: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Day> {
        self.need(tid, uid, Role::Editor).await?;
        Self::day_date(date)?;
        let key = format!("DAY#{date}");
        let cur = self.store.get(&trip_pk(tid), &key).await?;
        let (mut day, version): (Day, Option<u64>) = match cur {
            Some(row) => {
                let v = req_version(body)?;
                if row.get("version").and_then(Value::as_u64) != Some(v) {
                    return Err(ApiError::Conflict("version conflict".into()));
                }
                let mut b = row;
                b.insert("version".into(), (v + 1).into());
                (merge(&b, body, DAY_FIELDS)?, Some(v))
            }
            None => (
                merge(
                    json!({"date": date, "version": 1}).as_object().unwrap(),
                    body,
                    DAY_FIELDS,
                )?,
                None,
            ),
        };
        validate::day_text(&day.title, &day.note)?;
        day.entries.clear();
        match version {
            Some(v) => self.commit(tid, &key, &day, v).await?,
            None => self.create_row(tid, &key, &day).await?,
        }
        let b = self.load_bundle(tid).await?;
        Ok(b.days.into_iter().find(|d| d.date == date).unwrap_or(day))
    }

    pub async fn delete_day(&self, uid: &str, tid: &str, date: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Editor).await?;
        Self::day_date(date)?;
        let keys: Vec<(String, String)> = self
            .store
            .query(&trip_pk(tid), Some(&format!("DAY#{date}")))
            .await?
            .iter()
            .map(|r| (pk(r).into(), sk(r).into()))
            .collect();
        if keys.is_empty() {
            return Err(ApiError::NotFound);
        }
        self.store.delete_many(keys).await?;
        Ok(())
    }

    async fn entry_refs(&self, tid: &str, e: &DayEntry) -> ApiResult<()> {
        self.check_item_ref(tid, &e.item_id).await?;
        self.check_ref(tid, "legId", &e.leg_id, "LEG#").await
    }

    pub async fn create_entry(
        &self,
        uid: &str,
        tid: &str,
        date: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<DayEntry> {
        self.need(tid, uid, Role::Editor).await?;
        Self::day_date(date)?;
        let existing: Vec<DayEntry> = self
            .store
            .query(&trip_pk(tid), Some(&format!("DAY#{date}#ENTRY#")))
            .await?
            .iter()
            .map(from_row)
            .collect::<ApiResult<_>>()?;
        if existing.len() >= validate::MAX_ENTRIES_PER_DAY {
            return Err(ApiError::bad("at most 100 entries per day"));
        }
        let mut e: DayEntry = merge(&base(&new_id(), json!({})), body, ENTRY_FIELDS)?;
        if e.rank.is_none() {
            e.rank = Some(self.next_rank(existing.iter().filter_map(|x| x.rank.as_deref())));
        }
        validate::entry(&e)?;
        self.entry_refs(tid, &e).await?;
        // the Day row exists as soon as it has entries, so lists and versions stay uniform
        let day = Day {
            date: date.into(),
            version: 1,
            ..Default::default()
        };
        match self
            .store
            .put(
                row_of(&day, &trip_pk(tid), &format!("DAY#{date}")),
                Cond::NotExists,
            )
            .await
        {
            Ok(()) | Err(StoreError::ConditionFailed) => {}
            Err(x) => return Err(x.into()),
        }
        self.create_row(tid, &format!("DAY#{date}#ENTRY#{}", e.id), &e)
            .await?;
        Ok(e)
    }

    pub async fn update_entry(
        &self,
        uid: &str,
        tid: &str,
        date: &str,
        eid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<DayEntry> {
        Self::day_date(date)?;
        let key = format!("DAY#{date}#ENTRY#{eid}");
        let (e, v): (DayEntry, u64) = self.prepare(tid, uid, &key, body, ENTRY_FIELDS).await?;
        validate::entry(&e)?;
        self.entry_refs(tid, &e).await?;
        self.commit(tid, &key, &e, v).await?;
        Ok(e)
    }

    pub async fn delete_entry(&self, uid: &str, tid: &str, date: &str, eid: &str) -> ApiResult<()> {
        Self::day_date(date)?;
        self.delete_simple(uid, tid, &format!("DAY#{date}#ENTRY#{eid}"))
            .await
    }
}
