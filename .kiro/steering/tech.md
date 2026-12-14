---
inclusion: always
---
# Tech stack and commands

## Stack
- API: Rust workspace in `api/` (axum on AWS Lambda, provided.al2023, arm64). DynamoDB single table.
- Web: Vite, React 18, TypeScript, react-router, vitest. API types are generated from `docs/openapi.yaml`.
- Research: separate Lambda fed by SQS. Bedrock Converse (default profile `us.amazon.ergo-1.0`) plus AgentCore Gateway web search. Results live in a private S3 research bucket.
- Infra: AWS CDK (TypeScript) in `infra/`. Region us-east-2 (WAF stack in us-east-1). One stage per synth: `STAGE=dev|prod`, `ACCOUNT_ID` (12 digits).
- Auth: Cognito with Google login. CI/CD: GitHub Actions with OIDC to AWS.
- Tests: cargo test, vitest, jest, Playwright (`e2e/`).

## Commands (repo root unless noted)
- `make setup`, `make dev` (DynamoDB Local :8000, API :3001, web :5173; needs docker), `make down`
- `make test`, `make lint`, `make build`, `make gen` (regenerate `web/src/api/schema.d.ts`), `make e2e`, `make test-dynamo`
- API: `cd api && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
- Web: `cd web && npx tsc -b && npm run lint && npm test`
- OpenAPI lint: `npx --yes @redocly/cli@1.25.11 lint docs/openapi.yaml`
- Infra: `cd infra && npm test`, then `STAGE=dev ACCOUNT_ID=<fake 12-digit id> npx cdk synth --quiet`
- E2E: `cd e2e && npm test`. Ports come from `E2E_API_PORT` (default 3101) and `E2E_WEB_PORT` (default 5273). Check `ss -ltnp` for conflicts.
- Local server crate: `adventure-sketch-local` (`cargo run -p adventure-sketch-local`). Local research uses `RESEARCH_MODE=stub`, FX uses `FX_MODE=stub`. Cognito, Google, Bedrock and AgentCore do not run locally.
- On a small host: `CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`, one cargo at a time. DynamoDB Local tests need docker and otherwise run only in CI.

## CI/CD
- `Build` (`.github/workflows/build.yml`): jobs `rust`, `web`, `infra`, `e2e`, `openapi`, `workflows`. Runs on PRs and pushes to main.
- `Deploy` (`.github/workflows/deploy.yml`): manual `workflow_dispatch` only. `gh workflow run Deploy -R rdbatch/adventure-sketch --ref main -f stage=dev` (or `prod`). It deploys artifacts built by Build and compiles nothing.
