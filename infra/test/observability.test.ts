import { App } from "aws-cdk-lib";
import { Match, Template } from "aws-cdk-lib/assertions";
import { AdventureSketchStack } from "../lib/adventure-sketch-stack";

const env = { account: "111111111111", region: "us-east-2" };
const build = (stage: "dev" | "prod" = "dev", extra = {}) =>
  Template.fromStack(new AdventureSketchStack(new App(), "T", { stage, env, ...extra }));

const dashboardBody = (t: Template) => {
  const d: any = Object.values(t.findResources("AWS::CloudWatch::Dashboard"))[0];
  return JSON.stringify(d.Properties.DashboardBody);
};

describe("observability (dev)", () => {
  const t = build("dev", { alarmEmail: "a@example.com" });

  test("one dashboard named AdventureSketch-dev with the sections in order", () => {
    t.resourceCountIs("AWS::CloudWatch::Dashboard", 1);
    t.hasResourceProperties("AWS::CloudWatch::Dashboard", { DashboardName: "AdventureSketch-dev" });
    const body = dashboardBody(t);
    const at = (s: string) => body.indexOf(s);
    const order = ["health at a glance", "## Research", "## FX", "## API", "## Real users (RUM)", "## Infrastructure"].map(at);
    expect(order.every((i) => i > 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
    expect(body).toContain("docs/OBSERVABILITY.md");
    expect(body).toContain("alarm");
  });

  test("widgets use the metric names the code emits, and the RUM monitor by name", () => {
    const body = dashboardBody(t);
    for (const m of [
      "ResearchJobs", "ResearchFailures", "ResearchDurationMs", "ResearchToolCalls", "ResearchInputTokens", "ResearchOutputTokens",
      "SearchLatencyMs", "FetchLatencyMs", "BedrockThrottles", "DailyCapHit", "ResearchStarted", "ResearchCacheReads",
      "FxRefresh", "FxRefreshDurationMs", "FxSourceLatencyMs", "FxRateAgeHours", "FxReads", "FxOnDemandFetches",
      "Requests", "LatencyMs", "Status5xx", "Status4xx", "ColdStarts", "ApiConflicts", "ShareLinkAccesses", "DynamoThrottles",
      "JsErrorCount", "PageViewCount", "WebVitalsLargestContentfulPaint", "WebVitalsInteractionToNextPaint",
      "WebVitalsCumulativeLayoutShift", "PerformanceNavigationDuration", "Http5xxCount", "SessionCount",
    ]) expect(body).toContain(`\\"${m}\\"`);
    expect(body).toContain("AdventureSketch/dev");
    expect(body).toContain("adventure-sketch-dev"); // RUM application_name, by name
    expect(body).toContain("AWS/RUM");
    expect(body).toContain("AWS/Bedrock");
    expect(body).toContain("us.amazon.ergo-1.0");
    expect(body).toContain("us-east-1"); // CloudFront metrics live there
  });

  test("alarms exist, notify the SNS topic, and sparse metrics do not breach on missing data", () => {
    const alarms = Object.values(t.findResources("AWS::CloudWatch::Alarm")) as any[];
    const names = alarms.map((a) => a.Properties.AlarmName).sort();
    for (const n of ["ResearchFailureRate", "ResearchDlq", "ResearchDurationP90", "FxStale", "FxRefreshNotRunning", "FxRefreshErrors",
      "Api5xxRate", "ApiLatencyP99", "ApiLambdaErrors", "LambdaThrottles", "DynamoThrottles", "DynamoSystemErrors", "BedrockThrottles"]) {
      expect(names).toContain(`AdventureSketch-dev-${n}`);
    }
    for (const a of alarms) {
      expect(a.Properties.AlarmActions).toHaveLength(1);
      if (a.Properties.AlarmName !== "AdventureSketch-dev-FxRefreshNotRunning") expect(a.Properties.TreatMissingData).toBe("notBreaching");
    }
    t.hasResourceProperties("AWS::CloudWatch::Alarm", { AlarmName: "AdventureSketch-dev-FxRefreshNotRunning", TreatMissingData: "breaching" });
    const stale = alarms.find((a) => a.Properties.AlarmName === "AdventureSketch-dev-FxStale");
    expect(stale.Properties.Threshold).toBe(36);
    expect(JSON.stringify(stale.Properties)).toContain("FxRateAgeHours");
    expect(JSON.stringify(stale.Properties)).toContain("AdventureSketch/dev");
  });

  test("failed research sections: background retry metrics, alarm after 3 days, retry Lambda errors", () => {
    const body = dashboardBody(t);
    for (const m of ["BackgroundRetries", "FailedSections"]) expect(body).toContain(`\\"${m}\\"`);
    const alarms = Object.values(t.findResources("AWS::CloudWatch::Alarm")) as any[];
    const old = alarms.find((a) => a.Properties.AlarmName === "AdventureSketch-dev-ResearchSectionFailingDays");
    expect(old.Properties).toMatchObject({ MetricName: "OldestFailureDays", Threshold: 3, TreatMissingData: "notBreaching", Statistic: "Maximum" });
    expect(alarms.map((a) => a.Properties.AlarmName)).toContain("AdventureSketch-dev-ResearchRetryErrors");
  });

  test("no alarm actions without an alarm email", () => {
    const alarms = Object.values(build().findResources("AWS::CloudWatch::Alarm")) as any[];
    expect(alarms.length).toBeGreaterThan(10);
    for (const a of alarms) expect(a.Properties.AlarmActions).toBeUndefined();
  });

  test("Logs Insights queries and dashboard output", () => {
    const q = Object.values(t.findResources("AWS::Logs::QueryDefinition")) as any[];
    expect(q.map((x) => x.Properties.Name)).toEqual(expect.arrayContaining(["AdventureSketch-dev/ResearchFailuresByCode", "AdventureSketch-dev/ApiSlowestRequests"]));
    expect(t.toJSON().Outputs).toHaveProperty("DashboardUrl");
  });

  test("active X-Ray tracing on api, research and fx-refresh; retention set on every Lambda log group", () => {
    for (const n of ["api", "research", "research-retry", "fx-refresh"]) {
      t.hasResourceProperties("AWS::Lambda::Function", { FunctionName: `adventure-sketch-dev-${n}`, TracingConfig: { Mode: "Active" } });
    }
    const lr = Object.values(t.findResources("Custom::LogRetention")) as any[];
    expect(lr).toHaveLength(5); // api, research, research-retry, fx-refresh, pre-signup
    for (const r of lr) expect(r.Properties.RetentionInDays).toBe(30);
  });

  test("API access log has the route key, no raw path, retention, and a stage-scoped name", () => {
    t.hasResourceProperties("AWS::Logs::LogGroup", { LogGroupName: "/aws/vendedlogs/adventure-sketch-dev/api-access", RetentionInDays: 30 });
    const stage: any = Object.values(t.findResources("AWS::ApiGatewayV2::Stage"))[0];
    const fmt = stage.Properties.AccessLogSettings.Format;
    expect(fmt).toContain("$context.routeKey");
    for (const bad of ["$context.path", "$context.requestPath", "$context.identity", "$request", "Authorization"]) expect(fmt).not.toContain(bad);
    t.hasResourceProperties("AWS::Lambda::Function", { FunctionName: "adventure-sketch-dev-api", Environment: { Variables: Match.objectLike({ STAGE: "dev" }) } });
  });
});

test("prod keeps logs for 90 days", () => {
  const lr = Object.values(build("prod").findResources("Custom::LogRetention")) as any[];
  for (const r of lr) expect(r.Properties.RetentionInDays).toBe(90);
});
