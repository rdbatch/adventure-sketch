//! Drives the real router (with the dev auth layer, in-memory store) through every operation of
//! docs/openapi.yaml and validates each response against the contract: documented status, JSON body
//! matches the response schema, and every operation of the spec was exercised.
use adventure_sketch_domain::store::{MemStore, Store};
use adventure_sketch_lambda::wiring::build_app;
use adventure_sketch_local::dev_router;
use axum::{body::Body, http::Request, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

struct Contract {
    spec: Value,
    router: Router,
    seen: Mutex<BTreeSet<String>>,
}

impl Contract {
    fn new() -> Self {
        std::env::set_var("RESEARCH_MODE", "stub");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/openapi.yaml");
        let spec: Value = serde_yaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let store: Arc<dyn Store> =
            match adventure_sketch_lambda::dynamo::TempTableStore::from_env() {
                Some(t) => Arc::new(t),
                None => Arc::new(MemStore::new()),
            };
        let app = Arc::new(build_app(store));
        Contract {
            spec,
            router: dev_router(app),
            seen: Mutex::new(BTreeSet::new()),
        }
    }

    fn resolve<'a>(&'a self, v: &'a Value) -> &'a Value {
        match v.get("$ref").and_then(Value::as_str) {
            Some(r) => self
                .spec
                .pointer(r.trim_start_matches('#'))
                .unwrap_or_else(|| panic!("dangling {r}")),
            None => v,
        }
    }

    fn validate(&self, schema: &Value, instance: &Value, what: &str) {
        let root = json!({"components": self.spec["components"], "allOf": [schema]});
        let v = jsonschema::validator_for(&root).unwrap();
        let errs: Vec<String> = v
            .iter_errors(instance)
            .map(|e| format!("{} at {}", e, e.instance_path))
            .collect();
        assert!(errs.is_empty(), "{what}: {errs:?}\nbody: {instance}");
    }

    /// Calls `template` (with `{param}` placeholders filled from `params`) and checks the answer.
    async fn call(
        &self,
        method: &str,
        template: &str,
        params: &[(&str, &str)],
        user: Option<&str>,
        body: Option<Value>,
        expect: u16,
    ) -> Value {
        let raw = body.map(|b| ("application/json".to_string(), b.to_string().into_bytes()));
        self.call_raw(method, template, params, user, raw, expect)
            .await
    }

    /// Like `call`, with a body of any content type.
    async fn call_raw(
        &self,
        method: &str,
        template: &str,
        params: &[(&str, &str)],
        user: Option<&str>,
        body: Option<(String, Vec<u8>)>,
        expect: u16,
    ) -> Value {
        let mut path = template.to_string();
        for (k, v) in params {
            path = path.replace(&format!("{{{k}}}"), v);
        }
        let (path, query) = match path.split_once('?') {
            Some((p, q)) => (p.to_string(), Some(q.to_string())),
            None => (path, None),
        };
        let uri = match &query {
            Some(q) => format!("{path}?{q}"),
            None => path.clone(),
        };
        let mut rb = Request::builder().method(method).uri(uri);
        if let Some(u) = user {
            rb = rb.header("authorization", format!("Bearer {u}"));
        }
        let req = match body {
            Some((ct, b)) => rb.header("content-type", ct).body(Body::from(b)),
            None => rb.body(Body::empty()),
        }
        .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).to_string();
        assert_eq!(status, expect, "{method} {template}: {text}");

        let tpl = template.split('?').next().unwrap();
        let op = self.spec["paths"][tpl][method.to_lowercase()].clone();
        assert!(op.is_object(), "{method} {tpl} is not in the contract");
        self.seen
            .lock()
            .unwrap()
            .insert(format!("{} {tpl}", method.to_lowercase()));
        let documented = op["responses"].get(status.to_string());
        let general = [401u16, 429].contains(&status);
        assert!(
            documented.is_some() || general,
            "{method} {tpl} answered {status}, which the contract does not document"
        );
        if headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("image/svg+xml"))
        {
            assert!(op["responses"][status.to_string()]["content"]["image/svg+xml"].is_object());
            assert!(text.contains("<svg"), "{tpl}: not an SVG");
            return Value::Null;
        }
        let json_body: Value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or_else(|_| panic!("not JSON: {text}"))
        };
        let schema = match documented {
            Some(d) => self.resolve(d)["content"]["application/json"]["schema"].clone(),
            None => self.spec["components"]["schemas"]["Error"].clone(),
        };
        if schema.is_null() {
            if status == 204 {
                assert!(bytes.is_empty(), "204 must have no body");
            }
        } else {
            self.validate(&schema, &json_body, &format!("{method} {tpl} {status}"));
        }
        if tpl.starts_with("/extractions/") && status == 200 {
            assert_eq!(
                headers.get("cache-control").and_then(|v| v.to_str().ok()),
                Some("private, no-store")
            );
        }
        if tpl.starts_with("/shared/") {
            assert_eq!(
                headers.get("cache-control").and_then(|v| v.to_str().ok()),
                Some("private, no-store")
            );
        }
        json_body
    }
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str()
        .unwrap_or_else(|| panic!("missing {k} in {v}"))
        .to_string()
}

#[tokio::test]
async fn every_operation_matches_the_contract() {
    let c = Contract::new();
    let (alice, bob, carol, dan) = (
        "dev:alice:alice@x.com",
        "dev:bob:bob@x.com",
        "dev:carol:carol@x.com",
        "dev:dan:dan@x.com",
    );

    // system, auth
    c.call("GET", "/health", &[], None, None, 200).await;
    let countries = c.call("GET", "/meta/countries", &[], None, None, 200).await;
    assert!(countries
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["code"] == "JP"));
    c.call("GET", "/meta/cities?q=tok", &[], None, None, 401)
        .await;
    let cities = c
        .call(
            "GET",
            "/meta/cities?q=tok&limit=3",
            &[],
            Some(alice),
            None,
            200,
        )
        .await;
    assert_eq!(cities[0]["name"], "Tokyo");
    assert_eq!(cities[0]["timezone"], "Asia/Tokyo");
    c.call("GET", "/me", &[], None, None, 401).await;

    // image extraction
    let png = |n: usize| {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        b.resize(n, 0);
        ("image/png".to_string(), b)
    };
    let form = [("form", "lodging")];
    let got = c
        .call_raw(
            "POST",
            "/extractions/{form}",
            &form,
            Some(alice),
            Some(png(64)),
            200,
        )
        .await;
    assert_eq!(got["form"], "lodging");
    assert!(got["fields"]["name"].is_string());
    c.call_raw(
        "POST",
        "/extractions/{form}",
        &form,
        None,
        Some(png(64)),
        401,
    )
    .await;
    c.call_raw(
        "POST",
        "/extractions/{form}",
        &form,
        Some(alice),
        Some(("application/octet-stream".into(), png(64).1)),
        400,
    )
    .await;
    c.call_raw(
        "POST",
        "/extractions/{form}",
        &[("form", "nope")],
        Some(alice),
        Some(png(64)),
        404,
    )
    .await;
    c.call_raw(
        "POST",
        "/extractions/{form}",
        &form,
        Some(alice),
        Some(png(3_600_000)),
        413,
    )
    .await;
    c.call("GET", "/trips", &[], Some("Bearer nope"), None, 401)
        .await;
    c.call(
        "POST",
        "/trips",
        &[],
        Some(alice),
        Some(json!(["not", "an", "object"])),
        400,
    )
    .await;

    // profile and companions
    c.call("GET", "/me", &[], Some(alice), None, 200).await;
    c.call("GET", "/me", &[], Some(bob), None, 200).await;
    c.call("GET", "/me", &[], Some(carol), None, 200).await;
    let me = c
        .call(
            "PUT",
            "/me",
            &[],
            Some(alice),
            Some(json!({"displayName": "Alice", "homeCountry": "US"})),
            200,
        )
        .await;
    assert_eq!(me["homeCurrency"], "USD");
    c.call(
        "PUT",
        "/me",
        &[],
        Some(alice),
        Some(json!({"homeCountry": "ZZ"})),
        400,
    )
    .await;
    let jpeg = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2Q==";
    let pic = c
        .call(
            "PUT",
            "/me/picture",
            &[],
            Some(alice),
            Some(json!({"image": jpeg})),
            200,
        )
        .await;
    assert_eq!(pic["pictureUrl"], jpeg);
    assert_eq!(pic["pictureCustom"], true);
    c.call(
        "PUT",
        "/me/picture",
        &[],
        Some(alice),
        Some(json!({"image": "data:image/png;base64,AAAA"})),
        400,
    )
    .await;
    let pic = c
        .call("DELETE", "/me/picture", &[], Some(alice), None, 200)
        .await;
    assert_eq!(pic["pictureCustom"], false);
    assert!(pic.get("pictureUrl").is_none());
    let comp = c
        .call(
            "POST",
            "/me/companions",
            &[],
            Some(alice),
            Some(json!({"email": "bob@x.com"})),
            201,
        )
        .await;
    c.call(
        "POST",
        "/me/companions",
        &[],
        Some(alice),
        Some(json!({"email": "ghost@x.com"})),
        201,
    )
    .await;
    c.call(
        "POST",
        "/me/companions",
        &[],
        Some(alice),
        Some(json!({"email": "bad"})),
        400,
    )
    .await;
    let list = c
        .call("GET", "/me/companions", &[], Some(alice), None, 200)
        .await;
    assert_eq!(list.as_array().unwrap().len(), 2);

    // trips
    let trip = c
        .call(
            "POST",
            "/trips",
            &[],
            Some(alice),
            Some(json!({"name": "Japan", "startDate": "2026-03-09", "endDate": "2026-03-20", "stops": [{"name": "Tokyo", "country": "JP", "timezone": "Asia/Tokyo", "arrivalDate": "2026-03-09", "departureDate": "2026-03-20"}]})),
            201,
        )
        .await;
    let tid = s(&trip, "id");
    let p = [("tripId", tid.as_str())];
    c.call("POST", "/trips", &[], Some(alice), Some(json!({})), 400)
        .await;
    let trips = c
        .call("GET", "/trips?limit=1", &[], Some(bob), None, 200)
        .await;
    assert_eq!(
        trips["items"][0]["role"], "editor",
        "companion was auto-added"
    );
    assert_eq!(trips["items"][0]["cities"], json!(["Tokyo"]));
    c.call("GET", "/trips", &[], Some(alice), None, 200).await;
    c.call("GET", "/trips?limit=500", &[], Some(alice), None, 200)
        .await;
    let detail = c
        .call("GET", "/trips/{tripId}", &p, Some(alice), None, 200)
        .await;
    assert_eq!(detail["members"].as_array().unwrap().len(), 3);
    c.call("GET", "/trips/{tripId}", &p, Some(dan), None, 404)
        .await;
    let t2 = c
        .call(
            "PATCH",
            "/trips/{tripId}",
            &p,
            Some(bob),
            Some(json!({"version": 1, "name": "Japan 2026"})),
            200,
        )
        .await;
    assert_eq!(t2["version"], 2);
    c.call(
        "PATCH",
        "/trips/{tripId}",
        &p,
        Some(bob),
        Some(json!({"version": 1, "name": "stale"})),
        409,
    )
    .await;
    c.call(
        "PATCH",
        "/trips/{tripId}",
        &p,
        Some(bob),
        Some(json!({"version": 2, "private": true})),
        403,
    )
    .await;
    c.call(
        "PATCH",
        "/trips/{tripId}",
        &p,
        Some(dan),
        Some(json!({"version": 2, "name": "x"})),
        404,
    )
    .await;

    // stops, items
    let stop = c
        .call(
            "POST",
            "/trips/{tripId}/stops",
            &p,
            Some(alice),
            Some(json!({"name": "Kyoto", "country": "JP"})),
            201,
        )
        .await;
    let sid = s(&stop, "id");
    let ps = [("tripId", tid.as_str()), ("stopId", sid.as_str())];
    c.call("GET", "/trips/{tripId}/stops", &p, Some(alice), None, 200)
        .await;

    // briefing: home city, city ids, sections, operator endpoints
    let me = c
        .call(
            "PUT",
            "/me",
            &[],
            Some(alice),
            Some(json!({"homeCityId": "US-5128581"})),
            200,
        )
        .await;
    assert_eq!(me["homeCity"]["timezone"], "America/New_York");
    assert_eq!(
        (me["needsHomeCity"].clone(), me["homeCountry"].clone()),
        (json!(false), json!("US"))
    );
    let me = c
        .call(
            "PUT",
            "/me",
            &[],
            Some(alice),
            Some(json!({"displayName": "Alice"})),
            200,
        )
        .await;
    assert_eq!(
        me["homeCityId"], "US-5128581",
        "PUT without homeCityId keeps it"
    );
    c.call(
        "PUT",
        "/me",
        &[],
        Some(alice),
        Some(json!({"homeCityId": "US-1"})),
        400,
    )
    .await;
    let paris = c
        .call(
            "POST",
            "/trips/{tripId}/stops",
            &p,
            Some(alice),
            Some(json!({"name": "Paris", "cityId": "FR-2988507", "arrivalDate": "2026-12-30", "departureDate": "2027-01-02"})),
            201,
        )
        .await;
    assert_eq!(
        (paris["country"].clone(), paris["timezone"].clone()),
        (json!("FR"), json!("Europe/Paris"))
    );
    c.call(
        "POST",
        "/trips/{tripId}/stops",
        &p,
        Some(alice),
        Some(json!({"name": "Paris", "country": "JP", "cityId": "FR-2988507"})),
        400,
    )
    .await;
    let pp = [
        ("tripId", tid.as_str()),
        ("stopId", paris["id"].as_str().unwrap()),
    ];
    let b = c
        .call(
            "GET",
            "/trips/{tripId}/stops/{stopId}/briefing",
            &pp,
            Some(bob),
            None,
            200,
        )
        .await;
    assert_eq!(
        (b["needsCity"].clone(), b["needsHomeCity"].clone()),
        (json!(false), json!(true))
    );
    assert_eq!(b["header"]["countryName"], "France");
    assert_eq!(b["header"]["language"]["code"], "fr");
    assert_eq!(
        b["sections"]["plugs"]["data"]["plugTypes"],
        json!(["C", "E"])
    );
    assert_eq!(
        b["sections"]["weather"]["data"]["months"]
            .as_array()
            .unwrap()
            .len(),
        12
    );
    assert_eq!(
        b["sections"]["weather"]["data"]["tripMonths"],
        json!([1, 12])
    );
    assert_eq!(
        b["sections"]["holidays"]["data"]["years"],
        json!([2026, 2027])
    );
    assert_eq!(b["sections"]["dish"]["status"], "complete");
    assert_eq!(b["sections"]["crime"]["checkOfficialSources"], true);
    let b = c
        .call(
            "GET",
            "/trips/{tripId}/stops/{stopId}/briefing",
            &pp,
            Some(alice),
            None,
            200,
        )
        .await;
    assert_eq!(b["header"]["hoursFromHome"], 6.0);
    let b2 = b.clone();
    assert!(b["header"]["advisoryUrl"]
        .as_str()
        .unwrap()
        .contains("france"));
    // free text stop with no unique city: no sections
    let spring = c
        .call(
            "POST",
            "/trips/{tripId}/stops",
            &p,
            Some(alice),
            Some(json!({"name": "Springfield", "country": "US"})),
            201,
        )
        .await;
    let sp = [
        ("tripId", tid.as_str()),
        ("stopId", spring["id"].as_str().unwrap()),
    ];
    let b = c
        .call(
            "GET",
            "/trips/{tripId}/stops/{stopId}/briefing",
            &sp,
            Some(alice),
            None,
            200,
        )
        .await;
    assert_eq!(b["needsCity"], true);
    assert!(b.get("sections").is_none());
    c.call(
        "GET",
        "/trips/{tripId}/stops/{stopId}/briefing",
        &pp,
        Some(dan),
        None,
        404,
    )
    .await;
    let heads = c
        .call(
            "GET",
            "/trips/{tripId}/briefing-headers",
            &p,
            Some(alice),
            None,
            200,
        )
        .await;
    let heads = heads.as_array().unwrap();
    assert!(heads.iter().all(|h| h.get("sections").is_none()));
    assert!(heads.iter().any(|h| h["header"]["cityId"] == "FR-2988507"));
    c.call(
        "GET",
        "/trips/{tripId}/briefing-headers",
        &p,
        Some(dan),
        None,
        404,
    )
    .await;
    let op = "dev:operator1:op@x.com";
    let dish = [("section", "dish"), ("scopeKey", "FR-2988507")];
    c.call(
        "POST",
        "/operator/research/{section}/{scopeKey}/refresh",
        &dish,
        Some(alice),
        None,
        403,
    )
    .await;
    let r = c
        .call(
            "POST",
            "/operator/research/{section}/{scopeKey}/refresh",
            &dish,
            Some(op),
            None,
            202,
        )
        .await;
    assert_eq!(r["status"], "queued");
    c.call(
        "POST",
        "/operator/research/{section}/{scopeKey}/refresh",
        &[("section", "dish"), ("scopeKey", "FR")],
        Some(op),
        None,
        400,
    )
    .await;
    c.call(
        "DELETE",
        "/operator/research/{section}/{scopeKey}",
        &dish,
        Some(alice),
        None,
        403,
    )
    .await;
    c.call(
        "DELETE",
        "/operator/research/{section}/{scopeKey}?year=2027",
        &[("section", "holidays"), ("scopeKey", "FR")],
        Some(op),
        None,
        204,
    )
    .await;
    c.call(
        "GET",
        "/meta/flags/{file}",
        &[("file", "ZZ.svg")],
        None,
        None,
        404,
    )
    .await;
    c.call(
        "GET",
        "/meta/flags/{file}",
        &[("file", "JP.svg")],
        None,
        None,
        200,
    )
    .await;
    assert_eq!(b2["header"]["flag"]["path"], "/meta/flags/FR.svg");
    c.call(
        "POST",
        "/trips/{tripId}/stops",
        &p,
        Some(alice),
        Some(json!({"name": ""})),
        400,
    )
    .await;
    let st2 = c
        .call(
            "PATCH",
            "/trips/{tripId}/stops/{stopId}",
            &ps,
            Some(alice),
            Some(json!({"version": 1, "notes": "temples"})),
            200,
        )
        .await;
    assert_eq!(st2["version"], 2);
    c.call(
        "PATCH",
        "/trips/{tripId}/stops/{stopId}",
        &ps,
        Some(alice),
        Some(json!({"version": 1, "notes": "x"})),
        409,
    )
    .await;
    let item = c
        .call(
            "POST",
            "/trips/{tripId}/stops/{stopId}/items",
            &ps,
            Some(alice),
            Some(json!({"title": "Fushimi Inari", "category": "place"})),
            201,
        )
        .await;
    let iid = s(&item, "id");
    let pi = [
        ("tripId", tid.as_str()),
        ("stopId", sid.as_str()),
        ("itemId", iid.as_str()),
    ];
    c.call(
        "POST",
        "/trips/{tripId}/stops/{stopId}/items",
        &ps,
        Some(alice),
        Some(json!({"title": "Skipped one", "status": "skipped", "skipReason": "no time"})),
        201,
    )
    .await;
    let items = c
        .call(
            "GET",
            "/trips/{tripId}/stops/{stopId}/items?status=skipped",
            &ps,
            Some(alice),
            None,
            200,
        )
        .await;
    assert_eq!(items.as_array().unwrap().len(), 1);
    c.call(
        "PATCH",
        "/trips/{tripId}/stops/{stopId}/items/{itemId}",
        &pi,
        Some(alice),
        Some(json!({"version": 1, "status": "planned"})),
        200,
    )
    .await;
    c.call(
        "PATCH",
        "/trips/{tripId}/stops/{stopId}/items/{itemId}",
        &pi,
        Some(alice),
        Some(json!({"version": 1, "status": "done"})),
        409,
    )
    .await;

    // lodgings, legs
    let lodging = c.call("POST", "/trips/{tripId}/lodgings", &p, Some(alice), Some(json!({"name": "W Tokyo", "stopId": sid, "checkInDate": "2026-03-09", "checkInTime": "15:00", "checkOutDate": "2026-03-12", "confirmation": "ABC123"})), 201).await;
    let lid = s(&lodging, "id");
    let pl = [("tripId", tid.as_str()), ("lodgingId", lid.as_str())];
    c.call(
        "GET",
        "/trips/{tripId}/lodgings",
        &p,
        Some(alice),
        None,
        200,
    )
    .await;
    c.call(
        "PATCH",
        "/trips/{tripId}/lodgings/{lodgingId}",
        &pl,
        Some(alice),
        Some(json!({"version": 1, "notes": "late arrival"})),
        200,
    )
    .await;
    let leg = c.call("POST", "/trips/{tripId}/legs", &p, Some(alice), Some(json!({"mode": "flight", "fromName": "BOS", "toName": "NRT", "departAt": "2026-03-09T09:00", "arriveAt": "2026-03-10T13:00", "carrier": "JL", "number": "5", "confirmation": "XYZ"})), 201).await;
    // an old client sends fromName/toName; the response also carries from/to
    assert_eq!(leg["from"]["name"], "BOS");
    assert_eq!(leg["to"]["name"], "NRT");
    let leg2 = c.call("POST", "/trips/{tripId}/legs", &p, Some(alice), Some(json!({"mode": "train", "from": {"name": "Tokyo", "cityId": "JP-1850147"}, "to": {"name": "Kyoto station"}, "departAt": "2026-03-12T09:00"})), 201).await;
    assert_eq!(leg2["fromName"], "Tokyo");
    assert_eq!(leg2["from"]["cityId"], "JP-1850147");
    let gid = s(&leg, "id");
    let pg = [("tripId", tid.as_str()), ("legId", gid.as_str())];
    c.call("GET", "/trips/{tripId}/legs", &p, Some(alice), None, 200)
        .await;
    c.call(
        "PATCH",
        "/trips/{tripId}/legs/{legId}",
        &pg,
        Some(alice),
        Some(json!({"version": 1, "departTz": "America/New_York"})),
        200,
    )
    .await;
    c.call(
        "POST",
        "/trips/{tripId}/legs",
        &p,
        Some(alice),
        Some(json!({"departAt": "tomorrow"})),
        400,
    )
    .await;

    // days and entries
    let pd = [("tripId", tid.as_str()), ("date", "2026-03-10")];
    c.call(
        "PUT",
        "/trips/{tripId}/days/{date}",
        &pd,
        Some(alice),
        Some(json!({"title": "Arrive"})),
        200,
    )
    .await;
    c.call(
        "PUT",
        "/trips/{tripId}/days/{date}",
        &pd,
        Some(alice),
        Some(json!({"title": "Arrive!", "version": 1})),
        200,
    )
    .await;
    c.call(
        "PUT",
        "/trips/{tripId}/days/{date}",
        &pd,
        Some(alice),
        Some(json!({"title": "stale", "version": 1})),
        409,
    )
    .await;
    let entry = c
        .call(
            "POST",
            "/trips/{tripId}/days/{date}/entries",
            &pd,
            Some(alice),
            Some(json!({"title": "Ramen", "time": "19:00", "itemId": iid, "legId": gid})),
            201,
        )
        .await;
    let eid = s(&entry, "id");
    let pe = [
        ("tripId", tid.as_str()),
        ("date", "2026-03-10"),
        ("entryId", eid.as_str()),
    ];
    c.call(
        "PATCH",
        "/trips/{tripId}/days/{date}/entries/{entryId}",
        &pe,
        Some(alice),
        Some(json!({"version": 1, "durationMin": 60})),
        200,
    )
    .await;
    let days = c
        .call("GET", "/trips/{tripId}/days", &p, Some(alice), None, 200)
        .await;
    assert_eq!(days[0]["entries"][0]["title"], "Ramen");
    assert!(days[0]["stopId"].as_str().is_some());
    c.call(
        "PUT",
        "/trips/{tripId}/days/{date}",
        &[("tripId", tid.as_str()), ("date", "nope")],
        Some(alice),
        Some(json!({})),
        400,
    )
    .await;

    // members and invites
    let members = c
        .call("GET", "/trips/{tripId}/members", &p, Some(bob), None, 200)
        .await;
    assert!(members
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["status"] == "pending"));
    let pending = members
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["status"] == "pending")
        .unwrap()
        .clone();
    let pm = [
        ("tripId", tid.as_str()),
        ("memberId", pending["id"].as_str().unwrap()),
    ];
    c.call(
        "PATCH",
        "/trips/{tripId}/members/{memberId}",
        &pm,
        Some(alice),
        Some(json!({"role": "viewer"})),
        200,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/members/{memberId}",
        &pm,
        Some(alice),
        None,
        204,
    )
    .await;
    let dan_m = c
        .call(
            "POST",
            "/trips/{tripId}/members",
            &p,
            Some(alice),
            Some(json!({"email": "erin@x.com", "role": "viewer"})),
            201,
        )
        .await;
    assert_eq!(dan_m["status"], "pending");
    c.call(
        "POST",
        "/trips/{tripId}/members",
        &p,
        Some(alice),
        Some(json!({"email": "erin@x.com", "role": "owner"})),
        400,
    )
    .await;
    c.call(
        "POST",
        "/trips/{tripId}/members",
        &p,
        Some(bob),
        Some(json!({"email": "e@x.com", "role": "viewer"})),
        403,
    )
    .await;
    // erin signs in with the verified email: pending resolves
    let erin = "dev:erin:erin@x.com";
    c.call("GET", "/me", &[], Some(erin), None, 200).await;
    c.call("GET", "/trips/{tripId}", &p, Some(erin), None, 200)
        .await;

    let inv = c
        .call(
            "POST",
            "/trips/{tripId}/invites",
            &p,
            Some(alice),
            Some(json!({"email": "carol@x.com", "role": "editor"})),
            201,
        )
        .await;
    let token = s(&inv, "token");
    let pv = [
        ("tripId", tid.as_str()),
        ("inviteId", s(&inv, "id").leak() as &str),
    ];
    c.call("GET", "/trips/{tripId}/invites", &p, Some(alice), None, 200)
        .await;
    c.call(
        "POST",
        "/invites/{token}/accept",
        &[("token", token.as_str())],
        Some(dan),
        None,
        403,
    )
    .await;
    c.call(
        "POST",
        "/invites/{token}/accept",
        &[("token", token.as_str())],
        Some(carol),
        None,
        200,
    )
    .await;
    c.call(
        "POST",
        "/invites/{token}/accept",
        &[("token", token.as_str())],
        Some(carol),
        None,
        410,
    )
    .await;
    c.call(
        "POST",
        "/invites/{token}/accept",
        &[("token", "x".repeat(40).as_str())],
        Some(carol),
        None,
        404,
    )
    .await;
    let inv2 = c
        .call(
            "POST",
            "/trips/{tripId}/invites",
            &p,
            Some(alice),
            Some(json!({"email": "z@x.com", "role": "viewer"})),
            201,
        )
        .await;
    let _ = pv;
    c.call(
        "DELETE",
        "/trips/{tripId}/invites/{inviteId}",
        &[
            ("tripId", tid.as_str()),
            ("inviteId", s(&inv2, "id").as_str()),
        ],
        Some(alice),
        None,
        204,
    )
    .await;

    // share links and shared views
    let link = c.call("POST", "/trips/{tripId}/share-links", &p, Some(bob), Some(json!({"label": "family", "sections": ["summary", "lists", "skipped", "lodging", "legs", "days", "briefing_dish", "briefing_plugs"]})), 201).await;
    let (lk, token) = (s(&link, "id"), s(&link, "token"));
    let plk = [("tripId", tid.as_str()), ("linkId", lk.as_str())];
    c.call(
        "GET",
        "/trips/{tripId}/share-links",
        &p,
        Some(alice),
        None,
        200,
    )
    .await;
    c.call(
        "GET",
        "/trips/{tripId}/share-links",
        &p,
        Some(carol),
        None,
        200,
    )
    .await;
    c.call(
        "POST",
        "/trips/{tripId}/share-links",
        &p,
        Some(alice),
        Some(json!({"sections": []})),
        400,
    )
    .await;
    c.call(
        "PATCH",
        "/trips/{tripId}/share-links/{linkId}",
        &plk,
        Some(alice),
        Some(json!({"label": "everyone", "expiresAt": null})),
        200,
    )
    .await;
    let pt = [("token", token.as_str())];
    let shared = c.call("GET", "/shared/{token}", &pt, None, None, 200).await;
    let text = shared.to_string();
    assert!(
        !text.contains("ABC123") && !text.contains("XYZ") && !text.contains("alice@x.com"),
        "{text}"
    );
    let sh_today = c
        .call(
            "GET",
            "/shared/{token}/today?date=2026-03-10",
            &pt,
            None,
            None,
            200,
        )
        .await;
    assert_eq!(sh_today["day"]["entries"][0]["title"], "Ramen");
    // shared briefing: read only, only the sections the link lists, no header, stored sections only
    let sh_b = c
        .call("GET", "/shared/{token}/briefing", &pt, None, None, 200)
        .await;
    let paris_b = sh_b
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["sections"]["dish"]["status"] == "complete")
        .unwrap();
    assert!(paris_b.get("header").is_none());
    assert!(paris_b["sections"].get("transit").is_none());
    assert_eq!(paris_b["sections"]["plugs"]["status"], "complete");
    c.call(
        "GET",
        "/shared/{token}",
        &[("token", "y".repeat(43).as_str())],
        None,
        None,
        404,
    )
    .await;
    let narrow = c
        .call(
            "POST",
            "/trips/{tripId}/share-links",
            &p,
            Some(alice),
            Some(json!({"sections": ["summary"]})),
            201,
        )
        .await;
    let nt = s(&narrow, "token");
    c.call(
        "GET",
        "/shared/{token}/briefing",
        &[("token", nt.as_str())],
        None,
        None,
        404,
    )
    .await;
    c.call(
        "GET",
        "/shared/{token}/today",
        &[("token", nt.as_str())],
        None,
        None,
        404,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/share-links/{linkId}",
        &[
            ("tripId", tid.as_str()),
            ("linkId", s(&narrow, "id").as_str()),
        ],
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "GET",
        "/shared/{token}",
        &[("token", nt.as_str())],
        None,
        None,
        404,
    )
    .await;

    // today
    let today = c
        .call(
            "GET",
            "/trips/{tripId}/today?date=2026-03-10&tz=Asia/Tokyo",
            &p,
            Some(alice),
            None,
            200,
        )
        .await;
    assert_eq!(today["stop"]["name"], "Tokyo");
    assert_eq!(today["lodging"]["name"], "W Tokyo");
    assert_eq!(today["destination"]["country"], "JP");
    c.call(
        "GET",
        "/trips/{tripId}/today?date=bad",
        &p,
        Some(alice),
        None,
        200,
    )
    .await;
    c.call("GET", "/trips/{tripId}/today", &p, Some(alice), None, 200)
        .await;

    // opt-out and leaving
    let by = c
        .call("GET", "/me/added-by", &[], Some(bob), None, 200)
        .await;
    assert_eq!(by[0]["ownerId"], "alice");
    c.call(
        "DELETE",
        "/me/added-by/{ownerId}",
        &[("ownerId", "alice")],
        Some(bob),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/me/added-by/{ownerId}",
        &[("ownerId", "nobody")],
        Some(bob),
        None,
        404,
    )
    .await;
    c.call("POST", "/trips/{tripId}/leave", &p, Some(bob), None, 204)
        .await;
    c.call("POST", "/trips/{tripId}/leave", &p, Some(bob), None, 404)
        .await;
    c.call("POST", "/trips/{tripId}/leave", &p, Some(alice), None, 409)
        .await;

    // deletes
    c.call(
        "DELETE",
        "/trips/{tripId}/days/{date}/entries/{entryId}",
        &pe,
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/days/{date}",
        &pd,
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/legs/{legId}",
        &pg,
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/lodgings/{lodgingId}",
        &pl,
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/stops/{stopId}/items/{itemId}",
        &pi,
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/stops/{stopId}",
        &ps,
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/trips/{tripId}/stops/{stopId}",
        &ps,
        Some(alice),
        None,
        404,
    )
    .await;
    let cid = s(&comp, "id");
    c.call(
        "DELETE",
        "/me/companions/{companionId}",
        &[("companionId", cid.as_str())],
        Some(alice),
        None,
        204,
    )
    .await;
    c.call(
        "DELETE",
        "/me/companions/{companionId}",
        &[("companionId", cid.as_str())],
        Some(alice),
        None,
        404,
    )
    .await;
    c.call("DELETE", "/trips/{tripId}", &p, Some(carol), None, 403)
        .await;
    c.call("DELETE", "/trips/{tripId}", &p, Some(alice), None, 204)
        .await;
    c.call("GET", "/shared/{token}", &pt, None, None, 404).await;
    c.call("DELETE", "/me", &[], Some(carol), None, 204).await;

    // every operation of the contract was exercised
    let seen = c.seen.lock().unwrap().clone();
    let mut missing = vec![];
    for (path, item) in c.spec["paths"].as_object().unwrap() {
        for m in item
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| *k != "parameters")
        {
            if !seen.contains(&format!("{m} {path}")) {
                missing.push(format!("{m} {path}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "operations never exercised: {missing:?}"
    );
}
