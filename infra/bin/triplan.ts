import { App } from "aws-cdk-lib";
import { OidcStack } from "../lib/oidc-stack";
import { TriplanStack } from "../lib/triplan-stack";

const app = new App();
const region = "us-east-2";
const DEV_ACCOUNT = "111111111111";
const requireLambdas = app.node.tryGetContext("requireLambdas") === "true";
const alarmEmail = process.env.ALARM_EMAIL || undefined;
const bedrockModelId = process.env.BEDROCK_MODEL_ID || undefined;
const existingProviderArn = process.env.GITHUB_OIDC_PROVIDER_ARN || undefined;

new TriplanStack(app, "TriplanDev", {
  stage: "dev", env: { account: DEV_ACCOUNT, region }, requireLambdas, alarmEmail, bedrockModelId,
});
new OidcStack(app, "TriplanOidcDev", { stage: "dev", env: { account: DEV_ACCOUNT, region }, existingProviderArn });

// Prod exists only once the account id is known. Without PROD_ACCOUNT_ID nothing prod is synthesized or deployable.
const prodAccount = process.env.PROD_ACCOUNT_ID;
if (prodAccount) {
  if (!/^\d{12}$/.test(prodAccount)) throw new Error("PROD_ACCOUNT_ID must be a 12-digit account id");
  new TriplanStack(app, "TriplanProd", {
    stage: "prod", env: { account: prodAccount, region }, requireLambdas, alarmEmail, bedrockModelId,
  });
  new OidcStack(app, "TriplanOidcProd", { stage: "prod", env: { account: prodAccount, region } });
}
