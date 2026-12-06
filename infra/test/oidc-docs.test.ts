import * as fs from "fs";
import * as path from "path";
import { deployRolePolicies } from "./oidc-docs-util";

// The README shows the deploy role policies. They must equal what the stack synthesizes.
const readme = fs.readFileSync(path.join(__dirname, "..", "..", "README.md"), "utf8");

function block(stage: string, kind: string): unknown {
  const m = readme.match(new RegExp(`<!-- oidc:${stage}:${kind} -->\\s*\`\`\`json\\n([\\s\\S]*?)\`\`\``));
  if (!m) throw new Error(`README block oidc:${stage}:${kind} missing`);
  return JSON.parse(m[1]);
}

describe("README deploy role policies match synth", () => {
  for (const stage of ["dev", "prod"] as const) {
    const actual = deployRolePolicies(stage);
    test(`${stage} trust`, () => expect(block(stage, "trust")).toEqual(actual.trust));
    test(`${stage} permissions`, () => expect(block(stage, "permissions")).toEqual(actual.permissions));
  }
});
