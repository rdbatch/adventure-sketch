import { App } from "aws-cdk-lib";
import { OidcStack } from "../lib/oidc-stack";
import { TriplanStack } from "../lib/triplan-stack";
import { WafStack } from "../lib/waf-stack";

const app = new App();
const region = "us-east-2";
const DEV_ACCOUNT = "111111111111";
const requireLambdas = app.node.tryGetContext("requireLambdas") === "true";
const alarmEmail = process.env.ALARM_EMAIL || undefined;
const bedrockModelId = process.env.BEDROCK_MODEL_ID || undefined;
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
    apiReservedConcurrency, researchReservedConcurrency,
    webAclArn: waf?.webAclArn, crossRegionReferences: wafEnabled,
  });
}

triplan("TriplanDev", "dev", DEV_ACCOUNT);
new OidcStack(app, "TriplanOidcDev", { stage: "dev", env: { account: DEV_ACCOUNT, region }, existingProviderArn });

// Prod exists only once the account id is known. Without PROD_ACCOUNT_ID nothing prod is synthesized or deployable.
const prodAccount = process.env.PROD_ACCOUNT_ID;
if (prodAccount) {
  if (!/^\d{12}$/.test(prodAccount)) throw new Error("PROD_ACCOUNT_ID must be a 12-digit account id");
  triplan("TriplanProd", "prod", prodAccount);
  new OidcStack(app, "TriplanOidcProd", { stage: "prod", env: { account: prodAccount, region } });
}
