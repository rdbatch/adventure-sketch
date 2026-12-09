.PHONY: setup dev test build gen lint down e2e test-dynamo

setup:
	cd web && (npm ci || npm install)
	cd infra && (npm ci || npm install)
	cd api && cargo fetch

# DynamoDB Local (docker) + local API on :3001 + web on :5173. Ctrl-C stops the API and web.
dev:
	docker compose up -d dynamodb
	@echo "API :3001, web :5173, DynamoDB Local :8000"
	(cd api && DYNAMODB_ENDPOINT=http://localhost:8000 AWS_REGION=us-east-2 AWS_ACCESS_KEY_ID=local AWS_SECRET_ACCESS_KEY=local cargo run -p adventure-sketch-local) & \
	(cd web && VITE_AUTH_MODE=dev npm run dev); wait

down:
	docker compose down

# Regenerate API types from docs/openapi.yaml.
gen:
	cd web && npm run gen

lint:
	cd api && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings
	cd web && npm run lint
	npx --yes @redocly/cli@1.25.11 lint docs/openapi.yaml

test:
	cd api && cargo test --workspace
	cd web && npm run lint && npm test
	cd infra && npm test

# Playwright against the local API and web (needs Rust, Node, Chromium: see e2e/README.md).
e2e:
	cd e2e && (npm ci || npm install) && npx playwright install chromium && npm test

# DynamoStore against DynamoDB Local (docker compose service on :8000).
test-dynamo:
	docker compose up -d dynamodb
	cd api && DYNAMODB_ENDPOINT=http://localhost:8000 cargo test --workspace

# Synth uses a stub asset for any Lambda not built yet (see README).
build:
	cd api && cargo build --release
	cd web && npm run build
	cd infra && npm run build && npx cdk synth --quiet
