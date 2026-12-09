/**
 * CloudWatch RUM glue. Everything here is a no-op until initRum() has started the client, and the client
 * (aws-rum-web) is loaded with a dynamic import so it never blocks first paint or the main bundle.
 *
 * Privacy: only route templates, status codes and fixed event names are sent. See docs/RUM.md.
 */
import { config } from "../config";
import { apiTemplate, pageTemplate } from "./templates";

export type RumEvent = "research_refresh_clicked" | "research_failed_shown" | "city_typeahead_no_results" | "date_range_picked" | "render_error";

type Client = { recordPageView(id: string): void; recordEvent(type: string, data: object): void };
let client: Client | undefined;

const real = (v: string) => v !== "" && !v.includes("@@");

/** True when the user asks not to be tracked (Do Not Track or Global Privacy Control). */
export function trackingOptOut(nav: { doNotTrack?: string | null; globalPrivacyControl?: boolean } = navigator as never): boolean {
  const w = window as unknown as { doNotTrack?: string };
  const dnt = nav.doNotTrack ?? w.doNotTrack;
  return dnt === "1" || dnt === "yes" || nav.globalPrivacyControl === true;
}

export function rumConfigured(c = config): boolean {
  return real(c.rumAppMonitorId) && real(c.rumIdentityPoolId) && real(c.rumRegion);
}

function apiBasePath(): string {
  try {
    return new URL(config.apiBase, window.location.origin).pathname.replace(/\/$/, "");
  } catch {
    return "/api";
  }
}

/** Starts RUM once. Returns false when it is skipped (not configured, dev/mock, DNT/GPC). */
export async function initRum(): Promise<boolean> {
  if (client) return true;
  if (import.meta.env.DEV || config.mock || !rumConfigured() || trackingOptOut()) return false;
  const { AwsRum } = await import("aws-rum-web");
  const rum = new AwsRum(config.rumAppMonitorId, "1.0.0", config.rumRegion, {
    identityPoolId: config.rumIdentityPoolId,
    sessionSampleRate: config.rumSampleRate,
    allowCookies: true, // session continuity only, no user ids are set
    enableXRay: false,
    // "http" is not listed: the built-in plugin would record full URLs with ids. We record templates instead.
    telemetries: ["errors", "performance"],
    disableAutoPageView: true, // we report route templates, not real paths
    recordResourceUrl: false,
    pageIdFormat: "PATH",
  });
  client = rum as unknown as Client;
  recordPage(window.location.pathname);
  return true;
}

export function recordPage(pathname: string) {
  client?.recordPageView(pageTemplate(pathname));
}

/** Custom events carry no free text: only the fixed name and short, fixed-vocabulary fields. */
export function track(name: RumEvent, data: Record<string, string | number | boolean> = {}) {
  client?.recordEvent(`adventure-sketch.${name}`, data);
}

/** Failed API calls (status >= 400) and network errors, as the standard RUM http event with a template URL. */
export function trackHttp(url: string, method: string, status: number, statusText = "") {
  if (!client || (status > 0 && status < 400)) return;
  const request = { url: apiTemplate(url, apiBasePath()), method: method.toUpperCase() };
  client.recordEvent("com.amazon.rum.http_event", {
    version: "1.0.0",
    request,
    ...(status > 0 ? { response: { status, statusText: statusText.slice(0, 40) } } : { response: { status: 0, statusText: "network" } }),
  });
}

/** React render error: the error class and a short length-limited message. No component stack, no user content. */
export function trackRenderError(error: unknown) {
  const e = error instanceof Error ? error : new Error(String(error));
  // Long id-like words (ids, tokens) are masked before the message is cut to 80 characters.
  const message = e.message.replace(/[\w-]{16,}/g, "?").slice(0, 80);
  track("render_error", { name: e.name.slice(0, 40), message, messageLength: e.message.length });
}
