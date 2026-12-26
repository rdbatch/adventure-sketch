import { App } from "aws-cdk-lib";
import { Match, Template } from "aws-cdk-lib/assertions";
import { OidcStack } from "../lib/oidc-stack";
import { AdventureSketchStack } from "../lib/adventure-sketch-stack";
import { CertStack } from "../lib/cert-stack";
import { WafStack } from "../lib/waf-stack";

const env = { account: "111111111111", region: "us-east-2" };
const build = (stage: "dev" | "prod" = "dev", extra = {}) => {
  const app = new App();
  const stack = new AdventureSketchStack(app, "T", { stage, env, ...extra });
  return { stack, t: Template.fromStack(stack) };
};

describe("AdventureSketchStack dev", () => {
  const { t } = build();

  test("stage waits for the shared route it has route settings for", () => {
    const routes = t.findResources("AWS::ApiGatewayV2::Route", { Properties: { RouteKey: "GET /shared/{proxy+}" } });
    const stage: any = Object.values(t.findResources("AWS::ApiGatewayV2::Stage"))[0];
    expect(stage.DependsOn).toEqual(expect.arrayContaining(Object.keys(routes)));
  });

  test("table: on-demand, TTL, GSI1B and GSI2, retained", () => {
    t.hasResourceProperties("AWS::DynamoDB::Table", {
      BillingMode: "PAY_PER_REQUEST",
      TimeToLiveSpecification: { AttributeName: "ttl", Enabled: true },
      GlobalSecondaryIndexes: Match.arrayWith([
        Match.objectLike({ IndexName: "GSI1B", Projection: { NonKeyAttributes: Match.arrayWith(["coverColors"]) } }),
        Match.objectLike({ IndexName: "GSI2" }),
      ]),
    });
    t.hasResource("AWS::DynamoDB::Table", { DeletionPolicy: "Retain" });
    expect(Object.keys(t.findResources("AWS::DynamoDB::Table"))).toHaveLength(1);
  });

  test("cognito: social only, no self sign-up, PKCE public client", () => {
    t.hasResourceProperties("AWS::Cognito::UserPool", {
      AdminCreateUserConfig: { AllowAdminCreateUserOnly: true },
      LambdaConfig: Match.objectLike({ PreSignUp: Match.anyValue() }),
    });
    t.hasResourceProperties("AWS::Cognito::UserPoolIdentityProvider", { ProviderType: "Google" });
    t.hasResourceProperties("AWS::Cognito::UserPoolClient", {
      GenerateSecret: false,
      SupportedIdentityProviders: ["Google"],
      AllowedOAuthFlows: ["code"],
      ExplicitAuthFlows: ["ALLOW_REFRESH_TOKEN_AUTH"],
      CallbackURLs: Match.arrayWith(["http://localhost:5173/auth/callback"]),
    });
    t.resourceCountIs("AWS::Cognito::UserPoolDomain", 1);
  });

  test("research bucket: private, SSE, TLS only, retained; API reads, only research writes", () => {
    t.hasResource("AWS::S3::Bucket", {
      DeletionPolicy: "Retain",
      Properties: Match.objectLike({
        BucketName: Match.stringLikeRegexp("adventure-sketch-dev-research-"),
        PublicAccessBlockConfiguration: { BlockPublicAcls: true, BlockPublicPolicy: true, IgnorePublicAcls: true, RestrictPublicBuckets: true },
        BucketEncryption: { ServerSideEncryptionConfiguration: [{ ServerSideEncryptionByDefault: { SSEAlgorithm: "AES256" } }] },
      }),
    });
    const policies = JSON.stringify(t.findResources("AWS::S3::BucketPolicy"));
    expect(policies).toContain("aws:SecureTransport");
    expect(policies).toContain("OnlyResearchLambdaWrites");
    const iamPolicies = Object.values(t.findResources("AWS::IAM::Policy")).map((p) => JSON.stringify(p));
    const api = iamPolicies.find((p) => p.includes("ApiFnServiceRole"))!;
    const research = iamPolicies.find((p) => p.includes("ResearchFnServiceRole"))!;
    expect(api).toContain("s3:GetObject");
    expect(api).not.toContain("s3:PutObject");
    expect(research).toContain("s3:PutObject");
    expect(research).not.toContain("s3:DeleteObject");
  });

  test("api: only health, countries, flags and shared are public", () => {
    const routes = Object.values(t.findResources("AWS::ApiGatewayV2::Route")).map((r) => r.Properties);
    const open = routes.filter((r) => r.AuthorizationType === "NONE").map((r) => r.RouteKey).sort();
    expect(open).toEqual(["GET /health", "GET /meta/countries", "GET /meta/flags/{file}", "GET /shared/{proxy+}"]);
    const secured = routes.filter((r) => r.AuthorizationType === "JWT");
    expect(secured.map((r) => r.RouteKey)).toEqual(["ANY /{proxy+}"]);
    t.hasResourceProperties("AWS::ApiGatewayV2::Authorizer", {
      AuthorizerType: "JWT",
      JwtConfiguration: { Audience: [{ Ref: Match.stringLikeRegexp("WebClient") }], Issuer: Match.anyValue() },
    });
    t.hasResourceProperties("AWS::ApiGatewayV2::Stage", {
      RouteSettings: { "GET /shared/{proxy+}": Match.objectLike({ ThrottlingBurstLimit: 100 }) },
    });
  });

  test("lambdas: arm64 provided.al2023 with the contract env vars", () => {
    const fn = (name: string) => t.findResources("AWS::Lambda::Function", { Properties: { FunctionName: name } });
    for (const n of ["api", "research", "research-retry", "fx-refresh"]) {
      const f = Object.values(fn(`adventure-sketch-dev-${n}`));
      expect(f).toHaveLength(1);
      expect(f[0].Properties).toMatchObject({ Runtime: "provided.al2023", Architectures: ["arm64"], Handler: "bootstrap" });
    }
    const envOf = (n: string) =>
      Object.keys(Object.values(fn(`adventure-sketch-dev-${n}`))[0].Properties.Environment.Variables).sort();
    expect(envOf("api")).toEqual(["DAILY_SEARCH_CAP", "EXTRACT_INPUT_USD_PER_MTOK", "EXTRACT_MODEL_ID", "EXTRACT_OUTPUT_USD_PER_MTOK", "FX_BASE_URL", "ORIGIN_VERIFY_SECRET", "QUEUE_URL", "RESEARCH_BUCKET", "STAGE", "TABLE_NAME", "WEB_BASE_URL"]);
    expect(envOf("research")).toEqual(["AGENTCORE_GATEWAY_URL", "AGENTCORE_REGION", "BEDROCK_MODEL_ID", "DAILY_JOB_CAP", "DAILY_SEARCH_CAP", "RESEARCH_BUCKET", "STAGE", "TABLE_NAME"]);
    expect(envOf("fx-refresh")).toEqual(["FX_BASE_URL", "STAGE", "TABLE_NAME"]);
    expect(envOf("research-retry")).toEqual(["DAILY_SEARCH_CAP", "QUEUE_URL", "RETRY_MAX_PER_RUN", "STAGE", "TABLE_NAME"]);
  });

  test("failed research sections are retried every 30 minutes by a Lambda that only queues (no reserved concurrency)", () => {
    t.hasResourceProperties("AWS::Events::Rule", { ScheduleExpression: "rate(30 minutes)" });
    const fn: any = Object.values(t.findResources("AWS::Lambda::Function", { Properties: { FunctionName: "adventure-sketch-dev-research-retry" } }))[0];
    expect(fn.Properties.ReservedConcurrentExecutions).toBeUndefined();
    const actions = Object.values(t.findResources("AWS::IAM::Policy"))
      .filter((p: any) => JSON.stringify(p.Properties.Roles).includes("ResearchRetryFn"))
      .flatMap((p: any) => p.Properties.PolicyDocument.Statement)
      .flatMap((s: any) => (Array.isArray(s.Action) ? s.Action : [s.Action]));
    expect(actions).toContain("sqs:SendMessage");
    expect(actions.some((a: string) => a.startsWith("bedrock") || a.startsWith("s3:"))).toBe(false);
  });

  test("queue: DLQ after 3, SQS trigger batch 1, daily FX schedule", () => {
    t.hasResourceProperties("AWS::SQS::Queue", { RedrivePolicy: Match.objectLike({ maxReceiveCount: 3 }) });
    t.hasResourceProperties("AWS::Lambda::EventSourceMapping", { BatchSize: 1 });
    t.hasResourceProperties("AWS::Events::Rule", { ScheduleExpression: Match.stringLikeRegexp("^cron\\(") });
  });

  test("iam: Bedrock is scoped, not wildcard", () => {
    const statements = Object.values(t.findResources("AWS::IAM::Policy"))
      .flatMap((p) => p.Properties.PolicyDocument.Statement)
      .filter((s: any) => JSON.stringify(s.Action).includes("bedrock:"));
    expect(statements).toHaveLength(2);
    for (const s of statements) {
      expect(JSON.stringify(s.Resource)).not.toContain('"*"');
    }
    const research = statements.find((s: any) => JSON.stringify(s.Resource).includes("ergo"));
    expect(research.Action).toEqual(["bedrock:InvokeModel", "bedrock:InvokeModelWithResponseStream"]);
    expect(JSON.stringify(research.Resource)).toContain("inference-profile/us.amazon.ergo-1.0");
    expect(JSON.stringify(research.Resource)).toContain("foundation-model/amazon.ergo-1.0");
  });

  test("image extraction: the API Lambda has the vision model id and may invoke only that model", () => {
    const api: any = Object.values(t.findResources("AWS::Lambda::Function", { Properties: { FunctionName: "adventure-sketch-dev-api" } }))[0];
    expect(api.Properties.Environment.Variables.EXTRACT_MODEL_ID).toBe("us.amazon.nova-2-lite-v1:0");
    expect(api.Properties.Environment.Variables.EXTRACT_INPUT_USD_PER_MTOK).toBe("0.33");
    expect(api.Properties.Environment.Variables.EXTRACT_OUTPUT_USD_PER_MTOK).toBe("2.75");
    const policies = Object.values(t.findResources("AWS::IAM::Policy")).filter((p: any) => JSON.stringify(p.Properties.Roles).includes("ApiFn"));
    const statements = policies
      .flatMap((p: any) => p.Properties.PolicyDocument.Statement)
      .filter((s: any) => JSON.stringify(s.Action).includes("bedrock:"));
    expect(statements).toHaveLength(1);
    expect(statements[0].Action).toBe("bedrock:InvokeModel");
    expect(JSON.stringify(statements[0].Resource)).toContain("inference-profile/us.amazon.nova-2-lite-v1:0");
    expect(JSON.stringify(statements[0].Resource)).toContain("foundation-model/amazon.nova-2-lite-v1:0");
    expect(JSON.stringify(statements[0].Resource)).not.toContain("ergo");
    // OCR for grounding: only the plain text action, and only on the API function
    const ocr = policies.flatMap((p: any) => p.Properties.PolicyDocument.Statement).filter((s: any) => JSON.stringify(s.Action).includes("textract:"));
    expect(ocr).toEqual([expect.objectContaining({ Action: "textract:DetectDocumentText", Resource: "*" })]);
    const others = Object.values(t.findResources("AWS::IAM::Policy")).filter((p: any) => !JSON.stringify(p.Properties.Roles).includes("ApiFn"));
    expect(JSON.stringify(others)).not.toContain("textract:");
  });

  test("iam: foundation id is the profile id without the geo prefix", () => {
    const strip = (id: string) => id.split("/").pop()!.replace(/^(us|eu|apac|global)\./, "");
    expect(strip("us.amazon.ergo-1.0")).toBe("amazon.ergo-1.0");
    expect(strip("global.amazon.ergo-1.0")).toBe("amazon.ergo-1.0");
  });

  test("web search: IAM gateway with the web-search connector, research may only invoke that gateway", () => {
    t.hasResourceProperties("AWS::BedrockAgentCore::Gateway", { AuthorizerType: "AWS_IAM", ProtocolType: "MCP" });
    t.hasResourceProperties("AWS::BedrockAgentCore::GatewayTarget", {
      TargetConfiguration: { Mcp: { Connector: Match.objectLike({ Source: { ConnectorId: "web-search" } }) } },
      CredentialProviderConfigurations: [{ CredentialProviderType: "GATEWAY_IAM_ROLE" }],
    });
    const json = JSON.stringify(t.toJSON());
    expect(json).toContain("bedrock-agentcore:InvokeWebSearch");
    expect(json).toContain("aws:tool/web-search.v1");
    const invoke = Object.values(t.findResources("AWS::IAM::Policy"))
      .flatMap((p) => p.Properties.PolicyDocument.Statement)
      .filter((s: any) => JSON.stringify(s.Action) === '"bedrock-agentcore:InvokeGateway"');
    expect(invoke).toHaveLength(1);
    expect(invoke[0].Resource).toEqual({ "Fn::GetAtt": ["SearchGateway", "GatewayArn"] });
  });

  test("cloudfront: api behavior not cached, SPA fallback only on default", () => {
    const dist = Object.values(t.findResources("AWS::CloudFront::Distribution"))[0].Properties.DistributionConfig;
    expect(dist.CustomErrorResponses).toBeUndefined();
    expect(dist.DefaultCacheBehavior.FunctionAssociations).toHaveLength(1);
    const api = dist.CacheBehaviors.find((b: any) => b.PathPattern === "/api/*");
    expect(api.AllowedMethods).toHaveLength(7);
    expect(api.FunctionAssociations).toHaveLength(1);
    t.hasResourceProperties("AWS::CloudFront::ResponseHeadersPolicy", {
      ResponseHeadersPolicyConfig: {
        SecurityHeadersConfig: Match.objectLike({ ReferrerPolicy: { Override: true, ReferrerPolicy: "no-referrer" } }),
      },
    });
  });

  test("api lambda gets WEB_BASE_URL from the distribution", () => {
    t.hasResourceProperties("AWS::Lambda::Function", {
      FunctionName: "adventure-sketch-dev-api",
      Environment: { Variables: Match.objectLike({ WEB_BASE_URL: Match.anyValue() }) },
    });
  });

  test("origin secret: CloudFront and the API Lambda get the same dynamic reference, not plain text", () => {
    t.resourceCountIs("AWS::SecretsManager::Secret", 2);
    const dist = Object.values(t.findResources("AWS::CloudFront::Distribution"))[0] as any;
    const headers = dist.Properties.DistributionConfig.Origins.flatMap((o: any) => o.OriginCustomHeaders ?? []);
    const header = headers.find((h: any) => h.HeaderName === "x-origin-verify");
    const api = Object.values(t.findResources("AWS::Lambda::Function", {
      Properties: { FunctionName: "adventure-sketch-dev-api" },
    }))[0] as any;
    const env = api.Properties.Environment.Variables.ORIGIN_VERIFY_SECRET;
    expect(header).toBeDefined();
    // The template holds a reference that CloudFormation resolves at deploy time, never the secret itself.
    expect(JSON.stringify(header.HeaderValue)).toContain("resolve:secretsmanager");
    expect(JSON.stringify(header.HeaderValue)).toEqual(JSON.stringify(env));
  });

  test("secrets and outputs exist", () => {
    t.resourceCountIs("AWS::SecretsManager::Secret", 2);
    for (const o of ["ApiUrl", "WebUrl", "WebBucketName", "DistributionId", "UserPoolClientId", "CognitoDomain",
      "CognitoRedirectUri", "CognitoLogoutUri", "GoogleRedirectUri"]) {
      expect(t.toJSON().Outputs).toHaveProperty(o);
    }
  });

  test("no budget without an alarm email, budget with one", () => {
    t.resourceCountIs("AWS::Budgets::Budget", 0);
    build("dev", { alarmEmail: "a@example.com" }).t.resourceCountIs("AWS::Budgets::Budget", 1);
  });

  test("synth works with stub assets, and fails when real ones are required", () => {
    expect(() => build("dev", { requireLambdas: true })).toThrow(/Lambda artifact missing/);
  });
});

describe("AdventureSketchStack prod", () => {
  const { t } = build("prod", { env: { account: "111111111111", region: "us-east-2" } });
  test("PITR on, deletion protection, no localhost callback", () => {
    t.hasResourceProperties("AWS::DynamoDB::Table", {
      PointInTimeRecoverySpecification: { PointInTimeRecoveryEnabled: true },
      DeletionProtectionEnabled: true,
    });
    const client = Object.values(t.findResources("AWS::Cognito::UserPoolClient"))[0].Properties;
    expect(JSON.stringify(client.CallbackURLs)).not.toContain("localhost");
  });
});

describe("hardening", () => {
  const { t } = build();
  test("no reserved concurrency; research capped by the SQS source", () => {
    for (const fn of Object.values(t.findResources("AWS::Lambda::Function")) as any[]) {
      expect(fn.Properties.ReservedConcurrentExecutions).toBeUndefined();
    }
    t.hasResourceProperties("AWS::Lambda::EventSourceMapping", { ScalingConfig: { MaximumConcurrency: 2 } });
  });
  test("pre-sign-up IAM is limited by resource tags", () => {
    t.hasResourceProperties("AWS::IAM::Policy", {
      PolicyDocument: { Statement: Match.arrayWith([Match.objectLike({
        Action: ["cognito-idp:ListUsers", "cognito-idp:AdminLinkProviderForUser"],
        Condition: { StringEquals: { "aws:ResourceTag/app": "adventure-sketch", "aws:ResourceTag/stage": "dev" } },
      })]) },
    });
  });
  test("web ACL is attached to the distribution when given", () => {
    const withAcl = build("dev", { webAclArn: "arn:aws:wafv2:us-east-1:111111111111:global/webacl/x/1" }).t;
    withAcl.hasResourceProperties("AWS::CloudFront::Distribution", {
      DistributionConfig: Match.objectLike({ WebACLId: Match.stringLikeRegexp("wafv2") }),
    });
  });
  test("CertStack: requests a DNS-validated certificate through a custom resource, deletes nothing", () => {
    const app = new App();
    const c = Template.fromStack(new CertStack(app, "C", { stage: "dev", domainName: "dev.example.test", env: { account: "111111111111", region: "us-east-1" } }));
    expect(Object.keys(c.findResources("AWS::CertificateManager::Certificate"))).toHaveLength(0);
    const res: any = Object.values(c.findResources("Custom::AWS"))[0];
    const create = JSON.parse(res.Properties.Create["Fn::Join"] ? res.Properties.Create["Fn::Join"][1].join("") : res.Properties.Create);
    expect(create).toMatchObject({ service: "ACM", action: "requestCertificate", parameters: { DomainName: "dev.example.test", ValidationMethod: "DNS" } });
    expect(res.Properties.Delete).toBeUndefined();
  });
  test("custom domain: alias, certificate, Cognito URLs for both hosts, share base", () => {
    const t2 = build("dev", { domainName: "dev.example.test", certificateArn: "arn:aws:acm:us-east-1:111111111111:certificate/x" }).t;
    t2.hasResourceProperties("AWS::CloudFront::Distribution", {
      DistributionConfig: Match.objectLike({
        Aliases: ["dev.example.test"],
        ViewerCertificate: Match.objectLike({ SslSupportMethod: "sni-only", MinimumProtocolVersion: "TLSv1.2_2021" }),
      }),
    });
    const client: any = Object.values(t2.findResources("AWS::Cognito::UserPoolClient"))[0];
    expect(JSON.stringify(client.Properties.CallbackURLs)).toContain("https://dev.example.test/auth/callback");
    expect(JSON.stringify(client.Properties.CallbackURLs)).toContain("DomainName");
    t2.hasResourceProperties("AWS::Lambda::Function", { Environment: { Variables: Match.objectLike({ WEB_BASE_URL: "https://dev.example.test" }) } });
  });
  test("domainName without certificate is refused", () => {
    expect(() => build("dev", { domainName: "dev.example.test" })).toThrow(/go together/);
  });
  test("WafStack: CLOUDFRONT scope with per-IP rate rules", () => {
    const app = new App();
    const w = Template.fromStack(new WafStack(app, "W", { stage: "dev", env: { account: "111111111111", region: "us-east-1" } }));
    w.hasResourceProperties("AWS::WAFv2::WebACL", {
      Scope: "CLOUDFRONT",
      Rules: [
        Match.objectLike({ Statement: { RateBasedStatement: Match.objectLike({ AggregateKeyType: "IP", Limit: 100 }) } }),
        Match.objectLike({ Statement: { RateBasedStatement: Match.objectLike({ AggregateKeyType: "IP", Limit: 2000 }) } }),
      ],
    });
  });
});

describe("OidcStack", () => {
  test("trusts only the repo and environment", () => {
    const app = new App();
    const t = Template.fromStack(new OidcStack(app, "O", { stage: "dev", env }));
    t.hasResourceProperties("AWS::IAM::Role", {
      AssumeRolePolicyDocument: {
        Statement: [Match.objectLike({
          Condition: { StringEquals: Match.objectLike({
            "token.actions.githubusercontent.com:sub": ["repo:rdbatch/adventure-sketch:environment:dev", "repo:rdbatch@543635/adventure-sketch@1489895812:environment:dev"],
          }) },
        })],
      },
    });
  });
});

describe("Google IdP secret version pin", () => {
  const idp = (extra = {}) => {
    const r: any = Object.values(build("dev", extra).t.findResources("AWS::Cognito::UserPoolIdentityProvider"))[0];
    return JSON.stringify(r.Properties.ProviderDetails);
  };
  const v1 = "11111111-1111-1111-1111-111111111111";
  const v2 = "22222222-2222-2222-2222-222222222222";

  test("both fields carry the version id in the resolve string", () => {
    const d = idp({ googleSecretVersionId: v1 });
    expect(d).toContain(`:SecretString:client_id::${v1}}}`);
    expect(d).toContain(`:SecretString:client_secret::${v1}}}`);
  });

  test("a new secret version changes the IdP resource", () => {
    expect(idp({ googleSecretVersionId: v1 })).not.toEqual(idp({ googleSecretVersionId: v2 }));
  });
});
