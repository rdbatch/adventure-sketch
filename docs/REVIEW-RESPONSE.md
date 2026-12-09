# Review response

Status per finding of `design-review.md`. "D" = DESIGN.md section, "O" = openapi.yaml.

1. Accepted (owner decision: ID token as Bearer, authorizer audience = client id, email_verified required). D5, O `bearerAuth`.
2. Accepted. `SharedTodayView` filters every field by section. D6, O `SharedTodayView`.
3. Accepted. `Shared*` types without confirmation, versions or ids of users; section-to-data map; notes warning. D6, O `Shared*`.
4. Accepted. Single-use invite bound to verified email, `GET`/`DELETE /trips/{id}/invites`, pending resolve only when verified, pre-sign-up linking trigger (infra), alias limit documented. D5, D6, D14, O invites paths.
5. Accepted. `MemberUpdate.role` is editor or viewer; owner cannot be changed, removed or leave; account deletion deletes owned trips. D5, D13, O `MemberUpdate`, `leaveTrip`.
6. Accepted. `version` on Stop/Item/Lodging/Leg/Day/DayEntry, 409, per-entry day rows, PATCH merges. D4, O itinerary paths.
7. Accepted. Today algorithm, `tz` query param, `departTz`/`arriveTz` on legs. D6, O `getToday`, `LegFields`.
8. Accepted. `ANY /{proxy+}` with authorizer plus explicit public routes; Lambda rejects missing claims. D2, D14.
9. Accepted. Non-members get 404; 403 only for low role. D1, D5, O `NotFound`/`Forbidden`.
10. Accepted. Throttling on `/shared/*`, `no-referrer`, no path logging. D2.
11. Accepted. Country table check and stop match, `lockUntil`, short expiry for `failed`, SSRF rules, strict output schema, plain-text render. D7, D8, O `refreshPaymentResearch`.
12. Accepted. open.er-api.com only, one `FX/LATEST` item, cross-computed pairs, attribution. D7.
13. Accepted. Backend-owned country table, `GET /meta/countries`, stop timezone from the table. D7, O `listCountries`.
14. Accepted. `DELETE /me`. D5, O `deleteMe`.
15. Changed as decided. Trip name, dates, cities and private are denormalized on Member rows; GSI1SK is start date. D4.
16. Accepted. `maxLength`/`maxItems` everywhere, paginated queries and delete, delete SHARE/INVITE first. D3, D4, O.
17. Accepted. Stops max 50, companions max 25, chunked and idempotent first-login resolve, re-run on `GET /me`. D3, D5.
18. Changed as decided. GSI2 and GSI3 merged into one generic GSI2; key-only plus listed attributes. D4.
19. Accepted. Opaque `cmp_<ulid>` and `pend_<ulid>` ids in paths; no emails in paths. D6, O `/me/companions/{companionId}`, `/trips/{id}/members/{memberId}`.
20. Changed as decided. Companions stay auto-added as editors; `addCompanion` returns only `{id, email, status:'added'}`; `POST /trips/{id}/leave`, `GET /me/added-by`, `DELETE /me/added-by/{ownerId}` give opt-out. D6, O.
21. Accepted. Shared destinations use the owner's home currency; `needsHomeCountry` flag via `DestinationList`. D7, O `DestinationList`.
22. Accepted. `private` in `TripUpdate` and required on `Trip`/`TripSummary`; `ShareLinkCreate`/`ShareLinkUpdate` split; `members` in `TripDetail`; destinations removed from `SharedTrip`; `rank` strings for reorder; error code enum; 400/401/404/409/429 responses; defaults stated; PATCH merge; cross-trip id checks. D3, O.
23. Parked by owner decision. Soft delete listed in open items. D13.

Worker collisions: Build contracts (Lambda bins, output path, runtime, env vars, stub asset, `VITE_*`, `npm run gen`, MSW/Prism, dev auth in local crate only, deploy.yml owner, CloudFront strip and SPA fallback, contract tests, shared-file ownership) are in D14 and D11. Not-runnable-locally and cost notes are in D8 and D10.

Added by a later owner decision: all deployments in us-east-2, Bedrock via an inference profile. D15. `infra/bin/adventure-sketch.ts` and `deploy.yml` region updated to match.
