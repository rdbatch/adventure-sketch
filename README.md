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
| `TriplanOidcDev` | 111111111111 | GitHub OIDC provider + role `triplan-github-deploy-dev` |
| `TriplanDev` | 111111111111 | table, Cognito, API, Lambdas, queue, web hosting, alarms |
| `TriplanOidcProd`, `TriplanProd` | `PROD_ACCOUNT_ID` | same for prod. Not synthesized unless `PROD_ACCOUNT_ID` is set. |

Useful commands (in `infra/`): `npm test`, `npx cdk synth`. Synth works without Lambda builds (a stub asset is used). Deploys use `-c requireLambdas=true`, which fails if any Lambda zip is missing.

Optional environment variables for synth/deploy: `ALARM_EMAIL` (alarm emails + Bedrock budget), `BEDROCK_MODEL_ID` (inference profile, default `us.anthropic.claude-sonnet-4-5-20250929-v1:0`), `GITHUB_OIDC_PROVIDER_ARN` (reuse an existing provider), `PROD_ACCOUNT_ID`.

## Deploy runbook

### One-time, by the account owner (dev, account 111111111111, us-east-2)

1. Sign in to the account with admin rights.
2. Bootstrap CDK:
   `cd infra && npm ci && npx cdk bootstrap aws://111111111111/us-east-2`
3. Deploy the OIDC role once. If the account already has a GitHub OIDC provider, first run
   `export GITHUB_OIDC_PROVIDER_ARN=arn:aws:iam::111111111111:oidc-provider/token.actions.githubusercontent.com`
   then `npx cdk deploy TriplanOidcDev`.
4. In GitHub (repo `rdbatch/triplan`) > Settings > Environments, create `dev`. Create `prod` with required reviewers.
5. Create the Google OAuth client (Google Cloud Console > APIs & Services > Credentials > OAuth client ID, type Web application):
   - Authorized redirect URI: `https://triplan-dev-111111111111.auth.us-east-2.amazoncognito.com/oauth2/idpresponse` (also the `GoogleRedirectUri` stack output).
   - Authorized JavaScript origin: `https://triplan-dev-111111111111.auth.us-east-2.amazoncognito.com`.
6. Enable Bedrock model access for the Claude model in us-east-2 (Bedrock console > Model access). The model must be reachable through the inference profile in `BEDROCK_MODEL_ID`.
7. The first deploy creates both secrets with placeholder values. Fill them with the real values:
   ```
   aws secretsmanager put-secret-value --region us-east-2 --secret-id triplan/dev/google-oauth \
     --secret-string '{"client_id":"<id>","client_secret":"<secret>"}'
   aws secretsmanager put-secret-value --region us-east-2 --secret-id triplan/dev/brave-api-key \
     --secret-string '<brave key>'
   ```
   The Google identity provider reads the secret when CloudFormation deploys. After changing the Google secret, run the `Deploy` workflow again so Cognito picks it up. Until then, Google login fails.
8. Optional: set repository variables `ALARM_EMAIL` and `BEDROCK_MODEL_ID`.

After that every merge to `main` deploys dev from GitHub Actions (`deploy.yml`).

### Prod

1. Set the repository variable `PROD_ACCOUNT_ID` (Settings > Secrets and variables > Actions > Variables).
2. Repeat the one-time steps above in the prod account with `export PROD_ACCOUNT_ID=<id>` and the stacks `TriplanOidcProd` / `TriplanProd`. Secrets are `triplan/prod/...`.
3. The `prod` job in `deploy.yml` waits for approval on the `prod` environment. It is skipped while the variable is empty.

### What the pipeline does

`ci.yml` (PR and main): Rust fmt/clippy/test, web gen-diff/lint/test/build, CDK build/tests/synth, OpenAPI lint, actionlint.
`deploy.yml` (after CI passes on main): build Lambdas (`cargo lambda build --release --arm64`), `cdk deploy`, read stack outputs, build web with `VITE_*` values, upload to S3, invalidate CloudFront.

### Roll back

Redeploy a previous commit with the `Deploy` workflow (Run workflow). The table is retained on stack deletion.
