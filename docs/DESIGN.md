# TriPlan Design

TriPlan replaces the shared Google Doc a group uses to plan a trip: per-city lists (places, activities, food/drink, transit), a summary (cities and dates, lodging, travel legs, day-by-day plan, skipped list), plus foreign-country help (currency, FX, payment tips, travel advisory).

API contract: [openapi.yaml](openapi.yaml) is the single source of truth. Code follows it, not the other way round.

## 1. Principles

- Flexible: only `Trip.name` is required. Every section is optional and can be empty.
- Collaborative: all members with role owner or editor can edit everything.
- One API for every client (web now, mobile later). No web-only endpoints.
- Runs fully local (DynamoDB Local, local API server, Vite).
- Shared caches (FX, payment research) are global, not per user.

## 2. Architecture

```
Web (React) / Mobile ──HTTPS──> API Gateway (HTTP API, Cognito JWT authorizer)
                                   │
                                   ▼
                          Lambda "api" (Rust, axum via lambda_http)
                           │        │               │
                           ▼        ▼               ▼
                       DynamoDB   SQS research   FX API (daily)
                       (1 table)   queue
                                   │
                                   ▼
                          Lambda "research" (Rust)
                           │             │
                           ▼             ▼
                       Bedrock       DynamoDB
                    (web-grounded)   (cache, TTL)
```

- Web hosting: S3 + CloudFront. `/api/*` can be routed to the API on the same domain.
- Public routes (`/health`, `/shared/*`) skip the authorizer. Everything else needs a JWT.
- A scheduled EventBridge rule runs the `fx-refresh` function daily. The API also fetches on demand when a rate is stale (see 7).

## 3. Entity model

| Entity | Key fields |
|---|---|
| User | id (Cognito sub), email, displayName, homeCountry, homeCurrency |
| Trip | id, name, startDate?, endDate?, description?, ownerId, version |
| Member | tripId, userId, role (owner/editor/viewer) |
| Invite | token, tripId, email, role, expiresAt (link invites) |
| Companion | ownerId, email, userId? (set after first login), status active/pending |
| Pending member | tripId, email, role (a Member row with no userId yet) |
| Stop (city) | id, name, region? (state), country?, timezone?, arrival/departure dates?, order |
| Item | id, stopId, title, category (place/activity/food_drink/transit/other), status (idea/planned/skipped/done), notes, url, skipReason, parentId? |
| Lodging | id, stopId?, name, check-in/out date and time, confirmation |
| Leg | id, mode (flight/train/ferry/bus/car/other), from/to, departAt, arriveAt, carrier, number |
| Day | date, note, entries[] (time, title, links to item or leg) |
| ShareLink | id, token, tripId, sections[], expiresAt?, label |
| FxRate (global) | base, quote, date, rate |
| PaymentInfo (global) | country, cashUsage, cardAcceptance (Visa/MC/Amex), tips, sources[], researchedAt |

Notes on the example doc (Australia.docx):
- "Skipped for timing" is an Item with `status=skipped` and a `skipReason`. The skipped section is a view, not a separate list.
- Nested bullets (Fitzroy > lane ways) use `Item.parentId`.
- "W Brisbane // 3 nights // 3pm in, 12pm out" is a Lodging. Nights are derived from dates.
- "DL318 BOS → LAX" is a Leg.
- A Day's city is derived from the stop date ranges. It is not stored.
- Multi-country trips work because country, region and timezone live on each Stop.

## 4. DynamoDB single-table design

Table `triplan` (on-demand billing). Keys: `PK`, `SK`. GSI1: `GSI1PK`, `GSI1SK`. GSI2: `GSI2PK` (token lookup). GSI3: `GSI3PK`, `GSI3SK` (by email). Emails are lower-cased. TTL attribute: `ttl`.

| Item | PK | SK | Other |
|---|---|---|---|
| User | `USER#<uid>` | `PROFILE` | |
| Trip meta | `TRIP#<tid>` | `META` | version |
| Member | `TRIP#<tid>` | `MEMBER#<uid>` | GSI1PK=`USER#<uid>`, GSI1SK=`TRIP#<tid>` |
| Invite | `TRIP#<tid>` | `INVITE#<token-hash>` | GSI2PK=`INVITE#<token-hash>`, ttl |
| Companion | `USER#<uid>` | `COMPANION#<email>` | userId?, status; GSI3PK=`EMAIL#<email>`, GSI3SK=`COMPANION#<uid>` |
| Pending member | `TRIP#<tid>` | `PENDING#<email>` | role; GSI3PK=`EMAIL#<email>`, GSI3SK=`TRIP#<tid>` |
| Email index | `EMAIL#<email>` | `USER` | userId (written at first login; conditional put) |
| Stop | `TRIP#<tid>` | `STOP#<sid>` | order |
| Item | `TRIP#<tid>` | `ITEM#<sid>#<iid>` | |
| Lodging | `TRIP#<tid>` | `LODGING#<lid>` | |
| Leg | `TRIP#<tid>` | `LEG#<lid>` | |
| Day | `TRIP#<tid>` | `DAY#<yyyy-mm-dd>` | |
| ShareLink | `TRIP#<tid>` | `SHARE#<id>` | GSI2PK=`SHARE#<token-hash>` |
| FX rate (global) | `FX#<base>` | `<quote>#<yyyy-mm-dd>` | rate, ttl = 7 days |
| Payment info (global) | `PAY#<country>` | `INFO` | status, data, researchedAt, ttl = 1 year |

IDs are ULIDs, so lists sort by creation time. Tokens are stored as SHA-256 hashes; the raw token is shown once.

Access patterns:

| # | Pattern | Query |
|---|---|---|
| 1 | List my trips | GSI1: `GSI1PK=USER#uid`, then BatchGet `TRIP#tid/META` |
| 2 | Whole trip (members, stops, items, lodging, legs, days) | Query `PK=TRIP#tid` (one call) |
| 3 | One section | Query `PK=TRIP#tid` with `begins_with(SK, "LEG#")` etc. |
| 4 | Items of one city | `begins_with(SK, "ITEM#<sid>#")` |
| 5 | Check role | GetItem `TRIP#tid/MEMBER#uid` |
| 6 | Resolve share link | GSI2: `GSI2PK=SHARE#hash`, then filter sections |
| 7 | Accept invite | GSI2: `GSI2PK=INVITE#hash` |
| 8 | FX for a day | GetItem `FX#base/quote#date` |
| 9 | Payment info | GetItem `PAY#country/INFO` |
| 11 | List my companions | Query `PK=USER#uid`, `begins_with(SK, "COMPANION#")` |
| 12 | Companions to add on trip create | same as 11 (all rows, active and pending) |
| 13 | First login: find pending trips and companion rows for my email | GSI3: `GSI3PK=EMAIL#<email>` |
| 14 | Trip members including pending | Query `PK=TRIP#tid`, `begins_with(SK, "MEMBER#")` and `"PENDING#"` |
| 10 | Delete trip | Query `PK=TRIP#tid`, BatchWrite delete |

Concurrency: Trip meta uses a `version` counter with a conditional write (409 on mismatch). Child rows are last-write-wins. A trip is small enough that one Query (under 1 MB) returns all of it.

## 5. Auth

- Cognito user pool with **social login only**: Google first; Apple and Facebook can be added later as federated IdPs. The pool has no password sign-up (self sign-up and native username/password disabled), so we store and manage no credentials. Sign-in goes through the hosted UI with PKCE. Mobile uses the same pool later. The API gets an access token as `Authorization: Bearer`.
- API Gateway checks the JWT. The Lambda reads `sub` and `email` from claims and creates the User row on first call.
- Authorization is in the Lambda: look up the Member row (pattern 5) and compare to the role the route needs.
- First login (user row missing): create User, write `EMAIL#<email>/USER`, then query GSI3 for that email. For each `PENDING#` row, write a real `MEMBER#<uid>` row (with its GSI1 keys) and delete the pending row. For each `COMPANION#` row held by others, set `userId` and `status=active`. Do this in transactions; it is safe to repeat.
- Only verified emails count. The Google IdP gives `email_verified`; a token without it does not resolve pending invites.
- Local dev bypass: `AUTH_MODE=dev` (local server only, refused when running in Lambda) accepts `Authorization: Bearer dev:<userId>`. The web app has `VITE_AUTH_MODE=dev` to show a user picker. No Cognito is needed locally.

Role matrix:

| Action | owner | editor | viewer |
|---|---|---|---|
| Read trip | yes | yes | yes |
| Edit any section | yes | yes | no |
| Create/revoke share links | yes | yes | no |
| Invite, change roles, delete trip | yes | no | no |

## 6. Sharing

### Travel Companions
- A user's profile holds a list of companions, keyed by email (`/me/companions`). Adding someone who has no account stores a `pending` companion. No email is required to be sent for the data model to work; the web app can show a copy-able sign-in link and an email can be added later.
- Creating a trip (`POST /trips`) adds every companion as an `editor` member (full edit), unless `private: true`. Companions without an account become `PENDING#` members and turn into real members at their first login (see 5). The write is one transaction with the trip rows (up to 100 items; more companions than 90 are rejected at add time).
- Adding a companion later does not change existing trips. Removing a companion also leaves existing trips as they are.
- Collaborators on any trip can be added and removed ad hoc: `POST /trips/{id}/members` (email, role), `PATCH` and `DELETE /trips/{id}/members/{userId}` (owner only; `userId` can be a pending email). A private trip can still get collaborators this way.
- Link invites (`/invites/{token}/accept`) stay for sharing outside email. They also require sign-in.

### Collaborators and links
- Roles for added collaborators: editor or viewer. Companions are editors.
- Share link: a read-only URL `https://<web>/s/<token>`. The token is 256 random bits, base64url. No login.
- Each link lists `sections`: `summary`, `lists`, `lodging`, `legs`, `days`, `skipped`, `destinations`. The server filters the response to only those sections. A hidden section is absent from the JSON, not just hidden in the UI. Hidden sections return 404 on their endpoints (for example `/shared/{token}/today` needs `days`).
- Shared responses never include user ids or emails, and never confirmation numbers when `lodging` or `legs` are shared (stripped server-side; confirmed with owners before the first release).
- Links can expire and can be revoked. A revoked token returns 404. Responses have `Cache-Control: private, no-store`.
- The "today" view: `GET /trips/{id}/today` (members) and `GET /shared/{token}/today` (read-only). The web app highlights today in the day list during the trip. "Today" uses the timezone of the current stop, else UTC.

## 7. Caching

Both caches are global rows in the same table, shared by all users and trips.

FX:
- Source: a free no-key API (default: [Frankfurter](https://frankfurter.dev), ECB data, daily). Fallback: [open.er-api.com](https://open.er-api.com). Not AI.
- Row `FX#<base>/<quote>#<date>`, TTL 7 days. The `fx-refresh` Lambda runs daily and stores rates for every currency in use. On a read miss, the API fetches once and writes (conditional put, so two requests do not both fetch).
- Rate is "1 destination unit = x home units", with `asOf` date.

Payment research:
- Row `PAY#<country>/INFO` with TTL about 1 year (`ttl = researchedAt + 365d`). DynamoDB TTL deletion can lag up to 48 hours, so readers also check `researchedAt` and treat older than 1 year as stale.
- Content is about the destination only, so it is shared across users and trips. The answer does not depend on the user's home country.
- A `pending` row with a short TTL (15 min) acts as a lock so only one research job runs per country.
- Advisory link: built, not researched. `https://travel.state.gov/...` plus country slug, from a static country table in the domain crate. Only shown when home country is US. Other home countries are a later extension.

Foreign means `stop.country != user.homeCountry`. The profile has homeCountry and homeCurrency. Without them, the destination section is empty.

## 8. AI research

- Choice: Amazon Bedrock. It stays inside the AWS accounts, uses IAM (no API keys to store), and bills to the same account.
- Web grounding: the research Lambda must not answer from model memory. It uses an agent loop with two tools: `search(query)` and `fetch(url)`. Search runs on a search API (default: Brave Search API, key in Secrets Manager). The model reads the fetched pages and returns JSON that matches `PaymentInfo`, with `sources[]` listing URLs it used. A result with no sources is rejected and retried once, then stored as `failed`.
- Model: a Claude model on Bedrock with tool use via the Converse API. Model ID is config, not code.
- Output is validated against the schema before it is stored. Card acceptance values are enums (widespread to rare, unknown). The prompt asks specifically about cash use and Visa, Mastercard and Amex.
- Cost control: one job per country per year, `refresh` endpoint rate limited (1 per 24h per country), and a per-account daily job cap.

## 9. Async flow

1. `POST /trips` writes the trip (and companion members unless private), then for each distinct foreign country in the stops with no fresh `PAY#` row, writes a `pending` lock row and sends an SQS message `{country}`. It returns 201 at once.
2. Adding or changing a stop's country does the same check.
3. The research Lambda (SQS trigger, batch size 1, DLQ after 3 tries) runs the grounded research and writes `PAY#<country>/INFO` with `status=ready` and TTL.
4. The client polls `GET /trips/{id}/destinations`. `payments.status` is `pending`, `ready` or `failed`. Polling every few seconds while pending is enough; no websockets.

## 10. Local development

- `docker-compose.yml` runs DynamoDB Local on `:8000`.
- `cargo run -p triplan-local` serves the same axum router as Lambda on `:3001`. Env: `DYNAMODB_ENDPOINT=http://localhost:8000`, `AUTH_MODE=dev`.
- The local server creates the table on start if it is missing.
- Research locally: an in-process queue replaces SQS. `RESEARCH_MODE=stub` returns canned data; `RESEARCH_MODE=bedrock` uses real AWS credentials.
- `npm run dev` in `web/` serves `:5173` and proxies `/api/*` to `:3001`.
- `make setup`, `make dev`, `make test`, `make build` at the root.

## 11. Repo layout and ownership

```
api/                  Rust workspace              owner: backend worker
  crates/domain/        models, validation, shared logic (no AWS, no HTTP)
  crates/lambda/        axum router (lib) + Lambda entrypoint (bootstrap bin)
  crates/local/         local server (binds the router to a port)
web/                  Vite + React + TypeScript   owner: frontend worker
infra/                CDK app (TypeScript)        owner: infra worker
.github/workflows/    CI/CD                       owner: infra worker
docs/                 DESIGN.md, openapi.yaml     change by PR with both sides' review
docker-compose.yml, Makefile, README.md           change by PR, small edits
```

Rules:
- Each worker edits only their directory. Cross-boundary needs go through `docs/openapi.yaml` first.
- API changes: edit `openapi.yaml` in a PR, then implement in `api/` and `web/` separately.
- Backend crates: the research and fx code live in new crates added under `api/crates/` (for example `research`, `fx`). The Lambda crate may have several `[[bin]]` targets.
- Web generates its API types from `openapi.yaml` (for example `openapi-typescript`) into `web/src/api/`. It never hand-copies types.
- Infra consumes the built Lambda zip from `api/target/lambda/...` (built by `cargo lambda` in CI). It does not build Rust itself.

## 12. CI/CD

- `ci.yml`: on pull request and push to main. Runs `make setup`, `make test`, `make build`.
- `deploy.yml`: after CI passes on main, deploy `dev` (account 111111111111) automatically. Prod (account TBD) deploys by manual approval through a GitHub `prod` environment.
- AWS access uses GitHub OIDC: an IAM role per account trusts `token.actions.githubusercontent.com` for `repo:rdbatch/triplan` and the matching environment. No long-lived keys.
- The CDK stack has a `stage` (`dev` or `prod`). Prod account ID comes from `PROD_ACCOUNT_ID` until it is known.

## 13. Open items

- Prod AWS account ID.
- Search API for grounding (Brave default, needs a key in each account).
- Advisory links for non-US home countries.
- Offline support for the mobile "today" view.
