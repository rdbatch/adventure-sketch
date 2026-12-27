//! Service-level tests against the in-memory store (no DynamoDB Local needed).
use adventure_sketch_domain::ports::*;
use adventure_sketch_domain::store::{MemStore, Store};
use adventure_sketch_domain::svc::*;
use adventure_sketch_domain::*;
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub fn obj(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

pub fn id(sub: &str, email: &str, verified: bool) -> Identity {
    Identity {
        sub: sub.into(),
        email: Some(email.into()),
        email_verified: verified,
        name: Some(sub.to_uppercase()),
        picture: None,
        operator: false,
    }
}

pub struct Env {
    pub app: App,
    pub store: Arc<dyn Store>,
    pub clock: Arc<FixedClock>,
    pub research: Arc<StubResearch>,
    pub pool: Arc<adventure_sketch_domain::pool::StubPool>,
}

pub fn env() -> Env {
    // With DYNAMODB_ENDPOINT set, the same tests run against DynamoDB Local (a fresh table per test).
    let store: Arc<dyn Store> = match adventure_sketch_lambda::dynamo::TempTableStore::from_env() {
        Some(t) => Arc::new(t),
        None => Arc::new(MemStore::new()),
    };
    let clock = Arc::new(FixedClock::at("2026-03-10T12:00:00Z"));
    let research = Arc::new(StubResearch::new());
    let pool = Arc::new(adventure_sketch_domain::pool::StubPool::new());
    let app = App {
        pool: pool.clone(),
        store: store.clone(),
        fx: Arc::new(StubFx::new()),
        research: research.clone(),
        payments: research.clone(),
        clock: clock.clone(),
        extractor: Arc::new(StubExtractor),
        web_base_url: Some("https://web.example".into()),
    };
    Env {
        app,
        store,
        clock,
        research,
        pool,
    }
}

async fn login(e: &Env, sub: &str, email: &str) -> Identity {
    let i = id(sub, email, true);
    e.app.get_me(&i).await.unwrap();
    i
}

async fn trip_with(e: &Env, owner: &str, extra: Value) -> String {
    let mut b = obj(json!({"name": "Trip"}));
    b.extend(obj(extra));
    e.app.create_trip(owner, &b).await.unwrap().id
}

// ---------------------------------------------------------------------------------------------
// authz matrix

#[tokio::test]
async fn authz_matrix() {
    let e = env();
    for (u, m) in [
        ("own", "own@x.com"),
        ("edt", "edt@x.com"),
        ("vwr", "vwr@x.com"),
        ("out", "out@x.com"),
    ] {
        login(&e, u, m).await;
    }
    let tid = trip_with(&e, "own", json!({"private": true})).await;
    e.app
        .add_member(
            "own",
            &tid,
            &obj(json!({"email": "edt@x.com", "role": "editor"})),
        )
        .await
        .unwrap();
    e.app
        .add_member(
            "own",
            &tid,
            &obj(json!({"email": "vwr@x.com", "role": "viewer"})),
        )
        .await
        .unwrap();
    let stop = e
        .app
        .create_stop("own", &tid, &obj(json!({"name": "Tokyo"})))
        .await
        .unwrap();

    // non-member: 404 for everything, never 403
    assert_eq!(
        e.app.get_trip("out", &tid).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.list_stops("out", &tid).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app
            .create_stop("out", &tid, &obj(json!({"name": "x"})))
            .await
            .unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.delete_trip("out", &tid).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.list_members("out", &tid).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.today("out", &tid, None, None).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.leave_trip("out", &tid).await.unwrap_err(),
        ApiError::NotFound
    );

    // viewer: reads, cannot write
    assert!(e.app.get_trip("vwr", &tid).await.is_ok());
    assert_eq!(
        e.app
            .create_stop("vwr", &tid, &obj(json!({"name": "x"})))
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .update_stop(
                "vwr",
                &tid,
                &stop.id,
                &obj(json!({"version": 1, "name": "x"}))
            )
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .update_trip("vwr", &tid, &obj(json!({"version": 1, "name": "x"})))
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .create_share_link("vwr", &tid, &obj(json!({"sections": ["summary"]})))
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app.list_share_links("vwr", &tid).await.unwrap_err(),
        ApiError::Forbidden
    );

    // editor: edits and shares, cannot manage people, delete, or flip private
    assert!(e
        .app
        .create_stop("edt", &tid, &obj(json!({"name": "Kyoto"})))
        .await
        .is_ok());
    assert!(e
        .app
        .create_share_link("edt", &tid, &obj(json!({"sections": ["summary"]})))
        .await
        .is_ok());
    assert!(e
        .app
        .update_trip("edt", &tid, &obj(json!({"version": 1, "name": "Renamed"})))
        .await
        .is_ok());
    assert_eq!(
        e.app
            .update_trip("edt", &tid, &obj(json!({"version": 2, "private": false})))
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .add_member(
                "edt",
                &tid,
                &obj(json!({"email": "z@x.com", "role": "viewer"}))
            )
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .create_invite(
                "edt",
                &tid,
                &obj(json!({"email": "z@x.com", "role": "viewer"}))
            )
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .update_member("edt", &tid, "vwr", &obj(json!({"role": "editor"})))
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app.remove_member("edt", &tid, "vwr").await.unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app.delete_trip("edt", &tid).await.unwrap_err(),
        ApiError::Forbidden
    );

    // owner: everything; the owner role itself is untouchable and the owner cannot leave
    assert_eq!(
        e.app
            .update_member("own", &tid, "own", &obj(json!({"role": "viewer"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .update_member("own", &tid, "vwr", &obj(json!({"role": "owner"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .remove_member("own", &tid, "own")
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app.leave_trip("own", &tid).await.unwrap_err().status(),
        409
    );
    assert!(e
        .app
        .update_member("own", &tid, "vwr", &obj(json!({"role": "editor"})))
        .await
        .is_ok());

    // leaving removes access
    e.app.leave_trip("vwr", &tid).await.unwrap();
    assert_eq!(
        e.app.get_trip("vwr", &tid).await.unwrap_err(),
        ApiError::NotFound
    );

    e.app.delete_trip("own", &tid).await.unwrap();
    assert_eq!(
        e.app.get_trip("own", &tid).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.store
            .scan_all()
            .await
            .unwrap()
            .iter()
            .filter(|r| adventure_sketch_domain::store::pk(r) == format!("TRIP#{tid}"))
            .count(),
        0
    );
}

// ---------------------------------------------------------------------------------------------
// companions

#[tokio::test]
async fn companions_are_auto_added_unless_private() {
    let e = env();
    let owner = login(&e, "own", "own@x.com").await;
    login(&e, "pal", "pal@x.com").await;
    let added = e
        .app
        .add_companion("own", &obj(json!({"email": "PAL@x.com"})))
        .await
        .unwrap();
    assert_eq!(added.status, "added");
    assert_eq!(added.email, "pal@x.com");
    // unknown account: identical answer shape
    let ghost = e
        .app
        .add_companion("own", &obj(json!({"email": "ghost@x.com"})))
        .await
        .unwrap();
    assert_eq!(ghost.status, "added");
    // adding twice returns the same id
    assert_eq!(
        e.app
            .add_companion("own", &obj(json!({"email": "pal@x.com"})))
            .await
            .unwrap()
            .id,
        added.id
    );

    let tid = trip_with(&e, "own", json!({})).await;
    let members = e.app.list_members("own", &tid).await.unwrap();
    assert!(members
        .iter()
        .any(|m| m.id == "pal" && m.role == Role::Editor && m.status == "active"));
    assert!(members.iter().any(|m| m.status == "pending"
        && m.email.as_deref() == Some("ghost@x.com")
        && m.id.starts_with("pend_")));
    assert!(members
        .iter()
        .any(|m| m.id == "own" && m.role == Role::Owner));
    // the companion sees the trip in their list
    let (list, _) = e.app.list_trips("pal", None, None).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].role, Role::Editor);

    // private trips add nobody
    let tid2 = trip_with(&e, "own", json!({"private": true})).await;
    assert_eq!(e.app.list_members("own", &tid2).await.unwrap().len(), 1);
    assert_eq!(
        e.app.get_trip("pal", &tid2).await.unwrap_err(),
        ApiError::NotFound
    );

    // opt-out: future trips skip the person, the owner's list is unchanged
    let pal = id("pal", "pal@x.com", true);
    let by = e.app.list_added_by(&pal).await.unwrap();
    assert_eq!(by.len(), 1);
    assert_eq!(by[0].owner_id, "own");
    e.app.stop_auto_add_by(&pal, "own").await.unwrap();
    assert_eq!(
        e.app
            .stop_auto_add_by(&pal, "someone-else")
            .await
            .unwrap_err(),
        ApiError::NotFound
    );
    let tid3 = trip_with(&e, "own", json!({})).await;
    assert!(!e
        .app
        .list_members("own", &tid3)
        .await
        .unwrap()
        .iter()
        .any(|m| m.id == "pal"));
    assert_eq!(e.app.list_companions("own").await.unwrap().len(), 2);
    let _ = owner;
}

#[tokio::test]
async fn companion_limit_and_removal() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    for i in 0..25 {
        e.app
            .add_companion("own", &obj(json!({"email": format!("c{i}@x.com")})))
            .await
            .unwrap();
    }
    assert_eq!(
        e.app
            .add_companion("own", &obj(json!({"email": "c99@x.com"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .add_companion("own", &obj(json!({"email": "not-an-email"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    let first = e.app.list_companions("own").await.unwrap().remove(0);
    e.app.remove_companion("own", &first.id).await.unwrap();
    assert_eq!(
        e.app.remove_companion("own", &first.id).await.unwrap_err(),
        ApiError::NotFound
    );
}

// ---------------------------------------------------------------------------------------------
// first login resolves pending rows, only for a verified email

#[tokio::test]
async fn pending_members_resolve_at_first_verified_login() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    e.app
        .add_companion("own", &obj(json!({"email": "new@x.com"})))
        .await
        .unwrap();
    let tid = trip_with(&e, "own", json!({"name": "T"})).await;
    let added = e
        .app
        .add_member(
            "own",
            &tid,
            &obj(json!({"email": "later@x.com", "role": "viewer"})),
        )
        .await
        .unwrap();
    assert_eq!(added.status, "pending");
    assert_eq!(
        e.app.list_companions("own").await.unwrap()[0].status,
        "pending"
    );

    // an unverified email never matches
    let unverified = id("new", "new@x.com", false);
    e.app.get_me(&unverified).await.unwrap();
    assert_eq!(
        e.app.get_trip("new", &tid).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.list_companions("own").await.unwrap()[0].status,
        "pending"
    );

    // verified: pending turns real, companion row turns active
    let verified = id("new", "new@x.com", true);
    e.app.get_me(&verified).await.unwrap();
    let t = e.app.get_trip("new", &tid).await.unwrap();
    assert_eq!(t.trip.role, Role::Editor);
    assert_eq!(
        e.app.list_companions("own").await.unwrap()[0].status,
        "active"
    );
    assert!(!e
        .app
        .list_members("own", &tid)
        .await
        .unwrap()
        .iter()
        .any(|m| m.status == "pending" && m.email.as_deref() == Some("new@x.com")));

    // the explicitly added person also resolves, as viewer, on a later GET /me
    login(&e, "later", "later@x.com").await;
    assert_eq!(
        e.app.get_trip("later", &tid).await.unwrap().trip.role,
        Role::Viewer
    );
    // idempotent
    e.app.get_me(&verified).await.unwrap();
    assert_eq!(e.app.list_members("own", &tid).await.unwrap().len(), 3);
}

#[tokio::test]
async fn invites_are_single_use_and_bound_to_email() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    login(&e, "guest", "guest@x.com").await;
    login(&e, "other", "other@x.com").await;
    let tid = trip_with(&e, "own", json!({"private": true})).await;
    let inv = e
        .app
        .create_invite(
            "own",
            &tid,
            &obj(json!({"email": "guest@x.com", "role": "viewer"})),
        )
        .await
        .unwrap();
    let token = inv.token.clone().unwrap();
    assert!(e.app.list_invites("own", &tid).await.unwrap()[0]
        .token
        .is_none());

    assert_eq!(
        e.app
            .accept_invite(&id("other", "other@x.com", true), &token)
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .accept_invite(&id("guest", "guest@x.com", false), &token)
            .await
            .unwrap_err(),
        ApiError::Forbidden
    );
    assert_eq!(
        e.app
            .accept_invite(&id("guest", "guest@x.com", true), "nope")
            .await
            .unwrap_err(),
        ApiError::NotFound
    );
    let m = e
        .app
        .accept_invite(&id("guest", "guest@x.com", true), &token)
        .await
        .unwrap();
    assert_eq!(m.role, Role::Viewer);
    assert_eq!(
        e.app
            .accept_invite(&id("guest", "guest@x.com", true), &token)
            .await
            .unwrap_err(),
        ApiError::Gone
    );

    let inv2 = e
        .app
        .create_invite(
            "own",
            &tid,
            &obj(json!({"email": "other@x.com", "role": "editor"})),
        )
        .await
        .unwrap();
    e.clock.set("2026-03-20T12:00:00Z"); // after the 7-day expiry
    assert_eq!(
        e.app
            .accept_invite(&id("other", "other@x.com", true), &inv2.token.unwrap())
            .await
            .unwrap_err(),
        ApiError::Gone
    );
}

// ---------------------------------------------------------------------------------------------
// optimistic concurrency

#[tokio::test]
async fn version_conflicts() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let tid = trip_with(&e, "own", json!({})).await;
    let st = e
        .app
        .create_stop("own", &tid, &obj(json!({"name": "A", "notes": "n"})))
        .await
        .unwrap();
    assert_eq!(st.version, 1);

    let st2 = e
        .app
        .update_stop(
            "own",
            &tid,
            &st.id,
            &obj(json!({"version": 1, "name": "B"})),
        )
        .await
        .unwrap();
    assert_eq!(
        (st2.version, st2.name.as_str(), st2.notes.as_deref()),
        (2, "B", Some("n"))
    ); // merge keeps omitted fields
       // stale
    assert_eq!(
        e.app
            .update_stop(
                "own",
                &tid,
                &st.id,
                &obj(json!({"version": 1, "name": "C"}))
            )
            .await
            .unwrap_err()
            .status(),
        409
    );
    // missing version
    assert_eq!(
        e.app
            .update_stop("own", &tid, &st.id, &obj(json!({"name": "C"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    // empty string clears
    let st3 = e
        .app
        .update_stop(
            "own",
            &tid,
            &st.id,
            &obj(json!({"version": 2, "notes": ""})),
        )
        .await
        .unwrap();
    assert!(st3.notes.is_none());

    // trip
    assert_eq!(
        e.app
            .update_trip("own", &tid, &obj(json!({"version": 5, "name": "x"})))
            .await
            .unwrap_err()
            .status(),
        409
    );
    let t = e
        .app
        .update_trip(
            "own",
            &tid,
            &obj(json!({"version": 1, "name": "Renamed", "startDate": "2026-05-01"})),
        )
        .await
        .unwrap();
    assert_eq!(t.version, 2);
    // denormalized member row follows
    let (list, _) = e.app.list_trips("own", None, None).await.unwrap();
    assert_eq!(
        (
            list[0].name.as_str(),
            list[0].start_date.as_deref(),
            list[0].cities.clone()
        ),
        ("Renamed", Some("2026-05-01"), vec!["B".to_string()])
    );

    // day: create without version, then version is required and checked
    let d = e
        .app
        .put_day("own", &tid, "2026-05-02", &obj(json!({"title": "Walk"})))
        .await
        .unwrap();
    assert_eq!(d.version, 1);
    assert_eq!(
        e.app
            .put_day("own", &tid, "2026-05-02", &obj(json!({"title": "Run"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .put_day(
                "own",
                &tid,
                "2026-05-02",
                &obj(json!({"title": "Run", "version": 9}))
            )
            .await
            .unwrap_err()
            .status(),
        409
    );
    assert_eq!(
        e.app
            .put_day(
                "own",
                &tid,
                "2026-05-02",
                &obj(json!({"title": "Run", "version": 1}))
            )
            .await
            .unwrap()
            .version,
        2
    );

    // entries are separate rows: two editors on one day do not conflict
    let a = e
        .app
        .create_entry("own", &tid, "2026-05-02", &obj(json!({"title": "A"})))
        .await
        .unwrap();
    let b = e
        .app
        .create_entry("own", &tid, "2026-05-02", &obj(json!({"title": "B"})))
        .await
        .unwrap();
    assert!(a.rank < b.rank);
    e.app
        .update_entry(
            "own",
            &tid,
            "2026-05-02",
            &a.id,
            &obj(json!({"version": 1, "title": "A2"})),
        )
        .await
        .unwrap();
    e.app
        .update_entry(
            "own",
            &tid,
            "2026-05-02",
            &b.id,
            &obj(json!({"version": 1, "title": "B2"})),
        )
        .await
        .unwrap();
    assert_eq!(
        e.app
            .update_entry(
                "own",
                &tid,
                "2026-05-02",
                &a.id,
                &obj(json!({"version": 1, "title": "A3"}))
            )
            .await
            .unwrap_err()
            .status(),
        409
    );
}

#[tokio::test]
async fn validation_and_cross_trip_references() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let t1 = trip_with(&e, "own", json!({})).await;
    let t2 = trip_with(&e, "own", json!({})).await;
    let s1 = e
        .app
        .create_stop("own", &t1, &obj(json!({"name": "A"})))
        .await
        .unwrap();
    let s2 = e
        .app
        .create_stop("own", &t2, &obj(json!({"name": "B"})))
        .await
        .unwrap();
    assert_eq!(
        e.app
            .create_stop("own", &t1, &obj(json!({"name": "x", "country": "ZZ"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .create_stop(
                "own",
                &t1,
                &obj(json!({"name": "x", "arrivalDate": "2026-02-30"}))
            )
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .create_stop("own", &t1, &obj(json!({"name": ""})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .create_stop("own", &t1, &obj(json!({"name": "x".repeat(201)})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    // a stop of another trip is not usable here
    assert_eq!(
        e.app
            .create_lodging("own", &t1, &obj(json!({"name": "H", "stopId": s2.id})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert!(e
        .app
        .create_lodging("own", &t1, &obj(json!({"name": "H", "stopId": s1.id})))
        .await
        .is_ok());
    assert_eq!(
        e.app
            .create_leg("own", &t1, &obj(json!({"fromStopId": s2.id})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .create_item("own", &t1, &s2.id, &obj(json!({"title": "x"})))
            .await
            .unwrap_err(),
        ApiError::NotFound
    );
    // parent must be an item of the same stop
    let it = e
        .app
        .create_item("own", &t1, &s1.id, &obj(json!({"title": "Fitzroy"})))
        .await
        .unwrap();
    assert_eq!(
        (it.status, it.category),
        (ItemStatus::Idea, ItemCategory::Other)
    );
    let child = e
        .app
        .create_item(
            "own",
            &t1,
            &s1.id,
            &obj(json!({"title": "lane ways", "parentId": it.id})),
        )
        .await
        .unwrap();
    assert_eq!(
        e.app
            .create_item(
                "own",
                &t1,
                &s1.id,
                &obj(json!({"title": "x", "parentId": "nope"}))
            )
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .create_entry(
                "own",
                &t1,
                "2026-05-02",
                &obj(json!({"title": "x", "itemId": "nope"}))
            )
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert!(e
        .app
        .create_entry(
            "own",
            &t1,
            "2026-05-02",
            &obj(json!({"title": "x", "itemId": it.id}))
        )
        .await
        .is_ok());
    // deleting a parent removes nested children
    e.app.delete_item("own", &t1, &s1.id, &it.id).await.unwrap();
    assert!(e
        .app
        .list_items("own", &t1, &s1.id, None, None)
        .await
        .unwrap()
        .is_empty());
    let _ = child;
    // stop cap
    for i in 0..49 {
        e.app
            .create_stop("own", &t1, &obj(json!({"name": format!("s{i}")})))
            .await
            .unwrap();
    }
    assert_eq!(
        e.app
            .create_stop("own", &t1, &obj(json!({"name": "over"})))
            .await
            .unwrap_err()
            .status(),
        400
    );
}

/// L9: ids that point into another trip are rejected (400) on every write that carries a reference.
#[tokio::test]
async fn cross_trip_references_are_rejected_on_every_write() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let (t1, t2) = (
        trip_with(&e, "own", json!({})).await,
        trip_with(&e, "own", json!({})).await,
    );
    let a1 = e
        .app
        .create_stop("own", &t1, &obj(json!({"name": "A"})))
        .await
        .unwrap();
    let a2 = e
        .app
        .create_stop("own", &t2, &obj(json!({"name": "B"})))
        .await
        .unwrap();
    let item2 = e
        .app
        .create_item(
            "own",
            &t2,
            &a2.id,
            &obj(json!({"title": "other trip item"})),
        )
        .await
        .unwrap();
    let leg2 = e
        .app
        .create_leg(
            "own",
            &t2,
            &obj(json!({"mode": "train", "toStopId": a2.id})),
        )
        .await
        .unwrap();
    let lodging1 = e
        .app
        .create_lodging("own", &t1, &obj(json!({"name": "H", "stopId": a1.id})))
        .await
        .unwrap();
    let leg1 = e
        .app
        .create_leg(
            "own",
            &t1,
            &obj(json!({"mode": "train", "toStopId": a1.id})),
        )
        .await
        .unwrap();
    let entry1 = e
        .app
        .create_entry("own", &t1, "2026-05-02", &obj(json!({"title": "e"})))
        .await
        .unwrap();
    fn bad<T>(r: Result<T, ApiError>) -> u16 {
        match r {
            Err(x) => x.status(),
            Ok(_) => 200,
        }
    }
    // create paths
    assert_eq!(
        bad(e
            .app
            .create_leg(
                "own",
                &t1,
                &obj(json!({"mode": "bus", "fromStopId": a2.id}))
            )
            .await),
        400
    );
    assert_eq!(
        bad(e
            .app
            .create_leg("own", &t1, &obj(json!({"mode": "bus", "toStopId": a2.id})))
            .await),
        400
    );
    assert_eq!(
        bad(e
            .app
            .create_entry(
                "own",
                &t1,
                "2026-05-02",
                &obj(json!({"title": "x", "itemId": item2.id}))
            )
            .await),
        400
    );
    assert_eq!(
        bad(e
            .app
            .create_entry(
                "own",
                &t1,
                "2026-05-02",
                &obj(json!({"title": "x", "legId": leg2.id}))
            )
            .await),
        400
    );
    // update paths
    assert_eq!(
        bad(e
            .app
            .update_lodging(
                "own",
                &t1,
                &lodging1.id,
                &obj(json!({"version": lodging1.version, "stopId": a2.id}))
            )
            .await),
        400
    );
    assert_eq!(
        bad(e
            .app
            .update_leg(
                "own",
                &t1,
                &leg1.id,
                &obj(json!({"version": leg1.version, "fromStopId": a2.id}))
            )
            .await),
        400
    );
    assert_eq!(
        bad(e
            .app
            .update_entry(
                "own",
                &t1,
                "2026-05-02",
                &entry1.id,
                &obj(json!({"version": entry1.version, "itemId": item2.id}))
            )
            .await),
        400
    );
    assert_eq!(
        bad(e
            .app
            .update_entry(
                "own",
                &t1,
                "2026-05-02",
                &entry1.id,
                &obj(json!({"version": entry1.version, "legId": leg2.id}))
            )
            .await),
        400
    );
    // the same writes with ids of this trip work
    assert_eq!(
        bad(e
            .app
            .update_entry(
                "own",
                &t1,
                "2026-05-02",
                &entry1.id,
                &obj(json!({"version": entry1.version, "legId": leg1.id}))
            )
            .await),
        200
    );
}

// ---------------------------------------------------------------------------------------------
// sharing: a test per section proves hidden data never appears

const SECTIONS: [&str; 6] = ["summary", "lists", "skipped", "lodging", "legs", "days"];

/// marker text that exists only in the data of one section
fn marker(section: &str) -> &'static str {
    match section {
        "summary" => "MK_STOPNOTE",
        "lists" => "MK_LISTITEM",
        "skipped" => "MK_SKIPPEDITEM",
        "lodging" => "MK_LODGING",
        "legs" => "MK_CARRIER",
        "days" => "MK_DAYTITLE",
        _ => unreachable!(),
    }
}

async fn shareable(e: &Env) -> String {
    login(e, "own", "own@secret.example").await;
    let tid = trip_with(
        e,
        "own",
        json!({"name": "Shared trip", "startDate": "2026-03-09", "endDate": "2026-03-20"}),
    )
    .await;
    let st = e.app.create_stop("own", &tid, &obj(json!({"name": "Tokyo", "country": "JP", "timezone": "Asia/Tokyo", "arrivalDate": "2026-03-09", "departureDate": "2026-03-20", "notes": "MK_STOPNOTE"}))).await.unwrap();
    let a = e.app.create_item("own", &tid, &st.id, &obj(json!({"title": "MK_LISTITEM", "status": "planned", "skipReason": "MK_STALEREASON"}))).await.unwrap();
    e.app.create_item("own", &tid, &st.id, &obj(json!({"title": "MK_SKIPPEDITEM", "status": "skipped", "skipReason": "MK_SKIPREASON", "parentId": a.id}))).await.unwrap();
    e.app.create_lodging("own", &tid, &obj(json!({"name": "MK_LODGING", "stopId": st.id, "checkInDate": "2026-03-09", "checkOutDate": "2026-03-20", "confirmation": "MK_CONFIRM"}))).await.unwrap();
    let leg = e.app.create_leg("own", &tid, &obj(json!({"mode": "flight", "carrier": "MK_CARRIER", "confirmation": "MK_LEGCONFIRM", "departAt": "2026-03-10T08:00", "arriveAt": "2026-03-10T14:00"}))).await.unwrap();
    e.app
        .put_day(
            "own",
            &tid,
            "2026-03-10",
            &obj(json!({"title": "MK_DAYTITLE"})),
        )
        .await
        .unwrap();
    e.app
        .create_entry(
            "own",
            &tid,
            "2026-03-10",
            &obj(json!({"title": "walk", "itemId": a.id, "legId": leg.id})),
        )
        .await
        .unwrap();
    tid
}

/// L6: without `summary`, a link shows only the stops something visible points at.
#[tokio::test]
async fn shared_stops_are_limited_to_the_referenced_ones_without_summary() {
    let e = env();
    let tid = shareable(&e).await;
    // a second stop with nothing in it, outside the days shown
    e.app
        .create_stop(
            "own",
            &tid,
            &obj(json!({"name": "Hidden Town", "country": "JP", "arrivalDate": "2026-03-21", "departureDate": "2026-03-22"})),
        )
        .await
        .unwrap();
    let names = |t: &adventure_sketch_domain::SharedTrip| -> Vec<String> {
        t.stops.iter().flatten().map(|s| s.name.clone()).collect()
    };
    for (sections, want) in [
        (json!(["lists"]), vec!["Tokyo"]),
        (json!(["days"]), vec!["Tokyo"]),
        (json!(["lodging"]), vec!["Tokyo"]), // the page groups lodging under its city
        (json!(["legs"]), vec![]),
        (json!(["briefing_plugs"]), vec!["Tokyo", "Hidden Town"]), // a briefing is per city
        (json!(["summary"]), vec!["Tokyo", "Hidden Town"]),
    ] {
        let link = e
            .app
            .create_share_link("own", &tid, &obj(json!({ "sections": sections })))
            .await
            .unwrap();
        let t = e.app.shared_trip(&link.token).await.unwrap();
        assert_eq!(names(&t), want, "sections {sections}");
    }
}

/// Never present in any shared response, whatever the sections.
const NEVER: [&str; 11] = [
    "MK_CONFIRM",
    "MK_LEGCONFIRM",
    "MK_STALEREASON",
    "secret.example",
    "ownerId",
    "userId",
    "\"version\"",
    "\"email\"",
    "createdAt",
    "\"own\"",
    "MK_REGION_NEVER",
];

#[tokio::test]
async fn shared_view_per_section_never_leaks() {
    let e = env();
    let tid = shareable(&e).await;
    for section in SECTIONS {
        let link = e
            .app
            .create_share_link("own", &tid, &obj(json!({"sections": [section]})))
            .await
            .unwrap();
        let shared = e.app.shared_trip(&link.token).await.unwrap();
        let text = serde_json::to_string(&shared).unwrap();
        for n in NEVER {
            assert!(!text.contains(n), "[{section}] leaked {n}: {text}");
        }
        for other in SECTIONS.iter().filter(|o| **o != section) {
            // the notes marker is part of the stop and the day marker of the day; check by data owner
            let m = marker(other);
            let visible_via_label = false;
            assert!(
                !text.contains(m) || visible_via_label,
                "[{section}] shows data of {other} ({m}): {text}"
            );
        }
        assert!(
            text.contains(marker(section)),
            "[{section}] missing own data: {text}"
        );
        // the sections list is echoed, the name always shows
        assert!(text.contains("Shared trip"));
        // keys of hidden sections are absent, not empty
        let v: Value = serde_json::from_str(&text).unwrap();
        let has = |k: &str| v.get(k).is_some();
        assert_eq!(has("lodgings"), section == "lodging", "[{section}]");
        assert_eq!(has("legs"), section == "legs", "[{section}]");
        assert_eq!(has("days"), section == "days", "[{section}]");
        assert_eq!(
            has("items"),
            section == "lists" || section == "skipped",
            "[{section}]"
        );
        assert_eq!(has("startDate"), section == "summary", "[{section}]");
    }
}

#[tokio::test]
async fn shared_lists_hide_skipped_and_skipped_hides_lists() {
    let e = env();
    let tid = shareable(&e).await;
    let lists = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["lists"]})))
        .await
        .unwrap();
    let t = e.app.shared_trip(&lists.token).await.unwrap();
    let items = t.items.unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].skip_reason.is_none() && items[0].status != ItemStatus::Skipped);
    // stops show only label fields for lists
    let stop = &t.stops.unwrap()[0];
    assert!(stop.notes.is_none() && stop.timezone.is_none());

    let skipped = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["skipped"]})))
        .await
        .unwrap();
    let t = e.app.shared_trip(&skipped.token).await.unwrap();
    let items = t.items.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].skip_reason.as_deref(), Some("MK_SKIPREASON"));
    assert!(items[0].parent_id.is_none(), "parent is a hidden item");

    // both: parent link survives
    let both = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["lists", "skipped"]})))
        .await
        .unwrap();
    let items = e.app.shared_trip(&both.token).await.unwrap().items.unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|i| i.parent_id.is_some()));
}

#[tokio::test]
async fn shared_day_links_are_filtered_by_section() {
    let e = env();
    let tid = shareable(&e).await;
    let days = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["days"]})))
        .await
        .unwrap();
    let d = &e.app.shared_trip(&days.token).await.unwrap().days.unwrap()[0];
    assert!(d.entries[0].item_id.is_none() && d.entries[0].leg_id.is_none());
    let full = e
        .app
        .create_share_link(
            "own",
            &tid,
            &obj(json!({"sections": ["days", "lists", "legs"]})),
        )
        .await
        .unwrap();
    let d = &e.app.shared_trip(&full.token).await.unwrap().days.unwrap()[0];
    assert!(d.entries[0].item_id.is_some() && d.entries[0].leg_id.is_some());
}

#[tokio::test]
async fn raw_share_token_is_never_stored_or_listed() {
    let e = env();
    let tid = shareable(&e).await;
    let l = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
        .await
        .unwrap();
    assert!(l.token.ends_with(&l.hint) && l.hint.len() == 4);
    let listed =
        serde_json::to_string(&e.app.list_share_links("own", &tid).await.unwrap()).unwrap();
    assert!(!listed.contains(&l.token) && listed.contains(&l.hint));
    let rows = serde_json::to_string(&e.store.scan_all().await.unwrap()).unwrap();
    assert!(!rows.contains(&l.token), "raw token found in a stored row");
    assert!(e.app.shared_trip(&l.token).await.is_ok());
}

#[tokio::test]
async fn shared_endpoints_404_for_hidden_sections_and_bad_tokens() {
    let e = env();
    let tid = shareable(&e).await;
    let summary = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
        .await
        .unwrap();
    assert_eq!(
        e.app
            .shared_today(&summary.token, None, None)
            .await
            .unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.shared_briefing(&summary.token).await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.shared_trip("short").await.unwrap_err(),
        ApiError::NotFound
    );
    assert_eq!(
        e.app.shared_trip(&"a".repeat(43)).await.unwrap_err(),
        ApiError::NotFound
    );
    assert!(summary.url.unwrap().starts_with("https://web.example/s/"));

    // revoked and expired
    let l = e
        .app
        .create_share_link(
            "own",
            &tid,
            &obj(json!({"sections": ["summary"], "expiresAt": "2026-03-11T00:00:00Z"})),
        )
        .await
        .unwrap();
    assert!(e.app.shared_trip(&l.token).await.is_ok());
    e.clock.set("2026-03-12T00:00:00Z");
    assert_eq!(
        e.app.shared_trip(&l.token).await.unwrap_err(),
        ApiError::NotFound
    );
    e.app
        .revoke_share_link("own", &tid, &summary.id)
        .await
        .unwrap();
    assert_eq!(
        e.app.shared_trip(&summary.token).await.unwrap_err(),
        ApiError::NotFound
    );
    // cap
    for _ in 0..19 {
        e.app
            .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
            .await
            .unwrap();
    }
    assert_eq!(
        e.app
            .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
            .await
            .unwrap_err()
            .status(),
        400
    );
    assert_eq!(
        e.app
            .create_share_link("own", &tid, &obj(json!({"sections": []})))
            .await
            .unwrap_err()
            .status(),
        400
    );
}

#[tokio::test]
async fn shared_today_filters_every_field_by_section() {
    let e = env();
    let tid = shareable(&e).await;
    login(&e, "own2", "o2@x.com").await;
    e.app
        .update_me(
            &id("own", "own@secret.example", true),
            &obj(json!({"homeCountry": "US"})),
        )
        .await
        .unwrap();
    for section in ["summary", "lodging", "legs"] {
        let link = e
            .app
            .create_share_link("own", &tid, &obj(json!({"sections": ["days", section]})))
            .await
            .unwrap();
        let v = serde_json::to_value(
            e.app
                .shared_today(&link.token, Some("2026-03-10"), None)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(v.get("day").is_some(), "day always present");
        assert_eq!(
            v.get("stop").is_some(),
            section == "summary",
            "[{section}] stop"
        );
        assert_eq!(
            v.get("lodging").is_some(),
            section == "lodging",
            "[{section}] lodging"
        );
        assert_eq!(
            v.get("legs").is_some(),
            section == "legs",
            "[{section}] legs"
        );
        assert!(v.get("destination").is_none(), "[{section}] destination");
        assert_eq!(
            v.get("dayNumber").is_some(),
            section == "summary",
            "[{section}] dayNumber"
        );
        let text = v.to_string();
        for n in [
            "MK_CONFIRM",
            "MK_LEGCONFIRM",
            "secret.example",
            "\"version\"",
        ] {
            assert!(!text.contains(n), "[{section}] leaked {n}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// today and destinations

fn utc(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .unwrap()
        .with_timezone(&chrono::Utc)
}

fn stop(name: &str, tz: &str, a: &str, d: &str) -> Stop {
    Stop {
        id: name.into(),
        version: 1,
        name: name.into(),
        timezone: Some(tz.into()),
        arrival_date: Some(a.into()),
        departure_date: Some(d.into()),
        rank: Some(name.to_lowercase()),
        ..Default::default()
    }
}

fn nd(s: &str) -> Option<chrono::NaiveDate> {
    s.parse().ok()
}

#[test]
fn today_picks_the_stop_by_local_date() {
    let stops = vec![
        stop("Tokyo", "Asia/Tokyo", "2026-03-10", "2026-03-14"),
        stop("Paris", "Europe/Paris", "2026-03-14", "2026-03-20"),
    ];
    // 20:00 UTC on 03-10 is already 03-11 in Tokyo
    let c = compute_today(utc("2026-03-10T20:00:00Z"), None, None, &stops, None, None);
    assert_eq!(
        (
            c.date.to_string(),
            c.stop.unwrap().name,
            c.state,
            c.day_number
        ),
        ("2026-03-11".into(), "Tokyo".into(), "during", Some(2))
    );
    // travel day: both stops hold 03-14, the later one wins
    let c = compute_today(utc("2026-03-14T09:00:00Z"), None, None, &stops, None, None);
    assert_eq!(c.stop.unwrap().name, "Paris");
    // before the trip: no stop holds the date, UTC date, state before
    let c = compute_today(utc("2026-03-01T09:00:00Z"), None, None, &stops, None, None);
    assert!(c.stop.is_none());
    assert_eq!(
        (c.date.to_string(), c.state, c.day_number),
        ("2026-03-01".into(), "before", None)
    );
    // after
    let c = compute_today(utc("2026-04-01T09:00:00Z"), None, None, &stops, None, None);
    assert_eq!((c.state, c.stop.is_none()), ("after", true));
    // the last day counts for the last stop
    let c = compute_today(utc("2026-03-20T09:00:00Z"), None, None, &stops, None, None);
    assert_eq!((c.stop.unwrap().name, c.state), ("Paris".into(), "during"));
}

#[test]
fn today_tz_and_date_overrides() {
    let stops = vec![
        stop("Tokyo", "Asia/Tokyo", "2026-03-10", "2026-03-11"),
        stop("Honolulu", "Pacific/Honolulu", "2026-03-11", "2026-03-12"),
    ];
    let now = utc("2026-03-10T20:00:00Z"); // 03-11 05:00 in Tokyo, 03-10 10:00 in Honolulu
                                           // Tokyo is on 03-11 (its departure day, held by no other stop); Honolulu is still on 03-10
    assert_eq!(
        compute_today(now, None, None, &stops, None, None)
            .stop
            .unwrap()
            .name,
        "Tokyo"
    );
    let c = compute_today(
        now,
        None,
        "Pacific/Honolulu".parse().ok(),
        &stops,
        None,
        None,
    );
    assert_eq!(c.date.to_string(), "2026-03-10");
    assert_eq!(c.stop.unwrap().name, "Tokyo");
    // an explicit date wins over the clock
    let c = compute_today(now, nd("2026-03-11"), None, &stops, None, None);
    assert_eq!(
        (c.date.to_string(), c.stop.unwrap().name),
        ("2026-03-11".into(), "Honolulu".into())
    );
    // trip dates decide the state when set
    let c = compute_today(
        now,
        nd("2026-03-11"),
        None,
        &stops,
        nd("2026-03-12"),
        nd("2026-03-15"),
    );
    assert_eq!(c.state, "before");
}

#[tokio::test]
async fn member_today_and_destinations() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let tid = trip_with(
        &e,
        "own",
        json!({"startDate": "2026-03-09", "endDate": "2026-03-20"}),
    )
    .await;
    e.app.create_stop("own", &tid, &obj(json!({"name": "Tokyo", "country": "JP", "timezone": "Asia/Tokyo", "arrivalDate": "2026-03-09", "departureDate": "2026-03-20"}))).await.unwrap();
    e.app
        .create_stop(
            "own",
            &tid,
            &obj(json!({"name": "Chicago", "country": "US"})),
        )
        .await
        .unwrap();
    e.app
        .create_lodging(
            "own",
            &tid,
            &obj(json!({"name": "Inn", "checkInDate": "2026-03-09", "checkOutDate": "2026-03-12"})),
        )
        .await
        .unwrap();
    e.app
        .create_leg(
            "own",
            &tid,
            &obj(json!({"departAt": "2026-03-10T08:00", "carrier": "JL"})),
        )
        .await
        .unwrap();
    e.app
        .create_leg("own", &tid, &obj(json!({"departAt": "2026-03-15T08:00"})))
        .await
        .unwrap();

    // no home country: the flag, no items, no destination in today
    let d = dests(&e, "own", &tid).await;
    assert!(d.needs_home_country && d.items.is_empty());
    assert!(e
        .app
        .today("own", &tid, None, None)
        .await
        .unwrap()
        .destination
        .is_none());

    e.app
        .update_me(
            &id("own", "own@x.com", true),
            &obj(json!({"homeCountry": "US"})),
        )
        .await
        .unwrap();
    let d = dests(&e, "own", &tid).await;
    assert!(!d.needs_home_country);
    assert_eq!(d.home_currency.as_deref(), Some("USD"));
    assert_eq!(d.items.len(), 1, "the home country is not a destination");
    let jp = &d.items[0];
    assert_eq!(
        (
            jp.country.as_str(),
            jp.currency.as_str(),
            jp.country_name.as_deref()
        ),
        ("JP", "JPY", Some("Japan"))
    );
    assert!(jp.fx.as_ref().unwrap().rate > 0.0);
    assert_eq!(jp.payments.as_ref().unwrap().status, "ready"); // stub research answered at once
    assert!(jp.advisory_url.is_some());

    let t = e.app.today("own", &tid, None, None).await.unwrap();
    assert_eq!(
        (t.date.as_str(), t.state.as_str(), t.day_number),
        ("2026-03-10", "during", Some(2))
    );
    assert_eq!(t.stop.unwrap().name, "Tokyo");
    assert_eq!(t.lodging.unwrap().name, "Inn");
    assert_eq!(t.legs.unwrap().len(), 1);
    assert_eq!(t.destination.unwrap().country, "JP");
    // unusable date and tz are ignored
    assert_eq!(
        e.app
            .today("own", &tid, Some("bad"), Some("Mars/Base"))
            .await
            .unwrap()
            .date,
        "2026-03-10"
    );

    let _ = &e.research;
}

#[tokio::test]
async fn trip_create_kicks_off_research_for_foreign_countries() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    e.app
        .update_me(
            &id("own", "own@x.com", true),
            &obj(json!({"homeCountry": "US"})),
        )
        .await
        .unwrap();
    assert!(e.research.get("JP", chrono::Utc::now()).await.is_none());
    trip_with(
        &e,
        "own",
        json!({"stops": [{"name": "Tokyo", "country": "JP"}, {"name": "NYC", "country": "US"}]}),
    )
    .await;
    assert!(e.research.get("JP", chrono::Utc::now()).await.is_some());
    assert!(e.research.get("US", chrono::Utc::now()).await.is_none());
}

// ---------------------------------------------------------------------------------------------
// account deletion

#[tokio::test]
async fn delete_me_removes_owned_trips_and_memberships() {
    let e = env();
    let own = login(&e, "own", "own@x.com").await;
    let pal = login(&e, "pal", "pal@x.com").await;
    e.app
        .add_companion("own", &obj(json!({"email": "pal@x.com"})))
        .await
        .unwrap();
    let mine = trip_with(&e, "own", json!({})).await;
    let theirs = trip_with(&e, "pal", json!({})).await;
    e.app
        .add_member(
            "pal",
            &theirs,
            &obj(json!({"email": "own@x.com", "role": "viewer"})),
        )
        .await
        .unwrap();
    e.app.delete_me(&own).await.unwrap();
    assert_eq!(
        e.app.get_trip("pal", &mine).await.unwrap_err(),
        ApiError::NotFound
    );
    assert!(e.app.get_trip("pal", &theirs).await.is_ok());
    assert!(!e
        .app
        .list_members("pal", &theirs)
        .await
        .unwrap()
        .iter()
        .any(|m| m.id == "own"));
    assert!(e.app.get_user("own").await.unwrap().is_none());
    assert!(e
        .store
        .scan_all()
        .await
        .unwrap()
        .iter()
        .all(|r| !format!("{r:?}").contains("\"own\"")
            || adventure_sketch_domain::store::pk(r).starts_with("TRIP#")));
    assert!(e.app.user_id_by_email("own@x.com").await.unwrap().is_none());
    let _ = pal;
}

// ---------------------------------------------------------------------------------------------
// briefing: shared research pool

struct Dests {
    needs_home_country: bool,
    home_currency: Option<String>,
    items: Vec<DestinationInfo>,
}

async fn dests(e: &Env, uid: &str, tid: &str) -> Dests {
    let stops = e.app.list_stops(uid, tid).await.unwrap();
    let (h, c) = e.app.home_of(uid).await.unwrap();
    let mut items = vec![];
    let mut seen: Vec<String> = vec![];
    for country in stops.iter().filter_map(|s| s.country.clone()) {
        if seen.contains(&country) {
            continue;
        }
        seen.push(country.clone());
        if let Some(d) = e
            .app
            .destination_if_foreign(&country, h.as_deref(), c.as_deref())
            .await
        {
            items.push(d);
        }
    }
    Dests {
        needs_home_country: h.is_none(),
        home_currency: h.is_some().then(|| c.clone()).flatten(),
        items,
    }
}

#[tokio::test]
async fn two_users_share_one_research_round() {
    let e = env();
    login(&e, "ua", "ua@x.com").await;
    login(&e, "ub", "ub@x.com").await;
    let tokyo = json!({"stops": [{"name": "Tokyo", "cityId": "JP-1850147", "arrivalDate": "2026-04-01", "departureDate": "2026-04-05"}], "private": true});
    let ta = trip_with(&e, "ua", tokyo.clone()).await;
    let first = e.pool.starts.lock().unwrap().len();
    assert_eq!(
        first, 9,
        "one job per pooled key: 5 city + 3 country + 1 holiday year"
    );
    let tb = trip_with(&e, "ub", tokyo).await;
    // user B adds the same city months later: everything is cached, no new job
    let sb = e.app.list_stops("ub", &tb).await.unwrap().remove(0);
    let b = e.app.get_briefing("ub", &tb, &sb.id).await.unwrap();
    assert_eq!(e.pool.starts.lock().unwrap().len(), first);
    let s = b.sections.unwrap();
    for (name, sec) in [
        ("transit", &s.transit),
        ("weather", &s.weather),
        ("money", &s.money),
        ("holidays", &s.holidays),
        ("plugs", &s.plugs),
    ] {
        assert_eq!(sec.status, "complete", "{name}");
    }
    // a trip in a year with no holidays file starts only that year
    let sa = e.app.list_stops("ua", &ta).await.unwrap().remove(0);
    e.app
        .update_stop(
            "ua",
            &ta,
            &sa.id,
            &obj(json!({"version": sa.version, "arrivalDate": "2027-04-01", "departureDate": "2027-04-05"})),
        )
        .await
        .unwrap();
    let starts = e.pool.starts.lock().unwrap().clone();
    assert_eq!(starts.len(), first + 1);
    assert_eq!(
        starts.last().unwrap().object_key(),
        "research/country/JP/holidays-2027.json"
    );
}

#[tokio::test]
async fn briefing_needs_membership_and_a_city() {
    let e = env();
    login(&e, "ua", "ua@x.com").await;
    login(&e, "ux", "ux@x.com").await;
    let t = trip_with(
        &e,
        "ua",
        json!({"stops": [{"name": "Springfield", "country": "US"}]}),
    )
    .await;
    let st = e.app.list_stops("ua", &t).await.unwrap().remove(0);
    assert!(matches!(
        e.app.get_briefing("ux", &t, &st.id).await,
        Err(ApiError::NotFound)
    ));
    let b = e.app.get_briefing("ua", &t, &st.id).await.unwrap();
    assert!(b.needs_city && b.sections.is_none());
    assert_eq!(b.header.unwrap().country_name, "United States");
    assert!(e.pool.starts.lock().unwrap().is_empty());
}

// ---------------------------------------------------------------------------------------------
// share links: briefing sections, old `destinations` links; legs with from/to places

#[tokio::test]
async fn shared_briefing_shows_ticked_sections_only_and_starts_no_research() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let tid = trip_with(&e, "own", json!({"name": "T", "stops": [{"name": "Tokyo", "country": "JP", "cityId": "JP-1850147", "arrivalDate": "2026-04-01", "departureDate": "2026-04-05"}]})).await;
    let link = e
        .app
        .create_share_link(
            "own",
            &tid,
            &obj(json!({"sections": ["briefing_plugs", "briefing_dish"]})),
        )
        .await
        .unwrap();
    let starts = e.pool.starts.lock().unwrap().len();
    let b = e.app.shared_briefing(&link.token).await.unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(
        b[0].sections.keys().map(String::as_str).collect::<Vec<_>>(),
        ["dish", "plugs"]
    );
    assert_eq!(
        e.pool.starts.lock().unwrap().len(),
        starts,
        "a viewer never starts research"
    );
    // the page names the city, so the stop is exposed (name and dates only)
    let t = e.app.shared_trip(&link.token).await.unwrap();
    assert_eq!(t.stops.unwrap()[0].name, "Tokyo");
    // a link without briefing sections has no briefing
    let plain = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
        .await
        .unwrap();
    assert_eq!(
        e.app.shared_briefing(&plain.token).await.unwrap_err(),
        ApiError::NotFound
    );
}

#[tokio::test]
async fn old_destinations_links_keep_working_and_new_ones_cannot_use_it() {
    let e = env();
    let tid = shareable(&e).await;
    let link = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
        .await
        .unwrap();
    let mut row = e
        .store
        .get(&format!("TRIP#{tid}"), &format!("SHARE#{}", link.id))
        .await
        .unwrap()
        .unwrap();
    row.insert("sections".into(), json!(["summary", "destinations"]));
    e.store
        .put(row, adventure_sketch_domain::store::Cond::Exists)
        .await
        .unwrap();
    let t = e.app.shared_trip(&link.token).await.unwrap();
    assert_eq!(t.sections, vec![Section::Summary]);
    assert_eq!(
        e.app.list_share_links("own", &tid).await.unwrap()[0].sections,
        vec![Section::Summary]
    );
    assert!(e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["destinations"]})))
        .await
        .is_err());
}

#[tokio::test]
async fn legs_store_places_and_old_fields_map_both_ways() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let tid = trip_with(&e, "own", json!({"name": "T", "stops": [
        {"name": "Tokyo", "country": "JP", "cityId": "JP-1850147", "arrivalDate": "2026-04-01", "departureDate": "2026-04-05"},
        {"name": "Kyoto", "country": "JP", "arrivalDate": "2026-04-05", "departureDate": "2026-04-08"}]})).await;
    let stops = e.app.list_stops("own", &tid).await.unwrap();
    // a row saved before `from` / `to` existed: mapped on read, nothing lost
    let mut row = adventure_sketch_domain::store::Row::new();
    for (k, v) in [
        ("PK", json!(format!("TRIP#{tid}"))),
        ("SK", json!("LEG#old1")),
        ("id", json!("old1")),
        ("version", json!(1)),
        ("mode", json!("train")),
        ("fromName", json!("Tokyo")),
        ("toName", json!("Haneda")),
    ] {
        row.insert(k.into(), v);
    }
    e.store
        .put(row, adventure_sketch_domain::store::Cond::NotExists)
        .await
        .unwrap();
    let legs = e.app.list_legs("own", &tid).await.unwrap();
    assert_eq!(legs[0].from.as_ref().unwrap().city_id.as_deref(), None); // name only: matched by name
    assert_eq!(legs[0].from_stop_id.as_deref(), Some(stops[0].id.as_str()));
    assert_eq!(legs[0].to.as_ref().unwrap().name, "Haneda");
    assert!(legs[0].to_stop_id.is_none());
    // new clients: `from` and `to`; matched by cityId or by name, old fields follow
    let l = e.app.create_leg("own", &tid, &obj(json!({"from": {"name": "Home airport"}, "to": {"name": "Tokyo area", "cityId": "JP-1850147"}}))).await.unwrap();
    assert_eq!(
        (l.from_name.as_deref(), l.from_stop_id.clone()),
        (Some("Home airport"), None)
    );
    assert_eq!(l.to_stop_id.as_deref(), Some(stops[0].id.as_str()));
    // old clients: only the old fields
    let o = e
        .app
        .create_leg(
            "own",
            &tid,
            &obj(json!({"fromName": "Kyoto", "toName": "Somewhere"})),
        )
        .await
        .unwrap();
    assert_eq!(o.from.unwrap().name, "Kyoto");
    assert_eq!(o.from_stop_id.as_deref(), Some(stops[1].id.as_str()));
    // an update with `from` replaces the stale old fields of that end
    let u = e
        .app
        .update_leg(
            "own",
            &tid,
            &l.id,
            &obj(json!({"version": l.version, "from": {"name": "Kyoto"}})),
        )
        .await
        .unwrap();
    assert_eq!(
        (u.from_name.as_deref(), u.from_stop_id.as_deref()),
        (Some("Kyoto"), Some(stops[1].id.as_str()))
    );
    // bad input
    assert!(e
        .app
        .create_leg("own", &tid, &obj(json!({"from": {"name": ""}})))
        .await
        .is_err());
    assert!(e
        .app
        .create_leg(
            "own",
            &tid,
            &obj(json!({"to": {"name": "X", "cityId": "ZZ-1"}}))
        )
        .await
        .is_err());
}

// ---------------------------------------------------------------------------------------------
// cover colours

#[tokio::test]
async fn cover_colors_set_list_share_clear() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let tid = trip_with(&e, "own", json!({"coverColors": ["#0ea5e9", "#4f46e5"]})).await;
    let (list, _) = e.app.list_trips("own", None, None).await.unwrap();
    assert_eq!(
        list[0].cover_colors.as_deref(),
        Some(&["#0ea5e9".to_string(), "#4f46e5".to_string()][..])
    );

    for bad in [
        json!([]),
        json!(["red"]),
        json!(["#000000", "#111111", "#222222"]),
        json!("#000000"),
    ] {
        assert_eq!(
            e.app
                .update_trip("own", &tid, &obj(json!({"version": 1, "coverColors": bad})))
                .await
                .unwrap_err()
                .status(),
            400,
            "{bad}"
        );
    }
    let t = e
        .app
        .update_trip(
            "own",
            &tid,
            &obj(json!({"version": 1, "coverColors": ["#F97316"]})),
        )
        .await
        .unwrap();
    assert_eq!(t.cover_colors, Some(vec!["#F97316".to_string()]));
    let link = e
        .app
        .create_share_link("own", &tid, &obj(json!({"sections": ["lodging"]})))
        .await
        .unwrap();
    assert_eq!(
        e.app.shared_trip(&link.token).await.unwrap().cover_colors,
        Some(vec!["#F97316".to_string()])
    );

    let t = e
        .app
        .update_trip(
            "own",
            &tid,
            &obj(json!({"version": 2, "coverColors": null})),
        )
        .await
        .unwrap();
    assert!(t.cover_colors.is_none());
    let (list, _) = e.app.list_trips("own", None, None).await.unwrap();
    assert!(list[0].cover_colors.is_none());
}

#[tokio::test]
async fn leg_times_accept_a_bare_date_and_reject_other_shapes() {
    let e = env();
    login(&e, "own", "own@x.com").await;
    let tid = trip_with(&e, "own", json!({"name": "T"})).await;
    for ok in ["2026-04-01", "2026-04-01T09:30"] {
        let l = e
            .app
            .create_leg("own", &tid, &obj(json!({"departAt": ok})))
            .await
            .unwrap();
        assert_eq!(l.depart_at.as_deref(), Some(ok));
    }
    for bad in [
        "2026-04-01T09",
        "2026-13-01",
        "2026-04-01T09:30:00",
        "04/01/2026",
    ] {
        assert!(
            e.app
                .create_leg("own", &tid, &obj(json!({"departAt": bad})))
                .await
                .is_err(),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn items_nest_three_levels_and_take_booked() {
    let e = env();
    login(&e, "own", "own@secret.example").await;
    let t = trip_with(&e, "own", json!({"name": "Nest"})).await;
    let st = e
        .app
        .create_stop("own", &t, &obj(json!({"name": "Kyoto"})))
        .await
        .unwrap();
    let mk = |v: Value| obj(v);
    let a = e
        .app
        .create_item(
            "own",
            &t,
            &st.id,
            &mk(json!({"title": "a", "category": "food_drink", "status": "booked"})),
        )
        .await
        .unwrap();
    assert_eq!(a.status, ItemStatus::Booked);
    let b = e
        .app
        .create_item(
            "own",
            &t,
            &st.id,
            &mk(json!({"title": "b", "parentId": a.id})),
        )
        .await
        .unwrap();
    let c = e
        .app
        .create_item(
            "own",
            &t,
            &st.id,
            &mk(json!({"title": "c", "parentId": b.id})),
        )
        .await
        .unwrap();
    assert_eq!(c.parent_id.as_deref(), Some(b.id.as_str()));
    // an old client that never sends a status still gets idea
    assert_eq!(b.status, ItemStatus::Idea);
    // filter by the new status
    let booked = e
        .app
        .list_items("own", &t, &st.id, None, Some("booked"))
        .await
        .unwrap();
    assert_eq!(booked.len(), 1);
    // a parent cannot move under its own descendant
    let err = e
        .app
        .update_item(
            "own",
            &t,
            &st.id,
            &a.id,
            &mk(json!({"version": a.version, "parentId": c.id})),
        )
        .await
        .unwrap_err();
    assert_eq!(err.status(), 400);
    // a bad status is rejected
    assert_eq!(
        e.app
            .create_item(
                "own",
                &t,
                &st.id,
                &mk(json!({"title": "x", "status": "maybe"}))
            )
            .await
            .unwrap_err()
            .status(),
        400
    );
    // deleting the top item removes all levels
    e.app.delete_item("own", &t, &st.id, &a.id).await.unwrap();
    assert!(e
        .app
        .list_items("own", &t, &st.id, None, None)
        .await
        .unwrap()
        .is_empty());
}

// ---------------------------------------------------------------------------------------------
// image extraction

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];

/// Answers `value` at a cost of `cost` millionths; reserves `cost` too.
struct Fixed(Value, u64);
#[async_trait::async_trait]
impl ImageExtractor for Fixed {
    fn max_cost_micros(&self) -> u64 {
        self.1
    }
    async fn extract(
        &self,
        _: &adventure_sketch_domain::extract::FormSchema,
        _: &[u8],
        _: adventure_sketch_domain::extract::ImageType,
    ) -> Result<Extracted, ExtractFailed> {
        Ok(Extracted {
            value: self.0.clone(),
            seen: strings(&self.0),
            cost_micros: self.1,
        })
    }
}

/// Every string in a JSON value, one per line: OCR text in which all of the model's values are printed.
fn strings(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(strings).collect::<Vec<_>>().join("\n"),
        Value::Object(o) => o.values().map(strings).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Answers `value` for an image whose printed text is `.1`.
struct Seeing(Value, &'static str);
#[async_trait::async_trait]
impl ImageExtractor for Seeing {
    async fn extract(
        &self,
        _: &adventure_sketch_domain::extract::FormSchema,
        _: &[u8],
        _: adventure_sketch_domain::extract::ImageType,
    ) -> Result<Extracted, ExtractFailed> {
        Ok(Extracted {
            value: self.0.clone(),
            seen: self.1.into(),
            cost_micros: 0,
        })
    }
}

/// Fails with this billed cost (None: unknown) after reserving `.1`.
struct Failing(Option<u64>, u64);
#[async_trait::async_trait]
impl ImageExtractor for Failing {
    fn max_cost_micros(&self) -> u64 {
        self.1
    }
    async fn extract(
        &self,
        _: &adventure_sketch_domain::extract::FormSchema,
        _: &[u8],
        _: adventure_sketch_domain::extract::ImageType,
    ) -> Result<Extracted, ExtractFailed> {
        Err(ExtractFailed {
            code: "secret upstream detail".into(),
            cost_micros: self.0,
        })
    }
}

async fn day_value(e: &Env, pk: &str, field: &str) -> i64 {
    e.store
        .get(pk, "2026-03-10")
        .await
        .unwrap()
        .and_then(|r| r.get(field).and_then(Value::as_i64))
        .unwrap_or(0)
}

#[tokio::test]
async fn extract_rejects_bad_input() {
    let e = env();
    let a = &e.app;
    let png = Some("image/png");
    let st = |r: ApiResult<std::collections::BTreeMap<String, String>>| r.unwrap_err().status();
    assert_eq!(st(a.extract_form("u", "nope", PNG, png, None).await), 404);
    assert_eq!(
        st(a.extract_form("u", "lodging", PNG, None, None).await),
        400
    );
    assert_eq!(
        st(
            a.extract_form("u", "lodging", PNG, Some("application/octet-stream"), None)
                .await
        ),
        400
    );
    assert_eq!(
        st(a.extract_form("u", "lodging", b"", png, None).await),
        400
    );
    // JPEG bytes declared as PNG
    assert_eq!(
        st(
            a.extract_form("u", "lodging", &[0xFF, 0xD8, 0xFF, 0xE0], png, None)
                .await
        ),
        400
    );
    let mut big = PNG.to_vec();
    big.resize(3_500_001, 0);
    assert_eq!(
        st(a.extract_form("u", "lodging", &big, png, None).await),
        413
    );
    // a rejected request does not use the daily allowance
    assert!(e
        .store
        .get("EXTRACT#u", "2026-03-10")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn extract_returns_stub_fields_for_each_image_type() {
    let e = env();
    for (ct, bytes) in [
        ("image/png", PNG),
        ("IMAGE/JPEG; charset=x", &[0xFF, 0xD8, 0xFF, 0xE0][..]),
    ] {
        let r = e
            .app
            .extract_form("u", "lodging", bytes, Some(ct), None)
            .await
            .unwrap();
        assert_eq!(r["name"], "Hotel Sakura");
        assert_eq!(r["checkInTime"], "15:00");
    }
    // OCR cannot read WebP, so it is refused before anything is counted
    let webp = b"RIFF\x00\x00\x00\x00WEBPVP8 ";
    let r = e
        .app
        .extract_form("u", "lodging", webp, Some("image/webp"), None)
        .await;
    assert_eq!(r.unwrap_err().status(), 400);
}

#[tokio::test]
async fn extract_keeps_only_values_printed_in_the_image() {
    let mut e = env();
    e.app.extractor = Arc::new(Seeing(
        json!({
            "name": "Hilton Taipei Sinban",
            "url": "https://www.hilton.com/tw/en/hotels/xyz/",
            "checkInDate": "--03-01 Mon",
            "checkOutDate": "--03-06 Sat",
            "confirmation": "3100000006",
            "notes": "Breakfast included",
        }),
        "Confirmation number: 3100000006\nHilton Taipei Sinban\n1 MAR MON - 6 MAR SAT\nVisit website",
    ));
    let r = e
        .app
        .extract_form("u", "lodging", PNG, Some("image/png"), Some("2027-02-27"))
        .await
        .unwrap();
    // the invented link and the invented note are gone; what is printed stays
    let keys: Vec<_> = r.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        ["checkInDate", "checkOutDate", "confirmation", "name"]
    );
    assert_eq!(r["checkInDate"], "2027-03-01");
}

#[tokio::test]
async fn extract_sanitizes_hostile_model_output() {
    let mut e = env();
    e.app.extractor = Arc::new(Fixed(
        json!({
            "name": "  Hotel\u{0007} X  ",
            "stopId": "abc",
            "address": 42,
            "checkInDate": "2026-13-40",
            "checkOutDate": ["2026-04-02"],
            "checkInTime": "25:00",
            "url": "javascript:alert(1)",
            "notes": "x".repeat(6000),
            "confirmation": "AB 12",
        }),
        0,
    ));
    let r = e
        .app
        .extract_form("u", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap();
    assert_eq!(
        json!(r),
        json!({"name": "Hotel  X", "confirmation": "AB 12"})
    );
}

#[tokio::test]
async fn extract_failure_is_503_without_detail() {
    let mut e = env();
    e.app.extractor = Arc::new(Failing(Some(0), 6000));
    let err = e
        .app
        .extract_form("u", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap_err();
    assert_eq!(err.status(), 503);
    assert!(!err.public_message().contains("secret"));
    // a call Bedrock refused costs nothing: the slot and the reservation are given back
    assert_eq!(day_value(&e, "EXTRACT#u", "count").await, 0);
    assert_eq!(day_value(&e, "EXTRACTSPEND", "micros").await, 0);
}

#[tokio::test]
async fn a_billed_failure_keeps_the_slot_and_counts_its_cost() {
    let mut e = env();
    e.app.extractor = Arc::new(Failing(Some(1500), 6000));
    let err = e
        .app
        .extract_form("u", "lodging", PNG, Some("image/png"), None)
        .await;
    assert_eq!(err.unwrap_err().status(), 503);
    assert_eq!(day_value(&e, "EXTRACT#u", "count").await, 1);
    assert_eq!(day_value(&e, "EXTRACTSPEND", "micros").await, 1500);
}

#[tokio::test]
async fn an_unknown_cost_keeps_the_reservation_and_refunds_are_capped() {
    let mut e = env();
    e.app.extractor = Arc::new(Failing(None, 6000));
    for _ in 0..7 {
        let r = e
            .app
            .extract_form("u", "lodging", PNG, Some("image/png"), None)
            .await;
        assert_eq!(r.unwrap_err().status(), 503);
    }
    // the first 5 failures were given back, the last 2 were not
    assert_eq!(day_value(&e, "EXTRACT#u", "count").await, 2);
    assert_eq!(day_value(&e, "EXTRACT#u", "refunds").await, 5);
    // nobody knows what they cost, so each keeps its full reservation
    assert_eq!(day_value(&e, "EXTRACTSPEND", "micros").await, 7 * 6000);
}

#[tokio::test]
async fn the_reservation_is_corrected_to_the_real_cost() {
    struct Cheap;
    #[async_trait::async_trait]
    impl ImageExtractor for Cheap {
        fn max_cost_micros(&self) -> u64 {
            6000
        }
        async fn extract(
            &self,
            _: &adventure_sketch_domain::extract::FormSchema,
            _: &[u8],
            _: adventure_sketch_domain::extract::ImageType,
        ) -> Result<Extracted, ExtractFailed> {
            Ok(Extracted {
                value: json!({"name": "Hotel"}),
                seen: "Hotel".into(),
                cost_micros: 1000,
            })
        }
    }
    let mut e = env();
    e.app.extractor = Arc::new(Cheap);
    e.app
        .extract_form("u", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap();
    assert_eq!(day_value(&e, "EXTRACTSPEND", "micros").await, 1000);
}

#[tokio::test]
async fn extract_is_capped_per_user_per_day() {
    let e = env();
    for _ in 0..30 {
        e.app
            .extract_form("u", "lodging", PNG, Some("image/png"), None)
            .await
            .unwrap();
    }
    let err = e
        .app
        .extract_form("u", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap_err();
    assert_eq!(err, ApiError::RateLimited);
    // another user and the next day are not affected
    e.app
        .extract_form("v", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap();
    e.clock.set("2026-03-11T00:00:01Z");
    e.app
        .extract_form("u", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap();
    // the counter row expires by TTL and holds no image data
    let row = e
        .store
        .get("EXTRACT#u", "2026-03-10")
        .await
        .unwrap()
        .unwrap();
    assert!(row.contains_key("ttl"));
    assert_eq!(row["count"], 30);
}

#[tokio::test]
async fn extract_stops_at_the_daily_spend_cap() {
    let mut e = env();
    // each call reserves and costs $4: two fit under $10, the third would pass it and is refused before the call
    e.app.extractor = Arc::new(Fixed(json!({"name": "Hotel"}), 4_000_000));
    for _ in 0..2 {
        e.app
            .extract_form("u", "lodging", PNG, Some("image/png"), None)
            .await
            .unwrap();
    }
    let err = e
        .app
        .extract_form("v", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap_err();
    assert_eq!(err.status(), 503);
    // the refused request did not use v's daily allowance, and the spend row holds numbers only
    assert_eq!(day_value(&e, "EXTRACT#v", "count").await, 0);
    let row = e
        .store
        .get("EXTRACTSPEND", "2026-03-10")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row["micros"], 8_000_000);
    assert!(row.contains_key("ttl"));
    // the next UTC day starts again
    e.clock.set("2026-03-11T00:00:01Z");
    e.app
        .extract_form("v", "lodging", PNG, Some("image/png"), None)
        .await
        .unwrap();
}

#[tokio::test]
async fn extract_places_dates_without_a_year_near_the_hint() {
    let mut e = env();
    e.app.extractor = Arc::new(Fixed(
        json!({"checkInDate": "--03-01", "checkOutDate": "--03-06"}),
        0,
    ));
    let r = |near| {
        let a = &e.app;
        async move {
            a.extract_form("u", "lodging", PNG, Some("image/png"), near)
                .await
        }
    };
    // today is 2026-03-10 in this env: 1 March is closest in 2026
    assert_eq!(r(None).await.unwrap()["checkInDate"], "2026-03-01");
    // a trip starting in February 2027 puts it in 2027
    let m = r(Some("2027-02-27")).await.unwrap();
    assert_eq!(
        (m["checkInDate"].as_str(), m["checkOutDate"].as_str()),
        ("2027-03-01", "2027-03-06")
    );
    assert_eq!(r(Some("March")).await.unwrap_err().status(), 400);
}

const JPEG: &str = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQEAAAAAAAD/2Q==";

#[tokio::test]
async fn picture_is_the_upload_else_the_google_photo() {
    let e = env();
    let mut i = id("pic", "pic@x.com", true);
    i.picture = Some("https://lh3.example.com/a.jpg".into());
    let me = e.app.get_me(&i).await.unwrap();
    assert_eq!(me.picture_url.as_deref(), i.picture.as_deref());
    assert_eq!(me.picture_custom, Some(false));
    assert!(me.google_picture.is_none() && me.picture_data.is_none());

    let up = e.app.set_picture(&i, JPEG).await.unwrap();
    assert_eq!(up.picture_url.as_deref(), Some(JPEG));
    assert_eq!(up.picture_custom, Some(true));
    // a profile edit keeps the upload, and a changed Google photo does not replace it
    let mut obj = Map::new();
    obj.insert("displayName".into(), json!("Pic"));
    let kept = e.app.update_me(&i, &obj).await.unwrap();
    assert_eq!(kept.picture_url.as_deref(), Some(JPEG));
    i.picture = Some("https://lh3.example.com/b.jpg".into());
    assert_eq!(
        e.app.get_me(&i).await.unwrap().picture_url.as_deref(),
        Some(JPEG)
    );

    let cleared = e.app.clear_picture(&i).await.unwrap();
    assert_eq!(cleared.picture_custom, Some(false));
    assert_eq!(
        cleared.picture_url.as_deref(),
        Some("https://lh3.example.com/b.jpg")
    );

    // a non-https claim is ignored
    let mut j = id("pic2", "pic2@x.com", true);
    j.picture = Some("http://insecure.example.com/a.jpg".into());
    assert!(e.app.get_me(&j).await.unwrap().picture_url.is_none());
}

#[tokio::test]
async fn picture_upload_is_checked() {
    let e = env();
    let i = login(&e, "pic3", "pic3@x.com").await;
    for bad in [
        "",
        "data:image/png;base64,/9j/4AAQ",
        "data:image/jpeg;base64,!!!!",
        "data:image/jpeg;base64,aGVsbG8=",
        &format!("data:image/jpeg;base64,{}", "A".repeat(140_004)),
    ] {
        assert!(e.app.set_picture(&i, bad).await.is_err(), "{bad:.40}");
    }
}
