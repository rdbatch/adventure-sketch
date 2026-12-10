import { expect, test, type Page } from "@playwright/test";
import { call, loginAs, RUN, shot } from "./helpers";

// Destination Briefing against the local API in RESEARCH_MODE=stub (every section answers at once).
// Seattle is the home city. Trip dates are in April 2027, when US and Europe/Brazil clocks are in their spring state.

const SEATTLE = "US-5809844";
const TOKYO = "JP-1850147";
const PARIS = "FR-2988507";
const SAO_PAULO = "BR-3448439";

const user = `bri-${RUN}`;
let trip = "";
const stops: Record<string, string> = {};
let page: Page;

test.describe.configure({ mode: "serial" });

test("setup: a user with a home city and a trip to Tokyo, Paris and Sao Paulo", async ({ browser, request }) => {
  page = await loginAs(browser, user);
  expect((await call(request, user, "PUT", "/me", { homeCityId: SEATTLE })).status).toBe(200);
  const t = await call(request, user, "POST", "/trips", { name: "World tour", startDate: "2027-04-01", endDate: "2027-04-20" });
  trip = t.body.id;
  for (const [name, cityId, a, d] of [
    ["Tokyo", TOKYO, "2027-04-01", "2027-04-05"],
    ["Paris", PARIS, "2027-04-05", "2027-04-10"],
    ["Sao Paulo", SAO_PAULO, "2027-04-10", "2027-04-20"],
  ] as const) {
    const r = await call(request, user, "POST", `/trips/${trip}/stops`, { name, cityId, arrivalDate: a, departureDate: d });
    expect(r.status).toBe(201);
    stops[name] = r.body.id;
  }
  const noCity = await call(request, user, "POST", `/trips/${trip}/stops`, { name: "Nowhereville" });
  stops.Nowhereville = noCity.body.id;
});

test("the Money tab is gone and the web never calls the old money endpoints", async () => {
  const seen: string[] = [];
  page.on("request", (r) => seen.push(`${r.method()} ${new URL(r.url()).pathname}`));
  await page.goto(`/trips/${trip}/summary`);
  await expect(page.getByRole("heading", { name: "Tokyo" })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Trip sections" }).getByRole("link", { name: "Money" })).toHaveCount(0);
  await page.getByRole("link", { name: "Destination Briefing" }).first().click();
  await expect(page.getByRole("heading", { name: "Tokyo, Japan" })).toBeVisible();
  await expect(page.getByRole("button", { name: /Refresh research/ })).toHaveCount(0);
  expect(seen.filter((s) => /\/destinations/.test(s))).toEqual([]);
  page.removeAllListeners("request");
});

test("city card: country name, language, zone, offset text, briefing link", async ({ request }) => {
  await page.goto(`/trips/${trip}/summary`);
  const card = (name: string) => page.locator("li.card").filter({ has: page.getByRole("heading", { name, exact: true }) });
  const tokyo = card("Tokyo");
  await expect(tokyo.locator(".meta")).toContainText("Japan"); // country name next to the dates
  await expect(tokyo).not.toContainText(/\bJP\b/);
  await expect(tokyo).not.toContainText("Japanese"); // language lives on the briefing, not the card
  await expect(tokyo).not.toContainText("JPY"); // currency lives on the briefing, not the card
  await expect(tokyo).toContainText("Asia/Tokyo");
  await expect(tokyo.getByTestId("tz-diff")).toHaveText("16 hours ahead of Seattle");
  await expect(card("Paris").getByTestId("tz-diff")).toHaveText("9 hours ahead of Seattle");
  await expect(card("Sao Paulo").getByTestId("tz-diff")).toHaveText("4 hours ahead of Seattle");
  await expect(page.getByRole("link", { name: /travel advisory/i })).toHaveCount(0);

  // the server's computed hours agree with the text
  for (const [name, hours] of [["Tokyo", 16], ["Paris", 9], ["Sao Paulo", 4]] as const) {
    const b = await call(request, user, "GET", `/trips/${trip}/stops/${stops[name]}/briefing`);
    expect(b.body.header.hoursFromHome).toBe(hours);
  }
  await shot(page, "20-city-card");
  await page.setViewportSize({ width: 375, height: 800 });
  await shot(page, "20-city-card-375");
  await page.setViewportSize({ width: 1100, height: 900 });
});

test("Tokyo briefing: header, all ten sections, weather for April, plain text and safe links", async () => {
  await page.goto(`/trips/${trip}/stops/${stops.Tokyo}/briefing`);
  await expect(page.getByRole("heading", { name: "Tokyo, Japan" })).toBeVisible();
  const head = page.locator("header.bhead");
  await expect(head).toContainText("Japanese");
  await expect(head).toContainText("1 JPY = 0.0067 USD");
  await expect(head.getByTestId("tz-diff")).toHaveText("16 hours ahead of Seattle");
  for (const t of ["Money and Payments", "Transit", "Airport Info", "Crime", "Plugs and voltage", "Weather", "Customs", "Local laws", "National holidays", "Local dish"])
    await expect(page.getByRole("button", { name: new RegExp(`^${t}`) })).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByText(/AI-driven research performed on/).first()).toBeVisible();
  await expect(page.getByText(/AI-generated, verify/)).toHaveCount(0);
  // crime and laws carry the official-sources note
  await expect(page.locator('[data-section="crime"]').getByText(/Check official sources/)).toBeVisible();
  await expect(page.locator('[data-section="laws"]').getByText(/Check official sources/)).toBeVisible();
  await expect(page.locator('[data-section="crime"]').getByRole("link", { name: /travel advisory/i })).toHaveAttribute("rel", /noopener noreferrer/);
  // weather: April is the trip month
  const weather = page.locator('[data-section="weather"]');
  await expect(weather.getByText("During your trip")).toBeVisible();
  await expect(weather.locator(".monthcard strong")).toHaveText(["April"]);
  await expect(weather.locator("tbody tr")).toHaveCount(12);
  await expect(weather.locator("tr.trip-month")).toHaveCount(1);
  // every link is https, new tab, no opener
  const links = page.locator("main a[target=_blank]");
  const n = await links.count();
  expect(n).toBeGreaterThan(3);
  for (let i = 0; i < n; i++) {
    await expect(links.nth(i)).toHaveAttribute("href", /^https:\/\//);
    await expect(links.nth(i)).toHaveAttribute("rel", /noopener noreferrer/);
  }
  await shot(page, "21-briefing-tokyo");
  await page.setViewportSize({ width: 375, height: 800 });
  await shot(page, "21-briefing-tokyo-375");
  await page.screenshot({ path: "screenshots/21-briefing-tokyo-375-full.png", fullPage: true });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  await page.setViewportSize({ width: 1100, height: 900 });
});

test("Paris and Sao Paulo briefings", async () => {
  await page.goto(`/trips/${trip}/stops/${stops.Paris}/briefing`);
  await expect(page.getByRole("heading", { name: "Paris, France" })).toBeVisible();
  await expect(page.locator("header.bhead")).toContainText("French");
  await expect(page.locator("header.bhead")).toContainText("EUR");
  await expect(page.locator("header.bhead").getByTestId("tz-diff")).toHaveText("9 hours ahead of Seattle");
  await shot(page, "22-briefing-paris");
  await page.goto(`/trips/${trip}/stops/${stops["Sao Paulo"]}/briefing`);
  await expect(page.getByRole("heading", { name: "São Paulo, Brazil" })).toBeVisible();
  await expect(page.locator("header.bhead")).toContainText("Portuguese");
  await expect(page.locator("header.bhead")).toContainText("BRL");
  await expect(page.locator("header.bhead").getByTestId("tz-diff")).toHaveText("4 hours ahead of Seattle");
  await shot(page, "23-briefing-saopaulo");
});

test("sections: pending, failed and complete states, and polling until done", async () => {
  let calls = 0;
  await page.route("**/api/trips/*/stops/*/briefing", async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    calls++;
    // React StrictMode (dev) loads twice, so "first load" is the first two calls
    body.sections.transit = calls <= 2 ? { status: "pending", origin: "research" } : body.sections.transit;
    body.sections.airport = { status: "failed", origin: "research", failureReason: "no_sources" };
    body.sections.dish = { status: "pending", origin: "research" };
    await route.fulfill({ response: res, json: body });
  });
  await page.goto(`/trips/${trip}/stops/${stops.Tokyo}/briefing`);
  const transit = page.locator('[data-section="transit"]');
  await expect(transit.getByRole("status")).toContainText("Researching, this takes a few minutes");
  await expect(page.locator('[data-section="airport"]').getByText("Research failed for now")).toBeVisible();
  await expect(page.locator('[data-section="airport"]')).not.toContainText("no_sources"); // reason codes are not for display
  await expect(page.locator('[data-section="money"]').getByText(/Cash|Tipping/).first()).toBeVisible(); // the others still show
  await shot(page, "24-briefing-states");
  await page.setViewportSize({ width: 375, height: 800 });
  await shot(page, "24-briefing-states-375");
  await page.setViewportSize({ width: 1100, height: 900 });
  // dish stays pending, so polling continues; transit fills in on the next poll (5 s)
  await expect(transit.getByRole("status")).toHaveCount(0, { timeout: 15_000 });
  await expect(transit.getByText(/stub data/i).first()).toBeVisible();
  expect(calls).toBeGreaterThanOrEqual(3);
  await page.unroute("**/api/trips/*/stops/*/briefing");
});

test("a stop without a city asks for one, and picking it gives the briefing", async ({ request }) => {
  await page.goto(`/trips/${trip}/stops/${stops.Nowhereville}/briefing`);
  await expect(page.getByText(/Pick the city from the list/)).toBeVisible();
  await page.getByLabel("City", { exact: true }).fill("Osaka");
  await page.getByRole("option", { name: /Osaka, Japan/ }).first().click();
  await expect(page.getByRole("heading", { name: "Osaka, Japan" })).toBeVisible();
  const s = await call(request, user, "GET", `/trips/${trip}`);
  expect(s.body.stops.find((x: any) => x.id === stops.Nowhereville).cityId).toMatch(/^JP-/);
});

test("home city prompt: skippable, and does not block the app", async ({ browser }) => {
  const p = await loginAs(browser, `skip-${RUN}`);
  const prompt = p.getByRole("region", { name: "Set your home city" });
  await expect(prompt).toBeVisible();
  await shot(p, "25-home-prompt");
  await p.setViewportSize({ width: 375, height: 800 });
  await shot(p, "25-home-prompt-375");
  await p.setViewportSize({ width: 1100, height: 900 });
  // the app works while it is shown
  await p.getByRole("link", { name: "New trip" }).click();
  await expect(p.getByLabel("Trip name")).toBeVisible();
  await p.getByRole("button", { name: "Skip for now" }).click();
  await expect(prompt).toHaveCount(0);
  await p.reload();
  await expect(p.getByLabel("Trip name")).toBeVisible();
  await expect(prompt).toHaveCount(0); // stays skipped
  // the briefing falls back with a hint, no time difference
  await p.close();
});

test("home city prompt: set it with the typeahead", async ({ browser, request }) => {
  const u = `set-${RUN}`;
  const p = await loginAs(browser, u);
  const prompt = p.getByRole("region", { name: "Set your home city" });
  await expect(prompt).toBeVisible();
  await prompt.getByLabel("Home city").fill("Seat");
  await p.getByRole("option", { name: /Seattle, United States/ }).click();
  await expect(prompt).toHaveCount(0);
  const me = await call(request, u, "GET", "/me");
  expect(me.body.homeCityId).toBe(SEATTLE);
  expect(me.body.homeCountry).toBe("US");
  expect(me.body.needsHomeCity).toBe(false);
  await p.goto("/profile");
  await expect(p.getByLabel("Home city")).toHaveValue("Seattle, United States");
  await p.close();
});

test("no home city: briefing and card still work, without a time difference", async ({ browser, request }) => {
  const u = `nohome-${RUN}`;
  const p = await loginAs(browser, u);
  await p.getByRole("button", { name: "Skip for now" }).click();
  const t = await call(request, u, "POST", "/trips", { name: "Solo", startDate: "2027-04-01", endDate: "2027-04-05" });
  const s = await call(request, u, "POST", `/trips/${t.body.id}/stops`, { name: "Tokyo", cityId: TOKYO, arrivalDate: "2027-04-01", departureDate: "2027-04-05" });
  await p.goto(`/trips/${t.body.id}/summary`);
  const card = p.locator("li.card").filter({ has: p.getByRole("heading", { name: "Tokyo", exact: true }) });
  await expect(card).toContainText("Asia/Tokyo");
  await expect(card.getByTestId("tz-diff")).toHaveCount(0);
  await card.getByRole("link", { name: "Destination Briefing" }).click();
  await expect(p.getByRole("heading", { name: "Tokyo, Japan" })).toBeVisible();
  await expect(p.getByText(/Set your home city in your/)).toBeVisible();
  await expect(p.getByTestId("tz-diff")).toHaveCount(0);
  await shot(p, "26-briefing-no-home");
  expect(s.status).toBe(201);
  await p.close();
});
