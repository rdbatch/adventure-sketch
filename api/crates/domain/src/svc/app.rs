//! Core of the application service: wiring, identity, authorization, user bootstrap and the profile endpoints.
use crate::countries;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::ports::*;
use crate::store::*;
use crate::validate;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Who is calling. Built from verified JWT claims (Lambda) or the dev bypass (local crate only).
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    pub sub: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: Option<String>,
    /// `picture` claim (Google account photo URL).
    pub picture: Option<String>,
    /// Member of the Cognito group `operators` (operator endpoints only).
    pub operator: bool,
}

pub struct App {
    pub store: Arc<dyn Store>,
    pub fx: Arc<dyn FxProvider>,
    pub research: Arc<dyn ResearchQueue>,
    pub payments: Arc<dyn PaymentInfoStore>,
    /// Shared research pool of the destination briefing.
    pub pool: Arc<dyn crate::pool::ResearchPool>,
    pub clock: Arc<dyn Clock>,
    /// Vision model that fills a form schema from one image.
    pub extractor: Arc<dyn ImageExtractor>,
    /// Base URL of the web app, used to build share link URLs (`<base>/s/<token>`).
    pub web_base_url: Option<String>,
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::ConditionFailed => ApiError::Conflict("version conflict".into()),
            StoreError::Other(m) => ApiError::Internal(m),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TripMeta {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// One or two "#rrggbb" colours for the trip's cover gradient.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_colors: Option<Vec<String>>,
    pub version: u64,
    pub private: bool,
    pub owner_id: String,
    pub created_at: String,
    pub updated_at: String,
}

impl TripMeta {
    pub fn to_trip(&self, role: Role) -> Trip {
        Trip {
            id: self.id.clone(),
            name: self.name.clone(),
            start_date: self.start_date.clone(),
            end_date: self.end_date.clone(),
            description: self.description.clone(),
            cover_colors: self.cover_colors.clone(),
            version: self.version,
            private: self.private,
            role,
            owner_id: self.owner_id.clone(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

pub fn trip_pk(tid: &str) -> String {
    format!("TRIP#{tid}")
}
pub fn user_pk(uid: &str) -> String {
    format!("USER#{uid}")
}
pub fn new_id() -> String {
    ulid::Ulid::new().to_string()
}
pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
pub fn new_token() -> String {
    use rand::RngCore;
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}
pub fn role_str(r: Role) -> &'static str {
    match r {
        Role::Owner => "owner",
        Role::Editor => "editor",
        Role::Viewer => "viewer",
    }
}
pub fn parse_role(s: &str) -> Role {
    match s {
        "owner" => Role::Owner,
        "editor" => Role::Editor,
        _ => Role::Viewer,
    }
}
fn set(r: &mut Row, k: &str, v: impl Into<Value>) {
    r.insert(k.into(), v.into());
}

/// Cities shown in the trip list: stop names in order.
pub fn cities_of(stops: &[Stop]) -> Vec<String> {
    stops.iter().map(|s| s.name.clone()).collect()
}

/// Orders stops/items/entries by rank, ties by id (DESIGN 3).
pub fn rank_key(rank: &Option<String>, id: &str) -> (String, String) {
    (rank.clone().unwrap_or_default(), id.to_string())
}

impl App {
    pub fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }
    pub fn now_s(&self) -> String {
        self.now()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    /// A rank after every existing rank (base-36 millisecond clock; `max + "i"` when the clock is not ahead).
    pub fn next_rank<'a>(&self, existing: impl Iterator<Item = &'a str>) -> String {
        let max = existing.max().unwrap_or("").to_string();
        let ms = self.now().timestamp_millis().max(0) as u64;
        let mut cand = String::new();
        let mut n = ms;
        while n > 0 {
            cand.insert(0, std::char::from_digit((n % 36) as u32, 36).unwrap());
            n /= 36;
        }
        if cand.as_str() > max.as_str() {
            cand
        } else {
            format!("{max}i")
        }
    }

    // ---- authorization ---------------------------------------------------------------------

    /// Role of `uid` in the trip. Non-members get 404 (never 403).
    pub async fn role(&self, tid: &str, uid: &str) -> ApiResult<Role> {
        let row = self
            .store
            .get(&trip_pk(tid), &format!("MEMBER#{uid}"))
            .await?
            .ok_or(ApiError::NotFound)?;
        Ok(parse_role(s(&row, "role").unwrap_or("viewer")))
    }

    /// 404 for non-members, 403 when the role is below `min`.
    pub async fn need(&self, tid: &str, uid: &str, min: Role) -> ApiResult<Role> {
        let r = self.role(tid, uid).await?;
        if r < min {
            return Err(ApiError::Forbidden);
        }
        Ok(r)
    }

    pub async fn trip_meta(&self, tid: &str) -> ApiResult<TripMeta> {
        let row = self
            .store
            .get(&trip_pk(tid), "META")
            .await?
            .ok_or(ApiError::NotFound)?;
        from_row(&row)
    }

    // ---- users -----------------------------------------------------------------------------

    pub async fn get_user(&self, uid: &str) -> ApiResult<Option<User>> {
        match self.store.get(&user_pk(uid), "PROFILE").await? {
            Some(r) => Ok(Some(from_row(&r)?)),
            None => Ok(None),
        }
    }

    pub async fn user_id_by_email(&self, email: &str) -> ApiResult<Option<String>> {
        Ok(self
            .store
            .get(&format!("EMAIL#{email}"), "USER")
            .await?
            .and_then(|r| s(&r, "userId").map(String::from)))
    }

    /// Creates the User row on first call (and runs the pending resolve). Cheap on later calls (one GetItem).
    pub async fn ensure_user(&self, id: &Identity) -> ApiResult<User> {
        if let Some(u) = self.get_user(&id.sub).await? {
            return Ok(u);
        }
        let email = id
            .email
            .as_deref()
            .map(|e| e.trim().to_lowercase())
            .unwrap_or_default();
        let user = User {
            id: id.sub.clone(),
            email,
            display_name: id.name.clone().map(|n| n.chars().take(100).collect()),
            google_picture: google_picture(id),
            ..Default::default()
        };
        let mut row = row_of(&user, &user_pk(&id.sub), "PROFILE");
        set(&mut row, "createdAt", self.now_s());
        match self.store.put(row, Cond::NotExists).await {
            Ok(()) | Err(StoreError::ConditionFailed) => {}
            Err(e) => return Err(e.into()),
        }
        self.resolve_pending(id).await?;
        Ok(self.get_user(&id.sub).await?.unwrap_or(user))
    }

    /// First-login and every-`GET /me` resolution (DESIGN 5). Only for a verified email.
    /// Writes the email index, turns pending memberships into real ones and links companion rows held by others.
    /// Idempotent. Eventually consistent GSI2 is why this repeats.
    pub async fn resolve_pending(&self, id: &Identity) -> ApiResult<()> {
        let Some(email) = id
            .email
            .as_deref()
            .filter(|_| id.email_verified)
            .map(|e| e.trim().to_lowercase())
        else {
            return Ok(());
        };
        let uid = &id.sub;
        let mut idx = Row::new();
        set(&mut idx, "PK", format!("EMAIL#{email}"));
        set(&mut idx, "SK", "USER");
        set(&mut idx, "userId", uid.as_str());
        match self.store.put(idx, Cond::NotExists).await {
            Ok(()) | Err(StoreError::ConditionFailed) => {}
            Err(e) => return Err(e.into()),
        }
        if self.user_id_by_email(&email).await?.as_deref() != Some(uid.as_str()) {
            return Ok(()); // the email belongs to another account: never resolve for it
        }
        for key in self
            .store
            .query_gsi2(&format!("EMAIL#{email}"), None)
            .await?
        {
            let (p, k) = (pk(&key).to_string(), sk(&key).to_string());
            let Some(row) = self.store.get(&p, &k).await? else {
                continue;
            };
            if k.starts_with("PENDING#") {
                let tid = p.trim_start_matches("TRIP#").to_string();
                let role = parse_role(s(&row, "role").unwrap_or("viewer"));
                if self.trip_meta(&tid).await.is_ok() {
                    let mrow = self.build_member_row(&tid, uid, role).await?;
                    match self.store.put(mrow, Cond::NotExists).await {
                        Ok(()) | Err(StoreError::ConditionFailed) => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                self.store.delete(&p, &k).await?;
            } else if k.starts_with("COMPANION#")
                && p != user_pk(uid)
                && s(&row, "userId") != Some(uid.as_str())
            {
                let mut r = row.clone();
                set(&mut r, "userId", uid.as_str());
                set(&mut r, "status", "active");
                self.store.put(r, Cond::Exists).await?;
            }
        }
        Ok(())
    }

    // ---- profile ---------------------------------------------------------------------------

    pub async fn get_me(&self, id: &Identity) -> ApiResult<User> {
        let u = self.ensure_user(id).await?;
        self.resolve_pending(id).await?;
        let u = self.sync_google_picture(id, u).await?;
        Ok(with_home_city(with_picture(u)))
    }

    /// Keeps the stored Google photo URL equal to the sign-in claim. A missing claim keeps the stored value.
    async fn sync_google_picture(&self, id: &Identity, mut u: User) -> ApiResult<User> {
        let Some(g) = google_picture(id).filter(|g| u.google_picture.as_ref() != Some(g)) else {
            return Ok(u);
        };
        if let Some(mut row) = self.store.get(&user_pk(&id.sub), "PROFILE").await? {
            row.insert("googlePicture".into(), Value::String(g.clone()));
            self.store.put(row, Cond::None).await?;
        }
        u.google_picture = Some(g);
        Ok(u)
    }

    /// Stores an uploaded picture (`data:image/jpeg;base64,...`, a JPEG of at most 100 KB).
    pub async fn set_picture(&self, id: &Identity, image: &str) -> ApiResult<User> {
        validate::picture(image)?;
        self.set_picture_data(id, Some(image.to_string())).await
    }

    /// Removes the uploaded picture. The Google photo, when there is one, shows again.
    pub async fn clear_picture(&self, id: &Identity) -> ApiResult<User> {
        self.set_picture_data(id, None).await
    }

    async fn set_picture_data(&self, id: &Identity, data: Option<String>) -> ApiResult<User> {
        self.ensure_user(id).await?;
        let mut row = self
            .store
            .get(&user_pk(&id.sub), "PROFILE")
            .await?
            .ok_or(ApiError::NotFound)?;
        match data {
            Some(d) => row.insert("pictureData".into(), Value::String(d)),
            None => row.remove("pictureData"),
        };
        self.store.put(row.clone(), Cond::None).await?;
        let u: User = from_row(&row)?;
        Ok(with_home_city(with_picture(u)))
    }

    pub async fn update_me(&self, id: &Identity, body: &Map<String, Value>) -> ApiResult<User> {
        let cur = self.ensure_user(id).await?;
        let row = self
            .store
            .get(&user_pk(&id.sub), "PROFILE")
            .await?
            .ok_or(ApiError::NotFound)?;
        let mut u: User = merge(
            &row,
            body,
            &["displayName", "homeCountry", "homeCurrency", "homeCityId"],
        )?;
        validate::display_name(&u.display_name)?;
        if let Some(cid) = u.home_city_id.as_deref() {
            let c = crate::cities::by_id(cid)
                .ok_or_else(|| ApiError::bad("homeCityId: unknown city"))?;
            if u.home_city_id != cur.home_city_id && u.home_country.as_deref() != Some(c.country) {
                u.home_country = Some(c.country.to_string());
                if !body.contains_key("homeCurrency") {
                    u.home_currency = None;
                }
            }
        }
        validate::country("homeCountry", &u.home_country)?;
        validate::currency(&u.home_currency)?;
        if u.home_currency.is_none()
            && u.home_country.is_some()
            && u.home_country != cur.home_country
        {
            u.home_currency = u.home_country.as_deref().and_then(countries::currency);
        }
        u.id = cur.id;
        u.email = cur.email;
        let mut out = row_of(&u, &user_pk(&id.sub), "PROFILE");
        if let Some(c) = row.get("createdAt") {
            out.insert("createdAt".into(), c.clone());
        }
        self.store.put(out, Cond::None).await?;
        Ok(with_home_city(with_picture(u)))
    }

    /// Home country and currency of a user (currency falls back to the country default).
    pub async fn home_of(&self, uid: &str) -> ApiResult<(Option<String>, Option<String>)> {
        let u = self.get_user(uid).await?;
        let c = u.as_ref().and_then(|u| u.home_country.clone());
        let cur = u
            .and_then(|u| u.home_currency)
            .or_else(|| c.as_deref().and_then(countries::currency));
        Ok((c, cur))
    }

    /// Deletes the account: owned trips, memberships, companions, opt-outs, the email index and the profile.
    pub async fn delete_me(&self, id: &Identity) -> ApiResult<()> {
        let uid = &id.sub;
        let mut cursor = None;
        loop {
            let page = self
                .store
                .query_gsi1(&user_pk(uid), true, 100, cursor)
                .await?;
            for m in &page.rows {
                let tid = pk(m).trim_start_matches("TRIP#").to_string();
                if s(m, "role") == Some("owner") {
                    self.delete_trip_rows(&tid).await?;
                } else {
                    self.store.delete(pk(m), sk(m)).await?;
                }
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        let own: Vec<_> = self
            .store
            .query(&user_pk(uid), None)
            .await?
            .iter()
            .filter(|r| sk(r) != "PROFILE")
            .map(|r| (pk(r).to_string(), sk(r).to_string()))
            .collect();
        self.store.delete_many(own).await?;
        if let Some(email) = id.email.as_deref().map(|e| e.trim().to_lowercase()) {
            for key in self
                .store
                .query_gsi2(&format!("EMAIL#{email}"), Some("COMPANION#"))
                .await?
            {
                if let Some(mut r) = self.store.get(pk(&key), sk(&key)).await? {
                    if s(&r, "userId") == Some(uid.as_str()) {
                        r.remove("userId");
                        set(&mut r, "status", "pending");
                        self.store.put(r, Cond::Exists).await?;
                    }
                }
            }
            if self.user_id_by_email(&email).await?.as_deref() == Some(uid.as_str()) {
                self.store.delete(&format!("EMAIL#{email}"), "USER").await?;
            }
        }
        self.store.delete(&user_pk(uid), "PROFILE").await?;
        Ok(())
    }

    // ---- companions ------------------------------------------------------------------------

    pub async fn list_companions(&self, uid: &str) -> ApiResult<Vec<Companion>> {
        let rows = self.store.query(&user_pk(uid), Some("COMPANION#")).await?;
        Ok(rows
            .iter()
            .map(|r| Companion {
                id: s(r, "id").unwrap_or("").into(),
                email: s(r, "email").unwrap_or("").into(),
                status: if s(r, "userId").is_some() {
                    "active".into()
                } else {
                    "pending".into()
                },
                added_at: s(r, "addedAt").map(String::from),
            })
            .collect())
    }

    pub async fn add_companion(
        &self,
        uid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<CompanionAdded> {
        let email = validate::email(body.get("email").and_then(Value::as_str).unwrap_or(""))?;
        let existing = self.store.query(&user_pk(uid), Some("COMPANION#")).await?;
        if let Some(r) = existing
            .iter()
            .find(|r| s(r, "email") == Some(email.as_str()))
        {
            return Ok(CompanionAdded {
                id: s(r, "id").unwrap_or("").into(),
                email,
                status: "added".into(),
            });
        }
        if existing.len() >= validate::MAX_COMPANIONS {
            return Err(ApiError::bad("at most 25 companions"));
        }
        let cid = format!("cmp_{}", new_id());
        let mut row = Row::new();
        set(&mut row, "PK", user_pk(uid));
        set(&mut row, "SK", format!("COMPANION#{cid}"));
        set(&mut row, "id", cid.as_str());
        set(&mut row, "email", email.as_str());
        set(&mut row, "addedAt", self.now_s());
        if let Some(u) = self.user_id_by_email(&email).await? {
            set(&mut row, "userId", u);
        }
        set(&mut row, "GSI2PK", format!("EMAIL#{email}"));
        set(&mut row, "GSI2SK", format!("COMPANION#{uid}"));
        self.store.put(row, Cond::NotExists).await?;
        Ok(CompanionAdded {
            id: cid,
            email,
            status: "added".into(),
        })
    }

    pub async fn remove_companion(&self, uid: &str, cid: &str) -> ApiResult<()> {
        let sk = format!("COMPANION#{cid}");
        self.store
            .get(&user_pk(uid), &sk)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.store.delete(&user_pk(uid), &sk).await?;
        Ok(())
    }

    pub async fn list_added_by(&self, id: &Identity) -> ApiResult<Vec<AddedBy>> {
        let Some(email) = id
            .email
            .as_deref()
            .filter(|_| id.email_verified)
            .map(|e| e.trim().to_lowercase())
        else {
            return Ok(vec![]);
        };
        let mut out = vec![];
        for key in self
            .store
            .query_gsi2(&format!("EMAIL#{email}"), Some("COMPANION#"))
            .await?
        {
            let owner = sk_owner(&key);
            if owner.is_empty()
                || owner == id.sub
                || self
                    .store
                    .get(&user_pk(&id.sub), &format!("OPTOUT#{owner}"))
                    .await?
                    .is_some()
            {
                continue;
            }
            let u = self.get_user(&owner).await?;
            out.push(AddedBy {
                owner_id: owner,
                display_name: u.as_ref().and_then(|u| u.display_name.clone()),
                picture_url: u.and_then(|u| with_picture(u).picture_url),
            });
        }
        Ok(out)
    }

    pub async fn stop_auto_add_by(&self, id: &Identity, owner: &str) -> ApiResult<()> {
        if !self
            .list_added_by(id)
            .await?
            .iter()
            .any(|a| a.owner_id == owner)
        {
            return Err(ApiError::NotFound);
        }
        let mut r = Row::new();
        set(&mut r, "PK", user_pk(&id.sub));
        set(&mut r, "SK", format!("OPTOUT#{owner}"));
        set(&mut r, "createdAt", self.now_s());
        self.store.put(r, Cond::None).await?;
        Ok(())
    }

    // ---- member rows -----------------------------------------------------------------------

    /// A Member row with the denormalized trip fields (name, dates, cities, private) and the GSI1 keys.
    pub fn member_row(&self, meta: &TripMeta, uid: &str, role: Role, cities: &[String]) -> Row {
        let mut r = Row::new();
        set(&mut r, "PK", trip_pk(&meta.id));
        set(&mut r, "SK", format!("MEMBER#{uid}"));
        set(&mut r, "userId", uid);
        set(&mut r, "tripId", meta.id.as_str());
        set(&mut r, "role", role_str(role));
        set(&mut r, "tripName", meta.name.as_str());
        if let Some(d) = &meta.start_date {
            set(&mut r, "startDate", d.as_str());
        }
        if let Some(d) = &meta.end_date {
            set(&mut r, "endDate", d.as_str());
        }
        set(&mut r, "cities", json!(cities));
        if let Some(c) = &meta.cover_colors {
            set(&mut r, "coverColors", json!(c));
        }
        set(&mut r, "private", meta.private);
        set(&mut r, "joinedAt", self.now_s());
        set(&mut r, "GSI1PK", user_pk(uid));
        set(
            &mut r,
            "GSI1SK",
            format!(
                "{}#{}",
                meta.start_date.as_deref().unwrap_or("0000-00-00"),
                meta.id
            ),
        );
        r
    }

    pub async fn build_member_row(&self, tid: &str, uid: &str, role: Role) -> ApiResult<Row> {
        let meta = self.trip_meta(tid).await?;
        let stops = self.load_stops(tid).await?;
        Ok(self.member_row(&meta, uid, role, &cities_of(&stops)))
    }

    /// Re-writes the denormalized fields on every Member row of a trip (idempotent; at most 100 rows).
    pub async fn refresh_members(&self, tid: &str) -> ApiResult<()> {
        let meta = self.trip_meta(tid).await?;
        let cities = cities_of(&self.load_stops(tid).await?);
        for old in self.store.query(&trip_pk(tid), Some("MEMBER#")).await? {
            let uid = s(&old, "userId").unwrap_or("").to_string();
            let mut row = self.member_row(
                &meta,
                &uid,
                parse_role(s(&old, "role").unwrap_or("viewer")),
                &cities,
            );
            if let Some(j) = old.get("joinedAt") {
                row.insert("joinedAt".into(), j.clone());
            }
            match self.store.put(row, Cond::Exists).await {
                Ok(()) | Err(StoreError::ConditionFailed) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    pub async fn load_stops(&self, tid: &str) -> ApiResult<Vec<Stop>> {
        let mut v: Vec<Stop> = self
            .store
            .query(&trip_pk(tid), Some("STOP#"))
            .await?
            .iter()
            .map(from_row)
            .collect::<ApiResult<_>>()?;
        v.sort_by_key(|x| rank_key(&x.rank, &x.id));
        Ok(v)
    }
}

/// Adds the read-only `homeCity` and `needsHomeCity` to a profile for output.
/// The https photo URL of the Google account, when the claim is a plausible one.
fn google_picture(id: &Identity) -> Option<String> {
    id.picture
        .clone()
        .filter(|p| p.starts_with("https://") && p.len() <= 500 && !p.contains(char::is_whitespace))
}

/// Fills the output picture fields and drops the stored ones.
pub(crate) fn with_picture(mut u: User) -> User {
    u.picture_custom = Some(u.picture_data.is_some());
    u.picture_url = u.picture_data.take().or_else(|| u.google_picture.clone());
    u.google_picture = None;
    u
}

fn with_home_city(mut u: User) -> User {
    let c = u.home_city_id.as_deref().and_then(crate::cities::by_id);
    u.needs_home_city = Some(c.is_none());
    u.home_city = c.map(|c| HomeCity {
        city_id: c.city_id,
        name: c.name.into(),
        country: c.country.into(),
        country_name: countries::get(c.country)
            .map(|m| m.name)
            .unwrap_or_default(),
        timezone: c.timezone.into(),
    });
    u
}

/// Owner id out of a companion row key (`GSI2SK = COMPANION#<ownerUid>`).
fn sk_owner(r: &Row) -> String {
    s(r, "GSI2SK")
        .unwrap_or("")
        .trim_start_matches("COMPANION#")
        .to_string()
}
