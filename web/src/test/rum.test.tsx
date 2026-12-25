import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, test, vi } from "vitest";

const recorded: { pages: string[]; events: [string, object][]; inits: unknown[][] } = { pages: [], events: [], inits: [] };
vi.mock("aws-rum-web", () => ({
  AwsRum: class {
    constructor(...a: unknown[]) {
      recorded.inits.push(a);
    }
    recordPageView = (id: string) => recorded.pages.push(id);
    recordEvent = (t: string, d: object) => recorded.events.push([t, d]);
  },
}));

const mockConfig = vi.hoisted(() => ({
  apiBase: "/api", authMode: "dev", cognitoDomain: "", cognitoClientId: "", cognitoRedirectUri: "", cognitoLogoutUri: "",
  cognitoIdp: "", mock: false, rumAppMonitorId: "", rumIdentityPoolId: "", rumRegion: "", rumSampleRate: 1,
}));
vi.mock("../config", () => ({ config: mockConfig, redirectUri: () => "", logoutUri: () => "" }));

import { apiTemplate, pageTemplate } from "../rum/templates";

const dnt = (v: string) => Object.defineProperty(navigator, "doNotTrack", { value: v, configurable: true });
const ID = "0b9f1a52-7d3e-4c1a-9a55-3f2f6f0c1d22";
const TOKEN = "Zk3pQ9xV7mLw2RtYb8NcHd5Aa1sGf4Ue";

describe("templates", () => {
  test("pages: ids and share tokens become template names", () => {
    expect(pageTemplate(`/s/${TOKEN}`)).toBe("/s/:token");
    expect(pageTemplate(`/invite/${TOKEN}`)).toBe("/invite/:token");
    expect(pageTemplate(`/trips/${ID}/summary`)).toBe("/trips/:tripId/summary");
    expect(pageTemplate(`/trips/${ID}`)).toBe("/trips/:tripId");
    expect(pageTemplate("/trips/new")).toBe("/trips/new");
    expect(pageTemplate("/privacy")).toBe("/privacy");
    expect(pageTemplate("/")).toBe("/");
  });
  test("pages: unknown paths and unknown tabs are never sent as typed", () => {
    expect(pageTemplate(`/whatever/${TOKEN}`)).toBe("/(other)");
    expect(pageTemplate(`/trips/${ID}/${TOKEN}`)).toBe("/(other)");
  });
  test("api: ids, tokens, dates and countries are stripped; query and hash are dropped", () => {
    expect(apiTemplate(`https://x.example/api/trips/${ID}/stops/${ID}/items/${ID}?q=${TOKEN}#h`)).toBe("/api/trips/:tripId/stops/:stopId/items/:itemId");
    expect(apiTemplate(`/api/shared/${TOKEN}/today`)).toBe("/api/shared/:token/today");
    expect(apiTemplate(`/api/invites/${TOKEN}/accept`)).toBe("/api/invites/:token/accept");
    expect(apiTemplate(`/api/trips/${ID}/days/2026-05-01`)).toBe("/api/trips/:tripId/days/:date");
    expect(apiTemplate(`/api/shared/${TOKEN}/briefing`)).toBe("/api/shared/:token/briefing");
    expect(apiTemplate(`/api/meta/cities?q=Paris`)).toBe("/api/meta/cities");
  });
  test("api: unknown paths do not leak", () => {
    const t = apiTemplate(`/api/secret/${TOKEN}`);
    expect(t).toBe("/api/(other)");
    expect(apiTemplate(`/elsewhere/${TOKEN}`)).toBe("/(other)");
  });
});

describe("rum client", () => {
  beforeEach(() => {
    vi.resetModules();
    recorded.pages.length = 0;
    recorded.events.length = 0;
    recorded.inits.length = 0;
    Object.assign(mockConfig, { rumAppMonitorId: "", rumIdentityPoolId: "", rumRegion: "" });
    vi.stubEnv("DEV", false);
  });
  const real = () => Object.assign(mockConfig, { rumAppMonitorId: "mon-1", rumIdentityPoolId: "us-east-2:pool", rumRegion: "us-east-2" });

  test("no init without config or with unreplaced placeholders", async () => {
    const m = await import("../rum");
    expect(await m.initRum()).toBe(false);
    Object.assign(mockConfig, { rumAppMonitorId: "@@RUM_APP_MONITOR_ID@@", rumIdentityPoolId: "@@RUM_IDENTITY_POOL_ID@@", rumRegion: "@@RUM_REGION@@" });
    expect(await m.initRum()).toBe(false);
    expect(recorded.inits).toHaveLength(0);
  });

  test("Do Not Track and Global Privacy Control skip init", async () => {
    real();
    const m = await import("../rum");
    expect(m.trackingOptOut({ doNotTrack: "1" })).toBe(true);
    expect(m.trackingOptOut({ globalPrivacyControl: true })).toBe(true);
    expect(m.trackingOptOut({ doNotTrack: "0" })).toBe(false);
    dnt("1");
    expect(await m.initRum()).toBe(false);
    expect(recorded.inits).toHaveLength(0);
  });

  test("with config: starts once, no http plugin, page views and failed calls use templates only", async () => {
    real();
    dnt("0");
    const m = await import("../rum");
    expect(await m.initRum()).toBe(true);
    expect(await m.initRum()).toBe(true);
    expect(recorded.inits).toHaveLength(1);
    const cfg = recorded.inits[0][3] as { telemetries: string[]; disableAutoPageView: boolean };
    expect(cfg.telemetries).toEqual(["errors", "performance"]);
    expect(cfg.disableAutoPageView).toBe(true);
    m.recordPage(`/s/${TOKEN}`);
    m.recordPage(`/trips/${ID}/money`);
    m.trackHttp(`http://localhost:3000/api/trips/${ID}?x=${TOKEN}`, "get", 404, "Not Found");
    m.trackHttp(`http://localhost:3000/api/trips`, "GET", 200, "OK"); // success: not recorded
    m.trackHttp(`http://localhost:3000/api/trips/${ID}`, "GET", 0);
    m.track("date_range_picked");
    const all = JSON.stringify([recorded.pages, recorded.events]);
    expect(all).not.toContain(ID);
    expect(all).not.toContain(TOKEN);
    expect(recorded.pages).toContain("/s/:token");
    expect(recorded.events.map((e) => e[0])).toEqual(["com.amazon.rum.http_event", "com.amazon.rum.http_event", "adventure-sketch.date_range_picked"]);
  });

  test("error boundary records a render error event without long ids", async () => {
    real();
    dnt("0");
    const m = await import("../rum");
    await m.initRum();
    const { ErrorBoundary } = await import("../rum/ErrorBoundary");
    const Boom = () => {
      throw new TypeError(`bad ${TOKEN} ${"x".repeat(300)}`);
    };
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(<ErrorBoundary><Boom /></ErrorBoundary>);
    expect(screen.getByRole("alert")).toBeInTheDocument();
    const ev = recorded.events.find((e) => e[0] === "adventure-sketch.render_error")![1] as { name: string; message: string };
    expect(ev.name).toBe("TypeError");
    expect(ev.message.length).toBeLessThanOrEqual(80);
    expect(JSON.stringify(ev)).not.toContain(TOKEN);
  });
});
