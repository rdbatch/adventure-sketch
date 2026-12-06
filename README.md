# TriPlan

Collaborative trip-itinerary planner. See [docs/DESIGN.md](docs/DESIGN.md) and [docs/openapi.yaml](docs/openapi.yaml) (API source of truth).

| Dir | Stack |
|---|---|
| `api/` | Rust workspace (domain, lambda, local server) |
| `web/` | Vite + React + TypeScript |
| `infra/` | AWS CDK (TypeScript) |
| `.github/` | CI/CD, OIDC to AWS |

## Quick start
```
make setup   # install deps
make dev     # DynamoDB Local (docker), API on :3001, web on :5173
make test
make build
```
Needs Rust, Node 20+, Docker.
