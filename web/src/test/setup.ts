import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { setupServer } from "msw/node";
import { afterAll, afterEach, beforeAll, beforeEach } from "vitest";
import { handlers, resetDb } from "../mocks/handlers";
import { devLogin } from "../auth/auth";

export const server = setupServer(...handlers);

beforeAll(() => server.listen({ onUnhandledRequest: "error" }));
beforeEach(() => {
  resetDb();
  localStorage.clear();
  devLogin("dev-user");
});
afterEach(() => {
  server.resetHandlers();
  cleanup();
});
afterAll(() => server.close());
