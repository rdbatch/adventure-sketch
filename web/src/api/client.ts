import createClient from "openapi-fetch";
import type { components, paths } from "./schema";
import { authHeader, clearAuth } from "../auth/auth";
import { config } from "../config";
import { trackHttp } from "../rum";

export type S = components["schemas"];

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

// Absolute even when VITE_API_BASE_URL is "/api": Node's fetch (tests) rejects relative URLs.
const baseUrl = new URL(config.apiBase, window.location.origin).toString().replace(/\/$/, "");

export const client = createClient<paths>({ baseUrl, fetch: (req) => globalThis.fetch(req) }) // late-bound so test mocks can patch fetch;

client.use({
  async onRequest({ request }) {
    // Shared links are public: never send credentials to them.
    if (!new URL(request.url, "http://x").pathname.includes("/shared/")) {
      const h = await authHeader();
      if (h) request.headers.set("Authorization", h);
    }
    return request;
  },
  async onResponse({ request, response }) {
    if (response.status === 401 && request.headers.has("Authorization")) clearAuth();
    trackHttp(request.url, request.method, response.status, response.statusText);
    return response;
  },
  onError({ request }) {
    trackHttp(request.url, request.method, 0);
  },
});

type Result<T> = { data?: T; error?: unknown; response: Response };

/** Turns an openapi-fetch result into the data or a thrown ApiError. */
export async function call<T>(p: Promise<Result<T>>): Promise<T> {
  let r: Result<T>;
  try {
    r = await p;
  } catch {
    throw new ApiError(0, "network", "Cannot reach the server. Check your connection.");
  }
  if (r.response.ok) return r.data as T;
  const e = (r.error ?? {}) as { code?: string; message?: string };
  throw new ApiError(r.response.status, e.code ?? "error", e.message ?? `Request failed (${r.response.status})`);
}

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.status === 403) return "You don't have permission to do that.";
    if (e.status === 429) return "Too many requests. Wait a moment and try again.";
    return e.message;
  }
  return e instanceof Error ? e.message : "Something went wrong.";
}
