import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import App from "./App";
import { applyTheme, storedTheme } from "./theme";
import { initRum } from "./rum";
import { ErrorBoundary } from "./rum/ErrorBoundary";
import "@fontsource-variable/inter";
import "./styles.css";

applyTheme(storedTheme()); // before first paint

async function start() {
  if (import.meta.env.VITE_MOCK === "true") {
    // `npm run dev:mock`: the browser talks to the in-memory fake API instead of the backend.
    const { worker } = await import("./mocks/browser");
    await worker.start({ onUnhandledRequest: "bypass" });
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <ErrorBoundary>
        <BrowserRouter>
          <App />
        </BrowserRouter>
      </ErrorBoundary>
    </StrictMode>,
  );
}
void start().then(() => {
  // After first paint, off the critical path. Skipped when RUM is not configured or the user opted out.
  const go = () => void initRum().catch(() => undefined);
  if ("requestIdleCallback" in window) window.requestIdleCallback(go, { timeout: 3000 });
  else setTimeout(go, 1500);
});
