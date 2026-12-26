import { App } from "aws-cdk-lib";
import { OidcStack } from "../lib/oidc-stack";
import { AdventureSketchStack } from "../lib/adventure-sketch-stack";
import { CertStack } from "../lib/cert-stack";
import { STAGE_CONFIG } from "../lib/stage-config";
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
const extractModelId = process.env.EXTRACT_MODEL_ID || undefined;
const extractInputUsdPerMTok = process.env.EXTRACT_INPUT_USD_PER_MTOK ? Number(process.env.EXTRACT_INPUT_USD_PER_MTOK) : undefined;
const extractOutputUsdPerMTok = process.env.EXTRACT_OUTPUT_USD_PER_MTOK ? Number(process.env.EXTRACT_OUTPUT_USD_PER_MTOK) : undefined;
const googleSecretVersionId = process.env.GOOGLE_SECRET_VERSION_ID || undefined;
const existingProviderArn = process.env.GITHUB_OIDC_PROVIDER_ARN || undefined;

// WAF for CloudFront must be in us-east-1 (own stack). Disable with `-c waf=false` (no per-IP rate limit then).
const wafEnabled = app.node.tryGetContext("waf") !== "false";
function adventureSketch(id: string, stage: "dev" | "prod", account: string) {
  const waf = wafEnabled
    ? new WafStack(app, `${id}Waf`, { stage, env: { account, region: "us-east-1" }, crossRegionReferences: true })
    : undefined;
  const { domainName, attachDomain } = STAGE_CONFIG[stage];
  // Certificate for the custom domain (us-east-1). Created alone first; the main stack uses it only when attachDomain is set.
  const cert = domainName
    ? new CertStack(app, `${id}Cert`, { stage, domainName, env: { account, region: "us-east-1" }, crossRegionReferences: true })
    : undefined;
  return new AdventureSketchStack(app, id, {
    stage, env: { account, region }, requireLambdas, alarmEmail, bedrockModelId, extractModelId, extractInputUsdPerMTok, extractOutputUsdPerMTok, googleSecretVersionId,
    webAclArn: waf?.webAclArn, crossRegionReferences: wafEnabled || !!(cert && attachDomain),
    domainName: attachDomain ? domainName : undefined, certificateArn: attachDomain ? cert?.certificateArn : undefined,
  });
}

adventureSketch(`AdventureSketch${Stage}`, stage, account);
new OidcStack(app, `AdventureSketchOidc${Stage}`, { stage, env: { account, region }, existingProviderArn });
