# Adventure Sketch

Collaborative trip-itinerary planner. Contract: [docs/DESIGN.md](docs/DESIGN.md) and [docs/openapi.yaml](docs/openapi.yaml) (API source of truth). Monitoring: [docs/OBSERVABILITY.md](docs/OBSERVABILITY.md) (dashboard `AdventureSketch-<stage>`, metrics, alarms).

Real user monitoring (CloudWatch RUM): what is collected, privacy, cost, metrics: [docs/RUM.md](docs/RUM.md).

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

Cognito login, Google OAuth, Bedrock and AgentCore web search cannot run locally. Local research uses `RESEARCH_MODE=stub`, and image extraction uses a stub extractor that returns canned lodging values (`RESEARCH_MODE=bedrock` calls the real model).

## Infrastructure

`infra/` has these stacks:

| Stack | Account | What |
|---|---|---|
| `AdventureSketchDevWaf` | <DEV_ACCOUNT_ID> (us-east-1) | WAF web ACL for CloudFront, per-IP rate limits. Skip with `-c waf=false`. |
| `AdventureSketchDev` | <DEV_ACCOUNT_ID> | table, Cognito, API, Lambdas, queue, web hosting, alarms |
| `AdventureSketchProd` | `ACCOUNT_ID` of the `prod` environment | same for prod. One stage per synth/deploy (`STAGE=prod`). |

Useful commands (in `infra/`): `npm test`, `npx cdk synth`. Synth works without Lambda builds (a stub asset is used). Deploys use `-c requireLambdas=true`, which fails if any Lambda zip is missing.

Optional environment variables for synth/deploy: `ALARM_EMAIL` (alarm emails + Bedrock budget), `BEDROCK_MODEL_ID` (inference profile, default `us.amazon.ergo-1.0`), `EXTRACT_MODEL_ID` (vision-capable inference profile for image extraction, default `us.amazon.nova-2-lite-v1:0`), `GITHUB_OIDC_PROVIDER_ARN` (reuse an existing provider). Required: `STAGE` (`dev` or `prod`) and `ACCOUNT_ID` (12 digits). The app builds one stage per run.

## Deploy runbook (first deploy to dev, us-east-2)

Dev account: `<DEV_ACCOUNT_ID>` (no account ids are stored in this repo; `<DEV_ACCOUNT_ID>` and `<PROD_ACCOUNT_ID>` below stand for the `ACCOUNT_ID` of each stage; in a dev-account shell run `export STAGE=dev ACCOUNT_ID=$(aws sts get-caller-identity --query Account --output text)`, and set the same value as the secret `ACCOUNT_ID` of the GitHub environment `dev`). Nothing below is run by CI except the last deploy step. Run steps 1 to 3 once, from an admin shell (`aws sts get-caller-identity` must show the dev account).

### 1. Bootstrap CDK in two regions
```
cd infra && npm ci
npx cdk bootstrap aws://$ACCOUNT_ID/us-east-2
npx cdk bootstrap aws://$ACCOUNT_ID/us-east-1   # the WAF stack lives in us-east-1
```

### 2. Create the deploy role (CloudFormation, by hand)
Create the role once per account from `infra/bootstrap/github-deploy-role.yaml`. The exact commands for dev and prod are in [infra/bootstrap/README.md](infra/bootstrap/README.md). It makes role `adventure-sketch-github-deploy-<stage>`. Only jobs of `rdbatch/adventure-sketch` in the GitHub environment `dev` (or `prod`) can assume it. Do this before the first pipeline run. No role-ARN secret is needed: the workflows build the ARN from the account id and stage.

### 3. GitHub settings
Create environments `dev` and `prod` and apply this checklist (same as [.github/SETTINGS.md](.github/SETTINGS.md)):
- Environment `dev`: deployment branches = Selected branches, `main` only. To deploy a pull request to dev before merging, add that branch name under Deployment branches and tags, run `gh workflow run Deploy -R rdbatch/adventure-sketch --ref <branch> -f stage=dev`, and remove the entry afterwards.
- Environment `prod`: required reviewer = the owner; prevent self-review = **off**; deployment branches = `main` only. A prod release needs one approval.
- Repository > Actions > General > Workflow permissions: read-only by default.
- Branch protection on `main`: require a PR and the Build checks.
- Variables: `ALARM_EMAIL`, `BEDROCK_MODEL_ID` (optional). Environment secrets (Settings > Environments > `dev` / `prod` > Environment secrets): `ACCOUNT_ID`, the account id of that stage. Each environment has its own. The deploy job fails early while it is unset.
 Optional repository variables: `ALARM_EMAIL` (alarm emails and a 20 USD Bedrock budget), `BEDROCK_MODEL_ID`. No AWS keys are stored in GitHub: the role ARN is built from the account id in `deploy.yml`.

### 4. Google OAuth client
Google Cloud Console > APIs & Services > Credentials > Create OAuth client ID > Web application.
- Authorized JavaScript origin: `https://adventure-sketch-dev-<DEV_ACCOUNT_ID>.auth.us-east-2.amazoncognito.com`
- Authorized redirect URI: `https://adventure-sketch-dev-<DEV_ACCOUNT_ID>.auth.us-east-2.amazoncognito.com/oauth2/idpresponse` (the stack output `GoogleRedirectUri`)

Keep the client id and secret for step 6. If the consent screen is in "Testing", add your Google accounts as test users.

### 5. Bedrock
In the Bedrock console (us-east-2) > Model access, enable Amazon Ergo-1.0 (if access is not already on). The Lambda calls the US cross-region inference profile `us.amazon.ergo-1.0` (default; it routes to us-east-2, no In-Region option). Ergo is an Amazon model billed under Amazon Bedrock, so the Bedrock budget alarm covers it and AWS credits apply. Cost at 1.10 USD in / 3.30 USD out per 1M tokens: about 0.30 USD at the per-job caps (150k in, 40k out), usually far less. To use another profile, set the repository variable `BEDROCK_MODEL_ID` to its id or full ARN (list them with `aws bedrock list-inference-profiles --region us-east-2`). IAM allows only that profile and its foundation model. Image extraction (prefilling a form from a picture) needs model access to Amazon Nova 2 Lite too: the API Lambda calls `us.amazon.nova-2-lite-v1:0` by default, set the repository variable `EXTRACT_MODEL_ID` to use another vision-capable profile, and `EXTRACT_INPUT_USD_PER_MTOK` and `EXTRACT_OUTPUT_USD_PER_MTOK` to its prices (defaults match Nova 2 Lite). All extractions together stop at 10 USD of model spend per UTC day. Its IAM statement covers only that profile and its foundation model.

### 6. First deploy and secrets
The stack creates one secret with `REPLACE_ME` values, so the first deploy works but Google login does not yet.
1. Run the deploy: GitHub > Actions > Deploy > Run workflow on `main` (or merge to `main`). It deploys `AdventureSketchDevWaf` (us-east-1), then `AdventureSketchDev`, builds the web app and publishes it.
2. Put the real values in the secrets:
   ```
   aws secretsmanager put-secret-value --region us-east-2 --secret-id adventure-sketch/dev/google-oauth \
     --secret-string '{"client_id":"<id>","client_secret":"<secret>"}'
   ```
   Web search needs no key. The stack creates an AgentCore Gateway with the managed Web Search connector, and the research Lambda calls it with its IAM role (SigV4). Queries cost $7 per 1,000 after the monthly free queries (see `api/crates/research/README.md`).
3. Run the Deploy workflow again (same steps to rotate the Google secret later). CloudFormation reads a secret only when the resource using it is updated, so the Deploy job looks up the current secret version id (`secretsmanager:ListSecretVersionIds`, never the value) and passes it as `GOOGLE_SECRET_VERSION_ID`. The Cognito Google provider pins a `resolve:secretsmanager` reference ending in the version id, so a new secret version changes the template and updates the provider. The id is not secret. If the job warns that it could not read the version id, update the deploy role stack (see `infra/bootstrap/README.md`); without the id the deploy runs unpinned and a rotated secret does not reach Cognito.

### 7. Smoke test
Take the URLs from the `AdventureSketchDev` stack outputs (CloudFormation console, or `aws cloudformation describe-stacks --region us-east-2 --stack-name AdventureSketchDev`).
1. `curl -i <WebUrl>/api/health` returns 200. `curl -I <WebUrl>/` shows `referrer-policy: no-referrer` and the CSP.
2. Open `<WebUrl>`, sign in with Google. A new user lands on the trips list.
3. Create a trip, add a city and an item, reload: the data stays.
4. Create a share link, open `<WebUrl>/s/<token>` in a private window: it shows only the shared sections. Check the link starts with the `WebUrl` host (`WEB_BASE_URL` is set from the CloudFront domain).
5. Money tab: request research for an item. It should finish within a minute. If not, read the `adventure-sketch-dev-research` log group and the DLQ alarm.
6. Check the Lambda log groups for errors and that the alarm emails (if `ALARM_EMAIL` is set) are confirmed.

### Prod and the prod account id
1. Set the secret `ACCOUNT_ID` of the GitHub environment `prod` to the prod account id (Settings > Environments > prod > Environment secrets). The deploy job reads it (role ARN, `cdk deploy`) after the approval. Locally: `export STAGE=prod ACCOUNT_ID=<PROD_ACCOUNT_ID>`; `infra/bin/adventure-sketch.ts` then builds `AdventureSketchProd`, `AdventureSketchProdWaf`, `AdventureSketchOidcProd`.
2. In the prod account, repeat steps 1, 2, 4 (redirect URI uses the prod Cognito domain `adventure-sketch-prod-<account>`), 5 and 6. Secrets are named `adventure-sketch/prod/...`.
3. The `prod` job waits for approval on the `prod` environment. It fails early if `ACCOUNT_ID` of that environment is unset. One approval per release (only the `deploy` job is bound to the environment).

### Deploy role policies (reference)
These are the roles step 2 creates (the CloudFormation template matches `infra/lib/oidc-stack.ts`, checked by a test). The prod role is built with `STAGE=prod ACCOUNT_ID=<PROD_ACCOUNT_ID>`. The blocks are generated from `infra/lib/oidc-stack.ts` (existing OIDC provider case, partition `aws`); a jest test (`infra/test/oidc-docs.test.ts`) fails if they drift from the synth output. If the account has no GitHub OIDC provider yet, the stack creates one and the `Federated` value is that provider's ARN.

#### `adventure-sketch-github-deploy-dev` (<DEV_ACCOUNT_ID>)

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
          "token.actions.githubusercontent.com:sub": [
            "repo:rdbatch/adventure-sketch:environment:dev",
            "repo:rdbatch@543635/adventure-sketch@1489895812:environment:dev"
          ]
        }
      },
      "Effect": "Allow",
      "Principal": {
        "Federated": "arn:aws:iam::<DEV_ACCOUNT_ID>:oidc-provider/token.actions.githubusercontent.com"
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
        "arn:aws:iam::<DEV_ACCOUNT_ID>:role/cdk-hnb659fds-*-<DEV_ACCOUNT_ID>-us-east-2",
        "arn:aws:iam::<DEV_ACCOUNT_ID>:role/cdk-hnb659fds-*-<DEV_ACCOUNT_ID>-us-east-1"
      ]
    },
    {
      "Action": "cloudformation:DescribeStacks",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:cloudformation:us-east-2:<DEV_ACCOUNT_ID>:stack/AdventureSketch*/*",
        "arn:aws:cloudformation:us-east-1:<DEV_ACCOUNT_ID>:stack/AdventureSketch*/*",
        "arn:aws:cloudformation:us-east-2:<DEV_ACCOUNT_ID>:stack/Triplan*/*",
        "arn:aws:cloudformation:us-east-1:<DEV_ACCOUNT_ID>:stack/Triplan*/*"
      ]
    },
    {
      "Action": [
        "s3:ListBucket",
        "s3:GetBucketLocation"
      ],
      "Effect": "Allow",
      "Resource": [
        "arn:aws:s3:::adventure-sketch-dev-web-<DEV_ACCOUNT_ID>-us-east-2",
        "arn:aws:s3:::triplan-dev-web-<DEV_ACCOUNT_ID>-us-east-2"
      ]
    },
    {
      "Action": [
        "s3:PutObject",
        "s3:DeleteObject",
        "s3:GetObject"
      ],
      "Effect": "Allow",
      "Resource": [
        "arn:aws:s3:::adventure-sketch-dev-web-<DEV_ACCOUNT_ID>-us-east-2/*",
        "arn:aws:s3:::triplan-dev-web-<DEV_ACCOUNT_ID>-us-east-2/*"
      ]
    },
    {
      "Action": [
        "cloudfront:CreateInvalidation",
        "cloudfront:GetInvalidation"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:cloudfront::<DEV_ACCOUNT_ID>:distribution/*"
    },
    {
      "Action": "secretsmanager:ListSecretVersionIds",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:secretsmanager:us-east-2:<DEV_ACCOUNT_ID>:secret:adventure-sketch/dev/*",
        "arn:aws:secretsmanager:us-east-2:<DEV_ACCOUNT_ID>:secret:triplan/dev/*"
      ]
    }
  ],
  "Version": "2012-10-17"
}
```

#### `adventure-sketch-github-deploy-prod` (<PROD_ACCOUNT_ID>)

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
          "token.actions.githubusercontent.com:sub": [
            "repo:rdbatch/adventure-sketch:environment:prod",
            "repo:rdbatch@543635/adventure-sketch@1489895812:environment:prod"
          ]
        }
      },
      "Effect": "Allow",
      "Principal": {
        "Federated": "arn:aws:iam::<PROD_ACCOUNT_ID>:oidc-provider/token.actions.githubusercontent.com"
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
        "arn:aws:iam::<PROD_ACCOUNT_ID>:role/cdk-hnb659fds-*-<PROD_ACCOUNT_ID>-us-east-2",
        "arn:aws:iam::<PROD_ACCOUNT_ID>:role/cdk-hnb659fds-*-<PROD_ACCOUNT_ID>-us-east-1"
      ]
    },
    {
      "Action": "cloudformation:DescribeStacks",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:cloudformation:us-east-2:<PROD_ACCOUNT_ID>:stack/AdventureSketch*/*",
        "arn:aws:cloudformation:us-east-1:<PROD_ACCOUNT_ID>:stack/AdventureSketch*/*",
        "arn:aws:cloudformation:us-east-2:<PROD_ACCOUNT_ID>:stack/Triplan*/*",
        "arn:aws:cloudformation:us-east-1:<PROD_ACCOUNT_ID>:stack/Triplan*/*"
      ]
    },
    {
      "Action": [
        "s3:ListBucket",
        "s3:GetBucketLocation"
      ],
      "Effect": "Allow",
      "Resource": [
        "arn:aws:s3:::adventure-sketch-prod-web-<PROD_ACCOUNT_ID>-us-east-2",
        "arn:aws:s3:::triplan-prod-web-<PROD_ACCOUNT_ID>-us-east-2"
      ]
    },
    {
      "Action": [
        "s3:PutObject",
        "s3:DeleteObject",
        "s3:GetObject"
      ],
      "Effect": "Allow",
      "Resource": [
        "arn:aws:s3:::adventure-sketch-prod-web-<PROD_ACCOUNT_ID>-us-east-2/*",
        "arn:aws:s3:::triplan-prod-web-<PROD_ACCOUNT_ID>-us-east-2/*"
      ]
    },
    {
      "Action": [
        "cloudfront:CreateInvalidation",
        "cloudfront:GetInvalidation"
      ],
      "Effect": "Allow",
      "Resource": "arn:aws:cloudfront::<PROD_ACCOUNT_ID>:distribution/*"
    },
    {
      "Action": "secretsmanager:ListSecretVersionIds",
      "Effect": "Allow",
      "Resource": [
        "arn:aws:secretsmanager:us-east-2:<PROD_ACCOUNT_ID>:secret:adventure-sketch/prod/*",
        "arn:aws:secretsmanager:us-east-2:<PROD_ACCOUNT_ID>:secret:triplan/prod/*"
      ]
    }
  ],
  "Version": "2012-10-17"
}
```


### What the pipeline does
All workflows run on arm64 runners (`ubuntu-24.04-arm`).

`build.yml` (**Build**, on PRs and pushes to `main`, or by hand): compiles and tests everything with no AWS credentials. One `rust` job is the only Rust compile: fmt, clippy, one release-profile test pass (including the DynamoStore tests against DynamoDB Local) and the release binaries; the `e2e` job reuses its `adventure-sketch-local` binary. Web (generated types up to date, lint, test, build), CDK build/test/synth, Playwright e2e, OpenAPI lint, actionlint. The `rust` job runs natively on arm64 inside an Amazon Linux 2023 container (no cross compile; the job checks the binaries need glibc 2.34 or older) and uploads the artifacts named with the commit sha: `lambdas-<sha>` and `web-dist-<sha>` (web build with placeholders for the Cognito values).

`deploy.yml` (**Deploy**): compiles nothing. It downloads the artifacts of a successful Build of a push to `main`, runs `cdk deploy` on the downloaded Lambda directories, fills the stack outputs into the web build, uploads it to S3 and invalidates CloudFront. Nothing deploys by itself: Build runs on pull requests and on pushes to `main`, and a deploy is started by hand with `gh workflow run Deploy -R rdbatch/adventure-sketch --ref main -f stage=dev` (or Actions > Deploy > Run workflow, branch `main`). Choose stage `dev` or `prod`; optional inputs are a Build `run-id` or a `sha` (default: the head of `main`, which needs a successful Build). The `prod` environment asks for one approval.

### Roll back
Run `Deploy` by hand with the `sha` (or `run-id`) of a previous Build on `main`; artifacts are kept 14 days, after that re-run Build for that commit first. The table, buckets and user pool are retained on stack deletion.

## Attribution
City search uses data from [GeoNames](https://www.geonames.org) (cities15000 and admin1 codes), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The extract `api/crates/domain/src/cities.tsv` is changed from the original: it keeps only countries in the country table, and only these fields: name, ascii name, country, IANA time zone, population, GeoNames id and state or province name. `api/crates/domain/scripts/gen_cities.py` builds it.

Country flags are vendored from [Wikimedia Commons](https://commons.wikimedia.org); licence, author and source per file are in `api/crates/domain/flags/ATTRIBUTION.md`. Public holidays come from [Nager.Date](https://date.nager.at) (MIT). Plug types and mains voltage follow [IEC World Plugs](https://www.iec.ch/world-plugs).
