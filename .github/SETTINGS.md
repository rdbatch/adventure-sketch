# GitHub settings the owner must apply

Workflows cannot enforce these. Apply them in the repository settings.

## Environment `dev` (Settings > Environments > dev)
- Deployment branches and tags: **Selected branches** > `main` only.
- The OIDC trust already requires `environment:dev`, so a job on any other branch cannot assume the role once this is set.

## Environment `prod`
- **Required reviewers**: at least one person other than the author.
- Deployment branches: `main` only.
- Prevent self-review: on.
- Prod has two gated jobs (`deploy`, `publish`), so expect two approvals per release.

## Repository
- Actions > General > Workflow permissions: read-only by default.
- Branch protection on `main`: require PR and the CI checks.
- Variables: `ALARM_EMAIL`, `BEDROCK_MODEL_ID` (optional), `PROD_ACCOUNT_ID` (when prod exists).

## Pinned actions
All third-party actions are pinned by commit SHA with the version in a comment. To update, look up the SHA with
`gh api repos/<owner>/<repo>/git/ref/tags/<tag>` (dereference annotated tags with `git/tags/<sha>`).

## One-time AWS steps for the WAF (us-east-1)
- `npx cdk bootstrap aws://<account>/us-east-1` (per account).
- Redeploy the OIDC stack (`TriplanOidcDev`) so the deploy role may assume the us-east-1 bootstrap roles.
- Disable the WAF with `-c waf=false` if you do not want its cost (about 5 USD/month + 2 rules).
