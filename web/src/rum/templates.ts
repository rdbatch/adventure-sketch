/**
 * Turns real paths into templates, so ids and share tokens never reach CloudWatch RUM.
 * Anything that is not in the lists below becomes OTHER: an unknown path is never sent.
 */

export const OTHER = "/(other)";

const TRIP_TABS = ["summary", "lists", "lodging", "travel", "plan", "money", "sharing"];

/** Page routes (App.tsx). ":x" matches any one segment. `tab` is kept only when it is a known tab name. */
const PAGE_ROUTES = ["/", "/login", "/auth/callback", "/profile", "/trips/new", "/s/:token", "/invite/:token", "/trips/:tripId"];

/** API routes (docs/openapi.yaml), without the /api prefix. */
const API_ROUTES = [
  "/health", "/meta/countries", "/meta/cities", "/me", "/me/companions", "/me/companions/:companionId", "/me/added-by",
  "/me/added-by/:ownerId", "/trips", "/trips/:tripId", "/trips/:tripId/leave", "/trips/:tripId/today",
  "/trips/:tripId/stops", "/trips/:tripId/stops/:stopId", "/trips/:tripId/stops/:stopId/items",
  "/trips/:tripId/stops/:stopId/items/:itemId", "/trips/:tripId/lodgings", "/trips/:tripId/lodgings/:lodgingId",
  "/trips/:tripId/legs", "/trips/:tripId/legs/:legId", "/trips/:tripId/days", "/trips/:tripId/days/:date",
  "/trips/:tripId/days/:date/entries", "/trips/:tripId/days/:date/entries/:entryId", "/trips/:tripId/members",
  "/trips/:tripId/members/:memberId", "/trips/:tripId/invites", "/trips/:tripId/invites/:inviteId",
  "/invites/:token/accept", "/trips/:tripId/share-links", "/trips/:tripId/share-links/:linkId", "/shared/:token",
  "/shared/:token/today", "/shared/:token/destinations", "/trips/:tripId/destinations",
  "/trips/:tripId/destinations/:country/refresh",
];

const segs = (p: string) => p.split("/").filter(Boolean);

function match(routes: string[], path: string): string | undefined {
  const s = segs(path);
  return routes.find((r) => {
    const t = segs(r);
    return t.length === s.length && t.every((x, i) => x.startsWith(":") || x === s[i]);
  });
}

/** Path only: query and hash are dropped before this is called. Returns a template such as /s/:token. */
export function pageTemplate(pathname: string): string {
  const trimmed = pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
  const tabbed = /^\/trips\/[^/]+\/([^/]+)$/.exec(trimmed);
  if (tabbed && tabbed[1] !== "new") {
    return TRIP_TABS.includes(tabbed[1]) ? `/trips/:tripId/${tabbed[1]}` : OTHER;
  }
  return match(PAGE_ROUTES, trimmed) ?? OTHER;
}

/** Template for an API call, given its absolute or relative URL and the API base path (default /api). */
export function apiTemplate(url: string, base = "/api"): string {
  let path: string;
  try {
    path = new URL(url, "http://x").pathname; // query and hash dropped
  } catch {
    return `${base}${OTHER}`;
  }
  const b = base.replace(/\/$/, "");
  if (b && path.startsWith(b + "/")) path = path.slice(b.length);
  else if (b && path !== b) return OTHER;
  return `${b}${match(API_ROUTES, path) ?? OTHER}`;
}
