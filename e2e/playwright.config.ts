import { defineConfig } from "@playwright/test";

// Ports differ from the dev defaults (3001, 5173) so e2e can run next to a dev session.
const API = Number(process.env.E2E_API_PORT || 3101);
const WEB = Number(process.env.E2E_WEB_PORT || 5273);

export default defineConfig({
  testDir: "./tests",
  timeout: 60_000,
  fullyParallel: false,
  workers: 1, // one in-memory API server shared by all tests
  reporter: [["list"]],
  expect: { timeout: 8000 },
  use: { actionTimeout: 8000, baseURL: `http://localhost:${WEB}`, viewport: { width: 1100, height: 900 } },
  webServer: [
    {
      // CI sets ADVENTURE_SKETCH_LOCAL_BIN to the binary built by the rust job; locally cargo builds and runs it.
      command: process.env.ADVENTURE_SKETCH_LOCAL_BIN || "cargo run -p adventure-sketch-local",
      cwd: "../api",
      env: { PORT: String(API), RESEARCH_MODE: "stub", FX_MODE: "stub", WEB_BASE_URL: `http://localhost:${WEB}` },
      url: `http://localhost:${API}/health`,
      timeout: 600_000,
      reuseExistingServer: false,
    },
    {
      command: `npx vite --port ${WEB} --strictPort`,
      cwd: "../web",
      env: { API_PROXY_TARGET: `http://localhost:${API}` },
      url: `http://localhost:${WEB}`,
      reuseExistingServer: false,
    },
  ],
});
