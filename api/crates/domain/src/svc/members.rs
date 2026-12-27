//! Members, pending members and single-use invites.
use super::app::*;
use super::trips::Bundle;
use crate::error::{ApiError, ApiResult};
use crate::models::*;
use crate::store::*;
use crate::validate;
use chrono::Duration;
use serde_json::{json, Map, Value};

fn body_role(body: &Map<String, Value>) -> ApiResult<Role> {
    match body.get("role").and_then(Value::as_str) {
        Some("editor") => Ok(Role::Editor),
        Some("viewer") => Ok(Role::Viewer),
        _ => Err(ApiError::bad("role must be editor or viewer")),
    }
}

impl App {
    pub async fn members_view(&self, b: &Bundle) -> ApiResult<Vec<Member>> {
        let mut out = vec![];
        for r in &b.member_rows {
            let uid = s(r, "userId").unwrap_or("").to_string();
            let u = self.get_user(&uid).await?;
            let picture_url = u
                .clone()
                .and_then(|u| super::app::with_picture(u).picture_url);
            out.push(Member {
                id: uid.clone(),
                status: "active".into(),
                user_id: Some(uid),
                email: u
                    .as_ref()
                    .map(|u| u.email.clone())
                    .filter(|e| !e.is_empty()),
                display_name: u.and_then(|u| u.display_name),
                picture_url,
                role: parse_role(s(r, "role").unwrap_or("viewer")),
                joined_at: s(r, "joinedAt").map(String::from),
                trip_id: None,
            });
        }
        for r in &b.pending_rows {
            out.push(pending_view(r));
        }
        Ok(out)
    }

    pub async fn list_members(&self, uid: &str, tid: &str) -> ApiResult<Vec<Member>> {
        self.need(tid, uid, Role::Viewer).await?;
        let rows = self.store.query(&trip_pk(tid), None).await?;
        let b = Bundle {
            meta: self.trip_meta(tid).await?,
            member_rows: rows
                .iter()
                .filter(|r| sk(r).starts_with("MEMBER#"))
                .cloned()
                .collect(),
            pending_rows: rows
                .iter()
                .filter(|r| sk(r).starts_with("PENDING#"))
                .cloned()
                .collect(),
            stops: vec![],
            items: vec![],
            lodgings: vec![],
            legs: vec![],
            days: vec![],
        };
        self.members_view(&b).await
    }

    async fn member_count(&self, tid: &str) -> ApiResult<usize> {
        let rows = self.store.query(&trip_pk(tid), None).await?;
        Ok(rows
            .iter()
            .filter(|r| sk(r).starts_with("MEMBER#") || sk(r).starts_with("PENDING#"))
            .count())
    }

    async fn member_view_of(&self, tid: &str, uid: &str) -> ApiResult<Member> {
        let r = self
            .store
            .get(&trip_pk(tid), &format!("MEMBER#{uid}"))
            .await?
            .ok_or(ApiError::NotFound)?;
        let b = Bundle {
            meta: self.trip_meta(tid).await?,
            member_rows: vec![r],
            pending_rows: vec![],
            stops: vec![],
            items: vec![],
            lodgings: vec![],
            legs: vec![],
            days: vec![],
        };
        Ok(self.members_view(&b).await?.remove(0))
    }

    pub async fn add_member(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Member> {
        self.need(tid, uid, Role::Owner).await?;
        let email = validate::email(body.get("email").and_then(Value::as_str).unwrap_or(""))?;
        let role = body_role(body)?;
        if self.member_count(tid).await? >= validate::MAX_MEMBERS {
            return Err(ApiError::bad("at most 100 members per trip"));
        }
        if let Some(u) = self.user_id_by_email(&email).await? {
            let row = self.build_member_row(tid, &u, role).await?;
            self.store
                .put(row, Cond::NotExists)
                .await
                .map_err(|e| match e {
                    StoreError::ConditionFailed => ApiError::Conflict("already a member".into()),
                    o => o.into(),
                })?;
            return self.member_view_of(tid, &u).await;
        }
        let rows = self.store.query(&trip_pk(tid), Some("PENDING#")).await?;
        if rows.iter().any(|r| s(r, "email") == Some(email.as_str())) {
            return Err(ApiError::Conflict("already invited".into()));
        }
        let (_, row) = self.pending_row(tid, &email, role);
        self.store.put(row.clone(), Cond::NotExists).await?;
        Ok(pending_view(&row))
    }

    pub async fn update_member(
        &self,
        uid: &str,
        tid: &str,
        mid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Member> {
        let meta = self.owner_check(uid, tid).await?;
        let role = body_role(body)?;
        if mid == meta.owner_id {
            return Err(ApiError::bad("the owner role cannot be changed"));
        }
        let key = if mid.starts_with("pend_") {
            format!("PENDING#{mid}")
        } else {
            format!("MEMBER#{mid}")
        };
        let mut row = self
            .store
            .get(&trip_pk(tid), &key)
            .await?
            .ok_or(ApiError::NotFound)?;
        row.insert("role".into(), role_str(role).into());
        self.store.put(row.clone(), Cond::Exists).await?;
        if mid.starts_with("pend_") {
            Ok(pending_view(&row))
        } else {
            self.member_view_of(tid, mid).await
        }
    }

    pub async fn remove_member(&self, uid: &str, tid: &str, mid: &str) -> ApiResult<()> {
        let meta = self.owner_check(uid, tid).await?;
        if mid == meta.owner_id {
            return Err(ApiError::bad("the owner cannot be removed"));
        }
        let key = if mid.starts_with("pend_") {
            format!("PENDING#{mid}")
        } else {
            format!("MEMBER#{mid}")
        };
        self.store
            .get(&trip_pk(tid), &key)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.store.delete(&trip_pk(tid), &key).await?;
        Ok(())
    }

    async fn owner_check(&self, uid: &str, tid: &str) -> ApiResult<TripMeta> {
        self.need(tid, uid, Role::Owner).await?;
        self.trip_meta(tid).await
    }

    // ---- invites ---------------------------------------------------------------------------

    pub async fn create_invite(
        &self,
        uid: &str,
        tid: &str,
        body: &Map<String, Value>,
    ) -> ApiResult<Invite> {
        self.need(tid, uid, Role::Owner).await?;
        let email = validate::email(body.get("email").and_then(Value::as_str).unwrap_or(""))?;
        let role = body_role(body)?;
        let (id, token) = (new_id(), new_token());
        let expires = self.now() + Duration::days(7);
        let hash = sha256_hex(&token);
        let mut r = Row::new();
        for (k, v) in [
            ("PK", json!(trip_pk(tid))),
            ("SK", json!(format!("INVITE#{id}"))),
            ("id", json!(id)),
            ("email", json!(email)),
            ("role", json!(role_str(role))),
            ("tokenHash", json!(hash)),
            (
                "expiresAt",
                json!(expires.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            ),
            ("version", json!(1)),
            ("createdBy", json!(uid)),
            ("GSI2PK", json!(format!("INVITE#{hash}"))),
            ("GSI2SK", json!("INVITE")),
            ("ttl", json!((expires + Duration::days(30)).timestamp())),
        ] {
            r.insert(k.into(), v);
        }
        self.store.put(r, Cond::NotExists).await?;
        Ok(Invite {
            id,
            token: Some(token),
            email,
            role,
            expires_at: expires.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        })
    }

    pub async fn list_invites(&self, uid: &str, tid: &str) -> ApiResult<Vec<Invite>> {
        self.need(tid, uid, Role::Owner).await?;
        let now = self.now_s();
        Ok(self
            .store
            .query(&trip_pk(tid), Some("INVITE#"))
            .await?
            .iter()
            .filter(|r| s(r, "usedAt").is_none() && s(r, "expiresAt").unwrap_or("") > now.as_str())
            .map(|r| Invite {
                id: s(r, "id").unwrap_or("").into(),
                token: None,
                email: s(r, "email").unwrap_or("").into(),
                role: parse_role(s(r, "role").unwrap_or("viewer")),
                expires_at: s(r, "expiresAt").unwrap_or("").into(),
            })
            .collect())
    }

    pub async fn revoke_invite(&self, uid: &str, tid: &str, iid: &str) -> ApiResult<()> {
        self.need(tid, uid, Role::Owner).await?;
        let key = format!("INVITE#{iid}");
        self.store
            .get(&trip_pk(tid), &key)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.store.delete(&trip_pk(tid), &key).await?;
        Ok(())
    }

    /// Single use, bound to the invited verified email. 404 unknown, 410 expired or used, 403 wrong email.
    pub async fn accept_invite(&self, id: &Identity, token: &str) -> ApiResult<Member> {
        let me = self.ensure_user(id).await?;
        let hash = sha256_hex(token);
        let key = self
            .store
            .query_gsi2(&format!("INVITE#{hash}"), None)
            .await?
            .into_iter()
            .next()
            .ok_or(ApiError::NotFound)?;
        let mut inv = self
            .store
            .get(pk(&key), sk(&key))
            .await?
            .ok_or(ApiError::NotFound)?;
        if s(&inv, "tokenHash") != Some(hash.as_str()) {
            return Err(ApiError::NotFound);
        }
        if s(&inv, "usedAt").is_some()
            || s(&inv, "expiresAt").unwrap_or("") <= self.now_s().as_str()
        {
            return Err(ApiError::Gone);
        }
        let mine = id.email.as_deref().map(|e| e.trim().to_lowercase());
        if !id.email_verified
            || mine.as_deref() != s(&inv, "email")
            || mine.as_deref() != Some(me.email.as_str())
        {
            return Err(ApiError::Forbidden);
        }
        let tid = pk(&inv).trim_start_matches("TRIP#").to_string();
        let role = parse_role(s(&inv, "role").unwrap_or("viewer"));
        let version = inv.get("version").and_then(Value::as_u64).unwrap_or(1);
        inv.insert("usedAt".into(), self.now_s().into());
        inv.insert("version".into(), (version + 1).into());
        // Single use: only one caller wins the version condition. The invite and the member row are written in one
        // transaction, so a failure cannot spend the invite without making the caller a member.
        let mut ops = vec![Op::Put(inv, Cond::Version(version))];
        if self.role(&tid, &id.sub).await.is_err() {
            ops.push(Op::Put(
                self.build_member_row(&tid, &id.sub, role).await?,
                Cond::NotExists,
            ));
        }
        self.store.transact(ops).await.map_err(|e| match e {
            StoreError::ConditionFailed => ApiError::Gone,
            o => o.into(),
        })?;
        let mut m = self.member_view_of(&tid, &id.sub).await?;
        m.trip_id = Some(tid);
        Ok(m)
    }
}

fn pending_view(r: &Row) -> Member {
    Member {
        id: s(r, "id").unwrap_or("").into(),
        status: "pending".into(),
        user_id: None,
        email: s(r, "email").map(String::from),
        display_name: None,
        picture_url: None,
        role: parse_role(s(r, "role").unwrap_or("viewer")),
        joined_at: None,
        trip_id: None,
    }
}
