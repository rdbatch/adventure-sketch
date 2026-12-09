# Adventure Sketch web

Vite + React + TypeScript. Types and the API client come from `../docs/openapi.yaml`.

## Run

```bash
npm install
npm run dev          # http://localhost:5173, /api/* proxied to the local server on :3001 (prefix stripped)
npm run dev:mock     # same UI, but an in-memory fake API (MSW) answers; no backend needed
npm run gen          # regenerate src/api/schema.d.ts from ../docs/openapi.yaml
npm run lint && npm test && npm run build
```

`src/api/schema.d.ts` is generated and committed. CI runs `npm run gen` and fails on a `git diff`.

With `npm run dev` the default sign-in is the dev one (`VITE_AUTH_MODE=dev`): type any user id, the app sends `Authorization: Bearer dev:<id>`. The local server must be started with its dev auth layer.

## Environment variables (all build time)

| Name | Default | Meaning |
|---|---|---|
| `VITE_API_BASE_URL` | `/api` | Where the API lives. CloudFront strips `/api` in front of API Gateway. |
| `VITE_AUTH_MODE` | `dev` under `npm run dev`, otherwise `cognito` | `dev` shows a user-id box. `cognito` uses the hosted UI. |
| `VITE_COGNITO_DOMAIN` | empty | Hosted UI base URL, e.g. `https://<prefix>.auth.us-east-2.amazoncognito.com`. |
| `VITE_COGNITO_CLIENT_ID` | empty | App client id (also the authorizer audience). |
| `VITE_COGNITO_REDIRECT_URI` | `<origin>/auth/callback` | Must be an allowed callback URL of the app client. |
| `VITE_COGNITO_LOGOUT_URI` | `<origin>` | Must be an allowed sign-out URL. |
| `VITE_COGNITO_IDENTITY_PROVIDER` | empty | Optional, e.g. `Google`, to skip the provider picker. |
| `VITE_MOCK` | unset | `true` starts the MSW fake API in the browser (`npm run dev:mock`). Not for deploys. |

## Auth

Cognito hosted UI, authorization code with PKCE (S256, random `state`). The ID token is sent as `Authorization: Bearer <id_token>` and refreshed with the refresh token one minute before it expires. Tokens are in `localStorage`. Shared pages (`/s/<token>`) never send credentials.

## Layout

- `src/api/` generated schema, typed client (`openapi-fetch`), one function per operation (`api.ts`).
- `src/auth/` login state, PKCE, token refresh.
- `src/trip/` the trip workspace tabs; `views.tsx` holds the read-only pieces shared with the public page.
- `src/pages/` routes. `src/mocks/` the fake API used by `dev:mock` and the tests.
- `src/test/` vitest + Testing Library. The MSW handlers are in `src/mocks/handlers.ts`.

## Rules the UI follows

- Every string from users or the AI research is rendered as React text, never as HTML. URLs become links only when they are `http:` or `https:`.
- Updates send the row's `version`. On 409 the page shows "Someone else changed this" with a Reload button.
- `/s/<token>` renders only the sections the link lists, even if the response carried more, and adds `<meta name="referrer" content="no-referrer">`. The static host should also send the `Referrer-Policy: no-referrer` header for `/s/*`.
