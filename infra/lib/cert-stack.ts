import { CfnOutput, Stack, StackProps, Tags } from "aws-cdk-lib";
import * as cr from "aws-cdk-lib/custom-resources";
import * as iam from "aws-cdk-lib/aws-iam";
import { Construct } from "constructs";
import type { Stage } from "./adventure-sketch-stack";

export interface CertStackProps extends StackProps {
  stage: Stage;
  /** Public host name the certificate is for, for example dev.adventuresketch.app. */
  domainName: string;
}

/**
 * ACM certificate for the CloudFront alias. CloudFront only accepts certificates from us-east-1, so this is its own
 * stack in that region (like WafStack); AdventureSketchStack reads `certificateArn` through CDK cross-region references.
 *
 * DNS is not in Route 53, so the owner adds the validation CNAME by hand. A plain AWS::CertificateManager::Certificate
 * would keep the stack in CREATE_IN_PROGRESS until that happens (hours or days). This stack instead calls
 * acm:RequestCertificate once through a custom resource and finishes at once; the certificate then waits in
 * PENDING_VALIDATION on its own. Read the record with `aws acm describe-certificate`. Deleting the stack leaves the
 * certificate in place (no onDelete), so a stack delete never breaks a distribution that uses it.
 * shortcut: one certificate per stack create. A changed domainName does not request a new one; create a new stack
 * (or request by hand) when the domain changes.
 */
export class CertStack extends Stack {
  public readonly certificateArn: string;

  constructor(scope: Construct, id: string, props: CertStackProps) {
    super(scope, id, props);
    Tags.of(this).add("app", "adventure-sketch");
    Tags.of(this).add("stage", props.stage);

    const request = new cr.AwsCustomResource(this, "RequestCertificate", {
      installLatestAwsSdk: false,
      onCreate: {
        service: "ACM",
        action: "requestCertificate",
        parameters: {
          DomainName: props.domainName,
          ValidationMethod: "DNS",
          Options: { CertificateTransparencyLoggingPreference: "ENABLED" },
          Tags: [
            { Key: "app", Value: "adventure-sketch" },
            { Key: "stage", Value: props.stage },
          ],
        },
        physicalResourceId: cr.PhysicalResourceId.fromResponse("CertificateArn"),
      },
      policy: cr.AwsCustomResourcePolicy.fromStatements([
        new iam.PolicyStatement({ actions: ["acm:RequestCertificate", "acm:AddTagsToCertificate"], resources: ["*"] }),
      ]),
    });
    this.certificateArn = request.getResponseField("CertificateArn");
    new CfnOutput(this, "CertificateArn", { value: this.certificateArn, description: "ACM certificate (validate with the DNS CNAME from describe-certificate)" });
  }
}
