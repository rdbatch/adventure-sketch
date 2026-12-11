import { Duration } from "aws-cdk-lib";
import * as apigwv2 from "aws-cdk-lib/aws-apigatewayv2";
import * as cloudwatch from "aws-cdk-lib/aws-cloudwatch";
import * as cwActions from "aws-cdk-lib/aws-cloudwatch-actions";
import * as cloudfront from "aws-cdk-lib/aws-cloudfront";
import * as cognito from "aws-cdk-lib/aws-cognito";
import * as dynamodb from "aws-cdk-lib/aws-dynamodb";
import * as lambda from "aws-cdk-lib/aws-lambda";
import * as logs from "aws-cdk-lib/aws-logs";
import * as sns from "aws-cdk-lib/aws-sns";
import * as sqs from "aws-cdk-lib/aws-sqs";
import { Construct } from "constructs";

/** Log retention per stage. One place, used by every log group of the stack. */
export const logRetentionFor = (stage: string): logs.RetentionDays =>
  stage === "prod" ? logs.RetentionDays.THREE_MONTHS : logs.RetentionDays.ONE_MONTH;

/** Where the metric catalogue lives (linked from the dashboard). */
export const DOCS_URL = "https://github.com/rdbatch/adventure-sketch/blob/main/docs/OBSERVABILITY.md";

export interface ObservabilityProps {
  stage: "dev" | "prod";
  region: string;
  alarmTopic: sns.ITopic;
  /** Alarm actions are attached only when true (an alarm email is configured). */
  notify: boolean;
  apiFn: lambda.IFunction;
  researchFn: lambda.IFunction;
  retryFn: lambda.IFunction;
  fxFn: lambda.IFunction;
  table: dynamodb.ITable;
  queue: sqs.IQueue;
  dlq: sqs.IQueue;
  httpApi: apigwv2.IHttpApi;
  distribution: cloudfront.IDistribution;
  userPool: cognito.IUserPool;
  userPoolClientId: string;
  bedrockModelId: string;
  dailyJobCap: number;
  dailySearchCap: number;
}

/**
 * One dashboard `AdventureSketch-<stage>`, the alarms, and the Logs Insights queries. Metrics named here are produced by
 * `api/crates/metrics` (namespace `AdventureSketch/<stage>`), by AWS services, or by CloudWatch RUM (`AWS/RUM`, app monitor
 * `adventure-sketch-<stage>`, created in rum.ts by name only). Keep docs/OBSERVABILITY.md in sync.
 */
export class Observability extends Construct {
  public readonly dashboard: cloudwatch.Dashboard;
  public readonly alarms: cloudwatch.Alarm[] = [];
  public readonly dashboardUrl: string;

  constructor(scope: Construct, id: string, p: ObservabilityProps) {
    super(scope, id);
    const ns = `AdventureSketch/${p.stage}`;
    const rumApp = `adventure-sketch-${p.stage}`;
    const fiveMin = Duration.minutes(5);
    const hour = Duration.hours(1);
    const modelId = p.bedrockModelId.split("/").pop()!;

    // ---- metric helpers ----
    const custom = (name: string, dims: Record<string, string> | undefined, statistic: string, o: Partial<cloudwatch.MetricProps> = {}) =>
      new cloudwatch.Metric({
        namespace: ns, metricName: name, dimensionsMap: dims, statistic, period: fiveMin, ...o,
      });
    const rum = (name: string, statistic: string, o: Partial<cloudwatch.MetricProps> = {}) =>
      new cloudwatch.Metric({
        namespace: "AWS/RUM", metricName: name, dimensionsMap: { application_name: rumApp }, statistic, period: fiveMin, ...o,
      });
    const math = (expression: string, using: Record<string, cloudwatch.IMetric>, label: string, period = fiveMin) =>
      new cloudwatch.MathExpression({ expression, usingMetrics: using, label, period });
    /** Percentage of `part` in `whole` (both sparse: missing counts as 0; 0 when there is no traffic). */
    const rate = (part: cloudwatch.IMetric, whole: cloudwatch.IMetric, label: string, period = fiveMin) =>
      math("IF(w > 0, 100 * FILL(p, 0) / w, 0)", { p: part, w: whole }, label, period);

    const req = custom("Requests", undefined, "Sum");
    const e5 = custom("Status5xx", undefined, "Sum");
    const e4 = custom("Status4xx", undefined, "Sum");
    const lat = (stat: string, label?: string) => custom("LatencyMs", undefined, stat, { label: label ?? stat });
    const jobs = (outcome: string, period = fiveMin) => custom("ResearchJobs", { Outcome: outcome }, "Sum", { label: outcome, period });
    const fxResult = (r: string) => custom("FxRefresh", { Result: r }, "Sum", { label: r });
    const fxAge = custom("FxRateAgeHours", undefined, "Maximum", { period: hour, label: "FX age (hours)" });
    const rumJs = rum("JsErrorCount", "Sum");
    const rumViews = rum("PageViewCount", "Sum");
    const dlqDepth = p.dlq.metricApproximateNumberOfMessagesVisible({ period: fiveMin, statistic: "Maximum" });

    const fns: [string, lambda.IFunction][] = [["api", p.apiFn], ["research", p.researchFn], ["research-retry", p.retryFn], ["fx-refresh", p.fxFn]];
    const fnMetric = (name: string, stat: string, period = fiveMin) => fns.map(([label, f]) =>
      f.metric(name, { statistic: stat, period, label }));
    const ddbOps = ["GetItem", "PutItem", "UpdateItem", "DeleteItem", "Query", "TransactWriteItems", "TransactGetItems", "BatchWriteItem", "BatchGetItem"];
    const bedrock = (name: string, stat: string, label: string) => new cloudwatch.Metric({
      namespace: "AWS/Bedrock", metricName: name, dimensionsMap: { ModelId: modelId }, statistic: stat, period: fiveMin, label,
    });
    const cf = (name: string, stat: string, label: string) => new cloudwatch.Metric({
      namespace: "AWS/CloudFront", metricName: name, statistic: stat, period: fiveMin, label, region: "us-east-1",
      dimensionsMap: { DistributionId: p.distribution.distributionId, Region: "Global" },
    });
    const cog = (name: string, stat: string, label: string, extra: Record<string, string> = {}) => new cloudwatch.Metric({
      namespace: "AWS/Cognito", metricName: name, statistic: stat, period: Duration.hours(1), label,
      dimensionsMap: { UserPool: p.userPool.userPoolId, UserPoolClient: p.userPoolClientId, ...extra },
    });

    // ---- alarms ----
    const addAlarm = (name: string, o: {
      description: string; metric: cloudwatch.IMetric; threshold: number; periods?: number; datapoints?: number;
      op?: cloudwatch.ComparisonOperator; missing?: cloudwatch.TreatMissingData;
    }) => {
      const a = new cloudwatch.Alarm(this, name, {
        alarmName: `AdventureSketch-${p.stage}-${name}`,
        alarmDescription: `${o.description} Runbook: ${DOCS_URL}#alarms`,
        metric: o.metric,
        threshold: o.threshold,
        evaluationPeriods: o.periods ?? 1,
        datapointsToAlarm: o.datapoints,
        comparisonOperator: o.op ?? cloudwatch.ComparisonOperator.GREATER_THAN_OR_EQUAL_TO_THRESHOLD,
        treatMissingData: o.missing ?? cloudwatch.TreatMissingData.NOT_BREACHING,
      });
      if (p.notify) a.addAlarmAction(new cwActions.SnsAction(p.alarmTopic));
      this.alarms.push(a);
      return a;
    };

    const failed1h = jobs("failed", hour);
    const ok1h = jobs("ok", hour);
    /** Failed share of finished research jobs (ok + failed) in the last hour; 0 below `minJobs` jobs. */
    const failRate = (minJobs: number) => math(
      `IF((FILL(o, 0) + FILL(f, 0)) >= ${minJobs}, 100 * FILL(f, 0) / (FILL(o, 0) + FILL(f, 0)), 0)`,
      { o: ok1h, f: failed1h }, "failure rate %", hour);
    addAlarm("ResearchFailureRate", {
      description: "More than half of the research jobs in the last hour failed (at least 3 jobs).",
      metric: failRate(3),
      threshold: 50, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("ResearchDlq", {
      description: "A research message landed in the dead-letter queue.",
      metric: dlqDepth, threshold: 1,
    });
    addAlarm("ResearchRuns", {
      description: "Research (Bedrock) invocations per day above twice the payment job cap plus the briefing search cap: cost guard.",
      metric: p.researchFn.metricInvocations({ period: Duration.days(1), statistic: "Sum" }),
      threshold: p.dailyJobCap * 2 + p.dailySearchCap, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("AgentCoreSearches", {
      description: "AgentCore web searches per day above the briefing search cap: AgentCore spend guard (about 7 USD per 1000 searches).",
      metric: custom("ResearchToolCalls", { Tool: "search" }, "Sum", { period: Duration.days(1) }),
      threshold: p.dailySearchCap, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("BriefingFailures", {
      description: "More than 10 briefing research jobs failed in an hour.",
      metric: custom("BriefingJobs", { Outcome: "failed" }, "Sum", { period: hour }),
      threshold: 10, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("ResearchSectionFailingDays", {
      description: "A research section has failed on every try for more than 3 days (the background retry keeps trying; no_data gaps are not counted).",
      metric: custom("OldestFailureDays", undefined, "Maximum", { period: hour }),
      threshold: 3, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("ResearchRetryErrors", {
      description: "The research-retry Lambda failed (scan or queue error).",
      metric: p.retryFn.metricErrors({ period: hour }), threshold: 1,
    });
    addAlarm("ResearchDurationP90", {
      description: "Research job duration p90 above 180 s over an hour (Lambda timeout is 300 s).",
      metric: custom("ResearchDurationMs", undefined, "p90", { period: hour }),
      threshold: 180_000, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("FxStale", {
      description: "Stored FX rates are older than 36 hours.",
      metric: fxAge, threshold: 36, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("FxRefreshNotRunning", {
      description: "The daily fx-refresh Lambda was not invoked for two days.",
      metric: p.fxFn.metricInvocations({ period: Duration.days(1), statistic: "Sum" }),
      threshold: 1, periods: 2, op: cloudwatch.ComparisonOperator.LESS_THAN_THRESHOLD,
      missing: cloudwatch.TreatMissingData.BREACHING,
    });
    addAlarm("FxRefreshErrors", {
      description: "An FX refresh failed (source down or write error).",
      metric: fxResult("error").with({ period: hour }), threshold: 1,
    });
    addAlarm("Api5xxRate", {
      description: "API 5xx rate above 5% (at least 20 requests per 5 minutes), 2 of 3 periods.",
      metric: math("IF(w >= 20, 100 * FILL(p, 0) / w, 0)", { p: e5, w: req }, "5xx %"),
      threshold: 5, periods: 3, datapoints: 2, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("ApiLatencyP99", {
      description: "API latency p99 above 5 s for 3 periods of 5 minutes.",
      metric: lat("p99"), threshold: 5000, periods: 3, op: cloudwatch.ComparisonOperator.GREATER_THAN_THRESHOLD,
    });
    addAlarm("ApiLambdaErrors", {
      description: "API Lambda errors.", metric: p.apiFn.metricErrors({ period: fiveMin }), threshold: 5,
    });
    addAlarm("ResearchLambdaErrors", {
      description: "Research Lambda errors (SQS retries, then the DLQ).",
      metric: p.researchFn.metricErrors({ period: Duration.minutes(15) }), threshold: 3,
    });
    addAlarm("FxLambdaErrors", {
      description: "fx-refresh Lambda error.", metric: p.fxFn.metricErrors({ period: hour }), threshold: 1,
    });
    addAlarm("LambdaThrottles", {
      description: "Throttled invocations on the API, research or fx-refresh Lambda.",
      metric: math("a + r + f", {
        a: p.apiFn.metricThrottles({ period: fiveMin }), r: p.researchFn.metricThrottles({ period: fiveMin }),
        f: p.fxFn.metricThrottles({ period: fiveMin }),
      }, "throttles"),
      threshold: 1,
    });
    addAlarm("DynamoThrottles", {
      description: "DynamoDB throttled requests.",
      metric: p.table.metricThrottledRequestsForOperations({ operations: ddbOps.map((o) => o as dynamodb.Operation), period: fiveMin }),
      threshold: 1,
    });
    addAlarm("DynamoSystemErrors", {
      description: "DynamoDB system errors (5xx from the service).",
      metric: p.table.metricSystemErrorsForOperations({ operations: ddbOps.map((o) => o as dynamodb.Operation), period: fiveMin }),
      threshold: 1,
    });
    addAlarm("BedrockThrottles", {
      description: "Bedrock throttled the research agent 3 or more times in 15 minutes.",
      metric: custom("BedrockThrottles", undefined, "Sum", { period: Duration.minutes(15) }), threshold: 3,
    });
    // CloudFront publishes only in us-east-1, so it has dashboard widgets but no alarm (alarms cannot cross regions).

    // ---- dashboard ----
    const W = 24;
    const graph = (title: string, left: cloudwatch.IMetric[], o: Partial<cloudwatch.GraphWidgetProps> = {}) =>
      new cloudwatch.GraphWidget({ title, left, width: 8, height: 6, ...o });
    const num = (title: string, metrics: cloudwatch.IMetric[], o: Partial<cloudwatch.SingleValueWidgetProps> = {}) =>
      new cloudwatch.SingleValueWidget({ title, metrics, width: 3, height: 3, ...o });
    const text = (md: string, h = 1) => new cloudwatch.TextWidget({ markdown: md, width: W, height: h });

    this.dashboard = new cloudwatch.Dashboard(this, "Dashboard", {
      dashboardName: `AdventureSketch-${p.stage}`,
      defaultInterval: Duration.hours(6),
      periodOverride: cloudwatch.PeriodOverride.AUTO,
    });
    const d = this.dashboard;
    d.addWidgets(
      text(`# Adventure Sketch ${p.stage}: health at a glance\nOne dashboard for everything. Metrics catalogue, alarms and how to respond: [docs/OBSERVABILITY.md](${DOCS_URL}). Order: overview, research, FX, API, real users, then infrastructure.`, 2),
      new cloudwatch.AlarmStatusWidget({ title: "Alarms (all Adventure Sketch alarms)", alarms: this.alarms, width: W, height: 4 }),
    );
    d.addWidgets(
      num("API 5xx rate %", [rate(e5, req, "5xx %", Duration.hours(1))], { setPeriodToTimeRange: false }),
      num("API p99 latency ms", [lat("p99").with({ period: hour })]),
      num("Research failure rate %", [failRate(1)]),
      num("FX rate age (hours)", [fxAge]),
      num("Research DLQ depth", [dlqDepth.with({ period: hour })]),
      num("RUM JS error rate % of page views", [rate(rumJs.with({ period: hour }), rumViews.with({ period: hour }), "JS errors %", hour)]),
      num("RUM LCP p75 ms", [rum("WebVitalsLargestContentfulPaint", "p75", { period: hour })]),
      num("API Lambda errors (1h)", [p.apiFn.metricErrors({ period: hour })]),
    );

    // Research
    d.addWidgets(
      text("## Research\nAI payment research per country: queue, agent loop (search/fetch/Bedrock), outcomes. Jobs by outcome: `ok`, `failed`, `skipped_cached`, `duplicate`."),
      graph("Jobs by outcome", ["ok", "failed", "skipped_cached", "duplicate"].map((o) => jobs(o)), { stacked: true }),
      graph("Failures by code", ["sources_missing", "sources_not_seen", "bad_enum", "no_content", "bad_type", "cut_off", "other", "budget", "not_configured", "model", "store", "daily_cap"]
        .map((c) => custom("ResearchFailures", { Code: c }, "Sum", { label: c })), { stacked: true }),
      graph("Job duration (ms)", [custom("ResearchDurationMs", undefined, "p50"), custom("ResearchDurationMs", undefined, "p90"), custom("ResearchDurationMs", undefined, "Maximum")]),
      graph("Tool calls", [custom("ResearchToolCalls", { Tool: "search" }, "Sum", { label: "search" }), custom("ResearchToolCalls", { Tool: "fetch" }, "Sum", { label: "fetch" })], { stacked: true }),
      graph("Model tokens", [custom("ResearchInputTokens", undefined, "Sum", { label: "input" }), custom("ResearchOutputTokens", undefined, "Sum", { label: "output" })]),
      graph("Search and fetch latency (ms)", [custom("SearchLatencyMs", undefined, "p90", { label: "search p90" }), custom("FetchLatencyMs", undefined, "p90", { label: "fetch p90" }), custom("FetchFailures", undefined, "Sum", { label: "fetch failures" })]),
      graph("Started, daily cap hit, Bedrock throttles", [custom("ResearchStarted", undefined, "Sum", { label: "started" }), custom("DailyCapHit", undefined, "Sum", { label: "daily cap hit" }), custom("BedrockThrottles", undefined, "Sum", { label: "Bedrock throttles" })]),
      graph("Queue depth and oldest message age", [p.queue.metricApproximateNumberOfMessagesVisible({ statistic: "Maximum", label: "queue depth" })], {
        right: [p.queue.metricApproximateAgeOfOldestMessage({ statistic: "Maximum", label: "oldest age (s)" })],
      }),
      graph("DLQ depth", [dlqDepth.with({ label: "DLQ visible" })]),
      graph("Requests from the API and cache reads", ["queued", "already_fresh", "rate_limited", "error"].map((o) => custom("ResearchRequests", { Outcome: o }, "Sum", { label: o }))
        .concat(["hit", "stale", "miss"].map((r) => custom("ResearchCacheReads", { Result: r }, "Sum", { label: `read ${r}` })))),
    );

    // Briefing research (shared pool in S3; tokens and tool calls are in the Research graphs above)
    d.addWidgets(
      text("## Briefing research\nShared research pool of the destination briefing: one job per city or country group of sections. Searches count against `DAILY_SEARCH_CAP`."),
      graph("Briefing jobs by job", ["money", "customs_laws", "getting_around", "crime", "weather", "dish", "holidays"].map((j) => custom("BriefingJobs", { Job: j }, "Sum", { label: j })), { stacked: true }),
      graph("Briefing jobs by outcome, requests", [custom("BriefingJobs", { Outcome: "ready" }, "Sum", { label: "ready" }), custom("BriefingJobs", { Outcome: "failed" }, "Sum", { label: "failed" })]
        .concat(["queued", "capped"].map((o) => custom("BriefingRequests", { Outcome: o }, "Sum", { label: `requested ${o}` })))),
      graph("Background retries by job, failed sections", ["money", "customs_laws", "getting_around", "crime", "weather", "dish", "holidays"]
        .map((j) => custom("BackgroundRetries", { Job: j }, "Sum", { label: j, period: hour }))
        .concat([custom("FailedSections", undefined, "Maximum", { label: "failed sections now", period: hour })])),
      graph("Briefing job duration (ms)", [custom("BriefingJobMs", undefined, "p50"), custom("BriefingJobMs", undefined, "p90"), custom("BriefingJobMs", undefined, "Maximum")]),
      graph("Briefing failures by code", ["sources_missing", "sources_not_seen", "bad_enum", "no_content", "no_data", "bad_type", "cut_off", "other", "budget", "not_configured", "model", "store"]
        .map((c) => custom("BriefingFailures", { Code: c }, "Sum", { label: c })), { stacked: true }),
    );

    // FX
    d.addWidgets(
      text("## FX\nDaily rate refresh (03:15 UTC) and the read path. Age is hours since the stored rates were fetched."),
      num("Rates age (h)", [fxAge], { width: 4 }),
      graph("Rate age (hours)", [fxAge]),
      graph("Refresh results", ["updated", "unchanged", "error"].map(fxResult), { stacked: true }),
      graph("Refresh duration and source latency (ms)", [custom("FxRefreshDurationMs", undefined, "Maximum", { label: "refresh max" }), custom("FxSourceLatencyMs", undefined, "p90", { label: "source p90" })]),
      graph("Reads: cache, refreshed, stale fallback", ["cache", "refreshed", "stale_fallback"].map((r) => custom("FxReads", { Result: r }, "Sum", { label: r })), { stacked: true }),
      graph("On-demand fetches", [custom("FxOnDemandFetches", undefined, "Sum", { label: "on-demand" })]),
    );

    // API
    const apiLatency = [lat("p50"), lat("p90"), lat("p99")];
    d.addWidgets(
      text("## API\nOne EMF line per request, by route template (`GET /trips/{tid}`). 5xx and 4xx are published only when they happen."),
      graph("Requests", [req.with({ label: "requests" })]),
      graph("Latency p50 / p90 / p99 (ms)", apiLatency),
      graph("Errors 4xx / 5xx", [e4.with({ label: "4xx" }), e5.with({ label: "5xx" })]),
      graph("5xx rate %", [rate(e5, req, "5xx %")], { leftYAxis: { min: 0 } }),
      graph("Latency p99 by route group (ms)", ["GET /health", "GET /meta/countries", "GET /trips", "POST /trips", "GET /trips/{tid}", "GET /trips/{tid}/today", "GET /trips/{tid}/stops/{sid}/briefing", "GET /shared/{token}"]
        .map((r) => custom("LatencyMs", { Route: r }, "p99", { label: r }))),
      graph("Cold starts, conflicts (409), share-link accesses, Dynamo throttles", [
        custom("ColdStarts", undefined, "Sum", { label: "cold starts" }), custom("ApiConflicts", undefined, "Sum", { label: "409 conflicts" }),
        custom("ShareLinkAccesses", undefined, "Sum", { label: "share accesses" }), custom("DynamoThrottles", undefined, "Sum", { label: "Dynamo throttles" }),
      ]),
      graph("API Gateway: count, 4xx, 5xx", [
        new cloudwatch.Metric({ namespace: "AWS/ApiGateway", metricName: "Count", dimensionsMap: { ApiId: p.httpApi.apiId }, statistic: "Sum", period: fiveMin, label: "count" }),
        new cloudwatch.Metric({ namespace: "AWS/ApiGateway", metricName: "4xx", dimensionsMap: { ApiId: p.httpApi.apiId }, statistic: "Sum", period: fiveMin, label: "4xx" }),
        new cloudwatch.Metric({ namespace: "AWS/ApiGateway", metricName: "5xx", dimensionsMap: { ApiId: p.httpApi.apiId }, statistic: "Sum", period: fiveMin, label: "5xx" }),
      ]),
      graph("API Gateway latency (ms)", ["Latency", "IntegrationLatency"].map((n) =>
        new cloudwatch.Metric({ namespace: "AWS/ApiGateway", metricName: n, dimensionsMap: { ApiId: p.httpApi.apiId }, statistic: "p90", period: fiveMin, label: `${n} p90` }))),
    );

    // Real users (RUM)
    d.addWidgets(
      text(`## Real users (RUM)\nCloudWatch RUM app monitor \`${rumApp}\` (metric namespace AWS/RUM). Empty until real visitors load the web app.`),
      graph("Sessions and page views", [rum("SessionCount", "Sum", { label: "sessions" }), rumViews.with({ label: "page views" })]),
      graph("Page load time (ms)", [rum("PerformanceNavigationDuration", "p50", { label: "p50" }), rum("PerformanceNavigationDuration", "p90", { label: "p90" })]),
      graph("Web vitals: LCP and INP p75 (ms)", [rum("WebVitalsLargestContentfulPaint", "p75", { label: "LCP p75" }), rum("WebVitalsInteractionToNextPaint", "p75", { label: "INP p75" })]),
      graph("Web vitals: CLS p75", [rum("WebVitalsCumulativeLayoutShift", "p75", { label: "CLS p75" })]),
      graph("JS errors and rate", [rumJs.with({ label: "JS errors" })], { right: [rate(rumJs, rumViews, "JS errors % of page views")] }),
      graph("API calls seen by browsers: 4xx and 5xx", [rum("Http4xxCount", "Sum", { label: "4xx" }), rum("Http5xxCount", "Sum", { label: "5xx" })]),
      graph("Resource load time (ms)", [rum("PerformanceResourceDuration", "p90", { label: "p90" })]),
      graph("Apdex buckets", [rum("NavigationSatisfiedTransaction", "Sum", { label: "satisfied" }), rum("NavigationToleratedTransaction", "Sum", { label: "tolerated" }), rum("NavigationFrustratedTransaction", "Sum", { label: "frustrated" })], { stacked: true }),
    );

    // Infrastructure
    d.addWidgets(
      text("## Infrastructure\nAWS service metrics: Lambda, DynamoDB, SQS, CloudFront, Cognito, Bedrock, AgentCore."),
      graph("Lambda errors", fnMetric("Errors", "Sum")),
      graph("Lambda duration p90 (ms)", fnMetric("Duration", "p90")),
      graph("Lambda concurrent executions", fnMetric("ConcurrentExecutions", "Maximum")),
      graph("Lambda throttles", fnMetric("Throttles", "Sum")),
      graph("DynamoDB consumed capacity", [p.table.metricConsumedReadCapacityUnits({ period: fiveMin }), p.table.metricConsumedWriteCapacityUnits({ period: fiveMin })]),
      graph("DynamoDB throttled requests", [
        p.table.metricThrottledRequestsForOperations({ operations: ddbOps.map((o) => o as dynamodb.Operation), period: fiveMin, label: "throttled" }),
      ]),
      graph("DynamoDB system errors", [
        p.table.metricSystemErrorsForOperations({ operations: ddbOps.map((o) => o as dynamodb.Operation), period: fiveMin, label: "system errors" }),
      ]),
      graph("DynamoDB latency (ms)", ["GetItem", "PutItem", "UpdateItem", "Query", "TransactWriteItems"].map((op) =>
        p.table.metricSuccessfulRequestLatency({ dimensionsMap: { TableName: p.table.tableName, Operation: op }, period: fiveMin, label: op }))),
      graph("SQS: sent, received, deleted", [
        p.queue.metricNumberOfMessagesSent({ label: "sent" }), p.queue.metricNumberOfMessagesReceived({ label: "received" }), p.queue.metricNumberOfMessagesDeleted({ label: "deleted" }),
      ]),
      graph("CloudFront requests (us-east-1)", [cf("Requests", "Sum", "requests")]),
      graph("CloudFront error rate % (us-east-1)", [cf("4xxErrorRate", "Average", "4xx"), cf("5xxErrorRate", "Average", "5xx")], { region: "us-east-1" }),
      graph("Cognito sign-ins and federation (Google)", [
        cog("SignInSuccesses", "Sum", "sign-in ok"), cog("TokenRefreshSuccesses", "Sum", "token refresh ok"),
        cog("FederationSuccesses", "Sum", "federation ok", { IdentityProvider: "Google" }),
      ]),
      graph("Cognito failures (sample count minus sum)", [
        math("sn - sok", { sn: cog("SignInSuccesses", "SampleCount", "n"), sok: cog("SignInSuccesses", "Sum", "ok") }, "sign-in failed", hour),
        math("fn - fok", { fn: cog("FederationSuccesses", "SampleCount", "n", { IdentityProvider: "Google" }), fok: cog("FederationSuccesses", "Sum", "ok", { IdentityProvider: "Google" }) }, "federation failed", hour),
      ]),
      graph("Bedrock invocations and throttles", [bedrock("Invocations", "Sum", "invocations"), bedrock("InvocationThrottles", "Sum", "throttles"), bedrock("InvocationClientErrors", "Sum", "client errors")]),
      graph("Bedrock latency (ms)", [bedrock("InvocationLatency", "p50", "p50"), bedrock("InvocationLatency", "p90", "p90")]),
      graph("Bedrock tokens", [bedrock("InputTokenCount", "Sum", "input"), bedrock("OutputTokenCount", "Sum", "output")]),
      new cloudwatch.GraphWidget({
        title: "AgentCore gateway (web search): invocations, throttles, errors", width: 8, height: 6,
        left: [
          new cloudwatch.MathExpression({ expression: "SEARCH('{AWS/Bedrock-AgentCore,Operation} MetricName=\"Invocations\"', 'Sum', 300)", label: "", period: fiveMin }),
          new cloudwatch.MathExpression({ expression: "SEARCH('{AWS/Bedrock-AgentCore,Operation} MetricName=\"Throttles\"', 'Sum', 300)", label: "", period: fiveMin }),
          new cloudwatch.MathExpression({ expression: "SEARCH('{AWS/Bedrock-AgentCore,Operation} MetricName=\"SystemErrors\"', 'Sum', 300)", label: "", period: fiveMin }),
        ],
      }),
    );

    // ---- Logs Insights saved queries ----
    const q = (name: string, fn: lambda.IFunction, query: string) => new logs.CfnQueryDefinition(this, name, {
      name: `AdventureSketch-${p.stage}/${name}`,
      queryString: query,
      logGroupNames: [`/aws/lambda/${fn.functionName}`],
    });
    q("ResearchFailuresByCode", p.researchFn, "fields @timestamp, Code\n| filter ispresent(ResearchFailures)\n| stats count(*) as failures by Code\n| sort failures desc");
    q("ResearchJobsByCountry", p.researchFn, "fields Outcome, Country\n| filter ispresent(ResearchJobs)\n| stats count(*) as jobs by Country, Outcome\n| sort jobs desc");
    q("ResearchSlowestJobs", p.researchFn, "fields @timestamp, @requestId, ResearchDurationMs, Country, Outcome\n| filter ispresent(ResearchDurationMs)\n| sort ResearchDurationMs desc\n| limit 20");
    q("ApiSlowestRequests", p.apiFn, "fields @timestamp, requestId, Route, status, LatencyMs\n| filter ispresent(LatencyMs)\n| sort LatencyMs desc\n| limit 50");
    q("ApiServerErrors", p.apiFn, "fields @timestamp, requestId, Route, status, LatencyMs\n| filter status >= 500\n| sort @timestamp desc\n| limit 100");
    q("ApiColdStarts", p.apiFn, "filter @type = \"REPORT\" and ispresent(@initDuration)\n| fields @timestamp, @requestId, @initDuration, @duration, @maxMemoryUsed\n| sort @initDuration desc\n| limit 50");
    q("FxRefreshes", p.fxFn, "fields @timestamp, Result, FxRefreshDurationMs, FxSourceLatencyMs\n| filter ispresent(FxRefresh) or ispresent(FxSourceLatencyMs)\n| sort @timestamp desc\n| limit 50");

    this.dashboardUrl = `https://${p.region}.console.aws.amazon.com/cloudwatch/home?region=${p.region}#dashboards:name=AdventureSketch-${p.stage}`;
  }
}
