# Real user monitoring (CloudWatch RUM)

RUM shows what real users see: JavaScript errors, slow pages, failed API calls. It is on for dev. The web app starts it after first paint, only when the build has real RUM settings.

Where to look:
- **One dashboard** `AdventureSketch-<stage>` (CloudWatch > Dashboards): RUM metrics sit next to the API and research metrics.
- **RUM console** for one session at a time: CloudWatch > Application Signals > RUM > `adventure-sketch-<stage>`.

## What is collected

| Data | How | Detail |
|---|---|---|
| JS errors, unhandled rejections | automatic (`errors`) | message and short stack, as the browser reports them |
| Page views | `recordPageView` on every route change | route template: `/s/:token`, `/trips/:tripId/summary`, `/invite/:token` |
| Web vitals, navigation and resource timing | `performance` | LCP, CLS, INP, FID, TTFB, FCP. Resource URLs are off (`recordResourceUrl: false`) |
| Failed API calls (status 400+ or network error) | our own `com.amazon.rum.http_event` | method, template (`/api/trips/:tripId/stops/:stopId`), status. Successful calls are not sent |
| Custom events | `adventure-sketch.*` | `research_refresh_clicked`, `research_failed_shown`, `city_typeahead_no_results` (query length only), `date_range_picked`, `render_error` (error class, message cut to 80 chars with long id-like words masked, message length) |
| Session | cookie `cwr_s` | random session id, no user id |

The built-in `http` telemetry is not used: it records the full URL. Templates come from `web/src/rum/templates.ts`, which lists the known routes. Any path not in the list is sent as `/(other)`.

## What is NOT collected

User ids, emails, names, trip ids, share and invite tokens, query strings, hash, request or response bodies, trip content, free text typed by users, resource URLs. If the browser sends Do Not Track (`1`) or Global Privacy Control, RUM does not start at all.

Note: the browser itself adds the page `title` ("Adventure Sketch"), the user agent family and the country, as RUM always does.

## Cookie note

`allowCookies` is true so one visit keeps one session id (`cwr_s`, first party). It holds no user id. If the privacy policy needs consent for it, set `allowCookies: false` in `web/src/rum/index.ts`: every page load then counts as a new session.

## Sampling and cost

Cost is about $1 per 100,000 events. `rumSampleRate` is a CDK context value (`-c rumSampleRate=0.1`). Default 1.0 on dev, 0.1 on prod. The stack passes it to the web build as `RUM_SAMPLE_RATE`. X-Ray is off; `-c rumXRay=true` turns it on for the monitor config only (the client does not add trace headers).

## Infra

`infra/lib/rum.ts`: app monitor `adventure-sketch-<stage>` (domain = the CloudFront domain), Cognito identity pool for guests, a guest role with only `rum:PutRumEvents` on that monitor, and a retention setting on the log copy (30 days). Stack outputs: `RumAppMonitorId`, `RumRegion`, `RumIdentityPoolId`, `RumSampleRate`, `RumAppMonitorName`.
Deploy fills the web build placeholders `@@RUM_APP_MONITOR_ID@@`, `@@RUM_IDENTITY_POOL_ID@@`, `@@RUM_REGION@@`, `@@RUM_SAMPLE_RATE@@`. The CSP allows `connect-src` to `https://dataplane.rum.<region>.amazonaws.com` and `https://cognito-identity.<region>.amazonaws.com`. `aws-rum-web` is bundled, so `script-src` stays `'self'`.

## Metrics for the dashboard

Published to the namespace `AWS/RUM` by default, with no extra setup. Dimension `application_name` = `adventure-sketch-<stage>` (the app monitor name). Use these:

| Metric | Stat | Notes |
|---|---|---|
| `SessionCount` | Sum | new sessions |
| `PageViewCount` | Sum | |
| `JsErrorCount` | Sum | |
| `JsErrorCountPerSession` | Average | |
| `Http4xxCount`, `Http5xxCount` | Sum | from our failed-call events |
| `HttpStatusCodeCount` | Sum | extra dims `event_details.response.status`, `event_type` |
| `PerformanceNavigationDuration` | p50, p90 | ms |
| `WebVitalsLargestContentfulPaint` | p75 | ms |
| `WebVitalsInteractionToNextPaint` | p75 | ms |
| `WebVitalsCumulativeLayoutShift` | p75 | no unit |
| `WebVitalsFirstInputDelay` | p75 | ms |
| `NavigationFrustratedTransaction` | Sum | navigation over 8 s |
| `RumEventPayloadSize` | SampleCount | event volume, so cost |

Custom events are not metrics. Count them in Logs Insights on the log group `/aws/vendedlogs/RUMService_adventure-sketch-<stage><first 8 characters of the monitor id>` (filter on `event_type`).

## Turn it off

- Per user: Do Not Track or Global Privacy Control.
- Per build: leave the four `VITE_RUM_*` values empty (or the placeholders unreplaced). RUM does not start.
- In AWS: set `rumSampleRate` to `0`, or delete the `Rum` construct in `adventure-sketch-stack.ts`.
