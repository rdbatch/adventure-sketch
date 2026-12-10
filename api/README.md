# Adventure Sketch API (Rust)

Contract: `docs/openapi.yaml` (source of truth). Design: `docs/DESIGN.md`.

## Crates

| Crate | Role |
|---|---|
| `crates/domain` | Models, validation, country table, the `Store` port (+ in-memory store), the ports for FX and research, and `svc::App` (all business rules). No AWS, no HTTP. |
| `crates/lambda` | axum router (lib), DynamoDB `Store` (`dynamo`), Lambda claims auth (`auth`), env wiring (`wiring`), bin `api`. |
| `crates/local` | Local server and the dev auth bypass (`Bearer dev:<userId>`). The bypass exists only here. |
| `crates/fx`, `crates/research` | FX refresh and payment research (other owner). |

## Run locally

```sh
docker compose up -d dynamodb          # optional; without it the local server keeps data in memory
cd api
DYNAMODB_ENDPOINT=http://localhost:8000 cargo run -p adventure-sketch-local   # :3001
curl -H 'Authorization: Bearer dev:alice' localhost:3001/me
```

`Bearer dev:<userId>` signs in as that user with email `<userId>@dev.local` (verified). `Bearer dev:<userId>:<email>`
sets the email, so two dev users can be companions of each other. The local server creates the table when it is missing.

The local server listens on `127.0.0.1` only. Set `BIND_HOST=0.0.0.0` to reach it from other machines, but then anyone on
the network can sign in as any user with the dev bypass. The Lambda build does not use the bypass. It needs the
`ORIGIN_VERIFY_SECRET` value that CloudFront sends, and answers 403 without it.

## Test

```sh
cd api && cargo test --workspace
```

- `crates/domain/tests/svc.rs`: authz matrix, share-section leaks (one test per section), companions, pending
  resolution, invites, version conflicts, today algorithm. Runs on the in-memory store.
- `crates/local/tests/contract.rs`: calls every operation of `openapi.yaml` through the real router and validates each
  status and body against the spec's response schemas. It fails when an operation is never exercised.
- DynamoDB Local mode (opt-in): with `DYNAMODB_ENDPOINT=http://localhost:8000` set, `tests/svc.rs` and `contract.rs` run on
  `DynamoStore` (a fresh table per test) and `crates/lambda/tests/dynamo.rs` runs its store-level checks (projections,
  conditions, transactions, paging, GSI lookups, FX item). Without the variable those tests use the in-memory store or skip.
  DynamoDB Local needs Java: `java -Djava.library.path=./DynamoDBLocal_lib -jar DynamoDBLocal.jar -inMemory -port 8000`.

## Build the Lambda (arm64, provided.al2023)

```sh
pip3 install cargo-lambda        # once
cd api && cargo lambda build --release --arm64
# output: api/target/lambda/api/bootstrap
```

Tests do not need `cargo lambda`.

## Environment

| Var | Where | Meaning |
|---|---|---|
| `TABLE_NAME` | lambda (required) | DynamoDB table (`PK`/`SK`, `GSI1B`, `GSI2`) |
| `QUEUE_URL` | lambda | Research SQS queue. Unset: research is never started (payments stay `pending`). |
| `FX_BASE_URL` | lambda, local `FX_MODE=live` | Rates source, default `https://open.er-api.com/v6` |
| `STAGE` | lambda | Not read by the API |
| `WEB_BASE_URL` | lambda, local | Used for share link `url` (`<base>/s/<token>`). Optional. |
| `DYNAMODB_ENDPOINT` | local | DynamoDB Local URL. Unset: in-memory state. |
| `TABLE_NAME`, `PORT` | local | Table (`adventure-sketch`), port (`3001`) |
| `RESEARCH_MODE` | local | `stub` (default, canned data, in-process worker) or `bedrock` (real AWS) |
| `FX_MODE` | local | `live` fetches rates; anything else uses fixed stub rates |

The Lambda reads no `AUTH_MODE`. Identity comes only from the API Gateway JWT authorizer claims.

## Ports

`adventure_sketch_domain::ports` holds the traits the router uses: `FxProvider`, `ResearchQueue`, `PaymentInfoStore`.
`adventure_sketch_lambda::wiring` adapts the `fx` and `research` crates to them (`lambda_app`, `local_app`).
`wiring::build_app` is the offline variant with stubs only (used by the contract test).
