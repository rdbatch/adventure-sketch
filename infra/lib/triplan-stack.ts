import { Stack, StackProps } from "aws-cdk-lib";
import { Construct } from "constructs";

export interface TriplanStackProps extends StackProps {
  stage: "dev" | "prod";
}

/** Empty skeleton. Infra worker adds table (GSI1-3), Lambdas, API, Cognito (social login only: Google IdP, no password sign-up), hosting. */
export class TriplanStack extends Stack {
  constructor(scope: Construct, id: string, props: TriplanStackProps) {
    super(scope, id, props);
  }
}
