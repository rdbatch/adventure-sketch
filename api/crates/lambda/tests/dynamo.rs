//! DynamoStore against a real DynamoDB Local. Opt-in: every test returns early unless `DYNAMODB_ENDPOINT`
//! is set (e.g. `http://localhost:8000`). Each test uses its own table.
use adventure_sketch_domain::store::{s, sk, Cond, Op, Row, Store, StoreError};
use adventure_sketch_domain::Identity;
use adventure_sketch_lambda::dynamo::TempTableStore;
use adventure_sketch_lambda::wiring::build_app;
use serde_json::{json, Map, Value};
use std::sync::Arc;

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn row(v: Value) -> Row {
    obj(v)
}

fn setup() -> Option<Arc<TempTableStore>> {
    TempTableStore::from_env().map(Arc::new)
}

fn ident(sub: &str, email: &str) -> Identity {
    Identity {
        sub: sub.into(),
        email: Some(email.into()),
        email_verified: true,
        name: Some(sub.into()),
        picture: None,
        operator: false,
    }
}

#[tokio::test]
async fn table_has_the_designed_indexes_and_projections() {
    let Some(t) = setup() else { return };
    let d = t
        .store()
        .await
        .client()
        .describe_table()
        .table_name(t.table_name())
        .send()
        .await
        .unwrap();
    let table = d.table().unwrap();
    let keys: Vec<_> = table
        .key_schema()
        .iter()
        .map(|k| k.attribute_name().to_string())
        .collect();
    assert_eq!(keys, ["PK", "SK"]);
    let want = [
        (
            "GSI1B",
            vec![
                "cities",
                "coverColors",
                "endDate",
                "private",
                "role",
                "startDate",
                "tripId",
                "tripName",
            ],
        ),
        (
            "GSI2",
            vec![
                "email",
                "expiresAt",
                "role",
                "status",
                "tokenHash",
                "tripId",
                "usedAt",
                "userId",
            ],
        ),
    ];
    for (name, attrs) in want {
        let g = table
            .global_secondary_indexes()
            .iter()
            .find(|g| g.index_name() == Some(name))
            .unwrap_or_else(|| panic!("{name} missing"));
        let p = g.projection().unwrap();
        assert_eq!(p.projection_type().unwrap().as_str(), "INCLUDE");
        let mut got: Vec<_> = p.non_key_attributes().to_vec();
        got.sort();
        assert_eq!(got, attrs, "{name}");
    }
}

#[tokio::test]
async fn put_conditions_and_versions() {
    let Some(t) = setup() else { return };
    let r = |v: u64| row(json!({"PK":"TRIP#1","SK":"META","version":v,"name":"a"}));
    t.put(r(1), Cond::NotExists).await.unwrap();
    assert_eq!(
        t.put(r(1), Cond::NotExists).await,
        Err(StoreError::ConditionFailed)
    );
    t.put(r(2), Cond::Version(1)).await.unwrap();
    assert_eq!(
        t.put(r(3), Cond::Version(1)).await,
        Err(StoreError::ConditionFailed)
    );
    t.put(r(3), Cond::Exists).await.unwrap();
    assert_eq!(
        t.put(row(json!({"PK":"TRIP#9","SK":"META"})), Cond::Exists)
            .await,
        Err(StoreError::ConditionFailed)
    );
    assert_eq!(
        t.get("TRIP#1", "META").await.unwrap().unwrap()["version"],
        3
    );
    assert!(t.get("TRIP#1", "NOPE").await.unwrap().is_none());
    t.delete("TRIP#1", "META").await.unwrap();
    t.delete("TRIP#1", "META").await.unwrap(); // deleting a missing row is fine
    assert!(t.get("TRIP#1", "META").await.unwrap().is_none());
}

#[tokio::test]
async fn transact_is_all_or_nothing() {
    let Some(t) = setup() else { return };
    t.put(row(json!({"PK":"A","SK":"1","version":1})), Cond::None)
        .await
        .unwrap();
    let failing = vec![
        Op::Put(row(json!({"PK":"A","SK":"2"})), Cond::NotExists),
        Op::Put(
            row(json!({"PK":"A","SK":"1","version":2})),
            Cond::Version(7),
        ),
    ];
    assert_eq!(t.transact(failing).await, Err(StoreError::ConditionFailed));
    assert!(t.get("A", "2").await.unwrap().is_none(), "nothing written");
    t.transact(vec![
        Op::Put(row(json!({"PK":"A","SK":"2"})), Cond::NotExists),
        Op::Delete("A".into(), "1".into()),
    ])
    .await
    .unwrap();
    assert!(t.get("A", "1").await.unwrap().is_none());
    assert!(t.get("A", "2").await.unwrap().is_some());
}

#[tokio::test]
async fn whole_trip_query_pages_past_1mb_and_filters_by_prefix() {
    let Some(t) = setup() else { return };
    let big = "x".repeat(20_000);
    for i in 0..120 {
        t.put(
            row(json!({"PK":"TRIP#big","SK":format!("ITEM#{i:04}"),"blob":big})),
            Cond::None,
        )
        .await
        .unwrap();
    }
    t.put(row(json!({"PK":"TRIP#big","SK":"META"})), Cond::None)
        .await
        .unwrap();
    t.put(row(json!({"PK":"TRIP#other","SK":"META"})), Cond::None)
        .await
        .unwrap();
    // 120 x 20 KB = 2.4 MB: DynamoDB must return a LastEvaluatedKey at least once
    let all = t.query("TRIP#big", None).await.unwrap();
    assert_eq!(all.len(), 121);
    let sks: Vec<_> = all.iter().map(|r| sk(r).to_string()).collect();
    let mut sorted = sks.clone();
    sorted.sort();
    assert_eq!(sks, sorted);
    assert_eq!(t.query("TRIP#big", Some("ITEM#")).await.unwrap().len(), 120);
    assert_eq!(t.query("TRIP#big", Some("META")).await.unwrap().len(), 1);
}

#[tokio::test]
async fn gsi1_pages_in_order_and_projects_the_listing_fields() {
    let Some(t) = setup() else { return };
    for i in 0..5 {
        t.put(
            row(json!({
                "PK": format!("TRIP#{i}"), "SK": "MEMBER#u1", "GSI1PK": "USER#u1",
                "GSI1SK": format!("2026-0{}-01#{i}", i + 1), "tripId": format!("{i}"), "role": "owner",
                "tripName": format!("T{i}"), "startDate": "2026-01-01", "endDate": "2026-01-09",
                "cities": ["Rome"], "private": false, "secretNotProjected": "nope"
            })),
            Cond::None,
        )
        .await
        .unwrap();
    }
    let mut seen = vec![];
    let mut cursor = None;
    let mut pages = 0;
    loop {
        let p = t.query_gsi1("USER#u1", true, 2, cursor).await.unwrap();
        pages += 1;
        for r in &p.rows {
            assert_eq!(r["cities"], json!(["Rome"]));
            assert!(
                r.get("secretNotProjected").is_none(),
                "projection must be INCLUDE, not ALL"
            );
            seen.push(s(r, "tripId").unwrap().to_string());
        }
        match p.next {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(seen, ["4", "3", "2", "1", "0"]);
    assert!(pages >= 3);
    let asc = t.query_gsi1("USER#u1", false, 10, None).await.unwrap();
    assert_eq!(s(&asc.rows[0], "tripId"), Some("0"));
    assert!(t
        .query_gsi1("USER#u1", true, 2, Some("garbage!".into()))
        .await
        .is_err());
}

#[tokio::test]
async fn delete_many_handles_more_than_one_batch() {
    let Some(t) = setup() else { return };
    let mut keys = vec![];
    for i in 0..60 {
        t.put(
            row(json!({"PK":"TRIP#d","SK":format!("X#{i:03}")})),
            Cond::None,
        )
        .await
        .unwrap();
        keys.push(("TRIP#d".to_string(), format!("X#{i:03}")));
    }
    t.delete_many(keys).await.unwrap();
    assert!(t.query("TRIP#d", None).await.unwrap().is_empty());
}

#[tokio::test]
async fn app_flows_on_dynamodb() {
    let Some(t) = setup() else { return };
    let app = build_app(t.clone());
    let own = ident("own", "own@x.com");
    let pal = ident("pal", "pal@x.com");
    app.get_me(&own).await.unwrap();
    app.get_me(&pal).await.unwrap();
    app.add_companion("own", &obj(json!({"email": "pal@x.com"})))
        .await
        .unwrap();
    // an unregistered companion becomes a pending row, resolved at first login
    app.add_companion("own", &obj(json!({"email": "late@x.com"})))
        .await
        .unwrap();

    // trip create with companions: META + owner Member + companion rows in one TransactWrite
    let trip = app
        .create_trip(
            "own",
            &obj(json!({"name":"Italy","startDate":"2026-05-01","endDate":"2026-05-09"})),
        )
        .await
        .unwrap();
    let tid = trip.id.clone();
    let members = app.list_members("own", &tid).await.unwrap();
    assert!(members.iter().any(|m| m.id == "own"));
    assert!(members.iter().any(|m| m.id == "pal"));
    assert!(
        members.iter().any(|m| m.status == "pending"),
        "unregistered companion is pending"
    );

    // list via GSI1 for both members
    for u in ["own", "pal"] {
        let (list, _) = app.list_trips(u, None, None).await.unwrap();
        assert_eq!(list.len(), 1, "{u}");
        assert_eq!(list[0].name, "Italy");
    }

    // first login of the pending companion turns the pending row into a real member
    let late = ident("late", "late@x.com");
    // GSI2 is eventually consistent; get_me repeats the resolve like production does
    let mut ok = false;
    for _ in 0..20 {
        app.get_me(&late).await.unwrap();
        if app.list_trips("late", None, None).await.unwrap().0.len() == 1 {
            ok = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(ok, "pending membership resolved");
    assert!(t
        .query(&format!("TRIP#{tid}"), Some("PENDING#"))
        .await
        .unwrap()
        .is_empty());

    // share link token lookup via GSI2
    let link = app
        .create_share_link("own", &tid, &obj(json!({"sections": ["summary"]})))
        .await
        .unwrap();
    assert!(
        app.shared_trip(&link.token).await.is_ok(),
        "share token resolves"
    );
    assert!(app.shared_trip("not-a-token").await.is_err());

    // a stale version is rejected
    let upd = app
        .update_trip(
            "own",
            &tid,
            &obj(json!({"name":"Italy 2","version": trip.version})),
        )
        .await
        .unwrap();
    let stale = app
        .update_trip(
            "own",
            &tid,
            &obj(json!({"name":"Italy 3","version": trip.version})),
        )
        .await;
    assert!(
        stale.is_err(),
        "stale version must conflict (new version {})",
        upd.version
    );
    // the denormalized Member rows follow the rename
    assert_eq!(
        app.list_trips("pal", None, None).await.unwrap().0[0].name,
        "Italy 2"
    );

    // delete trip removes every row of the trip and the listing entries
    app.delete_trip("own", &tid).await.unwrap();
    assert!(t
        .query(&format!("TRIP#{tid}"), None)
        .await
        .unwrap()
        .is_empty());
    assert!(app
        .list_trips("own", None, None)
        .await
        .unwrap()
        .0
        .is_empty());
    assert!(app
        .list_trips("pal", None, None)
        .await
        .unwrap()
        .0
        .is_empty());
    assert!(app.shared_trip(&link.token).await.is_err());
}

#[tokio::test]
async fn fx_latest_item_round_trip() {
    let Some(t) = setup() else { return };
    use adventure_sketch_fx::{ddb::DynamoFxStore, FxStore, Snapshot};
    let st = DynamoFxStore::new(t.store().await.client().clone(), t.table_name());
    assert!(st.get_latest().await.unwrap().is_none());
    assert!(st.try_lock(100, 200).await.unwrap());
    assert!(!st.try_lock(150, 250).await.unwrap(), "lock held");
    assert!(
        st.get_latest().await.unwrap().is_none(),
        "lock alone is not a snapshot"
    );
    let snap = |d: &str| Snapshot {
        base: "USD".into(),
        as_of: d.into(),
        rates: [("EUR".to_string(), 0.9), ("JPY".to_string(), 150.5)].into(),
        fetched_at: 123,
    };
    assert!(st.put_latest(&snap("2026-03-02")).await.unwrap());
    assert!(
        !st.put_latest(&snap("2026-03-01")).await.unwrap(),
        "older snapshot rejected"
    );
    let got = st.get_latest().await.unwrap().unwrap();
    assert_eq!(got.as_of, "2026-03-02");
    assert_eq!(got.rates["JPY"], 150.5);
    // the app reads it through the Store port
    let r = t.get("FX", "LATEST").await.unwrap().unwrap();
    assert_eq!(r["base"], "USD");
}

#[tokio::test]
async fn research_job_is_owned_by_its_job_id() {
    let Some(t) = setup() else { return };
    use adventure_sketch_research::store::{DynamoPaymentStore, PaymentStore, Start};
    use adventure_sketch_research::{Acceptance, CardAcceptance, PaymentData, Status};
    let st = DynamoPaymentStore::new(t.store().await.client().clone(), t.table_name());
    let data = PaymentData {
        cash_usage: None,
        card_acceptance: CardAcceptance {
            visa: Acceptance::Common,
            mastercard: Acceptance::Common,
            amex: Acceptance::Unknown,
            notes: None,
        },
        tips: None,
        sources: vec![],
    };
    assert!(st.try_lock("AU", 100, 1000, false, "job1").await.unwrap());
    assert!(!st.try_lock("AU", 101, 1001, false, "job2").await.unwrap());
    assert_eq!(
        st.start_job("AU", "job2", 102, 1002).await.unwrap(),
        Start::Skip
    );
    assert_eq!(
        st.start_job("AU", "job1", 102, 1002).await.unwrap(),
        Start::First
    );
    assert_eq!(
        st.start_job("AU", "job1", 103, 1003).await.unwrap(),
        Start::Skip,
        "duplicate delivery while running"
    );
    assert_eq!(st.get("AU").await.unwrap().unwrap().status, Status::Running);
    assert_eq!(
        st.start_job("AU", "job1", 1003, 2000).await.unwrap(),
        Start::Resumed,
        "crashed run, lock expired"
    );
    // a forced refresh replaces the owner; the old job can no longer write
    assert!(st.try_lock("AU", 2001, 3000, true, "job3").await.unwrap());
    assert!(!st.put_ready("AU", &data, 2002, "job1").await.unwrap());
    assert!(!st.put_failed("AU", 2002, "job1").await.unwrap());
    assert!(st.put_ready("AU", &data, 2002, "job3").await.unwrap());
    let r = st.get("AU").await.unwrap().unwrap();
    assert_eq!((r.status, r.job_id), (Status::Ready, None));
    assert!(
        !st.put_ready("AU", &data, 2003, "job3").await.unwrap(),
        "owner is gone once ready"
    );
}

#[tokio::test]
async fn at_before_condition_is_atomic() {
    let Some(t) = setup() else { return };
    let marker = |at: i64| row(json!({"PK": "RESEARCHREFRESH#AU", "SK": "LAST", "at": at}));
    t.put(marker(1000), Cond::AtBefore(500)).await.unwrap();
    assert!(matches!(
        t.put(marker(1100), Cond::AtBefore(500)).await,
        Err(StoreError::ConditionFailed)
    ));
    t.put(marker(1200), Cond::AtBefore(1001)).await.unwrap();
}

/// Briefing status rows on DynamoDB Local: one lock per job, expiry, jobId-conditional finish, search budget.
#[tokio::test]
async fn briefing_status_rows_lock_and_finish() {
    use adventure_sketch_research::briefing::{DynamoStatus, Finish, StatusStore};
    let Some(t) = setup() else { return };
    let client = t.store().await.client().clone();
    let s = DynamoStatus::new(client, t.table_name());
    let scope = "JP-1850147";
    assert!(s.try_lock(scope, "transit", "j1", 100, 200).await.unwrap());
    assert!(
        !s.try_lock(scope, "transit", "j2", 150, 250).await.unwrap(),
        "locked"
    );
    assert!(s.owns(scope, "transit", "j1").await.unwrap());
    // a stale job cannot finish
    assert!(!s
        .finish(
            scope,
            &["transit".into()],
            "j2",
            Finish::Failed { reason: "x", at: 1 }
        )
        .await
        .unwrap());
    assert!(s
        .finish(
            scope,
            &["transit".into(), "airport".into()],
            "j1",
            Finish::Ready { researched_at: 160 }
        )
        .await
        .unwrap());
    let rows = s.rows(scope).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .all(|r| r.status == "ready" && r.researched_at == Some(160) && r.lock_until.is_none()));
    // not running any more: a new job may lock at once
    assert!(s.try_lock(scope, "transit", "j3", 170, 270).await.unwrap());
    // expired lock (crashed job) can be taken
    assert!(s.try_lock(scope, "transit", "j4", 300, 400).await.unwrap());
    assert_eq!(
        s.rows(scope)
            .await
            .unwrap()
            .iter()
            .find(|r| r.sk == "transit")
            .unwrap()
            .attempts,
        3
    );
    s.invalidate(scope, "airport").await.unwrap();
    assert!(
        s.rows(scope)
            .await
            .unwrap()
            .iter()
            .find(|r| r.sk == "airport")
            .unwrap()
            .invalid
    );
    s.add_searches("2027-01-01", 3, 0).await.unwrap();
    s.add_searches("2027-01-01", 2, 0).await.unwrap();
    assert_eq!(s.searches_today("2027-01-01").await.unwrap(), 5);
    assert_eq!(s.searches_today("2027-01-02").await.unwrap(), 0);
}

/// Failures in a row count up on DynamoDB Local and reset on success (drives the retry back-off).
#[tokio::test]
async fn briefing_failures_in_a_row_reset_on_success() {
    use adventure_sketch_research::briefing::{DynamoStatus, Finish, StatusStore};
    let Some(t) = setup() else { return };
    let s = DynamoStatus::new(t.store().await.client().clone(), t.table_name());
    let fail = |j: &'static str| {
        (
            j,
            Finish::Failed {
                reason: "sources_not_seen",
                at: 1,
            },
        )
    };
    for (i, j) in ["a", "b"].iter().enumerate() {
        assert!(s
            .try_lock("TW", "customs", j, 100 * (i as i64 + 1), 50)
            .await
            .unwrap());
        let (j, f) = fail(j);
        assert!(s
            .finish("TW", &["customs".into(), "laws".into()], j, f)
            .await
            .unwrap());
    }
    let rows = s.rows("TW").await.unwrap();
    assert!(
        rows.iter().all(|r| r.failures == 2 && r.status == "failed"),
        "{rows:?}"
    );
    assert!(s.try_lock("TW", "customs", "c", 500, 600).await.unwrap());
    assert!(s
        .finish(
            "TW",
            &["customs".into(), "laws".into()],
            "c",
            Finish::Ready { researched_at: 9 }
        )
        .await
        .unwrap());
    assert!(s.rows("TW").await.unwrap().iter().all(|r| r.failures == 0));
}

/// `failingSince` keeps the first failure of a streak, is cleared on success, and `failed_rows` scans
/// only failed research rows (drives the background retry and its failure-age alarm).
#[tokio::test]
async fn briefing_failing_since_and_failed_rows_scan() {
    use adventure_sketch_research::briefing::{DynamoStatus, Finish, StatusStore};
    let Some(t) = setup() else { return };
    let s = DynamoStatus::new(t.store().await.client().clone(), t.table_name());
    let sks = ["customs@US".to_string(), "laws@US".to_string()];
    for (id, at) in [("a", 100), ("b", 900)] {
        assert!(s.try_lock("TW", &sks[0], id, at, at + 50).await.unwrap());
        s.finish(
            "TW",
            &sks,
            id,
            Finish::Failed {
                reason: "model",
                at,
            },
        )
        .await
        .unwrap();
    }
    // a ready row and a failed row of another scope
    assert!(s.try_lock("JP", "money@US", "c", 1, 50).await.unwrap());
    s.finish(
        "JP",
        &["money@US".into()],
        "c",
        Finish::Ready { researched_at: 2 },
    )
    .await
    .unwrap();
    let failed = s.failed_rows().await.unwrap();
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(failed.iter().all(|(scope, r)| scope == "TW"
        && r.failing_since == Some(100)
        && r.failed_at == Some(900)
        && r.failures == 2));
    assert!(s.try_lock("TW", &sks[0], "d", 1000, 1050).await.unwrap());
    s.finish("TW", &sks, "d", Finish::Ready { researched_at: 3 })
        .await
        .unwrap();
    assert!(s.failed_rows().await.unwrap().is_empty());
    assert!(s
        .rows("TW")
        .await
        .unwrap()
        .iter()
        .all(|r| r.failing_since.is_none()));
}

#[tokio::test]
async fn add_is_atomic_and_capped() {
    let Some(t) = setup() else { return };
    let add = |d, max| {
        let t = t.clone();
        async move { t.add("CNT#x", "2026-01-01", "n", d, max, 99).await }
    };
    assert_eq!(add(3, Some(5)).await, Ok(3));
    assert_eq!(add(2, Some(5)).await, Ok(5));
    assert_eq!(add(1, Some(5)).await, Err(StoreError::ConditionFailed));
    assert_eq!(add(-2, None).await, Ok(3));
    let r = t.get("CNT#x", "2026-01-01").await.unwrap().unwrap();
    assert_eq!((r["n"].as_i64(), r["ttl"].as_i64()), (Some(3), Some(99)));
    // many writers at once: every add lands
    let all: Vec<_> = (0..20).map(|_| tokio::spawn(add(1, None))).collect();
    for h in all {
        h.await.unwrap().unwrap();
    }
    assert_eq!(
        t.get("CNT#x", "2026-01-01").await.unwrap().unwrap()["n"],
        23
    );
}
