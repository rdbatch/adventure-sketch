import * as path from "path";
import {
  CfnOutput, Duration, RemovalPolicy, SecretValue, Stack, StackProps, Tags,
} from "aws-cdk-lib";
import * as apigwv2 from "aws-cdk-lib/aws-apigatewayv2";
import { HttpJwtAuthorizer } from "aws-cdk-lib/aws-apigatewayv2-authorizers";
import { HttpLambdaIntegration } from "aws-cdk-lib/aws-apigatewayv2-integrations";
import * as agentcore from "aws-cdk-lib/aws-bedrockagentcore";
import * as budgets from "aws-cdk-lib/aws-budgets";
import * as acm from "aws-cdk-lib/aws-certificatemanager";
import * as cloudfront from "aws-cdk-lib/aws-cloudfront";
import * as origins from "aws-cdk-lib/aws-cloudfront-origins";
import * as cognito from "aws-cdk-lib/aws-cognito";
import * as dynamodb from "aws-cdk-lib/aws-dynamodb";
import * as events from "aws-cdk-lib/aws-events";
import * as targets from "aws-cdk-lib/aws-events-targets";
import * as iam from "aws-cdk-lib/aws-iam";
import * as lambda from "aws-cdk-lib/aws-lambda";
import { SqsEventSource } from "aws-cdk-lib/aws-lambda-event-sources";
import * as logs from "aws-cdk-lib/aws-logs";
import * as s3 from "aws-cdk-lib/aws-s3";
import * as secrets from "aws-cdk-lib/aws-secretsmanager";
import * as sns from "aws-cdk-lib/aws-sns";
import * as subs from "aws-cdk-lib/aws-sns-subscriptions";
import * as sqs from "aws-cdk-lib/aws-sqs";
import { Construct } from "constructs";
import { lambdaCode, LambdaBin } from "./lambda-assets";
import { logRetentionFor, Observability } from "./observability";
import { Rum } from "./rum";

export type Stage = "dev" | "prod";

export interface AdventureSketchStackProps extends StackProps {
  stage: Stage;
  /** Fail synth when a Lambda artifact is missing (deploy pipeline). Default false: stub asset. */
  requireLambdas?: boolean;
  /** Bedrock inference profile id (or model id) in us-east-2. */
  bedrockModelId?: string;
  /** Vision-capable Bedrock inference profile id (or ARN) for image extraction in the API Lambda (env EXTRACT_MODEL_ID). */
  extractModelId?: string;
  /** Prices of `extractModelId` in USD per million tokens. They drive the $10 daily spend cap on extraction. Default: Nova 2 Lite. */
  extractInputUsdPerMTok?: number;
  extractOutputUsdPerMTok?: number;
  /** Email for alarm and budget notifications. Optional. */
  alarmEmail?: string;
  /** Monthly Bedrock budget in USD. */
  bedrockBudgetUsd?: number;
  /** Max research jobs per day (env DAILY_JOB_CAP). */
  dailyJobCap?: number;
  /** Max AgentCore searches per day for briefing jobs (env DAILY_SEARCH_CAP, about 7 USD per 1000). */
  dailySearchCap?: number;
  /** WAF web ACL ARN (from WafStack in us-east-1) to attach to the CloudFront distribution. */
  webAclArn?: string;
  /** Version id of the Google OAuth secret (not secret). Pins the dynamic references, so a new secret version changes
   * the template and CloudFormation re-resolves them. The Deploy workflow looks up the AWSCURRENT id. Unset: unpinned. */
  googleSecretVersionId?: string;
  /** Custom domain for CloudFront (alias, Cognito URLs, share link base). Needs certificateArn. Unset: the CloudFront default URL. */
  domainName?: string;
  /** ISSUED ACM certificate for domainName, in us-east-1 (from CertStack). */
  certificateArn?: string;
}

export const DEFAULT_BEDROCK_MODEL_ID = "us.amazon.ergo-1.0";
export const DEFAULT_EXTRACT_MODEL_ID = "us.amazon.nova-2-lite-v1:0";

/** Bedrock invoke permission for one model: the inference profile plus the underlying foundation model in every region
 * the profile routes to. A full ARN override is used as is; the foundation id comes from its last path segment. */
function bedrockInvokeStatement(stack: Stack, modelId: string, actions: string[]): iam.PolicyStatement {
  const profileRef = modelId.startsWith("arn:") ? modelId : `arn:${stack.partition}:bedrock:${stack.region}:${stack.account}:inference-profile/${modelId}`;
  const foundationId = modelId.split("/").pop()!.replace(/^(us|eu|apac|global)\./, "");
  return new iam.PolicyStatement({
    actions,
    resources: [profileRef, `arn:${stack.partition}:bedrock:*::foundation-model/${foundationId}`],
  });
}

/** SPA fallback: only for the default (S3) behavior. Paths without a file extension go to index.html. */
const SPA_FUNCTION = `function handler(event) {
  var request = event.request;
  var uri = request.uri;
  if (uri.indexOf('.') === -1 || uri.charAt(uri.length - 1) === '/') { request.uri = '/index.html'; }
  return request;
}`;

/** Strip the /api prefix before the request reaches API Gateway. */
const API_STRIP_FUNCTION = `function handler(event) {
  var request = event.request;
  request.uri = request.uri.replace(/^\\/api(\\/|$)/, '/');
  return request;
}`;

export class AdventureSketchStack extends Stack {
  public readonly table: dynamodb.Table;
  public readonly userPool: cognito.UserPool;
  public readonly userPoolClient: cognito.UserPoolClient;
  public readonly httpApi: apigwv2.HttpApi;
  public readonly distribution: cloudfront.Distribution;
  public readonly observability: Observability;
  public readonly stubLambdas: LambdaBin[] = [];

  constructor(scope: Construct, id: string, props: AdventureSketchStackProps) {
    super(scope, id, props);
    const { stage } = props;
    const isProd = stage === "prod";
    const requireReal = props.requireLambdas ?? false;
    const modelId = props.bedrockModelId ?? DEFAULT_BEDROCK_MODEL_ID;
    const extractModelId = props.extractModelId ?? DEFAULT_EXTRACT_MODEL_ID;
    Tags.of(this).add("app", "adventure-sketch");
    Tags.of(this).add("stage", stage);

    // ---- DynamoDB: single table (DESIGN 4) ----
    this.table = new dynamodb.Table(this, "Table", {
      tableName: `adventure-sketch-${stage}`,
      partitionKey: { name: "PK", type: dynamodb.AttributeType.STRING },
      sortKey: { name: "SK", type: dynamodb.AttributeType.STRING },
      billingMode: dynamodb.BillingMode.PAY_PER_REQUEST,
      timeToLiveAttribute: "ttl",
      pointInTimeRecoverySpecification: { pointInTimeRecoveryEnabled: isProd },
      deletionProtection: isProd,
      removalPolicy: RemovalPolicy.RETAIN,
    });
    // "My trips" index, read by the API. Its name is not GSI1 because CloudFormation cannot change a GSI's projection
    // in place. Its keys are GSI1PK and GSI1SK.
    this.table.addGlobalSecondaryIndex({
      indexName: "GSI1B",
      partitionKey: { name: "GSI1PK", type: dynamodb.AttributeType.STRING },
      sortKey: { name: "GSI1SK", type: dynamodb.AttributeType.STRING },
      projectionType: dynamodb.ProjectionType.INCLUDE,
      nonKeyAttributes: ["tripId", "role", "tripName", "startDate", "endDate", "cities", "coverColors", "private"],
    });
    this.table.addGlobalSecondaryIndex({
      indexName: "GSI2",
      partitionKey: { name: "GSI2PK", type: dynamodb.AttributeType.STRING },
      sortKey: { name: "GSI2SK", type: dynamodb.AttributeType.STRING },
      projectionType: dynamodb.ProjectionType.INCLUDE,
      nonKeyAttributes: ["email", "role", "userId", "status", "tokenHash", "expiresAt", "usedAt", "tripId"],
    });

    // ---- Secrets (placeholders; a human fills them, see README) ----
    const googleSecret = new secrets.Secret(this, "GoogleOAuthSecret", {
      secretName: `adventure-sketch/${stage}/google-oauth`,
      description: "Google OAuth web client. JSON: {\"client_id\":\"...\",\"client_secret\":\"...\"}",
      secretStringValue: SecretValue.unsafePlainText('{"client_id":"REPLACE_ME","client_secret":"REPLACE_ME"}'),
    });

    // ---- Origin secret: CloudFront sends it as x-origin-verify and the API Lambda refuses requests without it. The
    // execute-api URL is public and skips the WAF, and an HTTP API has no resource policy that could name the one
    // distribution, so this shared value is the check. Generated by Secrets Manager: the template holds only a dynamic
    // reference. CloudFormation resolves it only when a resource changes, so after a rotation the stack needs a template
    // change (as with googleSecretVersionId) to pick up the new value on both the distribution and the Lambda.
    const originSecret = new secrets.Secret(this, "OriginVerifySecret", {
      secretName: `adventure-sketch/${stage}/origin-verify`,
      description: "Value of the x-origin-verify header that CloudFront sends to the API origin",
      generateSecretString: { excludePunctuation: true, passwordLength: 48 },
    });

    // ---- Web hosting bucket (named, so the deploy role can be scoped to it) ----
    const webBucket = new s3.Bucket(this, "WebBucket", {
      bucketName: `adventure-sketch-${stage}-web-${this.account}-${this.region}`,
      blockPublicAccess: s3.BlockPublicAccess.BLOCK_ALL,
      encryption: s3.BucketEncryption.S3_MANAGED,
      enforceSSL: true,
      removalPolicy: RemovalPolicy.RETAIN,
    });

    // ---- Research bucket: the shared briefing research pool (DESIGN 8a). Private, SSE, TLS only. Only the
    // research Lambda writes `research/*`; the API Lambda reads it (IAM grants below); nothing else is granted.
    // Freshness (1 year) is checked in code from `researchedAt`, so there is no expiry rule; the lifecycle
    // rule only cleans failed multipart uploads.
    const researchBucket = new s3.Bucket(this, "ResearchBucket", {
      bucketName: `adventure-sketch-${stage}-research-${this.account}-${this.region}`,
      blockPublicAccess: s3.BlockPublicAccess.BLOCK_ALL,
      encryption: s3.BucketEncryption.S3_MANAGED,
      enforceSSL: true,
      objectOwnership: s3.ObjectOwnership.BUCKET_OWNER_ENFORCED,
      lifecycleRules: [{ abortIncompleteMultipartUploadAfter: Duration.days(1) }],
      // RETAIN on every stage: the files are a cache, but deleting the stack must never drop a filled bucket.
      removalPolicy: RemovalPolicy.RETAIN,
    });

    // ---- Lambdas ----
    const code = (bin: LambdaBin) => {
      const c = lambdaCode(bin, requireReal);
      if (c.stub) this.stubLambdas.push(bin);
      return c.code;
    };
    const commonFn = {
      runtime: lambda.Runtime.PROVIDED_AL2023,
      architecture: lambda.Architecture.ARM_64,
      handler: "bootstrap",
      logRetention: logRetentionFor(stage),
      tracing: lambda.Tracing.ACTIVE,
    };

    // ---- Web search: AgentCore Gateway with the managed web-search connector (same region as the stack) ----
    // The gateway authenticates callers with IAM (SigV4). The service role is the connector's outbound identity.
    // Its gateway resource is a wildcard in this account and region: the gateway id is generated, and naming it here
    // would make the role, the gateway and the target depend on each other in a cycle.
    const gatewayRole = new iam.Role(this, "SearchGatewayRole", {
      description: "AgentCore Gateway service role: lets the gateway call the managed web search tool",
      assumedBy: new iam.ServicePrincipal("bedrock-agentcore.amazonaws.com", {
        conditions: {
          StringEquals: { "aws:SourceAccount": this.account },
          ArnLike: { "aws:SourceArn": `arn:${this.partition}:bedrock-agentcore:${this.region}:${this.account}:gateway/*` },
        },
      }),
      inlinePolicies: {
        webSearch: new iam.PolicyDocument({
          statements: [
            new iam.PolicyStatement({
              actions: ["bedrock-agentcore:InvokeGateway"],
              resources: [`arn:${this.partition}:bedrock-agentcore:${this.region}:${this.account}:gateway/*`],
            }),
            new iam.PolicyStatement({
              actions: ["bedrock-agentcore:InvokeWebSearch"],
              resources: [`arn:${this.partition}:bedrock-agentcore:${this.region}:aws:tool/web-search.v1`],
            }),
          ],
        }),
      },
    });
    const searchGateway = new agentcore.CfnGateway(this, "SearchGateway", {
      name: `adventure-sketch-${stage}-search`,
      description: "Web search for country research (AgentCore Web Search connector)",
      protocolType: "MCP",
      authorizerType: "AWS_IAM",
      roleArn: gatewayRole.roleArn,
    });
    const searchTarget = new agentcore.CfnGatewayTarget(this, "WebSearchTarget", {
      name: "web-search-tool",
      gatewayIdentifier: searchGateway.attrGatewayIdentifier,
      targetConfiguration: {
        mcp: {
          connector: {
            source: { connectorId: "web-search" },
            configurations: [{ name: "WebSearch", parameterValues: {} }],
          },
        },
      },
      credentialProviderConfigurations: [{ credentialProviderType: "GATEWAY_IAM_ROLE" }],
    });
    searchTarget.node.addDependency(gatewayRole);

    const dlq = new sqs.Queue(this, "ResearchDlq", { retentionPeriod: Duration.days(14), enforceSSL: true });
    const researchTimeout = Duration.minutes(5);
    const queue = new sqs.Queue(this, "ResearchQueue", {
      visibilityTimeout: Duration.minutes(30),
      deadLetterQueue: { queue: dlq, maxReceiveCount: 3 },
      enforceSSL: true,
    });

    const apiFn = new lambda.Function(this, "ApiFn", {
      ...commonFn,
      functionName: `adventure-sketch-${stage}-api`,
      code: code("api"),
      memorySize: 512,
      timeout: Duration.seconds(29),
      environment: {
        TABLE_NAME: this.table.tableName,
        QUEUE_URL: queue.queueUrl,
        FX_BASE_URL: "https://open.er-api.com/v6",
        RESEARCH_BUCKET: researchBucket.bucketName,
        DAILY_SEARCH_CAP: String(props.dailySearchCap ?? 300),
        EXTRACT_MODEL_ID: extractModelId,
        EXTRACT_INPUT_USD_PER_MTOK: String(props.extractInputUsdPerMTok ?? 0.33),
        EXTRACT_OUTPUT_USD_PER_MTOK: String(props.extractOutputUsdPerMTok ?? 2.75),
        STAGE: stage,
        ORIGIN_VERIFY_SECRET: originSecret.secretValue.unsafeUnwrap(),
      },
    });
    this.table.grantReadWriteData(apiFn);
    queue.grantSendMessages(apiFn);
    // The API only reads research files.
    apiFn.addToRolePolicy(new iam.PolicyStatement({ actions: ["s3:GetObject"], resources: [researchBucket.arnForObjects("research/*")] }));
    // Image extraction: the vision model only, and OCR (Textract has no resource-level permissions for this action).
    apiFn.addToRolePolicy(bedrockInvokeStatement(this, extractModelId, ["bedrock:InvokeModel"]));
    apiFn.addToRolePolicy(new iam.PolicyStatement({ actions: ["textract:DetectDocumentText"], resources: ["*"] }));

    const researchFn = new lambda.Function(this, "ResearchFn", {
      ...commonFn,
      functionName: `adventure-sketch-${stage}-research`,
      code: code("research"),
      memorySize: 1024,
      timeout: researchTimeout,
      environment: {
        TABLE_NAME: this.table.tableName,
        BEDROCK_MODEL_ID: modelId,
        AGENTCORE_GATEWAY_URL: searchGateway.attrGatewayUrl,
        AGENTCORE_REGION: this.region,
        DAILY_JOB_CAP: String(props.dailyJobCap ?? 50),
        DAILY_SEARCH_CAP: String(props.dailySearchCap ?? 300),
        RESEARCH_BUCKET: researchBucket.bucketName,
        STAGE: stage, // metrics namespace AdventureSketch/<stage>
      },
    });
    this.table.grantReadWriteData(researchFn);
    // Only the research Lambda writes research files (a PUT replaces an object atomically; no delete needed).
    researchFn.addToRolePolicy(new iam.PolicyStatement({ actions: ["s3:PutObject"], resources: [researchBucket.arnForObjects("research/*")] }));
    researchBucket.addToResourcePolicy(new iam.PolicyStatement({
      sid: "OnlyResearchLambdaWrites",
      effect: iam.Effect.DENY,
      principals: [new iam.AnyPrincipal()],
      actions: ["s3:PutObject", "s3:DeleteObject"],
      resources: [researchBucket.arnForObjects("*")],
      conditions: { ArnNotEquals: { "aws:PrincipalArn": researchFn.role!.roleArn } },
    }));
    researchFn.addToRolePolicy(
      new iam.PolicyStatement({ actions: ["bedrock-agentcore:InvokeGateway"], resources: [searchGateway.attrGatewayArn] }),
    );
    // No reserved concurrency (owner decision); maxConcurrency caps parallel research runs (Bedrock cost).
    researchFn.addEventSource(new SqsEventSource(queue, { batchSize: 1, maxConcurrency: 2 }));
    researchFn.addToRolePolicy(bedrockInvokeStatement(this, modelId, ["bedrock:InvokeModel", "bedrock:InvokeModelWithResponseStream"]));

    // Background retry of failed research sections: every 30 minutes (the shortest back-off), starts at most a
    // few jobs whose back-off has passed, through the same per-key lock, search cap and queue as the API.
    // It only scans and queues; the research Lambda above does the work. No reserved concurrency.
    const retryFn = new lambda.Function(this, "ResearchRetryFn", {
      ...commonFn,
      functionName: `adventure-sketch-${stage}-research-retry`,
      code: code("research-retry"),
      memorySize: 256,
      timeout: Duration.seconds(60),
      environment: {
        TABLE_NAME: this.table.tableName,
        QUEUE_URL: queue.queueUrl,
        DAILY_SEARCH_CAP: String(props.dailySearchCap ?? 300),
        RETRY_MAX_PER_RUN: "5",
        STAGE: stage,
      },
    });
    this.table.grantReadWriteData(retryFn);
    queue.grantSendMessages(retryFn);
    new events.Rule(this, "ResearchRetryEvery30Min", {
      schedule: events.Schedule.rate(Duration.minutes(30)),
      targets: [new targets.LambdaFunction(retryFn, { retryAttempts: 0 })],
    });

    const fxFn = new lambda.Function(this, "FxRefreshFn", {
      ...commonFn,
      functionName: `adventure-sketch-${stage}-fx-refresh`,
      code: code("fx-refresh"),
      memorySize: 256,
      timeout: Duration.seconds(60),
      environment: { TABLE_NAME: this.table.tableName, FX_BASE_URL: "https://open.er-api.com/v6", STAGE: stage },
    });
    this.table.grantReadWriteData(fxFn);
    new events.Rule(this, "FxDaily", {
      schedule: events.Schedule.cron({ minute: "15", hour: "3" }),
      targets: [new targets.LambdaFunction(fxFn, { retryAttempts: 2 })],
    });

    // ---- Cognito: social login only ----
    const preSignUp = new lambda.Function(this, "PreSignUpFn", {
      runtime: lambda.Runtime.NODEJS_22_X,
      architecture: lambda.Architecture.ARM_64,
      handler: "index.handler",
      code: lambda.Code.fromAsset(path.join(__dirname, "..", "lambda", "pre-signup")),
      timeout: Duration.seconds(10),
      logRetention: logRetentionFor(stage),
    });
    // Referencing the pool ARN here would make a cycle (pool -> trigger -> policy -> pool), so scope by the stack's
    // tags instead: only pools tagged app=adventure-sketch and stage=<stage> (Tags.of(this) above tags the pool).
    preSignUp.addToRolePolicy(
      new iam.PolicyStatement({
        actions: ["cognito-idp:ListUsers", "cognito-idp:AdminLinkProviderForUser"],
        resources: [`arn:${this.partition}:cognito-idp:${this.region}:${this.account}:userpool/*`],
        conditions: { StringEquals: { "aws:ResourceTag/app": "adventure-sketch", "aws:ResourceTag/stage": stage } },
      }),
    );

    this.userPool = new cognito.UserPool(this, "UserPool", {
      userPoolName: `adventure-sketch-${stage}`,
      selfSignUpEnabled: false, // no password sign-up; users only arrive via a federated IdP
      signInAliases: { email: true },
      autoVerify: { email: true },
      standardAttributes: { email: { required: true, mutable: true } },
      accountRecovery: cognito.AccountRecovery.NONE,
      lambdaTriggers: { preSignUp },
      removalPolicy: RemovalPolicy.RETAIN,
      deletionProtection: isProd,
    });
    // CloudFormation re-resolves a dynamic reference only when its resource is part of an update, so the version id is
    // part of the reference: rotating the secret then changes the template and the IdP is updated.
    const googleField = (jsonField: string) =>
      props.googleSecretVersionId
        ? SecretValue.secretsManager(googleSecret.secretArn, { jsonField, versionId: props.googleSecretVersionId })
        : googleSecret.secretValueFromJson(jsonField);
    const google = new cognito.UserPoolIdentityProviderGoogle(this, "GoogleIdp", {
      userPool: this.userPool,
      clientId: googleField("client_id").unsafeUnwrap(),
      clientSecretValue: googleField("client_secret"),
      scopes: ["openid", "email", "profile"],
      attributeMapping: {
        email: cognito.ProviderAttribute.GOOGLE_EMAIL,
        fullname: cognito.ProviderAttribute.GOOGLE_NAME,
        profilePicture: cognito.ProviderAttribute.GOOGLE_PICTURE,
        custom: { email_verified: cognito.ProviderAttribute.other("email_verified") },
      },
    });
    const domain = this.userPool.addDomain("HostedUi", {
      cognitoDomain: { domainPrefix: `adventure-sketch-${stage}-${this.account}` },
    });

    // ---- API Gateway HTTP API ----
    this.httpApi = new apigwv2.HttpApi(this, "HttpApi", {
      apiName: `adventure-sketch-${stage}`,
      createDefaultStage: true,
    });

    // ---- CloudFront (needs the API id only, not the routes, so no cycle with the authorizer) ----
    const apiOrigin = new origins.HttpOrigin(`${this.httpApi.apiId}.execute-api.${this.region}.amazonaws.com`, {
      protocolPolicy: cloudfront.OriginProtocolPolicy.HTTPS_ONLY,
      // CloudFront overwrites a viewer header of this name, so only this distribution can send the value.
      customHeaders: { "x-origin-verify": originSecret.secretValue.unsafeUnwrap() },
    });
    const headers = new cloudfront.ResponseHeadersPolicy(this, "SecurityHeaders", {
      securityHeadersBehavior: {
        strictTransportSecurity: { accessControlMaxAge: Duration.days(365), includeSubdomains: true, override: true },
        contentTypeOptions: { override: true },
        frameOptions: { frameOption: cloudfront.HeadersFrameOption.DENY, override: true },
        referrerPolicy: { referrerPolicy: cloudfront.HeadersReferrerPolicy.NO_REFERRER, override: true },
        contentSecurityPolicy: {
          override: true,
          contentSecurityPolicy: [
            "default-src 'self'",
            "script-src 'self'",
            "style-src 'self' 'unsafe-inline'",
            "img-src 'self' data: https:",
            // RUM: events go to the data plane, credentials come from the Cognito identity endpoint.
            `connect-src 'self' https://*.auth.${this.region}.amazoncognito.com https://dataplane.rum.${this.region}.amazonaws.com https://cognito-identity.${this.region}.amazonaws.com`,
            "frame-ancestors 'none'",
            "base-uri 'self'",
            "form-action 'self'",
          ].join("; "),
        },
      },
    });
    const spaFn = new cloudfront.Function(this, "SpaFallbackFn", {
      code: cloudfront.FunctionCode.fromInline(SPA_FUNCTION),
      runtime: cloudfront.FunctionRuntime.JS_2_0,
    });
    const stripFn = new cloudfront.Function(this, "ApiStripFn", {
      code: cloudfront.FunctionCode.fromInline(API_STRIP_FUNCTION),
      runtime: cloudfront.FunctionRuntime.JS_2_0,
    });
    if (!!props.domainName !== !!props.certificateArn) throw new Error("domainName and certificateArn go together");
    this.distribution = new cloudfront.Distribution(this, "Cdn", {
      // Alias plus certificate (SNI only; CDK's default for a certificate). The default *.cloudfront.net URL keeps working.
      ...(props.domainName && props.certificateArn
        ? { domainNames: [props.domainName], certificate: acm.Certificate.fromCertificateArn(this, "DomainCert", props.certificateArn) }
        : {}),
      defaultRootObject: "index.html",
      webAclId: props.webAclArn,
      minimumProtocolVersion: cloudfront.SecurityPolicyProtocol.TLS_V1_2_2021,
      httpVersion: cloudfront.HttpVersion.HTTP2_AND_3,
      defaultBehavior: {
        origin: origins.S3BucketOrigin.withOriginAccessControl(webBucket),
        viewerProtocolPolicy: cloudfront.ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
        responseHeadersPolicy: headers,
        functionAssociations: [{ function: spaFn, eventType: cloudfront.FunctionEventType.VIEWER_REQUEST }],
      },
      additionalBehaviors: {
        "/api/*": {
          origin: apiOrigin,
          viewerProtocolPolicy: cloudfront.ViewerProtocolPolicy.HTTPS_ONLY,
          allowedMethods: cloudfront.AllowedMethods.ALLOW_ALL,
          cachePolicy: cloudfront.CachePolicy.CACHING_DISABLED,
          // Forwards every viewer header except Host, including Authorization.
          originRequestPolicy: cloudfront.OriginRequestPolicy.ALL_VIEWER_EXCEPT_HOST_HEADER,
          responseHeadersPolicy: headers,
          functionAssociations: [{ function: stripFn, eventType: cloudfront.FunctionEventType.VIEWER_REQUEST }],
        },
      },
    });
    const cdnOrigin = `https://${this.distribution.distributionDomainName}`;
    // The app's public base URL: the custom domain when the stage has one, else the CloudFront default.
    const webOrigin = props.domainName ? `https://${props.domainName}` : cdnOrigin;
    // Share link base URL (<base>/s/<token>). Set after the distribution exists: the distribution needs only the API id,
    // not the function, so there is no cycle. Every path, including /s/*, gets Referrer-Policy: no-referrer from `headers`.
    apiFn.addEnvironment("WEB_BASE_URL", webOrigin);

    // ---- Cognito app client (public, PKCE, Google only) ----
    // The CloudFront default URL stays registered next to the custom domain.
    const appOrigins = [...new Set([webOrigin, cdnOrigin])];
    const callbackUrls = appOrigins.flatMap((o) => [`${o}/auth/callback`, `${o}/`]);
    const logoutUrls = appOrigins.map((o) => `${o}/`);
    if (!isProd) {
      callbackUrls.push("http://localhost:5173/auth/callback", "http://localhost:5173/");
      logoutUrls.push("http://localhost:5173/");
    }
    this.userPoolClient = this.userPool.addClient("WebClient", {
      userPoolClientName: `adventure-sketch-${stage}-web`,
      generateSecret: false,
      authFlows: {}, // overridden below: an empty set would emit nothing and Cognito would then enable SRP and custom auth
      supportedIdentityProviders: [cognito.UserPoolClientIdentityProvider.GOOGLE],
      oAuth: {
        flows: { authorizationCodeGrant: true },
        scopes: [cognito.OAuthScope.OPENID, cognito.OAuthScope.EMAIL, cognito.OAuthScope.PROFILE],
        callbackUrls,
        logoutUrls,
      },
      idTokenValidity: Duration.hours(1),
      accessTokenValidity: Duration.hours(1),
      refreshTokenValidity: Duration.days(30),
      enableTokenRevocation: true,
      preventUserExistenceErrors: true,
    });
    this.userPoolClient.node.addDependency(google);
    // Only refresh tokens. The hosted UI authorization-code flow does not use ExplicitAuthFlows (that list governs the
    // direct InitiateAuth/AdminInitiateAuth APIs), so login still works; token refresh via /oauth2/token needs this flow.
    (this.userPoolClient.node.defaultChild as cognito.CfnUserPoolClient).explicitAuthFlows = ["ALLOW_REFRESH_TOKEN_AUTH"];

    // ---- Routes: public ones have no authorizer, everything else needs the ID token ----
    const authorizer = new HttpJwtAuthorizer(
      "CognitoJwt",
      `https://cognito-idp.${this.region}.amazonaws.com/${this.userPool.userPoolId}`,
      { jwtAudience: [this.userPoolClient.userPoolClientId], authorizerName: "cognito-id-token" },
    );
    const integration = new HttpLambdaIntegration("ApiIntegration", apiFn);
    const publicRoutes: [apigwv2.HttpMethod, string][] = [
      [apigwv2.HttpMethod.GET, "/health"],
      // Static country list (openapi `security: []`). Deliberately public: no user data, cheap, cacheable. Documented in DESIGN.
      [apigwv2.HttpMethod.GET, "/meta/countries"],
      // Flag SVGs (openapi `security: []`): static public-domain or free-licence images, loaded by <img>, no token.
      [apigwv2.HttpMethod.GET, "/meta/flags/{file}"],
      [apigwv2.HttpMethod.GET, "/shared/{proxy+}"],
    ];
    const sharedRoutes: apigwv2.HttpRoute[] = [];
    for (const [method, p] of publicRoutes) {
      sharedRoutes.push(...this.httpApi.addRoutes({
        path: p,
        methods: [method],
        integration,
        authorizer: new apigwv2.HttpNoneAuthorizer(),
      }));
    }
    this.httpApi.addRoutes({
      path: "/{proxy+}",
      methods: [apigwv2.HttpMethod.ANY],
      integration,
      authorizer,
    });

    // Throttle the public share route. Stage-wide defaults are modest too.
    const cfnStage = this.httpApi.defaultStage!.node.defaultChild as apigwv2.CfnStage;
    // Access log: the route KEY (the template, e.g. `GET /shared/{proxy+}`), never the raw path: share tokens are in
    // the path. No IP, no headers, no query string, no identity.
    const accessLogs = new logs.LogGroup(this, "ApiAccessLogs", {
      logGroupName: `/aws/vendedlogs/adventure-sketch-${stage}/api-access`,
      retention: logRetentionFor(stage),
      removalPolicy: RemovalPolicy.DESTROY,
    });
    cfnStage.accessLogSettings = {
      destinationArn: accessLogs.logGroupArn,
      format: JSON.stringify({
        requestId: "$context.requestId", routeKey: "$context.routeKey", status: "$context.status",
        responseLatency: "$context.responseLatency", integrationLatency: "$context.integrationLatency",
        integrationStatus: "$context.integrationStatus", errorMessage: "$context.error.messageString",
        authorizerError: "$context.authorizer.error",
      }),
    };
    // API Gateway throttles per route, not per client, so these are a global ceiling. The per-IP limit is the WAF
    // rate rule on CloudFront (WafStack): sized so one abusive IP is blocked well before it can use the shared budget.
    cfnStage.defaultRouteSettings = { throttlingBurstLimit: 200, throttlingRateLimit: 100 };
    cfnStage.routeSettings = {
      "GET /shared/{proxy+}": { ThrottlingBurstLimit: 100, ThrottlingRateLimit: 50 },
    };
    // The stage must be created after the route it has settings for, or CloudFormation fails with "Unable to find Route".
    for (const r of sharedRoutes) cfnStage.node.addDependency(r);

    // ---- Alarms, dashboard and saved queries (observability.ts) ----
    const alarmTopic = new sns.Topic(this, "AlarmTopic", { enforceSSL: true });
    if (props.alarmEmail) alarmTopic.addSubscription(new subs.EmailSubscription(props.alarmEmail));
    this.observability = new Observability(this, "Observability", {
      stage, region: this.region, alarmTopic, notify: !!props.alarmEmail,
      apiFn, researchFn, retryFn, fxFn, table: this.table, queue, dlq, httpApi: this.httpApi, distribution: this.distribution,
      userPool: this.userPool, userPoolClientId: this.userPoolClient.userPoolClientId,
      bedrockModelId: modelId, dailyJobCap: props.dailyJobCap ?? 50, dailySearchCap: props.dailySearchCap ?? 300,
    });

    // AWS Budgets needs a subscriber, so the budget exists only when an alarm email is given.
    if (props.alarmEmail) {
      new budgets.CfnBudget(this, "BedrockBudget", {
        budget: {
          budgetName: `adventure-sketch-${stage}-bedrock-monthly`,
          budgetType: "COST",
          timeUnit: "MONTHLY",
          budgetLimit: { amount: props.bedrockBudgetUsd ?? 20, unit: "USD" },
          costFilters: { Service: ["Amazon Bedrock"] },
        },
        notificationsWithSubscribers: [80, 100].map((threshold) => ({
          notification: {
            notificationType: "ACTUAL",
            comparisonOperator: "GREATER_THAN",
            threshold,
            thresholdType: "PERCENTAGE",
          },
          subscribers: [{ subscriptionType: "EMAIL", address: props.alarmEmail! }],
        })),
      });
    }

    // ---- CloudWatch RUM (real user monitoring). Sample rate: context rumSampleRate, default 1.0 on dev, 0.1 on prod ----
    new Rum(this, "Rum", {
      stage,
      domain: props.domainName ?? this.distribution.distributionDomainName,
      sampleRate: Number(this.node.tryGetContext("rumSampleRate") ?? (isProd ? 0.1 : 1)),
      enableXRay: this.node.tryGetContext("rumXRay") === "true",
    });

    // ---- Outputs (read by deploy.yml, names are a contract) ----
    const out = (name: string, value: string, description: string) =>
      new CfnOutput(this, name, { value, description });
    out("ApiUrl", this.httpApi.apiEndpoint, "API Gateway URL. Refuses requests that CloudFront did not send (403)");
    out("WebUrl", webOrigin, "URL of the web app (custom domain when set)");
    out("CloudFrontDomain", this.distribution.distributionDomainName, "CloudFront domain name: the target of the DNS CNAME for the custom domain");
    out("WebBucketName", webBucket.bucketName, "S3 bucket for the web build");
    out("DistributionId", this.distribution.distributionId, "CloudFront distribution id");
    out("TableName", this.table.tableName, "DynamoDB table");
    out("QueueUrl", queue.queueUrl, "Research queue");
    out("ResearchBucketName", researchBucket.bucketName, "Private S3 bucket of the briefing research pool");
    out("UserPoolId", this.userPool.userPoolId, "Cognito user pool id");
    out("UserPoolClientId", this.userPoolClient.userPoolClientId, "Cognito app client id (VITE_COGNITO_CLIENT_ID)");
    out("CognitoDomain", domain.baseUrl(), "Hosted UI base URL (VITE_COGNITO_DOMAIN)");
    out("CognitoRedirectUri", `${webOrigin}/auth/callback`, "VITE_COGNITO_REDIRECT_URI");
    out("CognitoLogoutUri", `${webOrigin}/`, "VITE_COGNITO_LOGOUT_URI");
    out("GoogleSecretArn", googleSecret.secretArn, "Fill with the Google OAuth client (manual step)");
    out("SearchGatewayUrl", searchGateway.attrGatewayUrl, "AgentCore Gateway (web search) MCP endpoint");
    out("GoogleRedirectUri", `${domain.baseUrl()}/oauth2/idpresponse`, "Authorized redirect URI for the Google OAuth client");
    out("DashboardUrl", this.observability.dashboardUrl, "CloudWatch dashboard AdventureSketch-<stage>: all metrics, alarms and real-user monitoring");
    out("StubLambdas", this.stubLambdas.join(",") || "none", "Lambdas built from the stub asset (must be none when deploying)");
  }
}
