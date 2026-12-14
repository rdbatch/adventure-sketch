---
inclusion: always
---
# Repo structure

```
api/crates/domain    models.rs, validation, services (svc/), country and city tables. No AWS, no HTTP.
api/crates/lambda    axum router (lib) and bins: api, research-retry
api/crates/research  research agent, section schemas (sections.rs), SSRF guard (ssrf.rs), bin: research
api/crates/fx        FX rates, bin: fx-refresh
api/crates/metrics   metrics helpers
api/crates/local     local server with dev auth (adventure-sketch-local)
web/src              api/ (client, generated schema.d.ts), pages/, trip/, lib/, auth/, rum/, test/, mocks/
infra/lib            CDK stacks (adventure-sketch-stack, oidc-stack, waf-stack, cert-stack, observability, rum)
infra/bootstrap      deploy role CloudFormation and README
e2e/tests            Playwright specs
docs                 DESIGN.md, openapi.yaml, OBSERVABILITY.md, RUM.md
.github              workflows/ (build.yml, deploy.yml) and SETTINGS.md
```

## Contract rules
- `docs/openapi.yaml` is the API source of truth. Change it first, then the Rust models in `api/crates/domain/src/models.rs`, then run `make gen` for the web types. Never hand-edit `web/src/api/schema.d.ts`.
- Keep `docs/DESIGN.md` in step with behaviour changes. Monitoring changes go in `docs/OBSERVABILITY.md`, RUM changes in `docs/RUM.md`.
- Shared files (`Makefile`, `docker-compose.yml`, `README.md`) change only when the task needs it.
- `infra/lib/oidc-stack.ts` and the deploy-role blocks in `README.md` are tied by a jest test (`infra/test/oidc-docs.test.ts`). Update both together.
- Lambda bins are listed in the Build and Deploy workflows. A new bin needs both lists updated.
