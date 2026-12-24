import { CfnOutput, Duration, Stack, StackProps } from "aws-cdk-lib";
import * as iam from "aws-cdk-lib/aws-iam";
import { Construct } from "constructs";
import type { Stage } from "./adventure-sketch-stack";

export const GITHUB_REPO = "rdbatch/adventure-sketch";
/** Same repo in the immutable-subject form (owner@id/repo@id) that accounts with immutable OIDC subject claims emit.
 * Read it from `gh api repos/<repo>/actions/oidc/customization/sub` (sub_claim_prefix). Not a secret. */
export const GITHUB_REPO_IMMUTABLE = "rdbatch@543635/adventure-sketch@1489895812";

export interface OidcStackProps extends StackProps {
  stage: Stage;
  /** Reuse an existing GitHub OIDC provider in the account (only one may exist per URL). */
  existingProviderArn?: string;
}

/**
 * GitHub OIDC provider and the deploy role. A human deploys this stack once (see README, bootstrap).
 * The role only assumes the CDK bootstrap roles, plus the few direct calls deploy.yml makes.
 */
export class OidcStack extends Stack {
  public readonly role: iam.Role;

  constructor(scope: Construct, id: string, props: OidcStackProps) {
    super(scope, id, props);
    const { stage } = props;
    const provider = props.existingProviderArn
      ? iam.OpenIdConnectProvider.fromOpenIdConnectProviderArn(this, "Provider", props.existingProviderArn)
      : new iam.OpenIdConnectProvider(this, "Provider", {
          url: "https://token.actions.githubusercontent.com",
          clientIds: ["sts.amazonaws.com"],
        });

    this.role = new iam.Role(this, "DeployRole", {
      roleName: stage === "prod" ? "adventure-sketch-github-deploy-prod" : "triplan-github-deploy-dev",
      maxSessionDuration: Duration.hours(1),
      assumedBy: new iam.WebIdentityPrincipal(provider.openIdConnectProviderArn, {
        StringEquals: {
          "token.actions.githubusercontent.com:aud": "sts.amazonaws.com",
          // Only jobs that run in the matching GitHub environment of this repo.
          "token.actions.githubusercontent.com:sub": [
            `repo:${GITHUB_REPO}:environment:${stage}`,
            `repo:${GITHUB_REPO_IMMUTABLE}:environment:${stage}`,
          ],
        },
      }),
    });

    const acct = this.account;
    const partition = this.partition;
    // cdk deploy: assume the bootstrap roles (they hold the real CloudFormation/asset permissions).
    this.role.addToPolicy(
      new iam.PolicyStatement({
        actions: ["sts:AssumeRole"],
        resources: [
          `arn:${partition}:iam::${acct}:role/cdk-hnb659fds-*-${acct}-${this.region}`,
          // WafStack lives in us-east-1 (CloudFront-scope WAF), so its bootstrap roles are needed too.
          `arn:${partition}:iam::${acct}:role/cdk-hnb659fds-*-${acct}-us-east-1`,
        ],
      }),
    );
    // deploy.yml: read stack outputs.
    this.role.addToPolicy(
      new iam.PolicyStatement({
        actions: ["cloudformation:DescribeStacks"],
        resources: [
          `arn:${partition}:cloudformation:${this.region}:${acct}:stack/AdventureSketch*/*`,
          `arn:${partition}:cloudformation:us-east-1:${acct}:stack/AdventureSketch*/*`,
          // Legacy Triplan* names: keep until the old dev stacks are deleted.
          `arn:${partition}:cloudformation:${this.region}:${acct}:stack/Triplan*/*`,
          `arn:${partition}:cloudformation:us-east-1:${acct}:stack/Triplan*/*`,
        ],
      }),
    );
    // deploy.yml: sync the web build and invalidate the cache.
    const webBucketArn = `arn:${partition}:s3:::adventure-sketch-${stage}-web-${acct}-${this.region}`;
    const legacyWebBucketArn = `arn:${partition}:s3:::triplan-${stage}-web-${acct}-${this.region}`; // until old dev is deleted
    this.role.addToPolicy(
      new iam.PolicyStatement({
        actions: ["s3:ListBucket", "s3:GetBucketLocation"],
        resources: [webBucketArn, legacyWebBucketArn],
      }),
    );
    this.role.addToPolicy(
      new iam.PolicyStatement({
        actions: ["s3:PutObject", "s3:DeleteObject", "s3:GetObject"],
        resources: [`${webBucketArn}/*`, `${legacyWebBucketArn}/*`],
      }),
    );
    this.role.addToPolicy(
      new iam.PolicyStatement({
        actions: ["cloudfront:CreateInvalidation", "cloudfront:GetInvalidation"],
        resources: [`arn:${partition}:cloudfront::${acct}:distribution/*`],
      }),
    );

    // deploy.yml: find the AWSCURRENT version id of the Google secret (an id, never the value; no GetSecretValue).
    this.role.addToPolicy(
      new iam.PolicyStatement({
        actions: ["secretsmanager:ListSecretVersionIds"],
        resources: [`arn:${partition}:secretsmanager:${this.region}:${acct}:secret:adventure-sketch/${stage}/*`, `arn:${partition}:secretsmanager:${this.region}:${acct}:secret:triplan/${stage}/*`],
      }),
    );

    new CfnOutput(this, "DeployRoleArn", { value: this.role.roleArn, description: "AWS_DEPLOY_ROLE_ARN for the GitHub environment" });
  }
}
