# GitHub settings the owner must apply

Workflows cannot enforce these. Apply them in the repository settings.

## Environment `dev` (Settings > Environments > dev)
- Deployment branches and tags: **Selected branches** > `main` only.
- The OIDC trust already requires `environment:dev`, so a job on any other branch cannot assume the role once this is set.

## Environment `prod`
- **Required reviewers**: the owner (one-person team).
- Deployment branches: `main` only.
- Prevent self-review: **off** (the owner is the only reviewer and must be able to approve own runs).
- Only the `deploy` job uses the environment, so a release needs exactly one approval.
- prod is never deployed by a merge. Start it by hand: Actions > Deploy > Run workflow, branch `main`, stage `prod`. A merge to `main` deploys dev only.

## Repository
- Actions > General > Workflow permissions: read-only by default.
- Branch protection on `main`: require PR and the Build checks (job names: `rust`, `web`, `lambdas`, `infra`, `dynamo`, `e2e`, `openapi`, `workflows`; the workflow was renamed from CI to Build, the job names did not change, except the new `lambdas`).
- Variables: `ALARM_EMAIL`, `BEDROCK_MODEL_ID` (optional).
- Environment secrets: each of the environments `dev` and `prod` has its own secret `ACCOUNT_ID` (that stage's AWS account id). Only the gated deploy job reads it (for prod, after the approval) and fails early while it is unset. It must stay inside that one job: GitHub drops masked values passed through job outputs. No account id is stored in the repo.

## Pinned actions
All third-party actions are pinned by commit SHA with the version in a comment. To update, look up the SHA with
`gh api repos/<owner>/<repo>/git/ref/tags/<tag>` (dereference annotated tags with `git/tags/<sha>`).

## One-time AWS steps for the WAF (us-east-1)
- `npx cdk bootstrap aws://<account>/us-east-1` (per account).
- Create or update the deploy role stack (`infra/bootstrap/README.md`) so it may assume the us-east-1 bootstrap roles.
- Disable the WAF with `-c waf=false` if you do not want its cost (about 5 USD/month + 2 rules).

## Rotating the Google OAuth secret
1. `aws secretsmanager put-secret-value --region us-east-2 --secret-id triplan/<stage>/google-oauth --secret-string '{"client_id":"<id>","client_secret":"<secret>"}'`
2. Run the Deploy workflow for that stage. The deploy job reads the AWSCURRENT version id (not the value) and passes `GOOGLE_SECRET_VERSION_ID` to CDK, so the Cognito Google provider changes. No GitHub variable is needed.
3. The deploy role needs `secretsmanager:ListSecretVersionIds` on `triplan/<stage>/*`. After merging this change, update each deploy role stack once with the `aws cloudformation deploy` command in `infra/bootstrap/README.md`. Until then the job warns and deploys unpinned.
