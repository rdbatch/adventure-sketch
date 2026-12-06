.PHONY: setup dev test build
setup:
	cd web && npm ci || npm install
	cd infra && npm ci || npm install
	cd api && cargo fetch
dev:
	docker compose up -d dynamodb
	@echo "API :3001, web :5173"
	(cd api && DYNAMODB_ENDPOINT=http://localhost:8000 AUTH_MODE=dev cargo run -p triplan-local) & \
	(cd web && npm run dev); wait
test:
	cd api && cargo test
	cd web && npm run lint && npm test
	cd infra && npm test
build:
	cd api && cargo build --release
	cd web && npm run build
	cd infra && npm run build && npx cdk synth --quiet
