import { http, HttpResponse } from "msw";
import type { S } from "../api/client";
import type { Day, DayEntry, Item, Lodging, Stop } from "../api/types";

// An in-memory fake of the TriPlan API, shaped by docs/openapi.yaml (the types come from the generated schema).
// Used by `npm run dev:mock` and by the tests. It is not a second source of truth: the contract is the OpenAPI file.

type Trip = {
  meta: S["Trip"];
  stops: Stop[];
  items: Item[];
  lodgings: Lodging[];
  legs: S["Leg"][];
  days: Day[];
  members: S["Member"][];
  invites: S["Invite"][];
  links: (S["ShareLink"] & { token: string })[];
};

export const COUNTRIES: S["CountryMeta"][] = [
  { code: "US", name: "United States", currencies: ["USD"], timezones: ["America/New_York", "America/Los_Angeles"] },
  { code: "AU", name: "Australia", currencies: ["AUD"], timezones: ["Australia/Sydney", "Australia/Brisbane"] },
  { code: "JP", name: "Japan", currencies: ["JPY"], timezones: ["Asia/Tokyo"] },
];

export const CITIES: S["CitySuggestion"][] = [
  { name: "Tokyo", country: "JP", countryName: "Japan", timezone: "Asia/Tokyo", population: 35000000 },
  { name: "Toledo", country: "US", countryName: "United States", timezone: "America/New_York", population: 270000 },
  { name: "Sydney", country: "AU", countryName: "Australia", timezone: "Australia/Sydney", population: 4600000 },
];
const fold = (x: string) => x.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

export const db = {
  me: { id: "dev-user", email: "dev@example.com" } as S["User"],
  trips: new Map<string, Trip>(),
  companions: [] as S["Companion"][],
  n: 0,
  polls: new Map<string, number>(),
};

export function resetDb(seed?: (d: typeof db) => void) {
  db.me = { id: "dev-user", email: "dev@example.com" };
  db.trips.clear();
  db.companions = [];
  db.polls.clear();
  db.n = 0;
  seed?.(db);
}

const id = (p: string) => `${p}${(++db.n).toString().padStart(4, "0")}`;
const now = () => new Date().toISOString();
const err = (status: number, code: S["Error"]["code"], message: string) => HttpResponse.json({ code, message }, { status });
const notFound = () => err(404, "not_found", "Not found");
const stale = () => err(409, "conflict", "Version is stale");

export function addTrip(p: Partial<S["Trip"]> & { name: string }, extra: Partial<Omit<Trip, "meta">> = {}): Trip {
  const meta: S["Trip"] = { id: id("trip_"), version: 1, private: false, ownerId: db.me.id, role: "owner", createdAt: now(), updatedAt: now(), ...p };
  const t: Trip = { meta, stops: [], items: [], lodgings: [], legs: [], days: [], members: [{ id: db.me.id, userId: db.me.id, status: "active", role: "owner", email: db.me.email }], invites: [], links: [], ...extra };
  db.trips.set(meta.id, t);
  return t;
}

const summary = (t: Trip): S["TripSummary"] => ({
  id: t.meta.id, name: t.meta.name, startDate: t.meta.startDate, endDate: t.meta.endDate, role: t.meta.role, private: t.meta.private, cities: t.stops.map((s) => s.name),
});
const detail = (t: Trip): S["TripDetail"] => ({ ...t.meta, members: t.members, stops: t.stops.map((s) => (s.country && db.me.homeCountry && s.country !== db.me.homeCountry ? { ...s, advisoryUrl: `https://travel.state.gov/advisory/${s.country}` } : s)), items: t.items, lodgings: t.lodgings, legs: t.legs, days: t.days });

type Versioned = { id: string; version: number };
/** Merge-patch with the version check every update in the contract has. */
function patchRow<T extends Versioned>(rows: T[], rowId: string, body: Record<string, unknown>) {
  const row = rows.find((r) => r.id === rowId);
  if (!row) return notFound();
  if (body.version !== row.version) return stale();
  const { version: _v, ...rest } = body;
  void _v;
  for (const [k, v] of Object.entries(rest)) {
    if (v === "" || v === null) delete (row as Record<string, unknown>)[k];
    else (row as Record<string, unknown>)[k] = v;
  }
  row.version += 1;
  return HttpResponse.json(row);
}

function destinations(t: Trip): S["DestinationList"] {
  if (!db.me.homeCountry) return { needsHomeCountry: true, items: [] };
  const seen = new Set<string>();
  const items: S["DestinationInfo"][] = [];
  for (const s of t.stops) {
    if (!s.country || s.country === db.me.homeCountry || seen.has(s.country)) continue;
    seen.add(s.country);
    const c = COUNTRIES.find((x) => x.code === s.country);
    const polls = (db.polls.get(s.country) ?? 0) + 1;
    db.polls.set(s.country, polls);
    items.push({
      country: s.country,
      countryName: c?.name,
      currency: c?.currencies[0] ?? "USD",
      fx: { base: c?.currencies[0] ?? "USD", quote: db.me.homeCurrency ?? "USD", rate: 0.65, asOf: "2026-03-01T00:00:00Z", source: "Rates By Exchange Rate API (https://www.exchangerate-api.com)" },
      payments: polls < 2 ? { status: "pending" } : { status: "ready", cashUsage: "Cash is rarely needed.", tips: "Tap to pay works almost everywhere.", cardAcceptance: { visa: "widespread", mastercard: "widespread", amex: "limited" }, sources: [{ url: "https://example.com/pay", title: "Example guide" }], researchedAt: "2026-03-01T00:00:00Z" },
      advisoryUrl: "https://travel.state.gov/",
    });
  }
  return { needsHomeCountry: false, homeCurrency: db.me.homeCurrency, items };
}

function stopFor(t: Trip, date: string) {
  return [...t.stops].reverse().find((s) => s.arrivalDate && s.arrivalDate <= date && (!s.departureDate || date < s.departureDate));
}

function today(t: Trip, date: string): S["TodayView"] {
  const start = t.meta.startDate;
  const end = t.meta.endDate;
  const state = start && date < start ? "before" : end && date > end ? "after" : "during";
  const stop = stopFor(t, date);
  return {
    date,
    state,
    dayNumber: state === "during" && start ? Math.round((Date.parse(date) - Date.parse(start)) / 86400000) + 1 : undefined,
    stop,
    lodging: t.lodgings.find((l) => l.checkInDate && l.checkInDate <= date && (!l.checkOutDate || date < l.checkOutDate)),
    day: t.days.find((d) => d.date === date),
    legs: t.legs.filter((l) => l.departAt?.startsWith(date)),
  };
}

const localDate = () => {
  const n = new Date();
  return `${n.getFullYear()}-${String(n.getMonth() + 1).padStart(2, "0")}-${String(n.getDate()).padStart(2, "0")}`;
};

function shared(t: Trip, sections: S["Section"][]): S["SharedTrip"] {
  const has = (s: S["Section"]) => sections.includes(s);
  const out: S["SharedTrip"] = { name: t.meta.name, startDate: t.meta.startDate, endDate: t.meta.endDate, sections };
  const strip = <T extends object>(o: T, ...keys: string[]) => {
    const c = { ...o } as Record<string, unknown>;
    keys.forEach((k) => delete c[k]);
    return c;
  };
  if (has("summary") || has("lists") || has("days")) {
    out.stops = t.stops.map((s) => (has("summary") ? (strip(s, "version") as S["SharedStop"]) : { id: s.id, name: s.name, country: s.country, arrivalDate: s.arrivalDate, departureDate: s.departureDate }));
  }
  if (has("lists") || has("skipped")) {
    out.items = t.items
      .filter((i) => (i.status === "skipped" ? has("skipped") : has("lists")))
      .map((i) => strip(i, "version") as S["SharedItem"]);
  }
  if (has("lodging")) out.lodgings = t.lodgings.map((l) => strip(l, "version", "confirmation") as S["SharedLodging"]);
  if (has("legs")) out.legs = t.legs.map((l) => strip(l, "version", "confirmation") as S["SharedLeg"]);
  if (has("days"))
    out.days = t.days.map((d) => ({ ...(strip(d, "version", "entries") as S["SharedDay"]), entries: (d.entries ?? []).map((e) => strip(e, "version") as S["SharedDayEntry"]) }));
  return out;
}

const byToken = (token: string) => {
  for (const t of db.trips.values()) {
    const link = t.links.find((l) => l.token === token);
    if (link) return { t, link };
  }
  return undefined;
};

const trip = (tripId: string | readonly string[] | undefined) => db.trips.get(String(tripId));

export const handlers = [
  http.get("*/health", () => HttpResponse.json({ status: "ok", version: "mock" })),
  http.get("*/meta/cities", ({ request }) => {
    const u = new URL(request.url);
    const q = fold(u.searchParams.get("q") ?? "");
    const n = Number(u.searchParams.get("limit") ?? 8);
    return HttpResponse.json(q.length < 2 ? [] : CITIES.filter((c) => fold(c.name).startsWith(q)).slice(0, n));
  }),
  http.get("*/meta/countries", () => HttpResponse.json(COUNTRIES)),

  http.get("*/me", () => HttpResponse.json(db.me)),
  http.put("*/me", async ({ request }) => {
    db.me = { ...db.me, ...((await request.json()) as S["UserUpdate"]) };
    return HttpResponse.json(db.me);
  }),
  http.delete("*/me", () => new HttpResponse(null, { status: 204 })),
  http.get("*/me/companions", () => HttpResponse.json(db.companions)),
  http.post("*/me/companions", async ({ request }) => {
    const { email } = (await request.json()) as S["CompanionInput"];
    const c: S["Companion"] = { id: id("cmp_"), email, status: "pending" };
    db.companions.push(c);
    return HttpResponse.json({ id: c.id, email, status: "added" }, { status: 201 });
  }),
  http.delete("*/me/companions/:cid", ({ params }) => {
    db.companions = db.companions.filter((c) => c.id !== params.cid);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get("*/me/added-by", () => HttpResponse.json([])),

  http.get("*/trips", () => HttpResponse.json({ items: [...db.trips.values()].map(summary), nextCursor: null })),
  http.post("*/trips", async ({ request }) => {
    const b = (await request.json()) as S["TripCreate"];
    const t = addTrip({ name: b.name, startDate: b.startDate, endDate: b.endDate, description: b.description, private: b.private ?? false });
    return HttpResponse.json(t.meta, { status: 201 });
  }),
  http.get("*/trips/:tripId", ({ params }) => {
    const t = trip(params.tripId);
    return t ? HttpResponse.json(detail(t)) : notFound();
  }),
  http.patch("*/trips/:tripId", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const body = (await request.json()) as S["TripUpdate"];
    if (body.version !== t.meta.version) return stale();
    const { version: _v, ...rest } = body;
    void _v;
    for (const [k, v] of Object.entries(rest)) {
      if (v === null) delete (t.meta as Record<string, unknown>)[k];
      else (t.meta as Record<string, unknown>)[k] = v;
    }
    t.meta.version += 1;
    return HttpResponse.json(t.meta);
  }),
  http.delete("*/trips/:tripId", ({ params }) => {
    db.trips.delete(String(params.tripId));
    return new HttpResponse(null, { status: 204 });
  }),
  http.post("*/trips/:tripId/leave", () => new HttpResponse(null, { status: 204 })),
  http.get("*/trips/:tripId/today", ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    return HttpResponse.json(today(t, new URL(request.url).searchParams.get("date") ?? localDate()));
  }),

  http.post("*/trips/:tripId/stops", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const s = { ...((await request.json()) as S["StopInput"]), id: id("stop_"), version: 1 } as Stop;
    t.stops.push(s);
    return HttpResponse.json(s, { status: 201 });
  }),
  http.patch("*/trips/:tripId/stops/:rowId", async ({ params, request }) => {
    const t = trip(params.tripId);
    return t ? patchRow(t.stops, String(params.rowId), (await request.json()) as Record<string, unknown>) : notFound();
  }),
  http.delete("*/trips/:tripId/stops/:rowId", ({ params }) => {
    const t = trip(params.tripId);
    if (t) {
      t.stops = t.stops.filter((s) => s.id !== params.rowId);
      t.items = t.items.filter((i) => i.stopId !== params.rowId);
    }
    return new HttpResponse(null, { status: 204 });
  }),
  http.post("*/trips/:tripId/stops/:stopId/items", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const i = { ...((await request.json()) as S["ItemInput"]), id: id("item_"), version: 1, stopId: String(params.stopId) } as Item;
    t.items.push(i);
    return HttpResponse.json(i, { status: 201 });
  }),
  http.patch("*/trips/:tripId/stops/:stopId/items/:rowId", async ({ params, request }) => {
    const t = trip(params.tripId);
    return t ? patchRow(t.items, String(params.rowId), (await request.json()) as Record<string, unknown>) : notFound();
  }),
  http.delete("*/trips/:tripId/stops/:stopId/items/:rowId", ({ params }) => {
    const t = trip(params.tripId);
    if (t) t.items = t.items.filter((i) => i.id !== params.rowId && i.parentId !== params.rowId);
    return new HttpResponse(null, { status: 204 });
  }),

  ...(["lodgings", "legs"] as const).flatMap((kind) => [
    http.post(`*/trips/:tripId/${kind}`, async ({ params, request }) => {
      const t = trip(params.tripId);
      if (!t) return notFound();
      const row = { ...((await request.json()) as object), id: id(`${kind}_`), version: 1 };
      (t[kind] as unknown[]).push(row);
      return HttpResponse.json(row, { status: 201 });
    }),
    http.patch(`*/trips/:tripId/${kind}/:rowId`, async ({ params, request }) => {
      const t = trip(params.tripId);
      return t ? patchRow(t[kind] as Versioned[], String(params.rowId), (await request.json()) as Record<string, unknown>) : notFound();
    }),
    http.delete(`*/trips/:tripId/${kind}/:rowId`, ({ params }) => {
      const t = trip(params.tripId);
      if (t) (t[kind] as Versioned[]) = (t[kind] as Versioned[]).filter((r) => r.id !== params.rowId) as never;
      return new HttpResponse(null, { status: 204 });
    }),
  ]),

  http.put("*/trips/:tripId/days/:date", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const b = (await request.json()) as S["DayInput"];
    const existing = t.days.find((d) => d.date === params.date);
    if (existing) {
      if (b.version !== existing.version) return stale();
      Object.assign(existing, { title: b.title, note: b.note, version: existing.version + 1 });
      return HttpResponse.json(existing);
    }
    const d: Day = { date: String(params.date), version: 1, title: b.title, note: b.note, entries: [] };
    t.days.push(d);
    return HttpResponse.json(d);
  }),
  http.post("*/trips/:tripId/days/:date/entries", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    let d = t.days.find((x) => x.date === params.date);
    if (!d) t.days.push((d = { date: String(params.date), version: 1, entries: [] }));
    const e = { ...((await request.json()) as S["DayEntryInput"]), id: id("entry_"), version: 1 } as DayEntry;
    (d.entries ??= []).push(e);
    return HttpResponse.json(e, { status: 201 });
  }),
  http.patch("*/trips/:tripId/days/:date/entries/:rowId", async ({ params, request }) => {
    const d = trip(params.tripId)?.days.find((x) => x.date === params.date);
    return d ? patchRow(d.entries ?? [], String(params.rowId), (await request.json()) as Record<string, unknown>) : notFound();
  }),
  http.delete("*/trips/:tripId/days/:date/entries/:rowId", ({ params }) => {
    const d = trip(params.tripId)?.days.find((x) => x.date === params.date);
    if (d) d.entries = (d.entries ?? []).filter((e) => e.id !== params.rowId);
    return new HttpResponse(null, { status: 204 });
  }),

  http.get("*/trips/:tripId/members", ({ params }) => HttpResponse.json(trip(params.tripId)?.members ?? [])),
  http.post("*/trips/:tripId/members", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const b = (await request.json()) as S["MemberAdd"];
    const m: S["Member"] = { id: id("pend_"), status: "pending", email: b.email, role: b.role };
    t.members.push(m);
    return HttpResponse.json(m, { status: 201 });
  }),
  http.patch("*/trips/:tripId/members/:memberId", async ({ params, request }) => {
    const m = trip(params.tripId)?.members.find((x) => x.id === params.memberId);
    if (!m) return notFound();
    m.role = ((await request.json()) as S["MemberUpdate"]).role;
    return HttpResponse.json(m);
  }),
  http.delete("*/trips/:tripId/members/:memberId", ({ params }) => {
    const t = trip(params.tripId);
    if (t) t.members = t.members.filter((m) => m.id !== params.memberId);
    return new HttpResponse(null, { status: 204 });
  }),
  http.get("*/trips/:tripId/invites", ({ params }) => HttpResponse.json(trip(params.tripId)?.invites ?? [])),
  http.post("*/trips/:tripId/invites", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const b = (await request.json()) as S["InviteCreate"];
    const inv: S["Invite"] = { id: id("inv_"), token: `tok${db.n}`, email: b.email, role: b.role, expiresAt: new Date(Date.now() + 7 * 86400000).toISOString() };
    t.invites.push({ ...inv, token: undefined });
    return HttpResponse.json(inv, { status: 201 });
  }),
  http.delete("*/trips/:tripId/invites/:rowId", ({ params }) => {
    const t = trip(params.tripId);
    if (t) t.invites = t.invites.filter((i) => i.id !== params.rowId);
    return new HttpResponse(null, { status: 204 });
  }),
  http.post("*/invites/:token/accept", () => HttpResponse.json({ id: db.me.id, status: "active", role: "editor", tripId: "t1" })),

  http.get("*/trips/:tripId/share-links", ({ params }) => HttpResponse.json((trip(params.tripId)?.links ?? []).map((l) => ({ ...l, token: undefined })))),
  http.post("*/trips/:tripId/share-links", async ({ params, request }) => {
    const t = trip(params.tripId);
    if (!t) return notFound();
    const b = (await request.json()) as S["ShareLinkCreate"];
    const token = `share${db.n}`;
    const l: S["ShareLinkCreated"] = { id: id("link_"), token, hint: token.slice(-4), url: `http://localhost/s/${token}`, label: b.label, sections: b.sections, expiresAt: b.expiresAt ?? null, createdAt: now() };
    t.links.push({ id: l.id, token, hint: l.hint, label: l.label, sections: l.sections, expiresAt: l.expiresAt, createdAt: l.createdAt });
    return HttpResponse.json(l, { status: 201 });
  }),
  http.delete("*/trips/:tripId/share-links/:rowId", ({ params }) => {
    const t = trip(params.tripId);
    if (t) t.links = t.links.filter((l) => l.id !== params.rowId);
    return new HttpResponse(null, { status: 204 });
  }),

  http.get("*/trips/:tripId/destinations", ({ params }) => {
    const t = trip(params.tripId);
    return t ? HttpResponse.json(destinations(t)) : notFound();
  }),
  http.post("*/trips/:tripId/destinations/:country/refresh", ({ params }) => {
    db.polls.set(String(params.country), 0);
    return HttpResponse.json({ status: "pending" }, { status: 202 });
  }),

  http.get("*/shared/:token", ({ params }) => {
    const f = byToken(String(params.token));
    return f ? HttpResponse.json(shared(f.t, f.link.sections)) : notFound();
  }),
  http.get("*/shared/:token/today", ({ params, request }) => {
    const f = byToken(String(params.token));
    if (!f || !f.link.sections.includes("days")) return notFound();
    const v = today(f.t, new URL(request.url).searchParams.get("date") ?? localDate());
    const s = shared(f.t, f.link.sections);
    const has = (x: S["Section"]) => f.link.sections.includes(x);
    const day = s.days?.find((d) => d.date === v.date) ?? { date: v.date };
    const out: S["SharedTodayView"] = { date: v.date, state: v.state, dayNumber: v.dayNumber, day };
    if (has("summary") && v.stop) out.stop = s.stops?.find((x) => x.id === v.stop!.id);
    if (has("lodging") && v.lodging) out.lodging = s.lodgings?.find((x) => x.id === v.lodging!.id);
    if (has("legs")) out.legs = s.legs?.filter((l) => v.legs?.some((x) => x.id === l.id));
    return HttpResponse.json(out);
  }),
  http.get("*/shared/:token/destinations", ({ params }) => {
    const f = byToken(String(params.token));
    return f && f.link.sections.includes("destinations") ? HttpResponse.json(destinations(f.t)) : notFound();
  }),
];
