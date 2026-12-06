import { App } from "aws-cdk-lib";
import { TriplanStack } from "../lib/triplan-stack";

const app = new App();
const region = process.env.CDK_DEFAULT_REGION ?? "us-east-1";

new TriplanStack(app, "TriplanDev", { stage: "dev", env: { account: "111111111111", region } });
// TODO: set prod account id once known (PROD_ACCOUNT_ID).
new TriplanStack(app, "TriplanProd", { stage: "prod", env: { account: process.env.PROD_ACCOUNT_ID, region } });
