# TriPlan

Collaborative trip-itinerary planner. Contract: [docs/DESIGN.md](docs/DESIGN.md) and [docs/openapi.yaml](docs/openapi.yaml) (API source of truth).

| Dir | Stack |
|---|---|
| `api/` | Rust workspace (domain, lambda, local server) |
| `web/` | Vite + React + TypeScript |
| `infra/` | AWS CDK (TypeScript), region us-east-2 |
| `.github/` | CI/CD with GitHub OIDC to AWS |

## Local quick start

Needs Rust, Node 22, Docker.

```
make setup   # install dependencies
make dev     # DynamoDB Local :8000, API :3001, web :5173 (dev auth, no AWS account needed)
make test
make e2e         # Playwright against the local API and web (needs Chromium)
make test-dynamo  # API tests against DynamoDB Local (docker)
make build
make gen     # regenerate web API types from docs/openapi.yaml
make lint
make down    # stop DynamoDB Local
```

Cognito login, Google OAuth, Bedrock and the Brave key cannot run locally. Local research uses `RESEARCH_MODE=stub`.

## Infrastructure

`infra/` has these stacks:

| Stack | Account | What |
|---|---|---|
| `TriplanDevWaf` | 111111111111 (us-east-1) | WAF web ACL for CloudFront, per-IP rate limits. Skip with `-c waf=false`. |
| `TriplanOidcDev` | 111111111111 | GitHub OIDC provider + role `triplan-github-deploy-dev` |
| `TriplanDev` | 111111111111 | table, Cognito, API, Lambdas, queue, web hosting, alarms |
| `TriplanOidcProd`, `TriplanProd` | `PROD_ACCOUNT_ID` (222222222222) | same for prod. Not synthesized unless `PROD_ACCOUNT_ID` is set. |

Useful commands (in `infra/`): `npm test`, `npx cdk synth`. Synth works without Lambda builds (a stub asset is used). Deploys use `-c requireLambdas=true`, which fails if any Lambda zip is missing.

Optional environment variables for synth/deploy: `ALARM_EMAIL` (alarm emails + Bedrock budget), `BEDROCK_MODEL_ID` (inference profile, default `us.anthropic.claude-sonnet-4-5-20250929-v1:0`), `GITHUB_OIDC_PROVIDER_ARN` (reuse an existing provider), `PROD_ACCOUNT_ID`.

## Deploy runbook (first deploy to dev, us-east-2)

Dev account: `111111111111`. Nothing below is run by CI except the last deploy step. Run steps 1 to 3 once, from an admin shell (`aws sts get-caller-identity` must show the dev account).

### 1. Bootstrap CDK in two regions
```
cd infra && npm ci
npx cdk bootstrap aws://111111111111/us-east-2
npx cdk bootstrap aws://111111111111/us-east-1   # the WAF stack lives in us-east-1
```

### 2. Deploy the OIDC stack
If the account already has a GitHub OIDC provider, reuse it:
`export GITHUB_OIDC_PROVIDER_ARN=arn:aws:iam::111111111111:oidc-provider/token.actions.githubusercontent.com`

```
npx cdk deploy TriplanOidcDev
```
This creates role `triplan-github-deploy-dev`. Only jobs of `rdbatch/triplan` in the GitHub environment `dev` can assume it. Redeploy this stack whenever its code changes (the role also needs to reach the us-east-1 bootstrap roles) and before the first pipeline run.

### 3. GitHub settings
Create environments `dev` and `prod` and apply this checklist (same as [.github/SETTINGS.md](.github/SETTINGS.md)):
- Environment `dev`: deployment branches = Selected branches, `main` only.
- Environment `prod`: required reviewer = the owner; prevent self-review = **off**; deployment branches = `main` only. A prod release needs one approval.
- Repository > Actions > General > Workflow permissions: read-only by default.
- Branch protection on `main`: require a PR and the CI checks.
- Variables: `ALARM_EMAIL`, `BEDROCK_MODEL_ID` (optional), `PROD_ACCOUNT_ID` = `222222222222` (when prod goes live).
 Optional repository variables: `ALARM_EMAIL` (alarm emails and a 20 USD Bedrock budget), `BEDROCK_MODEL_ID`. No AWS keys are stored in GitHub: the role ARN is built from the account id in `deploy.yml`.

### 4. Google OAuth client
Google Cloud Console > APIs & Services > Credentials > Create OAuth client ID > Web application.
- Authorized JavaScript origin: `https://triplan-dev-111111111111.auth.us-east-2.amazoncognito.com`
- Authorized redirect URI: `https://triplan-dev-111111111111.auth.us-east-2.amazoncognito.com/oauth2/idpresponse` (the stack output `GoogleRedirectUri`)

Keep the client id and secret for step 6. If the consent screen is in "Testing", add your Google accounts as test users.

### 5. Bedrock
In the Bedrock console (us-east-2) > Model access, enable Anthropic Claude Sonnet 4.5. The Lambda calls the cross-region inference profile `us.anthropic.claude-sonnet-4-5-20250929-v1:0` (default). To use another one, set the repository variable `BEDROCK_MODEL_ID` to its profile id (list them with `aws bedrock list-inference-profiles --region us-east-2`). IAM allows only that profile and its foundation model.

### 6. First deploy and secrets
The stack creates two secrets with `REPLACE_ME` values, so the first deploy works but Google login does not yet.
1. Run the deploy: GitHub > Actions > Deploy > Run workflow on `main` (or merge to `main`). It deploys `TriplanDevWaf` (us-east-1), then `TriplanDev`, builds the web app and publishes it.
2. Put the real values in the secrets:
   ```
   aws secretsmanager put-secret-value --region us-east-2 --secret-id triplan/dev/google-oauth \
     --secret-string '{"client_id":"<id>","client_secret":"<secret>"}'
   aws secretsmanager put-secret-value --region us-east-2 --secret-id triplan/dev/brave-api-key \
     --secret-string '<Brave Search API key>'
   ```
   The Brave key comes from [brave.com/search/api](https://brave.com/search/api/) (a Search plan key). The research Lambda reads it at run time, so no redeploy.
3. Run the Deploy workflow again. Cognito reads the Google secret only while CloudFormation deploys, so Google login works after this second run.

### 7. Smoke test
Take the URLs from the `TriplanDev` stack outputs (CloudFormation console, or `aws cloudformation describe-stacks --region us-east-2 --stack-name TriplanDev`).
1. `curl -i <WebUrl>/api/health` returns 200. `curl -I <WebUrl>/` shows `referrer-policy: no-referrer` and the CSP.
2. Open `<WebUrl>`, sign in with Google. A new user lands on the trips list.
3. Create a trip, add a city and an item, reload: the data stays.
4. Create a share link, open `<WebUrl>/s/<token>` in a private window: it shows only the shared sections. Check the link starts with the `WebUrl` host (`WEB_BASE_URL` is set from the CloudFront domain).
5. Money tab: request research for an item. It should finish within a minute. If not, read the `triplan-dev-research` log group and the DLQ alarm.
6. Check the Lambda log groups for errors and that the alarm emails (if `ALARM_EMAIL` is set) are confirmed.

### Prod and the prod account id
1. Set the repository variable `PROD_ACCOUNT_ID` to `222222222222` (the prod account id; Settings > Secrets and variables > Actions > Variables). It plugs into `deploy.yml` (the `prod` job, role ARN) and, as `export PROD_ACCOUNT_ID=222222222222`, into the CDK app (`infra/bin/triplan.ts` creates `TriplanProd`, `TriplanProdWaf`, `TriplanOidcProd` only then).
2. In the prod account, repeat steps 1, 2, 4 (redirect URI uses the prod Cognito domain `triplan-prod-<account>`), 5 and 6. Secrets are named `triplan/prod/...`.
3. The `prod` job waits for approval on the `prod` environment. It is skipped while the variable is empty. One approval per release (only the `deploy` job is bound to the environment).

### Deploy role policies (reference)
These are the roles step 2 creates. The prod role needs `PROD_ACCOUNT_ID=222222222222` when the stack is deployed. The blocks are generated from `infra/lib/oidc-stack.ts` (existing OIDC provider case, partition `aws`); a jest test (`infra/test/oidc-docs.test.ts`) fails if they drift from the synth output. If the account has no GitHub OIDC provider yet, the stack creates one and the `Federated` value is that provider's ARN.

#### `triplan-github-deploy-dev` (111111111111)

Trust policy:

<!-- oidc:dev:trust -->
```json
{
  "Statement": [
    {
      "Action": "sts:AssumeRoleWithWebIdentity",
      "Condition": {
        "StringEquals": {
          "token.actions.githubusercontent.com:aud": "sts.amazonaws.com",
          "token.actions.githubusercontent.com:sub": "repo:rdbatch/triplan:environment:dev"
        }
      },
      "Effect": "Allow",
      "Principal": {
        "Federated": "arn:aws:iam::111111111111:oidc-provider/token.actions.githubusercontent.com"
      }
    }
  ],
  "Version": "2012-10-17"
}
```

Permissions policy (inline, attached to the role):

<!-- oidc:dev:permissions -->
```json
{
  "Statement": [
    {
      "Action": "sts:AssumeRole",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:iam::111111111111:role/cdk-hnb659fds-*-111111111111-us-east-2",
        "arn:aws:iam::111111111111:role/cdk-hnb659fds-*-111111111111-us-east-1"
      ]
    },
    {
      "Action": "cloudformation:DescribeStacks",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:cloudformation:us-east-2:111111111111:stack/Triplan*/*",
        "arn:aws:cloudformation:us-east-1:111111111111:stack/Triplan*/*"
      ]
    },
    {
      "Action": [
        "s3:ListBucket",
        "s3:GetBucketLocation"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:s3:::triplan-dev-web-111111111111-us-east-2"
    },
    {
      "Action": [
        "s3:PutObject",
        "s3:DeleteObject",
        "s3:GetObject"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:s3:::triplan-dev-web-111111111111-us-east-2/*"
    },
    {
      "Action": [
        "cloudfront:CreateInvalidation",
        "cloudfront:GetInvalidation"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:cloudfront::111111111111:distribution/*"
    }
  ],
  "Version": "2012-10-17"
}
```

#### `triplan-github-deploy-prod` (222222222222)

Trust policy:

<!-- oidc:prod:trust -->
```json
{
  "Statement": [
    {
      "Action": "sts:AssumeRoleWithWebIdentity",
      "Condition": {
        "StringEquals": {
          "token.actions.githubusercontent.com:aud": "sts.amazonaws.com",
          "token.actions.githubusercontent.com:sub": "repo:rdbatch/triplan:environment:prod"
        }
      },
      "Effect": "Allow",
      "Principal": {
        "Federated": "arn:aws:iam::222222222222:oidc-provider/token.actions.githubusercontent.com"
      }
    }
  ],
  "Version": "2012-10-17"
}
```

Permissions policy (inline, attached to the role):

<!-- oidc:prod:permissions -->
```json
{
  "Statement": [
    {
      "Action": "sts:AssumeRole",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:iam::222222222222:role/cdk-hnb659fds-*-222222222222-us-east-2",
        "arn:aws:iam::222222222222:role/cdk-hnb659fds-*-222222222222-us-east-1"
      ]
    },
    {
      "Action": "cloudformation:DescribeStacks",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:cloudformation:us-east-2:222222222222:stack/Triplan*/*",
        "arn:aws:cloudformation:us-east-1:222222222222:stack/Triplan*/*"
      ]
    },
    {
      "Action": [
        "s3:ListBucket",
        "s3:GetBucketLocation"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:s3:::triplan-prod-web-222222222222-us-east-2"
    },
    {
      "Action": [
        "s3:PutObject",
        "s3:DeleteObject",
        "s3:GetObject"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:s3:::triplan-prod-web-222222222222-us-east-2/*"
    },
    {
      "Action": [
        "cloudfront:CreateInvalidation",
        "cloudfront:GetInvalidation"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:cloudfront::222222222222:distribution/*"
    }
  ],
  "Version": "2012-10-17"
}
```


### What the pipeline does
`ci.yml` (PR and main): Rust fmt/clippy/test, web (generated types up to date, lint, test, build), CDK build/test/synth, DynamoDB Local store tests, Playwright e2e, OpenAPI lint, actionlint.
`deploy.yml` (after CI passes on a push to `main`, or by hand from `main`): without AWS credentials it builds the Lambdas (`cargo lambda build --release --arm64`) and the web app (with placeholders for the Cognito values). Then one job bound to the environment (the only approval for prod) configures credentials, runs `cdk deploy`, fills the stack outputs into the web build, uploads it to S3 and invalidates CloudFront.

### Roll back
Redeploy a previous commit with the `Deploy` workflow. The table, buckets and user pool are retained on stack deletion.
