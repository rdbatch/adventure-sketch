import { expect, test, type Page } from "@playwright/test";
import { call, loginAs, pickRange, RUN, shot } from "./helpers";

// The share page (cities in date order, panes, legs between cities) and the leg From/To typeahead,
// against the local API in RESEARCH_MODE=stub.

const TOKYO = "JP-1850147";
const PARIS = "FR-2988507";
const SAO_PAULO = "BR-3448439";
const user = `shl-${RUN}`;
let trip = "";
let owner: Page;
let fullToken = "";
const stops: Record<string, string> = {};

test.describe.configure({ mode: "serial" });

test("setup: three cities with a leg in, two between and one out", async ({ browser, request }) => {
  owner = await loginAs(browser, user);
  const t = await call(request, user, "POST", "/trips", { name: "World tour", startDate: "2027-04-01", endDate: "2027-04-20" });
  trip = t.body.id;
  for (const [name, cityId, a, d] of [
    ["Paris", PARIS, "2027-04-05", "2027-04-10"], // created out of order on purpose
    ["Tokyo", TOKYO, "2027-04-01", "2027-04-05"],
    ["Sao Paulo", SAO_PAULO, "2027-04-10", "2027-04-20"],
  ] as const) {
    const r = await call(request, user, "POST", `/trips/${trip}/stops`, { name, cityId, arrivalDate: a, departureDate: d });
    expect(r.status).toBe(201);
    stops[name] = r.body.id;
  }
  const leg = (body: object) => call(request, user, "POST", `/trips/${trip}/legs`, body);
  expect((await leg({ mode: "flight", from: { name: "Seattle airport (SEA)" }, to: { name: "Tokyo", cityId: TOKYO }, departAt: "2027-03-31T20:00", carrier: "JL", number: "68", confirmation: "SECRETPNR" })).status).toBe(201);
  expect((await leg({ mode: "flight", from: { name: "tokyo" }, to: { name: "Paris", cityId: PARIS }, departAt: "2027-04-05T12:00", carrier: "AF", number: "293" })).status).toBe(201);
  expect((await leg({ mode: "train", from: { name: "Tokyo" }, to: { name: "Haneda airport" }, departAt: "2027-04-05T07:30" })).status).toBe(201); // same gap, earlier
  expect((await leg({ mode: "flight", from: { name: "Paris", cityId: PARIS }, to: { name: "Sao Paulo", cityId: SAO_PAULO }, departAt: "2027-04-10T10:00", carrier: "LA", number: "8073" })).status).toBe(201);
  expect((await leg({ mode: "flight", fromName: "Sao Paulo", toName: "Seattle", departAt: "2027-04-20T22:00" })).status).toBe(201); // an old client's body
  const lodging = await call(request, user, "POST", `/trips/${trip}/lodgings`, { name: "Hotel Gracery", stopId: stops.Tokyo, checkInDate: "2027-04-01", checkOutDate: "2027-04-05", confirmation: "SECRETROOM" });
  expect(lodging.status).toBe(201);
  await call(request, user, "POST", `/trips/${trip}/stops/${stops.Paris}/items`, { title: "Louvre", status: "planned" });
});

test("the sharing form has one checkbox per section and per briefing section, and no money", async () => {
  await owner.goto(`/trips/${trip}/sharing`);
  const form = owner.locator("form.form").filter({ hasText: "Sections to share" });
  await expect(form.getByLabel("Lodging", { exact: true })).toBeVisible();
  await expect(form.getByLabel("Travel legs")).toBeVisible();
  await expect(form.getByLabel("Briefing: Weather")).toBeVisible();
  await expect(form.getByLabel(/Money|payment/i)).toHaveCount(0);
  await form.getByLabel("Lodging", { exact: true }).check();
  await form.getByLabel("Travel legs").check();
  await form.getByLabel("Briefing: Plugs and voltage").check();
  await form.getByLabel("Briefing: Weather").check();
  await form.getByLabel("Label (only you see it)").fill("everything");
  await shot(owner, "20-share-form");
  await form.getByRole("button", { name: "Create share link" }).click();
  const url = (await owner.locator("code.url").first().textContent())!;
  fullToken = url.split("/s/")[1];
});

async function order(a: Page) {
  // Heading texts of cities and legs, in page order
  return a.locator("h3, h4").evaluateAll((els) => els.map((e) => e.textContent ?? "").filter((x) => /^(Tokyo|Paris|Sao Paulo|Flight|Train)/.test(x)));
}

test("the shared page lists cities in date order with legs placed between them", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 900 } });
  const a = await ctx.newPage();
  const seen: string[] = [];
  a.on("request", (r) => seen.push(`${r.method()} ${new URL(r.url()).pathname}`));
  await a.goto(`/s/${fullToken}`);
  await expect(a.getByRole("heading", { name: "Tokyo", exact: true })).toBeVisible();
  const o = await order(a);
  expect(o).toEqual([
    "Flight: Seattle airport (SEA) to Tokyo",
    "Tokyo",
    "Train: Tokyo to Haneda airport",
    "Flight: tokyo to Paris",
    "Paris",
    "Flight: Paris to Sao Paulo",
    "Sao Paulo",
    "Flight: Sao Paulo to Seattle",
  ]);
  // panes: collapsed except the first one of the first city; keyboard toggles
  const tokyo = a.getByRole("article").filter({ has: a.getByRole("heading", { name: "Tokyo", exact: true }) });
  await expect(tokyo.getByRole("button", { name: "Lodging" })).toHaveAttribute("aria-expanded", "true");
  await expect(tokyo.getByText("Hotel Gracery")).toBeVisible();
  const weather = tokyo.getByRole("button", { name: "Weather" });
  await expect(weather).toHaveAttribute("aria-expanded", "false");
  await weather.focus();
  await a.keyboard.press("Enter");
  await expect(weather).toHaveAttribute("aria-expanded", "true");
  await a.keyboard.press("Space");
  await expect(weather).toHaveAttribute("aria-expanded", "false");
  await tokyo.getByRole("button", { name: "Plugs and voltage" }).click();
  await expect(tokyo.getByText(/Plug types?:/)).toBeVisible();
  await expect(tokyo.getByRole("button", { name: "Transit" })).toHaveCount(0); // not ticked
  await expect(a.getByText("SECRETPNR")).toHaveCount(0);
  await expect(a.getByText("SECRETROOM")).toHaveCount(0);
  await shot(a, "21-share-desktop");
  // the viewer never started research and never used owner endpoints
  expect(seen.filter((s) => !/\/shared\//.test(s) && /\/api\//.test(s) && /briefing|research|trips/.test(s))).toEqual([]);

  await a.setViewportSize({ width: 375, height: 800 });
  await weather.click();
  await shot(a, "22-share-375");
  expect(await a.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await ctx.close();
});

test("a link with only some sections shows only those; an old money value is ignored", async ({ browser, request }) => {
  const lists = await call(request, user, "POST", `/trips/${trip}/share-links`, { sections: ["lists"] });
  expect(lists.status).toBe(201);
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 900 } });
  const a = await ctx.newPage();
  await a.goto(`/s/${lists.body.token}`);
  await expect(a.getByRole("heading", { name: "Paris", exact: true })).toBeVisible();
  await expect(a.getByText("Louvre")).toBeVisible();
  await expect(a.getByRole("heading", { name: "Tokyo", exact: true })).toHaveCount(0); // nothing visible points at Tokyo
  await expect(a.getByText(/Flight:|Train:/)).toHaveCount(0);
  await expect(a.getByRole("button", { name: /Lodging|Weather/ })).toHaveCount(0);
  await shot(a, "23-share-lists-only");
  // the API refuses the removed value on new links
  expect((await call(request, user, "POST", `/trips/${trip}/share-links`, { sections: ["summary", "destinations"] })).status).toBe(400);
  expect((await request.get(`http://localhost:${process.env.E2E_API_PORT || 3101}/shared/${lists.body.token}/destinations`)).status()).toBe(404);
  // an old link that listed money: the page ignores the unknown value
  await a.route("**/shared/*", async (r) => {
    if (new URL(r.request().url()).pathname.split("/").length !== 3) return r.fallback();
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({ response: res, json: { ...j, sections: [...j.sections, "destinations"] } });
  });
  await a.reload();
  await expect(a.getByRole("heading", { name: "Paris", exact: true })).toBeVisible();
  await expect(a.getByText(/Money|payment/i)).toHaveCount(0);
  await ctx.close();
});

test("leg form: one From and one To typeahead, a picked city keeps its id, free text stays free text", async ({ request }) => {
  await owner.goto(`/trips/${trip}/travel`);
  await owner.getByRole("button", { name: "Add a travel leg" }).click();
  await expect(owner.getByLabel("From city")).toHaveCount(0);
  await expect(owner.getByLabel("To city")).toHaveCount(0);
  await owner.getByLabel("From", { exact: true }).fill("Osaka");
  await owner.getByRole("option", { name: /^Osaka/ }).first().click();
  await owner.getByLabel("To", { exact: true }).fill("Home sweet home");
  await pickRange(owner, "Travel dates", "2027-04-20", "2027-04-20");
  await owner.getByLabel("Departs (local time)").fill("09:00");
  await shot(owner, "24-leg-form");
  await owner.getByRole("button", { name: "Add leg" }).click();
  await expect(owner.getByText(/Home sweet home/)).toBeVisible();
  const legs = (await call(request, user, "GET", `/trips/${trip}/legs`)).body as any[];
  const l = legs.find((x) => x.to?.name === "Home sweet home");
  expect(l.from.name).toBe("Osaka");
  expect(l.from.cityId).toMatch(/^JP-/);
  expect(l.to.cityId).toBeUndefined();
  expect(l.fromName).toBe("Osaka");
  // editing shows both values, and an edit that only changes one end keeps the other
  await owner.getByRole("listitem").filter({ hasText: "Home sweet home" }).getByRole("button", { name: "Edit" }).click();
  await expect(owner.getByLabel("From", { exact: true })).toHaveValue("Osaka");
  await owner.getByLabel("To", { exact: true }).fill("Airport");
  await owner.getByRole("button", { name: "Save" }).click();
  await expect(owner.getByText(/Osaka to Airport/)).toBeVisible();
  const after = ((await call(request, user, "GET", `/trips/${trip}/legs`)).body as any[]).find((x) => x.id === l.id);
  expect(after.from.cityId).toBe(l.from.cityId);
  expect(after.to).toEqual({ name: "Airport" });
  await shot(owner, "25-legs-list");
});
