import { App } from "aws-cdk-lib";
import { OidcStack } from "../lib/oidc-stack";
import { TriplanStack } from "../lib/triplan-stack";
import { WafStack } from "../lib/waf-stack";

const app = new App();
const region = "us-east-2";
// One stage and one account per invocation: STAGE (dev|prod) and ACCOUNT_ID (12 digits). In CI both come from the
// GitHub environment of the same name (secrets.ACCOUNT_ID); locally from your shell.
const stage = process.env.STAGE ?? "";
if (stage !== "dev" && stage !== "prod") throw new Error("STAGE must be 'dev' or 'prod'");
const account = process.env.ACCOUNT_ID ?? "";
if (!/^\d{12}$/.test(account)) throw new Error("ACCOUNT_ID must be set to the 12-digit AWS account id of the stage (env var; in CI the ACCOUNT_ID secret of the GitHub environment)");
const Stage = stage === "dev" ? "Dev" : "Prod";
const requireLambdas = app.node.tryGetContext("requireLambdas") === "true";
const alarmEmail = process.env.ALARM_EMAIL || undefined;
const bedrockModelId = process.env.BEDROCK_MODEL_ID || undefined;
// LAMBDA_RESERVED_CONCURRENCY=off: reserve none (for accounts whose Lambda concurrency limit is still 10).
const reserveConcurrency = process.env.LAMBDA_RESERVED_CONCURRENCY !== "off";
const existingProviderArn = process.env.GITHUB_OIDC_PROVIDER_ARN || undefined;

// WAF for CloudFront must be in us-east-1 (own stack). Disable with `-c waf=false` (no per-IP rate limit then).
const wafEnabled = app.node.tryGetContext("waf") !== "false";
const apiReservedConcurrency = ctxNum("apiReservedConcurrency");
const researchReservedConcurrency = ctxNum("researchReservedConcurrency");
function ctxNum(key: string): number | undefined {
  const v = app.node.tryGetContext(key);
  if (v === undefined) return undefined;
  const n = Number(v);
  if (!Number.isInteger(n) || n < 0) throw new Error(`context ${key} must be a non-negative integer`);
  return n;
}
function triplan(id: string, stage: "dev" | "prod", account: string) {
  const waf = wafEnabled
    ? new WafStack(app, `${id}Waf`, { stage, env: { account, region: "us-east-1" }, crossRegionReferences: true })
    : undefined;
  return new TriplanStack(app, id, {
    stage, env: { account, region }, requireLambdas, alarmEmail, bedrockModelId,
    apiReservedConcurrency, researchReservedConcurrency, reserveConcurrency,
    webAclArn: waf?.webAclArn, crossRegionReferences: wafEnabled,
  });
}

triplan(`Triplan${Stage}`, stage, account);
new OidcStack(app, `TriplanOidc${Stage}`, { stage, env: { account, region }, existingProviderArn });
