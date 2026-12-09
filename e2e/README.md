# End-to-end tests

Playwright drives the real web app (Vite dev server) against the real local API (`cargo run -p adventure-sketch-local`, in-memory, dev auth, stub research and FX). No Docker, no AWS.

```
cd e2e
npm install
npx playwright install chromium   # once, installs in ~/.cache/ms-playwright
npm test                          # builds and starts the API on :3101 and the web app on :5273
```

Needs Rust and Node 20+. The first run compiles the API (minutes). Set `ADVENTURE_SKETCH_LOCAL_BIN` to a prebuilt `adventure-sketch-local` binary to skip cargo (CI does). Ports: `E2E_API_PORT`, `E2E_WEB_PORT`. Screenshots are written to `e2e/screenshots/`.

## Linux without root
Headless Chromium needs system libraries (`libatk`, `libX11`, `libgbm`, fonts, ...). On a bare host run `npx playwright install-deps chromium` as root. Without root, unpack the RPMs/debs into a directory and set `LD_LIBRARY_PATH` and `FONTCONFIG_FILE` before `npm test`.

## What is covered
Two dev users, companion add, trip create (companion auto-added, private trip not), cities, items (skip with reason), lodging, travel leg, day entries, Today card and highlight, 409 conflict and Reload, share link with limited sections opened logged out (hidden data absent in page and API), revoke, Money tab (stub research and FX), invite accept opens the trip.
Money tab also checks the collapsed panel, tooltip, and pending/failed states (response intercepted, since the stub answers instantly). Not covered: Cognito.
