# Adventure Sketch Design

Adventure Sketch replaces the shared Google Doc a group uses to plan a trip: per-city lists (places, activities, food/drink, transit), a summary (cities and dates, lodging, travel legs, day-by-day plan, skipped list), plus foreign-country help (currency, FX, payment tips, travel advisory).

API contract: [openapi.yaml](openapi.yaml) is the single source of truth. Code follows it, not the other way round. Review decisions are tracked in [REVIEW-RESPONSE.md](REVIEW-RESPONSE.md).

## 1. Principles

- Flexible: only `Trip.name` is required. Every section is optional and can be empty.
- Collaborative: members with role owner or editor can edit everything. Edits merge per row and are version-checked.
- One API for every client (web now, mobile later). No web-only endpoints.
- Runs fully local (DynamoDB Local, local API server, Vite).
- Shared caches (FX, payment research) are global, not per user.
- Non-members get 404 for any trip resource. 403 only means "member, role too low".

## 2. Architecture

```
Web (React) / Mobile ──HTTPS──> API Gateway (HTTP API, Cognito JWT authorizer)
                                   │
                                   ▼
                          Lambda "api" (Rust, axum via lambda_http)
                           │        │               │
                           ▼        ▼               ▼
                       DynamoDB   SQS research   (FX read from FX#latest)
                       (1 table)   queue
                                   │
                                   ▼
Lambda "research" (Rust) ──> Bedrock + search/fetch tools ──> DynamoDB (cache)
EventBridge daily ──> Lambda "fx-refresh" ──> open.er-api.com ──> DynamoDB
```

- Web hosting: S3 + CloudFront. `/api/*` is routed to the API on the same domain (see 14).
- Routing and auth: API Gateway has `ANY /{proxy+}` with the JWT authorizer, plus explicit unauthenticated routes `GET /health`, `GET /meta/countries` and `GET /shared/{proxy+}`. These match `security: []` in openapi (infra tests that the lists agree). The Lambda also rejects a missing claim on every non-public path.
- `/shared/*` has API Gateway throttling and a per-IP WAF rate rule on the CloudFront distribution. A CloudFront web ACL must live in us-east-1, so the WAF is its own stack (`AdventureSketch<Stage>Waf`, cross-region references) next to the us-east-2 app stack; skip it with `-c waf=false`. No Lambda has reserved concurrency (it would fail in accounts with the default limit of 10). The research queue's event source caps parallel research runs at 2 (`maxConcurrency`) to bound Bedrock spend. Shared responses are `Cache-Control: private, no-store`. Request paths of `/shared/*` are never logged (the token is in the URL). The web `/s/*` page sends `Referrer-Policy: no-referrer`.
- Privacy policy: the public page `/privacy` (`web/src/pages/Privacy.tsx`, plain text, no login) states what the app collects and why. It is linked from the footer of every page except `/s/<token>`. `docs/PRIVACY.md` is the same text. Change both together.

## 3. Entity model

| Entity | Key fields |
|---|---|
| User | id (Cognito sub), email, displayName, homeCountry, homeCurrency, homeCityId, pictureData (stored upload), googlePicture (stored URL) |
| Trip | id, name, startDate?, endDate?, description?, coverColors? (one or two `#rrggbb`, the cover gradient; also on the trip list and share pages), private, ownerId, version |
| Member | tripId, userId, role (owner/editor/viewer), denormalized trip name, dates, cities, private |
| Pending member | tripId, id `pend_<ulid>`, email, role |
| Invite | id, token, tripId, email, role, expiresAt (single use, bound to one verified email) |
| Companion | ownerId, id `cmp_<ulid>`, email, userId? (set after first login), status active/pending |
| AutoAddOptOut | userId, ownerId (the user stopped being auto-added by that owner) |
| Stop (city) | id, version, name, country?, timezone?, cityId?, arrival/departure dates?, rank |
| Item | id, version, stopId, title, category, status, notes, url, skipReason, parentId?, rank |
| Lodging | id, version, stopId?, name, check-in/out date and time, confirmation |
| Leg | id, version, mode, from and to (each `{name, cityId?}`), departAt, departTz, arriveAt, arriveTz, carrier, number |
| Day | date, version, title, note |
| DayEntry | id, version, date, rank, time, title, links to item or leg |
| ShareLink | id, token hash, hint (last 4 of the token), tripId, sections[], expiresAt?, label |
| FX latest (global) | one item: base, asOf, rates map |
| PaymentInfo (global) | country, status, data, researchedAt, expiresAt, lockUntil |

Defaults: `Item.status=idea`, `Item.category=other`, `Leg.mode=other`, `Trip.private=false`.

Notes on the example doc (Australia.docx):
- "Skipped for timing" is an Item with `status=skipped` and a `skipReason`. The skipped section is a view, not a separate list.
- Nested bullets (Fitzroy > lane ways) use `Item.parentId`. The parent must be an item of the same stop and trip.
- "W Brisbane // 3 nights // 3pm in, 12pm out" is a Lodging. Nights are derived from dates.
- "DL318 BOS → LAX" is a Leg. Each end is a `Place`: `{name, cityId?}`. The web form has one typeahead per end: pick a city (`cityId` stored) or type any place (home, an airport, somewhere outside the trip).
- Leg migration: rows written before `from`/`to` hold `fromName`, `toName`, `fromStopId` and `toStopId`. They are mapped on read (nothing is rewritten until the next edit). A write with `from`/`to` replaces the old fields of that end; a write with only old fields (an old client) replaces `from`/`to` from them. The server keeps `fromName`/`toName` in step with `from.name`/`to.name` and sets `fromStopId`/`toStopId` to the trip stop an end matches: same `cityId` as the stop (its own, or the unique match used by the briefing), else the same name ignoring case and accents. An end outside the trip has no stop id.
- A Day's city is derived from the stop date ranges. It is not stored.
- Multi-country trips work because country and timezone live on each Stop.

Cross-trip references: every `stopId`, `parentId`, `itemId`, `legId`, `fromStopId`, `toStopId` in a request is checked to belong to the same trip. Otherwise 400.

Size caps (also in openapi as `maxLength`/`maxItems`): name/title 200, notes and description 5000, URL 2048, stops per trip 50, day entries per day 100, companions per user 25, members per trip 100, share links per trip 20. A trip stays far under the 1 MB query page and the 400 KB item limit.

Ordering: stops and items use `rank`, a lowercase base-36 string. Moving a row writes only that row, with a rank between its neighbours. A create without a rank appends. Clients never rewrite other rows. If two ranks collide, the server breaks ties by id.

## 4. DynamoDB single-table design

Table `adventure-sketch` (on-demand billing). Keys: `PK`, `SK`. GSI1B (keys `GSI1PK`, `GSI1SK`; my trips; the name changed from `GSI1` because DynamoDB cannot change a GSI's projection in place). GSI2: `GSI2PK`, `GSI2SK` (one generic lookup index: tokens and emails). Both project keys plus only the attributes listed below. Emails are lower-cased. TTL attribute: `ttl` (cleanup only; logic never depends on it).

| Item | PK | SK | Other |
|---|---|---|---|
| User | `USER#<uid>` | `PROFILE` | |
| Trip meta | `TRIP#<tid>` | `META` | version, private, ownerId |
| Member | `TRIP#<tid>` | `MEMBER#<uid>` | role, tripName, startDate, endDate, cities[], private; GSI1PK=`USER#<uid>`, GSI1SK=`<startDate or 0000-00-00>#<tid>`; GSI1B is queried descending, so dated trips come newest first and undated trips last |
| Invite | `TRIP#<tid>` | `INVITE#<id>` | tokenHash, email, role, expiresAt, usedAt; GSI2PK=`INVITE#<token-hash>`, GSI2SK=`INVITE`; ttl |
| Companion | `USER#<uid>` | `COMPANION#<cid>` | email, userId?, status; GSI2PK=`EMAIL#<email>`, GSI2SK=`COMPANION#<uid>` |
| Pending member | `TRIP#<tid>` | `PENDING#<pid>` | email, role; GSI2PK=`EMAIL#<email>`, GSI2SK=`TRIP#<tid>` |
| Opt-out | `USER#<uid>` | `OPTOUT#<ownerId>` | |
| Email index | `EMAIL#<email>` | `USER` | userId (conditional put at first login) |
| Stop | `TRIP#<tid>` | `STOP#<sid>` | version, rank |
| Item | `TRIP#<tid>` | `ITEM#<sid>#<iid>` | version, rank |
| Lodging | `TRIP#<tid>` | `LODGING#<lid>` | version |
| Leg | `TRIP#<tid>` | `LEG#<lid>` | version |
| Day | `TRIP#<tid>` | `DAY#<yyyy-mm-dd>` | version, title, note |
| Day entry | `TRIP#<tid>` | `DAY#<yyyy-mm-dd>#ENTRY#<eid>` | version, rank |
| ShareLink | `TRIP#<tid>` | `SHARE#<id>` | tokenHash, hint, sections, label, expiresAt, createdAt; GSI2PK=`SHARE#<token-hash>`, GSI2SK=`SHARE` |
| FX latest (global) | `FX` | `LATEST` | base, asOf, rates (map, about 5 KB) |
| Payment info (global) | `PAY#<country>` | `INFO` | status, data, researchedAt, expiresAt, lockUntil, ttl (old Money tab; read as a money fallback until removed) |
| Briefing research status (global) | `RESEARCH#<ISO2 or cityId>` | `<section>` or `holidays#<year>` | status (running/ready/failed), jobId, lockUntil, attempts, failedAt, reason, researchedAt, invalid. No content (content is in S3, 8a) |
| Extraction counter | `EXTRACT#<userId>` | `<yyyy-mm-dd>` (UTC) | count, version, ttl (2 days) |
| Briefing search budget | `RESEARCHCAP#<yyyy-mm-dd>` | `SEARCHES` | n (searches used today), ttl |

IDs are ULIDs, so lists sort by creation time. Tokens are stored as SHA-256 hashes only; the raw token is never stored. An invite token is returned once, by `createInvite`. A share link token and URL are returned once, by `createShareLink` (`ShareLinkCreated`); list and update return metadata only (id, label, sections, expiresAt, createdAt, `hint` = last 4 characters). A lost link cannot be recovered: revoke it and create a new one. The web app shows the new link in a one-time box ("copy now, it will not be shown again").

Note on the Day sort: `DAY#<date>` sorts before `DAY#<date>#ENTRY#...`, so one `begins_with("DAY#")` query returns days with their entries in order.

Access patterns:

| # | Pattern | Query |
|---|---|---|
| 1 | List my trips | GSI1B: `GSI1PK=USER#uid`, paged. The Member row holds name, dates, cities, private, role. No BatchGet. Order is upcoming first by start date. |
| 2 | Whole trip | Query `PK=TRIP#tid`, loop on `LastEvaluatedKey` |
| 3 | One section | Query `PK=TRIP#tid` with `begins_with(SK, "LEG#")` etc. |
| 4 | Items of one city | `begins_with(SK, "ITEM#<sid>#")` |
| 5 | Check role | GetItem `TRIP#tid/MEMBER#uid`. Missing means 404 |
| 6 | Resolve share link | GSI2: `GSI2PK=SHARE#hash` |
| 7 | Accept invite | GSI2: `GSI2PK=INVITE#hash` |
| 8 | FX | GetItem `FX/LATEST`, cross-compute any pair |
| 9 | Payment info | GetItem `PAY#country/INFO` |
| 10 | Delete trip | Page through `PK=TRIP#tid`. Delete SHARE and INVITE rows first, META last, so a half-deleted trip serves no links |
| 11 | List my companions | Query `PK=USER#uid`, `begins_with(SK, "COMPANION#")` |
| 12 | Companions to add on trip create | same as 11, minus those with an `OPTOUT#<owner>` row |
| 13 | Rows waiting for my email | GSI2: `GSI2PK=EMAIL#<email>` (eventually consistent, so repeat, see 5) |
| 14 | Trip members including pending | Query `PK=TRIP#tid`, `begins_with(SK, "MEMBER#")` and `"PENDING#"` |
| 15 | Who has me as companion | GSI2: `GSI2PK=EMAIL#<my email>`, `begins_with(GSI2SK, "COMPANION#")` |

Denormalization: stop writes update `cities[]` on all Member rows of the trip, and trip name/date/private edits update them too. Fan-out is at most 100 rows, written in chunks. A failed fan-out is repaired by a retry (the write is idempotent) and a daily check is not needed for v1.

Concurrency: every mutable row has `version`. Update requests carry the version they read. The write is conditional on it, increments it, and returns 409 on mismatch. Day entries are their own rows, so two editors on one day only conflict if they edit the same entry. List and trip responses include versions.

## 5. Auth

- Cognito user pool with **social login only**: Google first; Apple and Facebook later. No password sign-up. Sign-in uses the hosted UI with PKCE. Mobile uses the same pool.
- Clients send the Cognito **ID token** as `Authorization: Bearer`. The ID token holds `sub`, `email` and `email_verified`; the access token does not. The API Gateway JWT authorizer checks the issuer and sets the audience to the app client id (an ID token's `aud` is the client id).
- The Lambda reads `sub`, `email`, `email_verified` from the claims and creates the User row on first call.
- Authorization is in the Lambda: GetItem the Member row (pattern 5) and compare to the role the route needs. No row means 404. A row with too low a role means 403.
- Pre-sign-up trigger (owner: infra). When a federated user signs in with an email that already belongs to another Cognito user and `email_verified=true`, the trigger links the new identity to the existing user (`AdminLinkProviderForUser`), so one person has one `sub`. This keeps the `EMAIL#<email>/USER` conditional put from failing. Unverified emails are never linked.
- Backend rule: pending members, pending companions and invites resolve only when `email_verified=true`. Apple private-relay and unverified Facebook addresses never match. Gmail dots and plus aliases do not match each other (documented limit).
- First login or `GET /me` with a verified email: write `EMAIL#<email>/USER`, then query GSI2 by email. For each `PENDING#` row write a real `MEMBER#<uid>` row (with GSI1 keys and denormalized trip fields) and delete the pending row. For each `COMPANION#` row held by others set `userId` and `status=active`. Work is chunked (at most 25 rows per transaction) and idempotent. GSI2 is eventually consistent, so the resolve also runs on every `GET /me`, not only the first login.
- Account deletion: `DELETE /me` removes the user, memberships, companion rows and opt-outs, and deletes every trip the user owns. Required by Apple sign-in rules.
- Local dev bypass: the `local` crate injects a dev auth layer into the router; it accepts `Bearer dev:<userId>` and auto-creates the User. The shared router and the Lambda build contain no dev check and no `AUTH_MODE` env read. The web app has `VITE_AUTH_MODE=dev` to show a free-text user id input, since there is no user list endpoint.

Role matrix:

| Action | owner | editor | viewer |
|---|---|---|---|
| Read trip | yes | yes | yes |
| Edit any section | yes | yes | no |
| Create/revoke share links | yes | yes | no |
| Invite, change roles (editor or viewer), remove members, delete trip, change `private` | yes | no | no |
| Leave trip | no (delete instead) | yes | yes |

The owner role cannot be granted, changed or removed through the API. Ownership transfer is not supported yet.

## 6. Sharing

### Travel Companions
- A user's profile holds a list of companions keyed by email, with an opaque id (`cmp_<ulid>`) used in paths (`/me/companions`). Max 25.
- `addCompanion` returns only `{id, email, status:'added'}` whether or not an account exists. It never returns a name or account status, so it cannot be used to find accounts.
- Creating a trip adds every companion as an `editor` member, unless `private: true`. This auto-add is a product choice by the owner. Companions without an account become `PENDING#` members and turn real at first verified login. The write is chunked; the trip create itself is one transaction of at most 100 items (50 stops cap, 25 companions cap).
- A person can see who auto-adds them (`GET /me/added-by`) and opt out (`DELETE /me/added-by/{ownerId}`). The owner's list does not change and shows no signal. A person can leave any trip they joined (`POST /trips/{id}/leave`); the owner cannot leave.
- Adding a companion later does not change existing trips. Removing one also leaves existing trips as they are.
- Collaborators can be added ad hoc: `POST /trips/{id}/members` (email, role editor or viewer, owner only). `PATCH` changes role to editor or viewer. `DELETE /trips/{id}/members/{memberId}` removes. `memberId` is the user id, or `pend_<ulid>` for a pending member. No emails appear in paths.
- Link invites: `POST /trips/{id}/invites` creates a single-use token bound to one email, 7-day expiry. `GET /trips/{id}/invites` lists them and `DELETE .../{inviteId}` revokes. `POST /invites/{token}/accept` requires sign-in and the caller's verified email to equal the invite email, else 403. Expired or used: 410. The invite is marked used and the member row is created in one transaction.

### Share links
- A read-only URL `https://<web>/s/<token>`. The token is 256 random bits, base64url. No login. Max 20 per trip.
- Each link lists `sections`. The server builds the response from section-to-data rules and only emits shared keys. A hidden section is absent from the JSON and its endpoints return 404.
- Shared responses use their own types (`SharedStop`, `SharedItem`, `SharedLodging`, `SharedLeg`, `SharedDay`, `SharedDayEntry`, `SharedTrip`, `SharedTodayView`). They never contain user ids, emails, versions or `confirmation`.

Section-to-data map:

| Section | Data exposed |
|---|---|
| `summary` | trip name, dates, stops (`SharedStop`). |
| `lists` | items with status other than skipped, plus the stops they belong to (stop name, country, dates only) so they can be grouped. |
| `skipped` | items with status skipped, with `skipReason`. If `lists` is shared without `skipped`, skipped items are dropped and `skipReason` is removed. |
| `lodging` | lodgings without `confirmation`. |
| `legs` | legs without `confirmation`. |
| `days` | days and entries. `DayEntry.itemId` is kept only when `lists` or `skipped` is shared, `legId` only when `legs` is shared. |
| `briefing_transit`, `briefing_airport`, `briefing_crime`, `briefing_plugs`, `briefing_weather`, `briefing_customs`, `briefing_laws`, `briefing_holidays`, `briefing_dish` | `/shared/{token}/briefing`: for every stop, only the briefing sections the link lists (stored results from the research pool; a public read never starts research). No header: it holds the owner's home city and currency. Money is not shareable. |

Stops are exposed in full by `summary`. Without `summary`, `lists`, `skipped`, `days`, `lodging` and `legs` expose only the stops that something visible points at (a visible item, a day's stop, a lodging's stop, the stop a leg starts or ends at), reduced to name, country and dates, and any briefing section exposes all stops that way (the page names each city), so a link for one list does not reveal the whole route. Sections that carry ids of other objects (`lodging` with `stopId`, `legs` with `fromStopId` and `toStopId`, `days` with `itemId` and `legId`) expose those ids even when the object they name is hidden; the ids are opaque ULIDs and carry no data. Free-text `notes` fields are shared as written. The web app warns the owner of this when creating a link.

- Share page (`/s/<token>`): the trip name, then every city in date order with its name and dates, and below it one collapsible pane per ticked section that has content (lodging, lists, skipped, day by day, and the briefing sections). Panes are collapsed except the first pane of the first city; each title is a button (Enter and Space toggle it) and all content is plain text. With `legs`, travel legs sit between the cities in time order: a leg goes after the city it leaves (`fromStopId`), else before the city it arrives at (`toStopId`), else by its departure date; a leg that starts outside the trip and arrives at the first city comes before it, and a leg that leaves the last city for somewhere outside comes after it. Legs between the same two cities are ordered by `departAt`. Days that belong to no city show in an "Other days" list.
- `GET /shared/{token}/today` needs `days`. Every other field of `SharedTodayView` appears only when its section is shared (`stop`=summary, `lodging`=lodging, `legs`=legs).
- The removed section value `destinations` (the old money view) is ignored when an old link is read: the link keeps working with its other sections, and a new link cannot use it (400).
- Links can expire and can be revoked. A revoked token returns 404.
- The "today" view algorithm: take now in UTC (or `date`). Candidate stops have `arrival <= d+1day` and `departure >= d-1day`. Convert now to a candidate's timezone and pick the stop whose `[arrival, departure)` holds that local date; on a tie pick the later stop. A `tz` query parameter (from the client) overrides the stop zone. With no match, use the UTC date and no stop. Legs carry `departTz` and `arriveTz`, defaulting to the from/to stop's zone.

## 7. Caching

Both caches are global rows in the same table.

FX:
- Source: [open.er-api.com](https://open.er-api.com) (about 160 currencies, free, no key). It is the only source; Frankfurter covers too few currencies. Its terms require attribution, so `FxRate.source` carries the text and web shows it.
- One item `FX/LATEST` holds a map of rates against one base (USD) and `asOf`. The `fx-refresh` Lambda runs daily, does one call and overwrites the item. Any pair is cross-computed: `rate(base→quote) = rates[quote] / rates[base]`.
- If the item is missing (first deploy, local), the API fetches once and writes it. A conditional write on `asOf` prevents two writers from racing. No per-pair rows, no scan.
- Rate means "1 destination unit = x home units", with `asOf`.

Payment research:
- Row `PAY#<country>/INFO`. Logic uses explicit fields, not DynamoDB TTL (TTL deletion can lag 48 hours and DynamoDB Local does not run it). `ttl` is only for cleanup.
- `ready`: `expiresAt = researchedAt + 90d` (a poisoned page must not steer advice for a year). Readers treat a row past `expiresAt` as stale.
- `failed`: `expiresAt = now + 1h` so a failure does not block the country for long.
- `pending`: `lockUntil = now + 15min`. Starting research is a conditional put: `attribute_not_exists OR lockUntil < now` (and not a fresh ready row). Only one job per country runs.
- Job owner: the API writes a random `jobId` into the pending row (lock) and into the SQS message `{country, jobId}`. The worker flips `pending` to `running` with a conditional update on `jobId` (also allowed for `running` with an expired lock, a retry of a crashed run) and skips everything else (duplicate delivery, a job replaced by a refresh). `ready` and `failed` are written conditionally on the same `jobId`, so a stale job cannot overwrite. The daily job slot is taken when the claim is the first, so retries do not use a second one. The API reports `running` as `pending`.
- Content is about the destination only, shared across users and trips.
- Advisory link: built from a static table in the domain crate (country slug). Only shown when the home country is US. Other home countries are an open item.
- Foreign means `stop.country != user.homeCountry`. Without a homeCountry, `GET destinations` returns `needsHomeCountry: true` and no items, so web can prompt.
- Share viewers are anonymous: the shared briefing has no header and no home-relative data (no FX, no time difference), so it holds nothing about the owner.

Country data: the backend owns a static table (code, name, currencies, IANA timezones) in the domain crate. `GET /meta/countries` serves it (public, cacheable). It is the one source for country validation, `DestinationInfo.countryName` and `currency`, and the web pickers. Web picks a stop's `timezone` from `timezones` of the chosen country (fallback `Intl.supportedValuesOf('timeZone')`). A multi-currency country uses its first currency.

## 8. AI research

- Choice: Amazon Bedrock. It stays inside the AWS accounts, uses IAM (no API keys to store), and bills to the same account.
- Web grounding: the research Lambda must not answer from model memory. It runs an agent loop with two tools: `search(query)` (Amazon Bedrock AgentCore Web Search, an AWS-managed connector on an AgentCore Gateway in the same region, called with the Lambda role over SigV4; queries stay in AWS, $7 per 1,000) and `fetch(url)`. The model returns JSON that matches `PaymentInfo`, with `sources[]`. A result with no sources is rejected and retried once, then stored as `failed`.
- Model: Amazon Ergo-1.0 on Bedrock (default profile `us.amazon.ergo-1.0`, a reasoning model, 1.10 USD in / 3.30 USD out per 1M tokens, billed under Amazon Bedrock so the Bedrock budget alarm and AWS credits apply), tool use via the Converse API. Model ID is config (`BEDROCK_MODEL_ID`).
- Inputs and abuse: `country` must be in the country table and the trip must have a stop in it (stop writes check). Unknown codes never start a job.
- `fetch` tool rules (SSRF): http and https only, ports 80 and 443 only. Resolve DNS first and refuse private, loopback, link-local and metadata addresses (10/8, 172.16/12, 192.168/16, 127/8, 169.254/16, ::1, fc00::/7, fe80::/10), including after redirects (follow at most 3, re-check each). Also refuse the Lambda runtime API on 127.0.0.1:9001. Response size cap 1 MB, timeout 10 s, text content types only.
- Poisoning: fetched pages are untrusted and the result is cached for all users. Output is validated against a strict schema: enums for acceptance, length-limited strings (see openapi), unknown fields dropped, at most 10 sources. Web renders all text as plain text, never HTML or markdown.
- Cost control: one job per country per 90 days, `refresh` limited to 1 per 24h per country (a conditional put of a marker row, written only after the research lock was taken; a refused refresh restores the row), per job at most 8 search/fetch calls, 60k characters of page text, 150k input tokens and 40k output tokens (reasoning counts as output; 8192 per call) (both attempts of a job share one budget), a per-account daily job cap in code (default 20, one slot per job, not per retry), and a CloudWatch/Budgets alarm. The Lambda fails soft (status `failed`) when the search gateway or Bedrock access is missing.

## 8a. Destination briefing and the research pool

`GET /trips/{tid}/stops/{sid}/briefing` (any member) returns header facts and ten sections for one stop. The old member endpoints `GET /trips/{tid}/destinations` and the user refresh were removed once the web app moved to the briefing. `GET /shared/{token}/destinations` was removed with the money view of share links. `PaymentInfo` and `PAY#` rows stay as the briefing's money fallback (and the country research queued when a trip is created).

City identity: a city is `<ISO2>-<GeoNames id>` (`cityId`, for example `JP-1850147`), from the embedded GeoNames table (`cities.tsv`, regenerated by `api/crates/domain/scripts/gen_cities.py`). `Stop.cityId` is optional and validated (country must match; an unset country and timezone are filled from the city). A stop without one gets `needsCity: true` and no sections. Older stops get a `cityId` on read when `(name, country)` matches exactly one city; it is derived per read, never written back, so a read never conflicts with an editor.

Header only: `GET /trips/{tid}/briefing-headers` returns the header of every stop (no sections, no research read or started), for the Summary city cards. The header carries `stateOrProvince` (GeoNames admin1, also on `CitySuggestion`).

Profile picture: Cognito maps the Google `picture` claim. `GET /me` stores it as `googlePicture` (https only). `PUT /me/picture` stores an uploaded JPEG (at most 100 KB, 256 by 256, cropped by the web app) as a data URL in `pictureData`; `DELETE /me/picture` removes it. Output carries only `pictureUrl` (upload first, else Google) and `pictureCustom`, also on members and `added-by`. Web shows the initials circle when there is no picture or the image fails to load.

Profile: `homeCityId` (omit-safe on PUT). `GET /me` adds the read-only `homeCity` and `needsHomeCity`. Setting the city sets `homeCountry` (and `homeCurrency` unless sent). The home city is only used for the time difference.

Where each fact comes from (facts are never researched):

| Field | Source |
|---|---|
| country name, currency | country table (`countries.rs`) |
| language | static table (`facts.rs`) |
| city timezone | GeoNames tz of the city |
| hours from home | computed per request from the two IANA zones on the arrival date (and departure date when DST changes in between); never stored |
| FX | existing FX rates (`FX/LATEST`) |
| advisory link | fixed per-country table (US home country only), never model output |
| flag | vendored Commons SVGs with a committed licence table, served by `GET /meta/flags/<ISO2>.svg` |
| plugs, voltage, frequency | static table (`facts.rs`, IEC World Plugs) |
| holidays | Nager.Date public holiday API, cached per country per year |
| money, transit, airport, crime, customs, laws, weather, dish | AI research (section 8) |

Sections: country level = money, plugs, customs, laws, holidays; city level = transit, airport, crime, weather, dish. Each section has its own `status` (`pending`, `complete`, `failed`), `origin`, `researchedAt`, `sources`, and typed `data` (openapi `<Name>Data`). Crime and laws carry `checkOfficialSources: true`. Weather holds 12 months of climate normals (high, low, rainy days), plus the trip months. Holidays are filtered to the stop dates; a stay across New Year reads two year files.

Policy (domain crate, `pool.rs`, the same for every backend): a result older than 365 days is stale; it is still served (`stale: true`) while a new job runs. A failed key is not retried for 30 minutes; the wait doubles with each failure in a row (status row `failures`, reset on success) up to 24 hours, and is 7 days for `no_data` (no dataset covers the key). Reading a briefing and every stop write (create trip, add or change a stop) start jobs for keys that are missing, stale or failed past the cool-down. A scheduled job also retries failed keys that nobody reopens (see Background retry below). A key with a fresh result never starts a job, so user B reading Tokyo after user A costs nothing. Operators (Cognito group `operators`, `cognito:groups` claim) can refresh or invalidate one key (`/operator/research/...`); every call writes an audit log line. There is no user refresh.

Storage: content lives only in the private research bucket `adventure-sketch-<stage>-research-<account>-<region>` (S3-managed encryption, public access blocked, TLS only, RETAIN). One JSON file per result: `research/country/<ISO2>/<section>.json` (for `money`, `customs` and `laws`: `<section>@<HOME>.json`, see Home country), `research/city/<ISO2>-<geonameId>/<section>.json`, `research/country/<ISO2>/holidays-<year>.json`, each with `schemaVersion`, `key`, `data`, `researchedAt`, `model`, `sources`. Only the research Lambda can write (`s3:PutObject` on `research/*` plus a bucket policy that denies writes by anyone else); the API Lambda has `s3:GetObject` only. An S3 PUT replaces an object atomically, so a reader never sees a half-written file; two writers mean the last write wins. Old `PAY#` rows stay until the old Money tab is removed; nothing else of research lives in DynamoDB except the status rows.

Status and locks: one DynamoDB row per (scope, section) (section 4). A job takes its lock with one conditional update on the row of its first section (no row, not running, or `lockUntil` passed), so one key never has two jobs in flight; the SQS message carries the `jobId`, and a duplicate or replaced delivery is skipped. Order of a job: write the files, then flip the rows to `ready` (conditional on `jobId`). A reader that sees `researchedAt` on a row reads the file; with no row or an `invalid` row it treats the result as missing. Failed jobs keep the old `researchedAt`, so old data stays visible while the section shows the last failure.

Jobs (one SQS message each, same queue, `maxConcurrency` 2, no reserved concurrency): `money` (country), `customs_laws` (country, customs and laws share sources), `getting_around` (city, transit and airport), `crime`, `weather`, `dish` (city), and `holidays` per country and year (Nager.Date, no AI, no search; countries Nager.Date lacks come from the static table `api/crates/research/src/holidays.tsv`, today TW 2026-2027 from the DGPA office calendar; others fail `no_data`). A new city with a new country costs 6 AI jobs; a second city in a known country costs 4. Each AI job has at most 4 search/fetch calls, 80k input and 32k output tokens (16k per call; reasoning counts as output), one retry on invalid output inside the same budget. The retry may cite any page the first attempt saw; when the source list is still invalid on the last chance (second submit, or no tool call left) it is replaced by https pages the agent read, then https search hits. The daily budget is counted in searches (`DAILY_SEARCH_CAP`, default 300), not jobs: at the cap new jobs are refused (`Capped`, the section stays pending) until the next UTC day. The `AgentCoreSearches` alarm guards AgentCore spend.

Home country (decision 2026-12-11): research is a shared pool, so the frame of a text must not depend on who triggered it. Research once leaned on UK sources and told a US reader that a drink-driving limit was a fraction "of England". Rules:
- Every prompt bans a default home: facts about the destination come from its own official sources (government, local-language government pages where better, official tourism boards), in the units the destination uses; aggregator, forum and other-country pages are refused unless the destination is that country.
- Sections whose text compares with or advises for the reader's country are keyed by (place, home country ISO2): `money`, `customs`, `laws`. The prompt gets the viewer's home country and compares only where it helps, in that country's own standard (US: BAC 0.08%, mph, Fahrenheit, USD) and prefers the home country's embassy or foreign ministry travel pages for the destination. A Boston and a Chicago user share the `US` rows; a UK user has their own. A viewer without a home country gets the `neutral` variant (no comparison).
- Sections that do not depend on origin stay keyed by place only: `transit`, `airport`, `crime`, `weather`, `dish`, `holidays` (plugs are static). Crime and laws still carry `checkOfficialSources`.
- Storage: status row SK `<section>@<HOME|neutral>` (the job lock is `money@US` or `customs@US`); file `research/country/<ISO2>/<section>@<HOME|neutral>.json`. Rows and files of the old key scheme (no `@`) are never read again and are not deleted; the new key is simply missing, so the next briefing open researches it. No schema version change.
- Cost: one more `money` + `customs_laws` pair (2 AI jobs, about 6 to 8 searches) per (destination country, home country) not yet researched. A new home country costs 2 jobs for each destination country its travellers open, not 2 jobs once. City sections do not multiply.
- A stop write researches the home variant of the writer; a companion opening the briefing starts their own variant. A share link shows the variants of the trip owner's home country and never starts research.
- Operators: `invalidate` clears every home variant of a section; `refresh` restarts the neutral variant only (the operator endpoints carry no home).

Background retry: the Lambda `research-retry` runs every 30 minutes (EventBridge `rate(30 minutes)`). It scans the failed status rows, keeps the lock rows of jobs (first section; rows of the old key scheme are skipped), and for each whose back-off has passed (`pool.rs` `cooldown`: 30 min doubling to 24 h, 7 days for `no_data`) it calls the same `BriefingRequester.start` as the API: the per-key lock (a job in flight is never doubled), the daily search cap check, the SQS queue (`maxConcurrency` 2) and in the worker the per-job caps. At most `RETRY_MAX_PER_RUN` (5) jobs per run, oldest failure first, and it uses half of `DAILY_SEARCH_CAP`, so retries never use up the day for readers. Status rows carry `failingSince` (first failure since the last success). Metrics: `BackgroundRetries` by `Job`, `FailedSections`, `OldestFailureDays` (excludes `no_data`), `BackgroundRetryCapped`; alarm `ResearchSectionFailingDays` when a section has failed for more than 3 days. The scan reads the whole table (shortcut: fine while the table is small; switch to a sparse index when it passes about 100 MB).

Validation: every section has a strict schema (`api/crates/research/src/sections.rs`, same fields and caps as openapi). Unknown fields are dropped; strings lose control characters, HTML tags and URLs, and are cut at a sentence end; placeholders ("N/A", "TBD", lorem ipsum) count as missing; enums and number ranges must match; weather needs all 12 months once each. Sources must be https URLs the agent saw in a search result or fetched (`ssrf.rs` guards every fetch). Empty output fails with `no_content`. The failure code (`failureReason`) is stored on the status row and logged.

Local and tests: `RESEARCH_MODE=stub` uses `StubPool`, which stores canned data for every section at once (fixed data for Tokyo, Paris, Sao Paulo; generic for others). In the local server a dev user id starting with `operator` acts as an operator.

## 9. Async flow

1. `POST /trips` writes the trip (and companion members unless private), then for each distinct foreign country in the stops with no fresh `PAY#` row, takes the lock (see 7) and sends an SQS message `{country}`. It returns 201 at once.
2. Adding or changing a stop's country does the same check.
3. The research Lambda (SQS trigger, batch size 1, DLQ after 3 tries) runs the research and writes `PAY#<country>/INFO` with `status=ready` or `failed`.
4. The client polls `GET /trips/{id}/destinations`. `payments.status` is `pending`, `ready` or `failed`. Polling every few seconds while pending is enough.

## 10. Local development

- `docker-compose.yml` runs DynamoDB Local on `:8000`.
- `cargo run -p adventure-sketch-local` serves the same axum router as Lambda on `:3001`, with the dev auth layer injected (see 5). Env: `DYNAMODB_ENDPOINT=http://localhost:8000`.
- The local server creates the table on start if it is missing.
- Research locally: an in-process queue replaces SQS. `RESEARCH_MODE=stub` returns canned data; `RESEARCH_MODE=bedrock` uses real AWS credentials. FX needs internet or a stub item. With `bedrock`, briefing files go to `RESEARCH_DIR` (default `.research`, the local stand-in for the bucket; written via temp file and rename) and status rows to DynamoDB Local (or memory).
- Image extraction locally uses a stub extractor with canned lodging values; `RESEARCH_MODE=bedrock` calls the real model (`EXTRACT_MODEL_ID`).
- `npm run dev` in `web/` serves `:5173` and proxies `/api/*` to `:3001`, stripping `/api`. The API has no prefix.
- `make setup`, `make dev`, `make test`, `make build` at the root.
- Not testable locally: Cognito hosted UI and PKCE callback, Google OAuth client creation (a human puts id and secret in Secrets Manager before the first deploy), AgentCore web search, Bedrock model access. One manual login smoke test on `dev` covers Cognito.

## 11. Repo layout and ownership

```
api/                  Rust workspace              owner: backend worker
  crates/domain/        models, validation, country table (no AWS, no HTTP)
  crates/lambda/        axum router (lib) + bins api, research, research-retry, fx-refresh
  crates/local/         local server + dev auth layer
web/                  Vite + React + TypeScript   owner: frontend worker
infra/                CDK app (TypeScript)        owner: infra worker
.github/workflows/    CI/CD                       owner: infra worker
Makefile, docker-compose.yml, README.md           owner: infra worker
docs/                 DESIGN.md, openapi.yaml     owner: one contract owner per round
```

Rules:
- Each worker edits only their directory. Cross-boundary needs go through `docs/openapi.yaml` first.
- Shared files: the infra worker owns `Makefile`, `docker-compose.yml` and `README.md`. Others request changes with a comment on the infra worker's PR (or an issue); they do not edit these files.
- `docs/openapi.yaml` and `docs/DESIGN.md` have a single writer per round (the contract owner). Others request changes the same way.
- Backend crates: research and fx code can live in new crates under `api/crates/`. The Lambda crate has the `[[bin]]` targets listed in 14.
- Web generates API types from `openapi.yaml` (see 14). It never hand-copies types.
- Backend contract checks: see 14.

## 12. CI/CD

- `ci.yml`: on pull request and push to main. Runs `make setup`, builds the Lambdas (see 14), then `make test` and `make build`. It also runs `redocly lint docs/openapi.yaml` and the web `npm run gen` diff check.
- `deploy.yml` (infra owns it): runs only when started by hand (`gh workflow run Deploy -R rdbatch/adventure-sketch --ref main -f stage=dev`, or the Actions UI), after Build has passed on the chosen `main` commit (account from the `ACCOUNT_ID` secret of the GitHub environment). Steps: build Lambdas, `cdk deploy`, read CDK outputs, build web with the `VITE_*` values, sync to S3, invalidate CloudFront. To try a pull request on dev before merging, run it from the branch: `gh workflow run Deploy -R rdbatch/adventure-sketch --ref <branch> -f stage=dev`. It deploys the head of that branch from the successful Build of that exact commit (the pull request run counts; its artifacts are built from the branch merged into `main`, so merge `main` into the branch first), and only for `dev`; `prod` still needs `main`. The `dev` environment must allow the branch (README, GitHub settings). Prod uses the same manual run with stage `prod`, plus one approval through the GitHub `prod` environment, which has its own `ACCOUNT_ID`.
- AWS access uses GitHub OIDC: an IAM role per account trusts `token.actions.githubusercontent.com` for `repo:rdbatch/adventure-sketch` and the matching environment. No long-lived keys.
- The CDK stack has a `stage` (`dev` or `prod`). The app builds one stage per run: env `STAGE` and `ACCOUNT_ID`. All stages deploy to us-east-2 (see 15).

## 13. Open items

- Prod AWS account ID.
- Advisory links for non-US home countries.
- Offline support for the mobile "today" view.
- Soft delete (`deletedAt`, 30-day window) for stops and trips, so an auto-added editor cannot destroy a trip permanently. Parked by the owner for now; adding it later needs a `deletedAt` filter on every read.
- Ownership transfer, and what happens to a trip when its owner deletes the account (v1: the trip is deleted).
- Email notifications for invites and companions.

## 14. Build contracts

These are the hand-off points between the backend, web and infra workers.

### Lambda artifacts
| Bin | Purpose | Env vars |
|---|---|---|
| `api` | HTTP API (axum via `lambda_http`) | `TABLE_NAME`, `QUEUE_URL`, `RESEARCH_BUCKET`, `DAILY_SEARCH_CAP`, `EXTRACT_MODEL_ID` (default `us.amazon.nova-2-lite-v1:0`), `FX_BASE_URL` (default `https://open.er-api.com/v6`), `STAGE` |
| `research` | SQS consumer, Bedrock research, briefing jobs | `TABLE_NAME`, `RESEARCH_BUCKET`, `BEDROCK_MODEL_ID`, `AGENTCORE_GATEWAY_URL`, `AGENTCORE_REGION`, `DAILY_JOB_CAP`, `DAILY_SEARCH_CAP` |
| `research-retry` | every 30 min, retries failed research sections after their back-off | `TABLE_NAME`, `QUEUE_URL`, `DAILY_SEARCH_CAP`, `RETRY_MAX_PER_RUN` (default 5) |
| `fx-refresh` | daily FX refresh | `TABLE_NAME`, `FX_BASE_URL` |

- Build: `cargo lambda build --release --arm64` in `api/`. Output: `api/target/lambda/<bin>/bootstrap` for each bin (`api`, `research`, `research-retry`, `fx-refresh`).
- Runtime: `provided.al2023`, architecture arm64, handler `bootstrap`.
- Infra uses `Code.fromAsset('../api/target/lambda/<bin>')`. When that directory is absent, `cdk synth` uses a stub asset (an empty directory with a placeholder `bootstrap` file), so `make build` passes before the Lambdas exist. `deploy.yml` and CI build the Lambdas before synth, and `deploy.yml` fails if a stub would be deployed.
- The `api` Lambda reads no `AUTH_MODE`. Dev auth exists only in the `local` crate.

### Web
- Build-time variables: `VITE_API_BASE_URL` (default `/api`), `VITE_COGNITO_DOMAIN`, `VITE_COGNITO_CLIENT_ID`, `VITE_COGNITO_REDIRECT_URI`, `VITE_COGNITO_LOGOUT_URI`, `VITE_AUTH_MODE` (`dev` or `cognito`). `deploy.yml` fills them from CDK outputs.
- Types: `npm run gen` runs `openapi-typescript ../docs/openapi.yaml -o src/api/schema.d.ts`. CI runs it and fails on a git diff.
- Mocks: dev and tests use MSW (or Prism) built from `openapi.yaml`, so web works without the backend. `make test` runs web tests.
- The token sent is the Cognito ID token (see 5).

### Backend
- Contract tests: validate real responses of the local server against `openapi.yaml` (for example schemathesis or a Rust OpenAPI validator) in `cargo test` or CI, plus `redocly lint` in CI.
- `GET /meta/countries` and the country table live in the domain crate.

### CloudFront and API Gateway (infra)
- `/api/*` behavior: a CloudFront Function (viewer request) strips the `/api` prefix. Caching disabled. The origin request policy forwards `Authorization`. Allowed methods all.
- SPA fallback: a viewer-request function on the **default** (S3) behavior rewrites paths without a file extension to `/index.html`. Distribution-wide custom error responses (403/404 to index.html) are not used, so API 404s stay API 404s.
- API Gateway: `ANY /{proxy+}` with the JWT authorizer (audience = app client id), plus unauthenticated `GET /health`, `GET /meta/countries`, `GET /shared/{proxy+}` with throttling on `/shared/*`.
- Cognito: pre-sign-up trigger for linking by verified email (see 5).

## 15. Region

Owner decision: every deployment (dev and prod) runs in **us-east-2**.

- CDK: the stack `env.region` is `us-east-2` for both stages. Account comes from env `ACCOUNT_ID` with `STAGE`; in CI it is the `ACCOUNT_ID` secret of the GitHub environment. No account id is stored in the repo.
- GitHub OIDC: the IAM role in each account is created in us-east-2 context (IAM is global; the role trust and session use region us-east-2). `deploy.yml` sets `aws-region: us-east-2` in `configure-aws-credentials` and `AWS_REGION=us-east-2` / `AWS_DEFAULT_REGION=us-east-2`.
- Cognito: the user pool, hosted-UI domain and app client live in us-east-2. The domain is `https://<prefix>.auth.us-east-2.amazoncognito.com`, the issuer is `https://cognito-idp.us-east-2.amazonaws.com/<poolId>`. Callback and logout URLs are the CloudFront URL (and `http://localhost:5173` for dev). They feed `VITE_COGNITO_*` (see 14).
- Lambda, DynamoDB, SQS, API Gateway, Secrets Manager, EventBridge: all us-east-2. The local server uses `AWS_REGION=us-east-2` too.
- CloudFront is global. If a **custom domain** is used on CloudFront, its ACM certificate must be requested in **us-east-1** (a CloudFront rule), so the stack then needs a second, us-east-1 stack or a cross-region certificate construct. The default `*.cloudfront.net` domain needs none. No custom domain is planned yet; flag it if one is added. An API Gateway custom domain would use a us-east-2 certificate.
- Bedrock: the model is called through an **inference profile** available in us-east-2 (for example a `us.` cross-region profile), not a bare foundation-model ID. The model ID or profile ARN is config (`BEDROCK_MODEL_ID`). IAM must allow `bedrock:InvokeModel` on the profile and on the underlying models in every region the profile routes to. Model access must be enabled in the account.

## 16. City typeahead and dates
- `GET /meta/cities?q=<prefix>&limit=8` (signed in, `Cache-Control: private, max-age=86400`) searches a GeoNames cities15000 extract (about 30,700 cities in the supported countries, 0.8 MB, embedded in the Lambda binary, parsed once per cold start). Case and accent insensitive prefix match on the name or ascii name, ranked by population. Data CC BY 4.0, see README.
- A Stop has no region. Old rows with a `region` attribute are read as is (unknown attributes are ignored) and lose it on the next write.
- `GET /trips/{id}` adds a read-only `advisoryUrl` to each stop in a country other than the viewer's home country. It is never stored. The Summary tab shows it as "Travel advisory"; the Money tab no longer does.
- One `DateRange` component is used for trip dates, a city's arrive/depart and lodging check in/out.

## 17. Image extraction
`POST /extractions/{form}` fills a form from one image. The client sends the raw image (`image/png` or `image/jpeg`, the formats both Bedrock and Textract read; not `application/octet-stream`; the web app re-encodes a WebP file as JPEG) and gets `{form, fields}` back, where `fields` holds only the values that were found and passed validation. The web app uses it to prefill an entity form. The user reviews and saves as usual.
- **Schema registry.** `api/crates/domain/src/extract.rs` holds `form_schema(id)`. A `FormSchema` is a list of `FieldDef {key, description, kind}` with kinds `Text{max_len}`, `Date{after}`, `Time`, `Url` and `Enum`, plus an optional cross-field check. `lodging` is the first entry: name, address, checkInDate, checkOutDate, checkInTime, checkOutTime, confirmation, url and notes (not `stopId`).
- **Adding a form.** Add one `FormSchema` entry to `form_schema` and its id to the `form` enum of `ExtractionFormParam` in `docs/openapi.yaml`, then run `make gen`. No route, service or adapter change is needed.
- **Sanitizing.** `sanitize` keeps only keys of the schema whose value is a string that passes the field check (the validators of `validate.rs`: dates, times, http(s) URLs, length limits), replaces control characters with spaces and trims. Anything else is dropped, never an error. For `lodging` a check-out date before the check-in date is dropped.
- **Dates without a year.** Booking pages often print "1 MAR Mon" with no year. The tool schema tells the model to write `YYYY-MM-DD` only when the year is printed, else `--MM-DD`, each optionally followed by the weekday. `resolve_date` then picks the year: one that matches the weekday, closest to `near`. A printed year is never changed: a full date whose weekday disagrees is dropped (one of the two was misread), so the field stays empty for the user. A `Date{after}` field without a year takes the first fitting date on or after that other field (check-out after check-in, also over New Year). `near` is the optional `?near=` query value (the web app sends the trip start) or today (UTC).
- **Derived fields (web).** A `FieldSpec` may carry `fromFill(found)`, run when the image gave no value for that field and the field is empty. The lodging City select uses it: `stopForPlace` (`web/src/lib/trip.ts`) picks the trip stop whose name appears as whole words in the extracted address (case and accents ignored), skipping the first comma-separated part (the street). When the address ends with a country name from the country table, stops in other countries are left out. Only when the address names no stop is the extracted property name searched the same way. With several matches it takes the stop whose dates hold the check-in date, else the longest name, else none. The model's output is untrusted and the web app renders values as plain text.
- **Grounding (nothing invented).** A vision model can return values it believes rather than reads (a hotel web address that is not on the page). So every extraction also reads the image's printed text with Amazon Textract `DetectDocumentText`, an OCR service that only transcribes, and `ground` (`api/crates/domain/src/ground.rs`) drops each model value that is not in that text before `sanitize` runs. Text fields need every word printed (case, punctuation and accents ignored). A web address needs the address itself printed (scheme, `www.` and a trailing `/` ignored, line breaks joined), so a link shown only as "Visit website" never fills the field. A date needs its day and month printed (month as a number or English name) and its year when the model gave one. A time needs its minutes (unless `:00`) and its hour, as written or on a 12-hour clock. An empty field is preferred to a guessed one. The OCR text also goes to the model, inside `<untrusted_ocr>` tags (angle brackets removed, at most 12,000 characters), with the instruction to copy values as spelled there, which fixes misread digits. OCR runs first (6 s timeout); if it fails, the model is not called and the answer is 503.
- **Model call.** `ImageExtractor` is the domain port (`StubExtractor` for tests and local work). The adapter in `crates/research/src/extract.rs` calls Bedrock Converse with the image as an `Image` content block, a system prompt that treats the image as untrusted data, and one forced tool whose input schema is `to_json_schema(form)`, so the answer is structured JSON. `max_tokens` is 1024. Model id: `EXTRACT_MODEL_ID`, default `us.amazon.nova-2-lite-v1:0` (a vision-capable inference profile). The research model is not assumed to accept images.
- **Limits.** Image at most 3.5 MB (Bedrock accepts 3.75 MB per image) and the magic bytes must match the declared type. The route accepts a body up to 4 MB, while every other route keeps 256 KiB. Between 3.5 and 4 MB, and above 4 MB, the answer is 413 `payload_too_large` in the contract's error shape. At most 30 extractions per user and UTC day (counter row above, version-checked puts), then 429. All users together stop at $10 of model spend per UTC day, kept in the row `EXTRACTSPEND/<day>` (millionths of a dollar, TTL). Both counters use the store's atomic `add` (DynamoDB `UpdateItem ADD` with a condition), so parallel requests cannot lose writes or slip past a cap. Before each call the service reserves the most one call can cost (one Textract page, $0.0015, plus 10,000 input and 1,024 output tokens at the prices `EXTRACT_INPUT_USD_PER_MTOK` / `EXTRACT_OUTPUT_USD_PER_MTOK`, default Nova 2 Lite, 0.33 and 2.75, so about $0.006) and answers 503 `unavailable` when that would pass $10. After the call it corrects the reservation to the cost from the token usage Bedrock reports. Bedrock bills that usage even when the reply has no usable tool call, so such a reply counts as billed. A failed call (or one still running after 20 s, the Bedrock operation timeout) is 503 `unavailable` with a fixed message. A failure that Bedrock billed keeps the user's slot. One that was refused before the model ran (cost 0) or whose cost is unknown (a timeout) gives the slot back, at most 5 times per user and day (field `refunds` on the user's counter row). An unknown cost keeps its full reservation, so the cap errs high.
- **No storage.** The image exists only as the request body in Lambda memory. It is not written to DynamoDB, S3, disk or logs, and neither are the extracted values. The access log line holds the route, status and latency only. The response is `Cache-Control: private, no-store`. The only stored items are the two counter rows.
- **IAM.** The API Lambda may call `bedrock:InvokeModel` on the extraction inference profile and its foundation model only (the research Lambda keeps its own statement), and `textract:DetectDocumentText` (that action has no resource-level permissions, so `*`).
- **Metric.** `ExtractionRequests` by outcome, see `docs/OBSERVABILITY.md`.
