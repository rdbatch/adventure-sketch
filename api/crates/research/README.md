# triplan-research

Researches payment methods for one country (cash, Visa/Mastercard/Amex acceptance, tips, sources) and caches the result in `PAY#<country>/INFO`. See `docs/DESIGN.md` sections 7, 8, 9.

## Run modes

| `RESEARCH_MODE` | What happens |
|---|---|
| `stub` | Canned data, no network. Default for the local server. |
| `bedrock` | Real agent loop: Bedrock Converse + Brave search + safe fetch. Default in the Lambda. |

The local server calls `triplan_research::local::start_from_env(store)`. It spawns an in-process worker and returns a `ResearchRequester`. The API calls `requester.request(country, now, force)` where SQS would be used in the cloud.

## Manual steps (cannot be done by code or CI)

### 1. Enable Bedrock model access (once per account, in us-east-2)
1. AWS console, region **us-east-2**, Amazon Bedrock, **Model access**.
2. Enable **Amazon Ergo-1.0** (if access is not already on). It is an Amazon model billed under Amazon Bedrock, so the Bedrock budget alarm covers it and AWS credits apply.
3. Find the **inference profile** id (Bedrock, Cross-region inference), for example `us.amazon.ergo-1.0` (Amazon Ergo-1.0, the default; US geo profile, routes to us-east-2; global profile `global.amazon.ergo-1.0`). Set `BEDROCK_MODEL_ID` to that profile id or ARN. A bare foundation-model id does not work for most newer models.
4. The Lambda role needs `bedrock:InvokeModel` on the profile **and** on the underlying foundation models in every region the profile routes to (see `api-research.md` handoff).
5. Check with: `aws bedrock-runtime converse --region us-east-2 --model-id <profile> --messages '[{"role":"user","content":[{"text":"hi"}]}]'`.

### 2. Brave Search API key (once per account)
1. Create an account at https://brave.com/search/api/ and subscribe to a plan (the free tier is enough for dev; one job uses at most 10 search+fetch calls).
2. Put the key in the Secrets Manager secret that infra created (`SEARCH_SECRET_ARN`), as a plain string or JSON `{"apiKey":"<key>"}`:
   `aws secretsmanager put-secret-value --region us-east-2 --secret-id <arn> --secret-string '{"apiKey":"<key>"}'`
3. Without a key, jobs end as `failed` (1 hour expiry). Nothing crashes.

## Safety rules (summary)

- `fetch`: http/https only, ports 80/443, DNS resolved first, all addresses checked (private, loopback, link-local, metadata, CGNAT, ULA, IPv4-mapped IPv6), connection pinned to the checked address, redirects followed by hand (max 3, each re-checked), 1 MB and 10 s caps, text content types only.
- Pages and search snippets reach the model wrapped in `<untrusted_page>` / `<untrusted_search_results>` and the system prompt tells the model to ignore instructions in them.
- Caps per job (both attempts together): 8 tool calls, 60000 characters of page text, 150000 input tokens, 40000 output tokens (Ergo-1.0 is a reasoning model: reasoning counts as output, so each call allows 8192 and no temperature is sent). Price 1.10 USD in / 3.30 USD out per 1M tokens, so at most about 0.30 USD per job, 14 turns per attempt. Per-day cap: `DAILY_JOB_CAP` jobs (default 20) per table, one slot per job.
- Output schema: enums, 1000-char text, 200-char titles, at most 10 sources, unknown fields dropped, control characters stripped, **sources must be URLs the agent really saw** in a search result or fetch. No valid source: one retry, then `failed`.

## Tests

`cargo test -p triplan-research` runs offline. Bedrock, Brave, DNS and HTTP are behind traits (`Llm`, `Searcher`, `Resolver`/`Transport`) with scripted fakes. Not covered offline: the DynamoDB store (only item mapping is tested), the Bedrock SDK call, and real DNS.
