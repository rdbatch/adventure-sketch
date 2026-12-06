import { App } from "aws-cdk-lib";
import { Template } from "aws-cdk-lib/assertions";
import { OidcStack } from "../lib/oidc-stack";

export const ACCOUNTS = { dev: "111111111111", prod: "222222222222" } as const;

/** Resolve CDK tokens the way the account sees them: partition "aws", joins flattened. */
function plain(v: any): any {
  if (Array.isArray(v)) return v.map(plain);
  if (v && typeof v === "object") {
    if (v["Fn::Join"]) return v["Fn::Join"][1].map((p: any) => (p?.Ref === "AWS::Partition" ? "aws" : plain(p))).join(v["Fn::Join"][0]);
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, plain(x)]));
  }
  return v;
}

/** Trust and permissions policy of the deploy role as synthesized (existing OIDC provider reused). */
export function deployRolePolicies(stage: "dev" | "prod") {
  const acct = ACCOUNTS[stage];
  const stack = new OidcStack(new App(), `Oidc${stage}`, {
    stage,
    env: { account: acct, region: "us-east-2" },
    existingProviderArn: `arn:aws:iam::${acct}:oidc-provider/token.actions.githubusercontent.com`,
  });
  const t = Template.fromStack(stack);
  const role = Object.values(t.findResources("AWS::IAM::Role"))[0] as any;
  const pol = Object.values(t.findResources("AWS::IAM::Policy"))[0] as any;
  // The README shows placeholders instead of the fake test ids.
  const ph = (v: any) => JSON.parse(JSON.stringify(plain(v)).split(acct).join(`<${stage.toUpperCase()}_ACCOUNT_ID>`));
  return { trust: ph(role.Properties.AssumeRolePolicyDocument), permissions: ph(pol.Properties.PolicyDocument) };
}
