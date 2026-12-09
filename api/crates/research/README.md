# adventure-sketch-research

Researches payment methods for one country (cash, Visa/Mastercard/Amex acceptance, tips, sources) and caches the result in `PAY#<country>/INFO`. See `docs/DESIGN.md` sections 7, 8, 9.

## Run modes

| `RESEARCH_MODE` | What happens |
|---|---|
| `stub` | Canned data, no network. Default for the local server. |
| `bedrock` | Real agent loop: Bedrock Converse + AgentCore Web Search + safe fetch. Default in the Lambda. |

The local server calls `adventure_sketch_research::local::start_from_env(store)`. It spawns an in-process worker and returns a `ResearchRequester`. The API calls `requester.request(country, now, force)` where SQS would be used in the cloud.

## Manual steps (cannot be done by code or CI)

### 1. Enable Bedrock model access (once per account, in us-east-2)
1. AWS console, region **us-east-2**, Amazon Bedrock, **Model access**.
2. Enable **Amazon Ergo-1.0** (if access is not already on). It is an Amazon model billed under Amazon Bedrock, so the Bedrock budget alarm covers it and AWS credits apply.
3. Find the **inference profile** id (Bedrock, Cross-region inference), for example `us.amazon.ergo-1.0` (Amazon Ergo-1.0, the default; US geo profile, routes to us-east-2; global profile `global.amazon.ergo-1.0`). Set `BEDROCK_MODEL_ID` to that profile id or ARN. A bare foundation-model id does not work for most newer models.
4. The Lambda role needs `bedrock:InvokeModel` on the profile **and** on the underlying foundation models in every region the profile routes to (see `api-research.md` handoff).
5. Check with: `aws bedrock-runtime converse --region us-east-2 --model-id <profile> --messages '[{"role":"user","content":[{"text":"hi"}]}]'`.

### 2. Web search (Amazon Bedrock AgentCore Web Search; nothing to put in a secret)
The stack creates an AgentCore Gateway in us-east-2 (inbound auth `AWS_IAM`) with the managed `web-search` connector as a target. Its service role may call `bedrock-agentcore:InvokeWebSearch` on `arn:aws:bedrock-agentcore:us-east-2:aws:tool/web-search.v1`. The research Lambda role may call `bedrock-agentcore:InvokeGateway` on that one gateway only. Lambda env: `AGENTCORE_GATEWAY_URL` (the gateway MCP endpoint) and `AGENTCORE_REGION`.

- Search queries stay inside AWS. No third-party search key or account.
- Cost: $7 per 1,000 queries after the free monthly queries (shared by the whole account or organization). A job makes at most 8 tool calls (search and fetch together), so at most 8 queries (the cap is 8 tool calls), and one job runs per country per 90 days. A full refresh of 50 countries is under 400 queries, about $3.
- Before the first deploy, check that Web Search is offered in us-east-2 for your account (console: Bedrock AgentCore > Gateways > Add target > Web Search) and that the account's AgentCore Gateway quotas allow one gateway. The deploying role (CDK CloudFormation execution role from `cdk bootstrap`) must be allowed to manage `bedrock-agentcore` gateways; the default admin policy does.
- Without `AGENTCORE_GATEWAY_URL`, or if the gateway answers with an error, the job ends as `failed` (1 hour expiry). Nothing crashes.
- Client: `src/search.rs` speaks MCP over HTTPS (`initialize`, `tools/list`, `tools/call`), SigV4-signed for service `bedrock-agentcore`. Results are untrusted text, wrapped like fetched pages.

## Safety rules (summary)

- `fetch`: http/https only, ports 80/443, DNS resolved first, all addresses checked (private, loopback, link-local, metadata, CGNAT, ULA, IPv4-mapped IPv6), connection pinned to the checked address, redirects followed by hand (max 3, each re-checked), 1 MB and 10 s caps, text content types only.
- Pages and search snippets reach the model wrapped in `<untrusted_page>` / `<untrusted_search_results>` and the system prompt tells the model to ignore instructions in them.
- Caps per job (both attempts together): 8 tool calls, 60000 characters of page text, 150000 input tokens, 40000 output tokens (Ergo-1.0 is a reasoning model: reasoning counts as output, so each call allows 8192 and no temperature is sent). Price 1.10 USD in / 3.30 USD out per 1M tokens, so at most about 0.30 USD per job, 14 turns per attempt. Per-day cap: `DAILY_JOB_CAP` jobs (default 20) per table, one slot per job.
- Output schema: enums, 1000-char text, 200-char titles, at most 10 sources, unknown fields dropped, control characters stripped, **sources must be URLs the agent really saw** in a search result or fetch. No valid source: one retry, then `failed`.

## Tests

`cargo test -p adventure-sketch-research` runs offline. Bedrock, AgentCore search, DNS and HTTP are behind traits (`Llm`, `Searcher`, `Resolver`/`Transport`) with scripted fakes. Not covered offline: the DynamoDB store (only item mapping is tested), the Bedrock SDK call, and real DNS.

## Live check against real services
Runs the whole agent loop (real Bedrock + real AgentCore gateway, in-memory store, nothing written to AWS):

```
AWS_PROFILE=<dev profile> AWS_REGION=us-east-2 BEDROCK_MODEL_ID=us.amazon.ergo-1.0 \
AGENTCORE_GATEWAY_URL=<gateway url from the stack outputs> \
  cargo run -p adventure-sketch-research --example live -- JP AU
```
It prints each model turn and search result count, then the result. Exit code 1 if a country fails.
