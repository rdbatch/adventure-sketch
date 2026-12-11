import * as fs from "fs";
import * as path from "path";
import { Code } from "aws-cdk-lib/aws-lambda";

export type LambdaBin = "api" | "research" | "research-retry" | "fx-refresh";

const infraDir = path.resolve(__dirname, "..");
const stubDir = path.join(infraDir, "stub-asset");

export interface LambdaCode {
  code: Code;
  stub: boolean;
}

/** Real artifact from api/target/lambda/<bin>/ (cargo lambda build), else a stub so synth always works. */
export function lambdaCode(bin: LambdaBin, requireReal: boolean): LambdaCode {
  const dir = path.resolve(infraDir, "..", "api", "target", "lambda", bin);
  if (fs.existsSync(path.join(dir, "bootstrap"))) return { code: Code.fromAsset(dir), stub: false };
  if (requireReal) {
    throw new Error(`Lambda artifact missing: ${dir}/bootstrap. Run 'cargo lambda build --release --arm64' in api/.`);
  }
  return { code: Code.fromAsset(stubDir), stub: true };
}
