# Observability

One CloudWatch dashboard per stage, `AdventureSketch-<stage>`, shows everything: research, FX, API, real users (RUM) and the AWS services. The link is the `DashboardUrl` stack output and appears in the Deploy job summary.

Code: `api/crates/metrics` (emits), `infra/lib/observability.ts` (dashboard, alarms, saved queries). RUM is created in `infra/lib/rum.ts` as app monitor `adventure-sketch-<stage>`; the dashboard refers to it by that name.

## How metrics are produced

CloudWatch Embedded Metric Format (EMF): the Lambda prints one JSON line, CloudWatch Logs turns it into metrics. No `PutMetricData` call, no extra latency. Namespace `AdventureSketch/<stage>` (`STAGE` env var; with no `STAGE`, such as local runs and unit tests, nothing is printed).

Rules, enforced in `adventure_sketch_metrics::Emf`:

- Dimension names must be in `ALLOWED_DIMS`: `Route`, `Outcome`, `Code`, `Country`, `Result`, `Tool`. Anything else is refused. Never an id, token, email or free text.
- Values are cut to 64 characters and limited to `[A-Za-z0-9 _./:{}-]`.
- `Route` is the matched template (`GET /trips/{tid}`), never the raw path. Share tokens never appear.
- The API line has `requestId`, `method`, `status` as plain fields (not dimensions). No headers, query, body or identity.
- API Gateway access logs use `$context.routeKey` (template), status, latencies, requestId. No path, IP or headers.

## Metrics catalogue (namespace `AdventureSketch/<stage>`)

Each metric name times each dimension set is one billed custom metric.

| Metric | Dimensions | Unit | Meaning |
|---|---|---|---|
| ResearchJobs | Outcome; Outcome+Country | Count | Jobs by outcome: `ok`, `failed`, `skipped_cached`, `duplicate` |
| ResearchFailures | Code | Count | Failed jobs by reason code: `sources_missing`, `sources_not_seen`, `bad_enum`, `no_content`, `bad_type`, `cut_off`, `other`, `budget`, `not_configured`, `model`, `store`, `daily_cap` |
| ResearchDurationMs | none | ms | Time of a job that ran |
| ResearchStarted | none | Count | Jobs that took a daily slot |
| DailyCapHit | none | Count | Jobs refused by the daily cap |
| ResearchToolCalls | Tool (`search`, `fetch`) | Count | Tool calls per job |
| ResearchInputTokens, ResearchOutputTokens | none | Count | Model tokens per job |
| SearchLatencyMs, FetchLatencyMs | none | ms | One sample per call |
| FetchFailures | none | Count | Failed page fetches |
| BedrockThrottles | none | Count | Throttled Converse calls |
| ResearchRequests | Outcome (`queued`, `already_fresh`, `rate_limited`, `error`) | Count | API asked for research |
| ExtractionRequests | Outcome (`ok`, `ocr_error`, `model_error`) | Count | Image extraction calls (OCR, then the vision model; `ocr_error` means the model was not called). Calls refused before the model (bad input, daily cap) are not counted. No image or extracted value is logged |
| ResearchCacheReads | Result (`hit`, `stale`, `miss`, `error`) | Count | API read of the research cache |
| BriefingJobs | Job (`money`, `customs_laws`, `getting_around`, `crime`, `weather`, `dish`, `holidays`); Outcome (`ready`, `failed`) | Count | Finished briefing jobs. The log line also carries `reason`, `scope`, `searches`, `fetches`, `inputTokens`, `outputTokens` |
| BriefingJobMs | none | ms | Time of a briefing job |
| BriefingFailures | Code (`sources_missing`, `sources_not_seen`, `no_content`, `no_data`, `bad_enum`, `bad_type`, `cut_off`, `other`, `budget`, `not_configured`, `model`, `store`) | Count | Failed briefing jobs by reason code (log field `job`) |
| BriefingRequests | Outcome (`queued`, `capped`) | Count | API started a briefing job, or the daily search cap refused it (log field `job`) |
| BackgroundRetries | Job (as `BriefingJobs`) | Count | Failed jobs the `research-retry` Lambda queued (every 30 min, back-off respected, at most 5 per run) |
| FailedSections, OldestFailureDays, BackgroundRetryCapped | none | Count, days, 0/1 | Per retry run: failed jobs now, longest continuous failure in days (`no_data` gaps not counted), 1 when the daily search cap stopped the run |
| FxRefresh | Result (`updated`, `unchanged`, `error`) | Count | Refresh results |
| FxRefreshDurationMs, FxSourceLatencyMs | none | ms | Refresh and source HTTP time |
| FxOnDemandFetches | none | Count | Refresh triggered by a read (rates missing or stale) |
| FxRateAgeHours | none | gauge | Age of stored rates. Emitted on every read and after every refresh, even a failed one |
| FxReads | Result (`cache`, `refreshed`, `stale_fallback`) | Count | Read path outcome. `stale_fallback` = served old rates |
| Requests | Route; none | Count | API requests |
| LatencyMs | Route; none | ms | API latency (use p50/p90/p99) |
| Status4xx, Status5xx | Route; none | Count | Published only when an error happens |
| ApiConflicts | none | Count | 409 responses (version conflicts) |
| ShareLinkAccesses | none | Count | `/shared/*` requests (count only) |
| ColdStarts | none | Count | First request of an API Lambda instance |
| DynamoThrottles | none | Count | DynamoDB throttle errors seen by the API |

Not created: per-user, per-trip or per-model metrics. Bedrock tokens and latency per model come from `AWS/Bedrock`. Lambda init duration is in the Lambda `REPORT` line (query `ApiColdStarts`).

## Dashboard `AdventureSketch-<stage>`

Top to bottom: title and docs link; alarm status of all Adventure Sketch alarms; key numbers (API 5xx rate, API p99, research failure rate, FX age, DLQ depth, RUM JS error rate, LCP p75, API Lambda errors); then sections Research, Briefing research, FX, API, Real users (RUM), Infrastructure (Lambda, DynamoDB, SQS, CloudFront, Cognito, Bedrock, AgentCore gateway).

Notes:

- CloudFront metrics exist only in `us-east-1`; those widgets read from there. There is no CloudFront alarm (an alarm cannot read another region).
- API Gateway HTTP APIs publish no throttle metric (429 is inside 4xx). Lambda throttles are on the dashboard.
- RUM widgets (`AWS/RUM`, `application_name = adventure-sketch-<stage>`) are empty until visitors load the web app.
- AgentCore gateway widgets use a metric search on `AWS/Bedrock-AgentCore` and fill in once the gateway has traffic.
- Cognito metrics show up after the first sign-in.

## Alarms

Names are `AdventureSketch-<stage>-<Name>`. They notify the SNS topic when `ALARM_EMAIL` is set; without it they only change state. Missing data does not breach, except `FxRefreshNotRunning`.

| Alarm | Fires when | What to do |
|---|---|---|
| ResearchFailureRate | over 50% of at least 3 research jobs failed in 1 h | Run `ResearchFailuresByCode`. `sources_*` = model output; `model`/`budget` = Bedrock or limits; `store` = DynamoDB |
| ResearchDlq | DLQ has 1+ message | A job failed 3 times. Read the DLQ message (country), check research logs, redrive after the fix |
| ResearchRuns | Research Lambda invocations in a day above 2x `DAILY_JOB_CAP` + `DAILY_SEARCH_CAP` | Cost guard. Look for a retry loop |
| ResearchDurationP90 | job p90 above 180 s for 1 h | Check `SearchLatencyMs`, `FetchLatencyMs`, Bedrock latency. Lambda timeout is 300 s |
| FxStale | stored rates older than 36 h | Run `FxRefreshes`. Source down or Lambda not running |
| FxRefreshNotRunning | no fx-refresh invocation for 2 days | Check the EventBridge rule `FxDaily` |
| FxRefreshErrors | an FX refresh failed | Source `open.er-api.com` down or bad payload. Reads serve old rates meanwhile |
| Api5xxRate | 5xx above 5% (20+ requests per 5 min), 2 of 3 periods | Run `ApiServerErrors`, then the Lambda logs for the requestId |
| ApiLatencyP99 | p99 above 5 s for 15 min | Run `ApiSlowestRequests`, check DynamoDB and cold starts |
| ApiLambdaErrors | 5+ API Lambda errors in 5 min | Lambda log group `/aws/lambda/adventure-sketch-<stage>-api` |
| ResearchLambdaErrors | 3+ in 15 min | SQS retries, then the DLQ |
| FxLambdaErrors | 1+ in 1 h | See FxRefreshErrors |
| LambdaThrottles | any throttle on api, research, fx-refresh | Check account concurrency (dev accounts can be as low as 10) |
| DynamoThrottles | throttled requests | On-demand table; look for a hot key |
| DynamoSystemErrors | DynamoDB 5xx | AWS side; check the Health Dashboard |
| BedrockThrottles | 3+ throttles in 15 min | Lower research `maxConcurrency` or request a quota increase |
| AgentCoreSearches | AgentCore searches in a day above `DAILY_SEARCH_CAP` (default 300) | AgentCore spend guard (about 7 USD per 1000 searches). The cap stops new briefing jobs; check for a retry loop |
| BriefingFailures | more than 10 failed briefing jobs in 1 h | Logs Insights on the research log group: `filter ispresent(BriefingJobs) and reason != "ok" | stats count() by reason`. Failed sections retry on the next read after the back-off, or by the `research-retry` Lambda |
| ResearchSectionFailingDays | `OldestFailureDays` above 3 | A section failed on every try for more than 3 days. Read the failed status rows (`RESEARCH#<scope>`, `reason`, `failingSince`) and the research log; operators can invalidate or refresh the key |
| ResearchRetryErrors | the `research-retry` Lambda errored | Scan or SQS error. The next run (30 min) tries again |

## Logs Insights saved queries

Prefix `AdventureSketch-<stage>/`: `ResearchFailuresByCode`, `ResearchJobsByCountry`, `ResearchSlowestJobs`, `ApiSlowestRequests`, `ApiServerErrors`, `ApiColdStarts`, `FxRefreshes`. Open them in CloudWatch, Logs Insights, Saved queries.

## Logs and tracing

- Every Lambda log group keeps logs 30 days in dev and 90 in prod (`logRetentionFor` in `observability.ts`). The API access log group is `/aws/vendedlogs/adventure-sketch-<stage>/api-access`, same retention.
- X-Ray active tracing is on for the api, research and fx-refresh Lambdas (free tier: 100,000 traces a month).
- Logs are JSON with `requestId`. Never log secrets, tokens, emails, trip content or request bodies.

## Cost notes

- About 30 metrics names; with dimensions, a quiet dev stage creates roughly 50 custom metrics and a busy one up to about 170 (API routes: 2 metrics per route; research: outcome x country). Custom metrics cost about 0.30 USD per metric per month (first 10 free), so about 12 to 50 USD a month. To cut cost, drop the `Route` dimension from `Requests` and `LatencyMs` in `api/crates/lambda/src/obs.rs`.
- Dashboard: 3 USD a month (first 3 dashboards free). Alarms: about 0.10 USD each, 0.30 for math alarms.
- Log ingestion: one EMF line of about 500 bytes per API request, billed as normal log data.
- EMF itself costs nothing beyond the log line.

## Adding a metric

Use `Emf::new().dim(..).group(&[&[..]]).metric(..).emit()`. Pick dimensions from `ALLOWED_DIMS`. Add the widget in `observability.ts` using the exact name, and a row in the catalogue above. Add a test with `capture_start()` / `capture_take()`.
