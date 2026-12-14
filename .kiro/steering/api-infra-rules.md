---
inclusion: fileMatch
fileMatchPattern: "{api,infra}/**"
---
# API and infra rules
- `domain` stays free of AWS and HTTP code. Ports are in `ports.rs`, DynamoDB code is in the lambda crate (`dynamo.rs`).
- Research changes: prompts and rules in the research crate, schemas in `sections.rs`, key layout in `docs/DESIGN.md` section 8a.
- `cargo clippy --workspace --all-targets -- -D warnings` must pass.
- CDK: no reserved concurrency, no account ids in code or tests (fake ids), stack changes pass `npm test` and `cdk synth` with `STAGE` and `ACCOUNT_ID` set.
- Alarms, metrics and the dashboard are described in `docs/OBSERVABILITY.md`. Update it with infra changes.
