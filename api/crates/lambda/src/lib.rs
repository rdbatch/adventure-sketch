//! HTTP router shared by the Lambda entrypoint and the local server.
//! The router has no auth of its own: it reads an `Identity` from the request extensions. The Lambda build
//! fills it from API Gateway JWT claims (`auth::claims_layer`); the local crate injects its dev bypass.
//! A request without an identity gets 401 on every non-public path.
pub mod auth;
pub mod dynamo;
pub mod obs;
pub mod origin;
pub mod pool;
pub mod retry;
pub mod wiring;

use adventure_sketch_domain::{countries, ApiError, App, Health, Identity};
use axum::{
    async_trait,
    body::Bytes,
    extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State},
    http::{header, request::Parts, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::sync::Arc;

type S = Arc<App>;
type R<T> = Result<T, E>;

pub struct E(pub ApiError);

impl From<ApiError> for E {
    fn from(e: ApiError) -> Self {
        E(e)
    }
}

impl IntoResponse for E {
    fn into_response(self) -> Response {
        if let ApiError::Internal(m) = &self.0 {
            eprintln!(
                "{}",
                json!({"level": "ERROR", "message": "internal error", "detail": m})
            );
        }
        let status =
            StatusCode::from_u16(self.0.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (
            status,
            Json(json!({"code": self.0.code(), "message": self.0.public_message()})),
        )
            .into_response()
    }
}

/// The signed-in caller. Creates the User row on first call.
pub struct Auth(pub Identity);

#[async_trait]
impl FromRequestParts<S> for Auth {
    type Rejection = E;
    async fn from_request_parts(parts: &mut Parts, app: &S) -> Result<Self, E> {
        let id = parts
            .extensions
            .get::<Identity>()
            .cloned()
            .ok_or(E(ApiError::Unauthorized))?;
        if id.sub.is_empty() {
            return Err(E(ApiError::Unauthorized));
        }
        app.ensure_user(&id).await?;
        Ok(Auth(id))
    }
}

/// A JSON object body. Anything else is a 400 in the contract's error shape.
pub struct Body(pub Map<String, Value>);

#[async_trait]
impl FromRequest<S> for Body {
    type Rejection = E;
    async fn from_request(req: Request, state: &S) -> Result<Self, E> {
        let bytes = Bytes::from_request(req, state)
            .await
            .map_err(|_| E(ApiError::bad("unreadable or too large body")))?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(m)) => Ok(Body(m)),
            _ => Err(E(ApiError::bad("body must be a JSON object"))),
        }
    }
}

#[derive(Deserialize)]
struct Page {
    limit: Option<usize>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct TodayQ {
    date: Option<String>,
    tz: Option<String>,
}

#[derive(Deserialize)]
struct ItemQ {
    category: Option<String>,
    status: Option<String>,
}

fn created<T: Serialize>(v: T) -> (StatusCode, Json<T>) {
    (StatusCode::CREATED, Json(v))
}

const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;

pub fn router(app: Arc<App>) -> Router {
    let shared = Router::new()
        .route("/shared/:token", get(shared_trip))
        .route("/shared/:token/today", get(shared_today))
        .route("/shared/:token/briefing", get(shared_briefing))
        .layer(middleware::from_fn(no_store));

    // Image uploads (4 MiB; the service accepts 3.5 MB, see `MAX_IMAGE_BYTES` in the domain crate): a larger body limit on this route only. The route's own layer is the innermost one, so it
    // replaces the global limit. The responses are never cached.
    let extract = Router::new()
        .route("/extractions/:form", post(extract_form))
        .layer(DefaultBodyLimit::max(4 * 1024 * 1024))
        .layer(middleware::from_fn(no_store));

    Router::new()
        .route("/health", get(|| async { Json(Health::ok()) }))
        .route("/meta/countries", get(list_countries))
        .route("/meta/cities", get(list_cities))
        .route("/meta/flags/:file", get(get_flag))
        .route("/me", get(get_me).put(update_me).delete(delete_me))
        .route("/me/picture", put(put_picture).delete(delete_picture))
        .route("/me/companions", get(list_companions).post(add_companion))
        .route("/me/companions/:cid", delete(remove_companion))
        .route("/me/added-by", get(list_added_by))
        .route("/me/added-by/:owner", delete(stop_auto_add))
        .route("/trips", get(list_trips).post(create_trip))
        .route(
            "/trips/:tid",
            get(get_trip).patch(update_trip).delete(delete_trip),
        )
        .route("/trips/:tid/leave", post(leave_trip))
        .route("/trips/:tid/today", get(today))
        .route("/trips/:tid/stops", get(list_stops).post(create_stop))
        .route(
            "/trips/:tid/stops/:sid",
            patch(update_stop).delete(delete_stop),
        )
        .route(
            "/trips/:tid/stops/:sid/items",
            get(list_items).post(create_item),
        )
        .route(
            "/trips/:tid/stops/:sid/items/:iid",
            patch(update_item).delete(delete_item),
        )
        .route(
            "/trips/:tid/lodgings",
            get(list_lodgings).post(create_lodging),
        )
        .route(
            "/trips/:tid/lodgings/:id",
            patch(update_lodging).delete(delete_lodging),
        )
        .route("/trips/:tid/legs", get(list_legs).post(create_leg))
        .route("/trips/:tid/legs/:id", patch(update_leg).delete(delete_leg))
        .route("/trips/:tid/days", get(list_days))
        .route("/trips/:tid/days/:date", put(put_day).delete(delete_day))
        .route("/trips/:tid/days/:date/entries", post(create_entry))
        .route(
            "/trips/:tid/days/:date/entries/:eid",
            patch(update_entry).delete(delete_entry),
        )
        .route("/trips/:tid/members", get(list_members).post(add_member))
        .route(
            "/trips/:tid/members/:mid",
            patch(update_member).delete(remove_member),
        )
        .route("/trips/:tid/invites", get(list_invites).post(create_invite))
        .route("/trips/:tid/invites/:iid", delete(revoke_invite))
        .route("/invites/:token/accept", post(accept_invite))
        .route("/trips/:tid/share-links", get(list_links).post(create_link))
        .route(
            "/trips/:tid/share-links/:lid",
            patch(update_link).delete(revoke_link),
        )
        .route("/trips/:tid/stops/:sid/briefing", get(get_briefing))
        .route("/trips/:tid/briefing-headers", get(briefing_headers))
        .route(
            "/operator/research/:section/:scope",
            delete(operator_invalidate),
        )
        .route(
            "/operator/research/:section/:scope/refresh",
            post(operator_refresh),
        )
        .merge(shared)
        .merge(extract)
        .fallback(|| async { E(ApiError::NotFound) })
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(middleware::from_fn(obs::metrics_layer))
        .with_state(app)
}

#[derive(Deserialize)]
struct ExtractQuery {
    /// A day the form's dates are expected near (the trip start): dates without a year are placed closest to it.
    near: Option<String>,
}

/// `POST /extractions/{form}`: the body is the raw image. It is handed to the service as a slice and dropped
/// with the request. A body over the route limit is a 413 in the contract's error shape.
async fn extract_form(
    State(app): State<S>,
    Auth(id): Auth,
    Path(form): Path<String>,
    Query(q): Query<ExtractQuery>,
    req: Request,
) -> R<Json<Value>> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = Bytes::from_request(req, &app).await.map_err(|e| {
        // Only a body over the route limit is 413; a body that could not be read (a dropped connection) is 400.
        E(if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::PayloadTooLarge
        } else {
            ApiError::bad("could not read the image")
        })
    })?;
    let fields = app
        .extract_form(
            &id.sub,
            &form,
            &bytes,
            content_type.as_deref(),
            q.near.as_deref(),
        )
        .await?;
    Ok(Json(json!({"form": form, "fields": fields})))
}

/// `/shared/*`: responses must never be cached by shared caches or browsers.
async fn no_store(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    res
}

async fn list_countries() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "public, max-age=86400")],
        Json(countries::all()),
    )
}

#[derive(Deserialize)]
struct CityQ {
    q: Option<String>,
    limit: Option<usize>,
}

async fn list_cities(Auth(_): Auth, Query(q): Query<CityQ>) -> impl IntoResponse {
    let found =
        adventure_sketch_domain::cities::search(q.q.as_deref().unwrap_or(""), q.limit.unwrap_or(8));
    (
        [(header::CACHE_CONTROL, "private, max-age=86400")],
        Json(found),
    )
}

async fn get_flag(Path(file): Path<String>) -> R<impl IntoResponse> {
    let svg = adventure_sketch_domain::flags::svg(&file).ok_or(E(ApiError::NotFound))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=604800"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'",
            ),
        ],
        svg,
    ))
}

// ---- me

async fn get_me(State(a): State<S>, Auth(id): Auth) -> R<Json<Value>> {
    Ok(Json(json!(a.get_me(&id).await?)))
}
async fn update_me(State(a): State<S>, Auth(id): Auth, Body(b): Body) -> R<Json<Value>> {
    Ok(Json(json!(a.update_me(&id, &b).await?)))
}
async fn put_picture(State(a): State<S>, Auth(id): Auth, Body(b): Body) -> R<Json<Value>> {
    let image = b.get("image").and_then(Value::as_str).unwrap_or("");
    Ok(Json(json!(a.set_picture(&id, image).await?)))
}
async fn delete_picture(State(a): State<S>, Auth(id): Auth) -> R<Json<Value>> {
    Ok(Json(json!(a.clear_picture(&id).await?)))
}
async fn delete_me(State(a): State<S>, Auth(id): Auth) -> R<StatusCode> {
    a.delete_me(&id).await?;
    Ok(NO_CONTENT)
}
async fn list_companions(State(a): State<S>, Auth(id): Auth) -> R<Json<Value>> {
    Ok(Json(json!(a.list_companions(&id.sub).await?)))
}
async fn add_companion(State(a): State<S>, Auth(id): Auth, Body(b): Body) -> R<impl IntoResponse> {
    Ok(created(a.add_companion(&id.sub, &b).await?))
}
async fn remove_companion(
    State(a): State<S>,
    Auth(id): Auth,
    Path(cid): Path<String>,
) -> R<StatusCode> {
    a.remove_companion(&id.sub, &cid).await?;
    Ok(NO_CONTENT)
}
async fn list_added_by(State(a): State<S>, Auth(id): Auth) -> R<Json<Value>> {
    Ok(Json(json!(a.list_added_by(&id).await?)))
}
async fn stop_auto_add(
    State(a): State<S>,
    Auth(id): Auth,
    Path(owner): Path<String>,
) -> R<StatusCode> {
    a.stop_auto_add_by(&id, &owner).await?;
    Ok(NO_CONTENT)
}

// ---- trips

async fn list_trips(State(a): State<S>, Auth(id): Auth, Query(q): Query<Page>) -> R<Json<Value>> {
    // the contract documents no 400 here: out-of-range limits are clamped to 1..=100
    let (items, next) = a.list_trips(&id.sub, q.limit, q.cursor).await?;
    Ok(Json(json!({"items": items, "nextCursor": next})))
}
async fn create_trip(State(a): State<S>, Auth(id): Auth, Body(b): Body) -> R<impl IntoResponse> {
    Ok(created(a.create_trip(&id.sub, &b).await?))
}
async fn get_trip(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.get_trip(&id.sub, &t).await?)))
}
async fn update_trip(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_trip(&id.sub, &t, &b).await?)))
}
async fn delete_trip(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<StatusCode> {
    a.delete_trip(&id.sub, &t).await?;
    Ok(NO_CONTENT)
}
async fn leave_trip(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<StatusCode> {
    a.leave_trip(&id.sub, &t).await?;
    Ok(NO_CONTENT)
}
async fn today(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Query(q): Query<TodayQ>,
) -> R<Json<Value>> {
    Ok(Json(json!(
        a.today(&id.sub, &t, q.date.as_deref(), q.tz.as_deref())
            .await?
    )))
}

// ---- itinerary

async fn list_stops(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.list_stops(&id.sub, &t).await?)))
}
async fn create_stop(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_stop(&id.sub, &t, &b).await?))
}
async fn update_stop(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s)): Path<(String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_stop(&id.sub, &t, &s, &b).await?)))
}
async fn delete_stop(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s)): Path<(String, String)>,
) -> R<StatusCode> {
    a.delete_stop(&id.sub, &t, &s).await?;
    Ok(NO_CONTENT)
}
async fn list_items(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s)): Path<(String, String)>,
    Query(q): Query<ItemQ>,
) -> R<Json<Value>> {
    Ok(Json(json!(
        a.list_items(&id.sub, &t, &s, q.category.as_deref(), q.status.as_deref())
            .await?
    )))
}
async fn create_item(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s)): Path<(String, String)>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_item(&id.sub, &t, &s, &b).await?))
}
async fn update_item(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s, i)): Path<(String, String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_item(&id.sub, &t, &s, &i, &b).await?)))
}
async fn delete_item(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s, i)): Path<(String, String, String)>,
) -> R<StatusCode> {
    a.delete_item(&id.sub, &t, &s, &i).await?;
    Ok(NO_CONTENT)
}
async fn list_lodgings(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
) -> R<Json<Value>> {
    Ok(Json(json!(a.list_lodgings(&id.sub, &t).await?)))
}
async fn create_lodging(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_lodging(&id.sub, &t, &b).await?))
}
async fn update_lodging(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, l)): Path<(String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_lodging(&id.sub, &t, &l, &b).await?)))
}
async fn delete_lodging(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, l)): Path<(String, String)>,
) -> R<StatusCode> {
    a.delete_lodging(&id.sub, &t, &l).await?;
    Ok(NO_CONTENT)
}
async fn list_legs(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.list_legs(&id.sub, &t).await?)))
}
async fn create_leg(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_leg(&id.sub, &t, &b).await?))
}
async fn update_leg(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, l)): Path<(String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_leg(&id.sub, &t, &l, &b).await?)))
}
async fn delete_leg(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, l)): Path<(String, String)>,
) -> R<StatusCode> {
    a.delete_leg(&id.sub, &t, &l).await?;
    Ok(NO_CONTENT)
}
async fn list_days(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.list_days(&id.sub, &t).await?)))
}
async fn put_day(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, d)): Path<(String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.put_day(&id.sub, &t, &d, &b).await?)))
}
async fn delete_day(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, d)): Path<(String, String)>,
) -> R<StatusCode> {
    a.delete_day(&id.sub, &t, &d).await?;
    Ok(NO_CONTENT)
}
async fn create_entry(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, d)): Path<(String, String)>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_entry(&id.sub, &t, &d, &b).await?))
}
async fn update_entry(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, d, e)): Path<(String, String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_entry(&id.sub, &t, &d, &e, &b).await?)))
}
async fn delete_entry(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, d, e)): Path<(String, String, String)>,
) -> R<StatusCode> {
    a.delete_entry(&id.sub, &t, &d, &e).await?;
    Ok(NO_CONTENT)
}

// ---- members, invites

async fn list_members(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.list_members(&id.sub, &t).await?)))
}
async fn add_member(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.add_member(&id.sub, &t, &b).await?))
}
async fn update_member(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, m)): Path<(String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_member(&id.sub, &t, &m, &b).await?)))
}
async fn remove_member(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, m)): Path<(String, String)>,
) -> R<StatusCode> {
    a.remove_member(&id.sub, &t, &m).await?;
    Ok(NO_CONTENT)
}
async fn list_invites(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.list_invites(&id.sub, &t).await?)))
}
async fn create_invite(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_invite(&id.sub, &t, &b).await?))
}
async fn revoke_invite(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, i)): Path<(String, String)>,
) -> R<StatusCode> {
    a.revoke_invite(&id.sub, &t, &i).await?;
    Ok(NO_CONTENT)
}
async fn accept_invite(
    State(a): State<S>,
    Auth(id): Auth,
    Path(token): Path<String>,
) -> R<Json<Value>> {
    Ok(Json(json!(a.accept_invite(&id, &token).await?)))
}

// ---- share links and shared views

async fn list_links(State(a): State<S>, Auth(id): Auth, Path(t): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.list_share_links(&id.sub, &t).await?)))
}
async fn create_link(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
    Body(b): Body,
) -> R<impl IntoResponse> {
    Ok(created(a.create_share_link(&id.sub, &t, &b).await?))
}
async fn update_link(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, l)): Path<(String, String)>,
    Body(b): Body,
) -> R<Json<Value>> {
    Ok(Json(json!(a.update_share_link(&id.sub, &t, &l, &b).await?)))
}
async fn revoke_link(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, l)): Path<(String, String)>,
) -> R<StatusCode> {
    a.revoke_share_link(&id.sub, &t, &l).await?;
    Ok(NO_CONTENT)
}
async fn shared_trip(State(a): State<S>, Path(token): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.shared_trip(&token).await?)))
}
async fn shared_today(
    State(a): State<S>,
    Path(token): Path<String>,
    Query(q): Query<TodayQ>,
) -> R<Json<Value>> {
    Ok(Json(json!(
        a.shared_today(&token, q.date.as_deref(), q.tz.as_deref())
            .await?
    )))
}

// ---- briefing

async fn get_briefing(
    State(a): State<S>,
    Auth(id): Auth,
    Path((t, s)): Path<(String, String)>,
) -> R<Json<Value>> {
    Ok(Json(json!(a.get_briefing(&id.sub, &t, &s).await?)))
}

async fn briefing_headers(
    State(a): State<S>,
    Auth(id): Auth,
    Path(t): Path<String>,
) -> R<Json<Value>> {
    Ok(Json(json!(a.briefing_headers(&id.sub, &t).await?)))
}

async fn shared_briefing(State(a): State<S>, Path(token): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(a.shared_briefing(&token).await?)))
}

#[derive(Deserialize)]
struct YearQ {
    year: Option<i32>,
}

/// Audit line for operator actions (CloudWatch Logs).
fn audit(op: &str, id: &Identity, section: &str, scope: &str, year: Option<i32>, ok: bool) {
    println!(
        "{}",
        json!({"audit": op, "operator": id.sub, "section": section, "scope": scope, "year": year, "ok": ok})
    );
}

async fn operator_invalidate(
    State(a): State<S>,
    Auth(id): Auth,
    Path((sec, scope)): Path<(String, String)>,
    Query(q): Query<YearQ>,
) -> R<StatusCode> {
    let r = a.operator_invalidate(&id, &sec, &scope, q.year).await;
    audit("invalidate", &id, &sec, &scope, q.year, r.is_ok());
    r?;
    Ok(NO_CONTENT)
}

async fn operator_refresh(
    State(a): State<S>,
    Auth(id): Auth,
    Path((sec, scope)): Path<(String, String)>,
    Query(q): Query<YearQ>,
) -> R<impl IntoResponse> {
    let r = a.operator_refresh(&id, &sec, &scope, q.year).await;
    audit("refresh", &id, &sec, &scope, q.year, r.is_ok());
    Ok((StatusCode::ACCEPTED, Json(r?)))
}
