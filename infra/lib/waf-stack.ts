import { CfnOutput, Stack, StackProps, Tags } from "aws-cdk-lib";
import * as wafv2 from "aws-cdk-lib/aws-wafv2";
import { Construct } from "constructs";
import type { Stage } from "./adventure-sketch-stack";

export interface WafStackProps extends StackProps {
  stage: Stage;
  /** Max requests per IP per 5 minutes to /api/shared/*. */
  sharedLimit?: number;
  /** Max requests per IP per 5 minutes to /api/*. */
  apiLimit?: number;
}

/**
 * WAF web ACL for the CloudFront distribution. WAFv2 with CLOUDFRONT scope must live in us-east-1, so this is its own
 * stack in that region; AdventureSketchStack reads `webAclArn` through CDK cross-region references (SSM parameters).
 * Needs `cdk bootstrap aws://<account>/us-east-1` once. Cost: about 5 USD/month for the ACL, 1 USD per rule, 0.60 USD per million requests.
 * shortcut: two IP rate rules only, no managed rule groups. Add AWSManagedRulesCommonRuleSet if abuse shows up.
 */
export class WafStack extends Stack {
  public readonly webAclArn: string;

  constructor(scope: Construct, id: string, props: WafStackProps) {
    super(scope, id, props);
    Tags.of(this).add("app", "adventure-sketch");
    Tags.of(this).add("stage", props.stage);

    const rateRule = (name: string, priority: number, limit: number, prefix: string): wafv2.CfnWebACL.RuleProperty => ({
      name,
      priority,
      action: { block: {} },
      statement: {
        rateBasedStatement: {
          limit,
          aggregateKeyType: "IP",
          evaluationWindowSec: 300,
          scopeDownStatement: {
            byteMatchStatement: {
              searchString: prefix,
              fieldToMatch: { uriPath: {} },
              positionalConstraint: "STARTS_WITH",
              textTransformations: [{ priority: 0, type: "NONE" }],
            },
          },
        },
      },
      visibilityConfig: { cloudWatchMetricsEnabled: true, metricName: name, sampledRequestsEnabled: true },
    });

    const acl = new wafv2.CfnWebACL(this, "WebAcl", {
      name: `adventure-sketch-${props.stage}-cdn`,
      scope: "CLOUDFRONT",
      defaultAction: { allow: {} },
      rules: [
        rateRule("SharedPerIp", 0, props.sharedLimit ?? 100, "/api/shared/"),
        rateRule("ApiPerIp", 1, props.apiLimit ?? 2000, "/api/"),
      ],
      visibilityConfig: { cloudWatchMetricsEnabled: true, metricName: `adventure-sketch-${props.stage}-cdn`, sampledRequestsEnabled: true },
    });
    this.webAclArn = acl.attrArn;
    new CfnOutput(this, "WebAclArn", { value: acl.attrArn });
  }
}
