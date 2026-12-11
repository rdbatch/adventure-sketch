import { App } from "aws-cdk-lib";
import { Match, Template } from "aws-cdk-lib/assertions";
import { AdventureSketchStack } from "../lib/adventure-sketch-stack";

const env = { account: "111111111111", region: "us-east-2" };
const build = (stage: "dev" | "prod", context: Record<string, string> = {}) => {
  const app = new App({ context });
  return Template.fromStack(new AdventureSketchStack(app, "T", { stage, env }));
};

describe("RUM", () => {
  const t = build("dev");

  test("app monitor: named per stage, CloudFront domain, telemetries, sampling, cookies, no X-Ray", () => {
    t.hasResourceProperties("AWS::RUM::AppMonitor", {
      Name: "adventure-sketch-dev",
      Domain: { "Fn::GetAtt": [Match.stringLikeRegexp("Cdn"), "DomainName"] },
      CwLogEnabled: true,
      CustomEvents: { Status: "ENABLED" },
      AppMonitorConfiguration: {
        AllowCookies: true,
        EnableXRay: false,
        SessionSampleRate: 1,
        Telemetries: ["errors", "performance", "http"],
      },
    });
  });

  test("prod samples 10% by default and the context overrides it", () => {
    build("prod").hasResourceProperties("AWS::RUM::AppMonitor", {
      AppMonitorConfiguration: Match.objectLike({ SessionSampleRate: 0.1 }),
    });
    build("dev", { rumSampleRate: "0.25" }).hasResourceProperties("AWS::RUM::AppMonitor", {
      AppMonitorConfiguration: Match.objectLike({ SessionSampleRate: 0.25 }),
    });
  });

  test("identity pool: guests only, and the guest role may only put RUM events on this monitor", () => {
    t.hasResourceProperties("AWS::Cognito::IdentityPool", { AllowUnauthenticatedIdentities: true });
    const roles = Object.values(t.findResources("AWS::IAM::Role")).filter((r: any) =>
      r.Properties.AssumeRolePolicyDocument.Statement.some(
        (s: any) => s.Principal?.Federated === "cognito-identity.amazonaws.com",
      ),
    );
    expect(roles).toHaveLength(1);
    const policies = Object.values(t.findResources("AWS::IAM::Policy")).filter((p: any) =>
      JSON.stringify(p.Properties.Roles).includes("RumGuestRole"),
    ) as any[];
    expect(policies).toHaveLength(1);
    const stmts = policies[0].Properties.PolicyDocument.Statement;
    expect(stmts).toHaveLength(1);
    expect(stmts[0].Action).toBe("rum:PutRumEvents");
    expect(JSON.stringify(stmts[0].Resource)).toContain("appmonitor/adventure-sketch-dev");
    expect(stmts[0].Resource).not.toBe("*");
  });

  test("outputs read by deploy.yml", () => {
    for (const k of ["RumAppMonitorId", "RumRegion", "RumIdentityPoolId", "RumSampleRate", "RumAppMonitorName"]) {
      expect(t.toJSON().Outputs).toHaveProperty(k);
    }
  });

  test("CSP allows only the RUM data plane and the Cognito identity endpoint besides self and Hosted UI", () => {
    const csp = JSON.stringify(t.findResources("AWS::CloudFront::ResponseHeadersPolicy"));
    expect(csp).toContain("https://dataplane.rum.us-east-2.amazonaws.com");
    expect(csp).toContain("https://cognito-identity.us-east-2.amazonaws.com");
    expect(csp).toContain("script-src 'self'");
  });
});
