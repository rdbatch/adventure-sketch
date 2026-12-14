---
inclusion: always
---
# Conventions decided with the owner

## Repo and git
- Commit author: `Ryan Batchelder <ryan@rdbatch.dev>`. Pass it with `git -c user.name=... -c user.email=...`, never change git config. Check `git log -1 --format='%an <%ae>'` before pushing.
- Never push to `main`. Work on a branch, open a PR, squash-merge with `gh pr merge --squash` once the six required checks (`rust`, `web`, `infra`, `e2e`, `openapi`, `workflows`) are green on the latest commit. Merge `origin/main` into the branch when main moves. No force push.
- No AWS account ids or certificate ARNs in repo files, variables or secrets text. The account id is the environment secret `ACCOUNT_ID`. Tests and docs use fake ids or placeholders.
- Do not commit screenshot churn or `tsconfig.tsbuildinfo` changes.
- Comments describe what exists now, not history. Do not add tests that guard a removed item coming back.

## Infra and deploy
- Deploy region us-east-2. AWS resources use the prefix `adventure-sketch`.
- Build and Deploy are separate workflows. Deploy compiles nothing. Dev deploy is a manual dispatch. Prod is manual with one approval (self-review allowed).
- No Lambda reserved concurrency. Cap research with the SQS event source `maxConcurrency`.
- The deploy role trust lists both the name-based and the immutable-id GitHub OIDC `sub` forms, each pinned to the environment.
- A DynamoDB table accepts one GSI create or delete per update. Add the new index in one deploy and remove the old one in a later deploy.

## Research safety
- Sources must be https URLs the agent saw. `fetch` allows ports 80 and 443 only, resolves DNS first, refuses private, loopback, link-local and metadata addresses (also after redirects, max 3), caps at 1 MB and 10 s, text types only.
- Fetched pages and search results are untrusted and wrapped in `<untrusted_*>` tags.
- Output uses strict schemas (`sections.rs`, same limits as openapi): unknown fields dropped, strings stripped of control characters, HTML and URLs. The web app renders research as plain text, never HTML or markdown.
- Cache keys: city sections by place (`<ISO2>-<geonameId>`), country sections by country. `money`, `customs` and `laws` are keyed by country plus the viewer's home country (`<section>@<HOME|neutral>`).
- Prompts state facts from the destination's own official sources, in its own units. Never assume a home country.

## Verification
- Check UI and research changes locally in a real browser (Playwright) against the running app, take screenshots, open them and fix layout problems. Unit tests alone are not enough.
- Before pushing, run the full local suite from `tech.md` (clippy with `-D warnings`, cargo test, web tsc/eslint/vitest, infra jest and cdk synth with fake `STAGE` and `ACCOUNT_ID`, Playwright e2e).
