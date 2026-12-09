import { useSyncExternalStore } from "react";
import { config, logoutUri, redirectUri } from "../config";

// Auth state lives in a tiny external store so the API client can read the token outside React.
// shortcut: tokens are kept in localStorage; move to in-memory + refresh cookie if the BFF ever exists.
const KEY = "adventure-sketch.auth";
const PKCE_KEY = "adventure-sketch.pkce";

type Stored = { mode: "dev"; userId: string } | { mode: "cognito"; idToken: string; refreshToken?: string; exp: number };

let state: Stored | null = load();
const listeners = new Set<() => void>();

function load(): Stored | null {
  try {
    const raw = localStorage.getItem(KEY);
    return raw ? (JSON.parse(raw) as Stored) : null;
  } catch {
    return null;
  }
}
function set(next: Stored | null) {
  state = next;
  if (next) localStorage.setItem(KEY, JSON.stringify(next));
  else localStorage.removeItem(KEY);
  listeners.forEach((l) => l());
}

export function useAuthed(): boolean {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state !== null,
  );
}

export function devLogin(userId: string) {
  set({ mode: "dev", userId: userId.trim() });
}

export function logout() {
  const wasCognito = state?.mode === "cognito";
  set(null);
  if (wasCognito && config.cognitoDomain) {
    const q = new URLSearchParams({ client_id: config.cognitoClientId, logout_uri: logoutUri() });
    window.location.assign(`${config.cognitoDomain}/logout?${q}`);
  }
}

function b64url(bytes: Uint8Array): string {
  let s = "";
  bytes.forEach((b) => (s += String.fromCharCode(b)));
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
const rand = (n: number) => b64url(crypto.getRandomValues(new Uint8Array(n)));

export async function pkceChallenge(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return b64url(new Uint8Array(digest));
}

/** Redirects to the Cognito hosted UI (authorization code + PKCE). */
export async function cognitoLogin() {
  const verifier = rand(48);
  const stateParam = rand(16);
  sessionStorage.setItem(PKCE_KEY, JSON.stringify({ verifier, state: stateParam }));
  const q = new URLSearchParams({
    response_type: "code",
    client_id: config.cognitoClientId,
    redirect_uri: redirectUri(),
    scope: "openid email profile",
    code_challenge: await pkceChallenge(verifier),
    code_challenge_method: "S256",
    state: stateParam,
  });
  if (config.cognitoIdp) q.set("identity_provider", config.cognitoIdp);
  window.location.assign(`${config.cognitoDomain}/oauth2/authorize?${q}`);
}

function jwtExp(token: string): number {
  try {
    const payload = JSON.parse(atob(token.split(".")[1].replace(/-/g, "+").replace(/_/g, "/")));
    return typeof payload.exp === "number" ? payload.exp * 1000 : Date.now() + 3600_000;
  } catch {
    return Date.now() + 3600_000;
  }
}

async function tokenRequest(body: Record<string, string>) {
  const res = await fetch(`${config.cognitoDomain}/oauth2/token`, {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({ client_id: config.cognitoClientId, ...body }),
  });
  if (!res.ok) throw new Error("Sign-in failed");
  return (await res.json()) as { id_token: string; refresh_token?: string };
}

/** Finishes the hosted-UI redirect: checks state, trades the code for tokens. */
export async function handleCallback(search: string) {
  const p = new URLSearchParams(search);
  const err = p.get("error_description") || p.get("error");
  if (err) throw new Error(err);
  const saved = JSON.parse(sessionStorage.getItem(PKCE_KEY) || "null") as { verifier: string; state: string } | null;
  sessionStorage.removeItem(PKCE_KEY);
  const code = p.get("code");
  if (!saved || !code || p.get("state") !== saved.state) throw new Error("Sign-in was not started here. Try again.");
  const t = await tokenRequest({
    grant_type: "authorization_code",
    code,
    redirect_uri: redirectUri(),
    code_verifier: saved.verifier,
  });
  set({ mode: "cognito", idToken: t.id_token, refreshToken: t.refresh_token, exp: jwtExp(t.id_token) });
}

/** Value for the Authorization header, or undefined when signed out. Refreshes an expiring ID token. */
export async function authHeader(): Promise<string | undefined> {
  if (!state) return undefined;
  if (state.mode === "dev") return `Bearer dev:${state.userId}`;
  if (state.exp - Date.now() < 60_000 && state.refreshToken) {
    try {
      const t = await tokenRequest({ grant_type: "refresh_token", refresh_token: state.refreshToken });
      set({ mode: "cognito", idToken: t.id_token, refreshToken: t.refresh_token ?? state.refreshToken, exp: jwtExp(t.id_token) });
    } catch {
      set(null);
      return undefined;
    }
  }
  return state ? `Bearer ${(state as { idToken: string }).idToken}` : undefined;
}

export function clearAuth() {
  set(null);
}
