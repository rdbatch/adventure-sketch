import { readFileSync } from "fs";
import { join } from "path";
import { App } from "aws-cdk-lib";
import { Template } from "aws-cdk-lib/assertions";
import { parse } from "yaml";
import { OidcStack } from "../lib/oidc-stack";

const raw = readFileSync(join(__dirname, "../bootstrap/github-deploy-role.yaml"), "utf8");

// CFN-aware parse: !Sub x -> {"Fn::Sub": x}, !Ref x -> {"Ref": x}, !GetAtt a.b -> {"Fn::GetAtt": [a,b]}.
const tag = (name: string, fn = `Fn::${name}`) => ({
  tag: `!${name}`,
  resolve: (v: unknown) => ({ [fn]: name === "GetAtt" && typeof v === "string" ? v.split(".") : v }),
});
const tpl = parse(raw, {
  customTags: [
    ...["Sub", "If", "Equals", "Not", "GetAtt"].map((n) => ({ ...tag(n), collection: undefined })),
    tag("Ref", "Ref"),
  ].flatMap((t) => [
    { tag: t.tag, scalar: true, resolve: (s: string) => t.resolve(s) },
    { tag: t.tag, collection: "seq" as const, resolve: (s: unknown) => t.resolve(s) },
  ]).map((t) => ({ ...t, resolve: (v: any) => t.resolve(typeof v === "object" && v?.toJSON ? v.toJSON() : v) })),
}) as any;

const ACCT = "111111111111";
const params: Record<string, string> = {
  Stage: "dev", GitHubRepo: "rdbatch/adventure-sketch", GitHubRepoImmutable: "rdbatch@543635/adventure-sketch@1489895812", WebRegion: "us-east-2", "AWS::AccountId": ACCT, "AWS::Partition": "aws",
};

/** Resolve the CFN/CDK intrinsics used in policies to plain strings. */
function res(v: any): any {
  if (Array.isArray(v)) return v.map(res);
  if (v && typeof v === "object") {
    if ("Ref" in v) return params[v.Ref] ?? `<${v.Ref}>`;
    if ("Fn::Sub" in v) return String(v["Fn::Sub"]).replace(/\$\{([^}]+)\}/g, (_, k) => params[k] ?? `<${k}>`);
    if ("Fn::If" in v) {
      const [condition, yes, no] = v["Fn::If"];
      return res(condition === "IsProd" && params.Stage === "prod" ? yes : no);
    }
    if ("Fn::Join" in v) return v["Fn::Join"][1].map(res).join(v["Fn::Join"][0]);
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, res(x)]));
  }
  return v;
}
const norm = (stmts: any[]) =>
  stmts
    .map((s) => res(s))
    .map((s) => JSON.stringify({
      e: s.Effect, a: [].concat(s.Action).sort(), r: [].concat(s.Resource).sort(),
    }))
    .sort();

test("template has no 12-digit account ids", () => {
  expect(raw).not.toMatch(/\d{12}/);
});

test("template parameters", () => {
  expect(tpl.Parameters.Stage.AllowedValues).toEqual(["dev", "prod"]);
  expect(tpl.Parameters.GitHubRepo.Default).toBe("rdbatch/adventure-sketch");
  expect(tpl.Parameters.OidcProviderArn.Default).toBe("");
  expect(tpl.Parameters.CreateOidcProvider.Default).toBe("false");
  expect(tpl.Outputs.RoleArn).toBeDefined();
});

describe("matches the CDK OidcStack", () => {
  const cdk = Template.fromStack(
    new OidcStack(new App(), "O", { stage: "dev", env: { account: ACCT, region: "us-east-2" } }),
  ).toJSON();
  const cdkRole: any = Object.values(cdk.Resources).find((r: any) => r.Type === "AWS::IAM::Role" && r.Properties.RoleName);
  const cdkPolicy: any = Object.values(cdk.Resources).find((r: any) => r.Type === "AWS::IAM::Policy" && JSON.stringify(r).includes("DeployRole"));
  const role = tpl.Resources.DeployRole.Properties;

  test("role name, session length, trust", () => {
    expect(res(role.RoleName)).toBe(cdkRole.Properties.RoleName);
    expect(role.MaxSessionDuration).toBe(cdkRole.Properties.MaxSessionDuration);
    const a = role.AssumeRolePolicyDocument.Statement[0];
    const b = cdkRole.Properties.AssumeRolePolicyDocument.Statement[0];
    expect(a.Action).toBe(b.Action);
    expect(a.Effect).toBe(b.Effect);
    expect(res(a.Condition)).toEqual(res(b.Condition));
  });

  test("prod uses the Adventure Sketch role name", () => {
    const prod = Template.fromStack(
      new OidcStack(new App(), "P", { stage: "prod", env: { account: ACCT, region: "us-east-2" } }),
    ).toJSON();
    const prodRole: any = Object.values(prod.Resources).find((r: any) => r.Type === "AWS::IAM::Role" && r.Properties.RoleName);
    expect(prodRole.Properties.RoleName).toBe("adventure-sketch-github-deploy-prod");
  });

  test("permission statements", () => {
    const mine = role.Policies[0].PolicyDocument.Statement;
    expect(norm(mine)).toEqual(norm(cdkPolicy.Properties.PolicyDocument.Statement));
  });
});
