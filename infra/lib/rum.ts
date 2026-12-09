import { ArnFormat, CfnOutput, Duration, Fn, Stack } from "aws-cdk-lib";
import { AwsCustomResource, AwsCustomResourcePolicy, PhysicalResourceId } from "aws-cdk-lib/custom-resources";
import { RetentionDays } from "aws-cdk-lib/aws-logs";
import * as cognito from "aws-cdk-lib/aws-cognito";
import * as iam from "aws-cdk-lib/aws-iam";
import * as rum from "aws-cdk-lib/aws-rum";
import { Construct } from "constructs";

export interface RumProps {
  stage: string;
  /** CloudFront domain of the web app (distribution.distributionDomainName). RUM only accepts events from this domain. */
  domain: string;
  /**
   * Share of user sessions that send data, 0..1. Dev 1.0. Prod: set 0.1 (context `rumSampleRate`) once traffic grows.
   * Cost is $1 per 100k events.
   */
  sampleRate: number;
  /** Add X-Ray trace headers to API calls. Off by default (needs X-Ray tracing on the API too). */
  enableXRay?: boolean;
  /** Retention of the CloudWatch Logs copy of the events. Default 30 days. */
  logRetention?: RetentionDays;
}

/**
 * CloudWatch RUM for the web app: app monitor, an identity pool that lets browsers send events as guests, and the
 * stack outputs the web build needs (placeholders RUM_APP_MONITOR_ID, RUM_IDENTITY_POOL_ID, RUM_REGION).
 *
 * The app monitor is named `adventure-sketch-<stage>`. Its metrics are published to the AWS/RUM namespace with the dimension
 * application_name=adventure-sketch-<stage>, with no extra setup (see docs/RUM.md).
 */
export class Rum extends Construct {
  public readonly appMonitor: rum.CfnAppMonitor;
  public readonly identityPool: cognito.CfnIdentityPool;
  public readonly guestRole: iam.Role;
  public readonly appMonitorName: string;

  constructor(scope: Construct, id: string, props: RumProps) {
    super(scope, id);
    const stack = Stack.of(this);
    this.appMonitorName = `adventure-sketch-${props.stage}`;

    this.appMonitor = new rum.CfnAppMonitor(this, "Monitor", {
      name: this.appMonitorName,
      domain: props.domain,
      // Keep the CloudWatch Logs copy: it allows Logs Insights queries. Retention is set below.
      cwLogEnabled: true,
      customEvents: { status: "ENABLED" },
      appMonitorConfiguration: {
        allowCookies: true, // session continuity only; the client sends no user ids
        enableXRay: props.enableXRay ?? false,
        sessionSampleRate: props.sampleRate,
        telemetries: ["errors", "performance", "http"],
      },
    });

    this.identityPool = new cognito.CfnIdentityPool(this, "Pool", {
      identityPoolName: `adventure_sketch_${props.stage}_rum`,
      allowUnauthenticatedIdentities: true,
      allowClassicFlow: false,
    });

    // Guests may do one thing: send events to this app monitor.
    this.guestRole = new iam.Role(this, "GuestRole", {
      assumedBy: new iam.FederatedPrincipal(
        "cognito-identity.amazonaws.com",
        {
          StringEquals: { "cognito-identity.amazonaws.com:aud": this.identityPool.ref },
          "ForAnyValue:StringLike": { "cognito-identity.amazonaws.com:amr": "unauthenticated" },
        },
        "sts:AssumeRoleWithWebIdentity",
      ),
      maxSessionDuration: Duration.hours(1),
    });
    this.guestRole.addToPolicy(
      new iam.PolicyStatement({
        actions: ["rum:PutRumEvents"],
        resources: [
          stack.formatArn({ service: "rum", resource: "appmonitor", resourceName: this.appMonitorName }),
        ],
      }),
    );
    new cognito.CfnIdentityPoolRoleAttachment(this, "Roles", {
      identityPoolId: this.identityPool.ref,
      roles: { unauthenticated: this.guestRole.roleArn },
    });

    // RUM creates the log group /aws/vendedlogs/RUMService_<name><first 8 chars of id> itself, with no expiry. Set one.
    // shortcut: if the group does not exist yet this is skipped (ResourceNotFoundException ignored); re-deploy sets it.
    const logGroupName = `/aws/vendedlogs/RUMService_${this.appMonitorName}${Fn.select(0, Fn.split("-", this.appMonitor.attrId))}`;
    const retention = new AwsCustomResource(this, "LogRetention", {
      onUpdate: {
        service: "CloudWatchLogs",
        action: "putRetentionPolicy",
        parameters: { logGroupName, retentionInDays: props.logRetention ?? RetentionDays.ONE_MONTH },
        physicalResourceId: PhysicalResourceId.of(`${logGroupName}-retention`),
        ignoreErrorCodesMatching: "ResourceNotFoundException",
      },
      policy: AwsCustomResourcePolicy.fromStatements([
        new iam.PolicyStatement({
          actions: ["logs:PutRetentionPolicy"],
          resources: [stack.formatArn({ service: "logs", resource: "log-group", resourceName: `${logGroupName}:*`, arnFormat: ArnFormat.COLON_RESOURCE_NAME })],
        }),
      ]),
    });
    retention.node.addDependency(this.appMonitor);

    // Outputs live in the stack scope: deploy.yml reads them by plain logical id.
    const out = (name: string, value: string, description: string) => new CfnOutput(stack, name, { value, description });
    out("RumAppMonitorId", this.appMonitor.attrId, "CloudWatch RUM app monitor id (RUM_APP_MONITOR_ID)");
    out("RumRegion", stack.region, "Region of the RUM app monitor (RUM_REGION)");
    out("RumIdentityPoolId", this.identityPool.ref, "Cognito identity pool for RUM guests (RUM_IDENTITY_POOL_ID)");
    out("RumSampleRate", String(props.sampleRate), "Session sample rate the web client uses (RUM_SAMPLE_RATE)");
    out("RumAppMonitorName", this.appMonitorName, "RUM app monitor name = value of the application_name metric dimension");
  }
}
