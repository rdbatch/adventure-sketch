import { expect, test, type Page } from "@playwright/test";
import { call, iso, loginAs, pickRange, RUN, shot } from "./helpers";

const ann = `ann-${RUN}`;
const bob = `bob-${RUN}`;
const cat = `cat-${RUN}`;
let annPage: Page;
let tripId = "";
let privateId = "";

test.describe.configure({ mode: "serial" });

test("dev sign-in as two users, add a companion", async ({ browser, request }) => {
  const bobPage = await loginAs(browser, bob); // bob exists before ann adds him
  await bobPage.close();
  annPage = await loginAs(browser, ann);
  await shot(annPage, "01-trips-empty");
  await annPage.goto("/profile");
  await annPage.getByLabel("Companion email").fill(`${bob}@dev.local`);
  await annPage.getByRole("button", { name: "Add companion" }).click();
  await expect(annPage.getByText(`${bob}@dev.local`)).toBeVisible();
  await shot(annPage, "02-profile-companions");
  const comps = await call(request, ann, "GET", "/me/companions");
  expect(comps.body).toHaveLength(1);
});

test("create trip: companion auto-added, private trip not", async ({ request }) => {
  await annPage.goto("/trips/new");
  await expect(annPage.getByRole("note")).toContainText("1 travel companion will be added");
  await annPage.getByLabel("Trip name").fill("Japan spring");
  await annPage.getByRole("button", { name: "Create trip" }).click();
  await expect(annPage.getByRole("heading", { name: "Japan spring" })).toBeVisible();
  tripId = annPage.url().match(/trips\/([^/]+)/)![1];
  const m = (await call(request, ann, "GET", `/trips/${tripId}/members`)).body as any[];
  expect(m.map((x) => x.userId).sort()).toEqual([ann, bob].sort());
  expect(m.find((x) => x.userId === bob).role).toBe("editor");

  await annPage.goto("/trips/new");
  await annPage.getByLabel("Trip name").fill("Secret trip");
  await annPage.getByLabel("Private trip").check();
  await expect(annPage.getByRole("note")).toContainText("will not be added");
  await annPage.getByRole("button", { name: "Create trip" }).click();
  await expect(annPage.getByRole("heading", { name: "Secret trip" })).toBeVisible();
  privateId = annPage.url().match(/trips\/([^/]+)/)![1];
  const pm = (await call(request, ann, "GET", `/trips/${privateId}/members`)).body as any[];
  expect(pm.map((x) => x.userId)).toEqual([ann]);
  // bob sees the shared trip only
  const bobTrips = (await call(request, bob, "GET", "/trips")).body.items.map((t: any) => t.name);
  expect(bobTrips).toEqual(["Japan spring"]);
});

test("trip dates, cities, lists, lodging, travel, day entries, skip", async () => {
  const p = annPage;
  await p.goto(`/trips/${tripId}/summary`);
  await p.getByRole("button", { name: "Edit trip details" }).click();
  await pickRange(p, "Trip dates", iso(-1), iso(4));
  await p.getByRole("button", { name: "Save" }).click();
  await expect(p.getByRole("button", { name: "Edit trip details" })).toBeVisible();

  // Typeahead: typing fills name, country and time zone. Dates come from the range picker.
  const addCity = async (typed: string, name: string, country: string, tz: string, arr: string, dep: string) => {
    await p.getByRole("button", { name: "Add a city" }).click();
    await p.getByLabel("City or place name").fill(typed);
    const opt = p.getByRole("option", { name: new RegExp(`^${name}, Japan`) }).first();
    await expect(opt).toBeVisible();
    if (name === "Tokyo") await shot(p, "12-add-city-typeahead");
    await opt.click();
    await expect(p.getByLabel("Country")).toHaveValue(country);
    await expect(p.getByLabel("Time zone")).toHaveValue(tz);
    if (name === "Kyoto") {
      // In sequence: the picker opens on the previous city's last day and offers it as a one-click start. Nothing is preselected.
      await p.getByRole("button", { name: "Dates, not set" }).click();
      const dlg = p.getByRole("dialog", { name: /Dates/ });
      await expect(dlg.locator(`button[data-date="${arr}"]`)).toBeVisible();
      await expect(dlg.getByRole("button", { name: /^Start on / })).toBeVisible();
      await expect(p.getByRole("button", { name: "Dates, not set" })).toBeVisible();
      await shot(p, "18-city-start-shortcut");
      await p.keyboard.press("Escape");
    }
    await pickRange(p, "Dates", arr, dep);
    await p.getByRole("button", { name: "Add city" }).click();
    await expect(p.getByRole("heading", { name })).toBeVisible();
  };
  await addCity("tok", "Tokyo", "JP", "Asia/Tokyo", iso(-1), iso(2));
  await addCity("kyo", "Kyoto", "JP", "Asia/Tokyo", iso(2), iso(4));
  await shot(p, "03-summary");

  // lists
  await p.getByRole("link", { name: "Lists" }).click();
  const tokyo = p.getByRole("region", { name: "Tokyo list" });
  await tokyo.getByRole("button", { name: "Add to Tokyo" }).click();
  await tokyo.getByLabel("Name").fill("Senso-ji");
  await tokyo.getByLabel("Type").selectOption({ index: 1 });
  await tokyo.getByLabel("Notes").fill("SECRET-NOTE go early");
  await tokyo.getByRole("button", { name: "Add item" }).click();
  await expect(tokyo.getByText("Senso-ji")).toBeVisible();
  await tokyo.getByRole("button", { name: "Add to Tokyo" }).click();
  await tokyo.getByLabel("Name").fill("Tsukiji market");
  await tokyo.getByRole("button", { name: "Add item" }).click();
  await expect(tokyo.getByText("Tsukiji market")).toBeVisible();
  // skip with reason, then restore, then skip again
  const row = tokyo.getByRole("listitem").filter({ hasText: "Tsukiji market" });
  await row.getByRole("button", { name: /^Skip/ }).click();
  await tokyo.getByLabel("Why skip it? (optional)").fill("too crowded");
  await tokyo.getByRole("button", { name: "Mark skipped" }).click();
  await expect(tokyo.getByRole("region", { name: "Skipped" })).toContainText("too crowded");
  await shot(p, "04-lists-skipped");

  // lodging
  await p.getByRole("link", { name: "Lodging" }).click();
  await p.getByRole("button", { name: "Add lodging" }).click();
  await p.getByLabel("Name").fill("Hotel Gracery");
  await p.getByLabel("City").selectOption({ label: "Tokyo" });
  await pickRange(p, "Check in and out", iso(-1), iso(2));
  await p.getByLabel("Address").fill("1-19-1 Kabukicho");
  await p.getByRole("button", { name: "Add lodging" }).last().click();
  await expect(p.getByText("Hotel Gracery").first()).toBeVisible();
  await shot(p, "05-lodging");

  // travel leg
  await p.getByRole("link", { name: "Travel" }).click();
  await p.getByRole("button", { name: "Add a travel leg" }).click();
  await p.getByLabel("How").selectOption({ index: 1 });
  await p.getByLabel("From city").selectOption({ label: "Tokyo" });
  await p.getByLabel("To city").selectOption({ label: "Kyoto" });
  await p.getByLabel("Departs (local time)").fill(`${iso(2)}T09:00`);
  await p.getByLabel("Arrives (local time)").fill(`${iso(2)}T11:30`);
  await p.getByRole("button", { name: "Add leg" }).click();
  await expect(p.getByText(/Tokyo/).first()).toBeVisible();
  await shot(p, "06-travel");

  // day by day
  await p.getByRole("link", { name: "Day by day" }).click();
  await expect(p.getByTestId("today-day")).toBeVisible();
  await p.getByTestId("today-day").getByRole("button", { name: "Add entry" }).click();
  await p.getByLabel("Time").fill("10:30");
  await p.getByLabel("What").fill("Tea ceremony");
  await p.getByRole("button", { name: "Add to plan" }).click();
  await expect(p.getByTestId("today-day")).toContainText("Tea ceremony");
  await expect(p.getByRole("heading", { name: /^Today ·/ })).toBeVisible();
  await shot(p, "07-day-by-day-today");
});

test("concurrent edit gives the 409 reload path", async ({ browser, request }) => {
  const p = annPage;
  await p.goto(`/trips/${tripId}/summary`);
  await p.getByRole("button", { name: "Edit trip details" }).click();
  // bob changes the trip after ann loaded it
  const cur = (await call(request, bob, "GET", `/trips/${tripId}`)).body;
  const r = await call(request, bob, "PATCH", `/trips/${tripId}`, { version: cur.version, description: "bob was here" });
  expect(r.status).toBe(200);
  await p.getByLabel("Description").fill("ann was here");
  await p.getByRole("button", { name: "Save" }).click();
  await expect(p.getByText("Someone else changed this at the same time.")).toBeVisible();
  await shot(p, "08-conflict");
  await p.getByRole("button", { name: "Reload latest" }).click();
  await expect(p.getByText("Someone else changed this")).toHaveCount(0);
  await expect(p.getByLabel("Description")).toHaveValue("bob was here"); // the open form shows the fresh values
});

test("share link with limited sections, opened logged out", async ({ browser, request }) => {
  const p = annPage;
  await p.goto(`/trips/${tripId}/sharing`);
  await p.getByLabel("Summary (cities and dates)").uncheck(); // checked by default
  await p.getByLabel("Day-by-day plan").check();
  await p.getByLabel("Lists (places").check();
  await p.getByLabel("Label (only you see it)").fill("for mum");
  await p.getByRole("button", { name: "Create share link" }).click();
  const url = (await p.locator("code.url").first().textContent())!;
  expect(url).toMatch(/\/s\//);
  await expect(p.getByText("will not be shown again")).toBeVisible();
  await shot(p, "09-sharing");
  // the server keeps no raw token: after a reload the list shows metadata only
  await p.reload();
  await expect(p.getByText("for mum")).toBeVisible();
  await expect(p.getByText(/Link ending in/)).toBeVisible();
  await expect(p.locator("code.url")).toHaveCount(0);

  const anon = await browser.newContext({ viewport: { width: 1100, height: 900 } });
  const a = await anon.newPage();
  const authSeen: string[] = [];
  a.on("request", (r) => r.headers()["authorization"] && authSeen.push(r.url()));
  await a.goto(new URL(url).pathname);
  await expect(a.getByRole("heading", { name: "Japan spring" })).toBeVisible();
  await expect(a.getByRole("heading", { name: "Lists" })).toBeVisible();
  await expect(a.getByText("Senso-ji")).toBeVisible();
  await expect(a.getByRole("heading", { name: /^Today ·/ })).toBeVisible();
  await expect(a.getByTestId("today-day")).toBeVisible();
  await expect(a.getByText("Tea ceremony").first()).toBeVisible();
  // hidden sections: lodging, legs, summary, skipped, money
  await expect(a.getByText("Hotel Gracery")).toHaveCount(0);
  await expect(a.getByRole("heading", { name: "Lodging" })).toHaveCount(0);
  await expect(a.getByRole("heading", { name: "Travel" })).toHaveCount(0);
  await expect(a.getByRole("heading", { name: "Cities" })).toHaveCount(0);
  await expect(a.getByText("too crowded")).toHaveCount(0);
  await expect(a.getByRole("heading", { name: "Money" })).toHaveCount(0);
  expect(authSeen).toEqual([]);
  await shot(a, "10-shared-view");

  // the API never carries hidden data either
  const token = url.split("/s/")[1];
  const raw = await request.get(`http://localhost:${process.env.E2E_API_PORT || 3101}/shared/${token}`);
  const txt = await raw.text();
  expect(txt).not.toContain("Hotel Gracery");
  expect(txt).not.toContain("too crowded");
  await anon.close();

  // revoke: the link stops working
  await p.getByRole("button", { name: "Revoke" }).click();
  await expect(p.getByText("No share links yet.")).toBeVisible();
  const gone = await request.get(`http://localhost:${process.env.E2E_API_PORT || 3101}/shared/${token}`);
  expect(gone.status()).toBe(404);
});

test("money tab: stub research ready (local stub resolves instantly), stub FX", async ({ request }) => {
  const p = annPage;
  await p.goto("/profile");
  await p.getByLabel("Home country").selectOption("US");
  await p.getByRole("button", { name: "Save" }).click();
  await expect.poll(async () => (await call(request, ann, "GET", "/me")).body.homeCountry).toBe("US");
  await p.goto(`/trips/${tripId}/money`);
  await expect(p.getByRole("heading", { name: "Japan", exact: true })).toBeVisible();
  const toggle = p.getByRole("button", { name: /Payment tips: Japan/ });
  await expect(toggle).toBeEnabled({ timeout: 30_000 });
  await expect(toggle).toHaveAttribute("aria-expanded", "false"); // collapsed by default
  await expect(p.getByText(/AI-generated, verify/)).toBeHidden();
  await expect(p.getByText(/JPY|¥/).first()).toBeVisible(); // currency and rate stay outside the fold
  await expect(p.getByText(/travel advisory/i)).toHaveCount(0); // moved to the Summary tab
  await shot(p, "11-money");
  await toggle.click();
  await expect(p.getByText(/AI-generated, verify/)).toBeVisible();
  await shot(p, "11-money-open");
  await toggle.focus();
  await p.keyboard.press("Enter");
  await expect(p.getByText(/AI-generated, verify/)).toBeHidden();

  // rates attribution lives in a tooltip at the end of the rate line
  // the local stub FX has no link, so give it the real attribution text
  const SRC = "Rates By Exchange Rate API (https://www.exchangerate-api.com)";
  await p.route("**/trips/*/destinations", async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    for (const it of body.items) if (it.fx) it.fx.source = SRC;
    await route.fulfill({ response: res, json: body });
  });
  await p.reload();
  const tip = p.getByRole("button", { name: "Exchange rate source" });
  await tip.hover();
  await expect(p.getByRole("tooltip")).toContainText(/Rates by/i);
  const link = p.getByRole("tooltip").getByRole("link");
  await expect(link).toHaveAttribute("rel", /noopener/);
  await link.hover(); // moving onto the link keeps it open
  await expect(p.getByRole("tooltip")).toBeVisible();
  await shot(p, "11-money-tooltip");
  await p.mouse.move(0, 0);
  await expect(p.getByRole("tooltip")).toBeHidden();
  await tip.focus();
  await expect(p.getByRole("tooltip")).toBeVisible();
  await p.keyboard.press("Escape");
  await expect(p.getByRole("tooltip")).toBeHidden();
  await p.unroute("**/trips/*/destinations");

  // pending and failed states (the local stub resolves at once, so intercept the response)
  for (const status of ["pending", "failed"] as const) {
    await p.route("**/trips/*/destinations", async (route) => {
      const res = await route.fetch();
      const body = await res.json();
      for (const it of body.items) it.payments = { status };
      await route.fulfill({ response: res, json: body });
    });
    await p.reload();
    const t = p.getByRole("button", { name: /Payment tips: Japan/ });
    await expect(t).toBeDisabled();
    if (status === "pending") await expect(p.getByRole("status")).toContainText("Researching");
    else { await expect(p.getByText("Research failed for now")).toBeVisible(); await expect(p.getByRole("status")).toHaveCount(0); }
    await shot(p, `11-money-${status}`);
    await p.setViewportSize({ width: 375, height: 800 });
    await shot(p, `11-money-${status}-375`);
    await p.setViewportSize({ width: 1100, height: 900 });
    await p.unroute("**/trips/*/destinations");
  }

  await p.goto(`/trips/${tripId}/summary`);
  const links = p.getByRole("link", { name: "Travel advisory" });
  await expect(links).toHaveCount(2); // Tokyo and Kyoto, both foreign for a US user
  await expect(links.first()).toHaveAttribute("target", "_blank");
  await expect(links.first()).toHaveAttribute("rel", /noopener/);
  await shot(p, "13-summary-advisory");
});

test("date range picker: keyboard, same-day, limits, two months wide and one month on a phone", async () => {
  const p = annPage;
  await p.goto(`/trips/${tripId}/summary`);
  await p.getByRole("button", { name: "Add a city" }).click();
  await p.getByLabel("City or place name").fill("Osaka");
  await p.getByRole("button", { name: "Dates, not set" }).click();
  const panel = p.getByRole("dialog", { name: /Dates/ });
  await expect(panel.getByRole("grid")).toHaveCount(2); // 1100 px wide
  await expect(panel.locator(`button[data-date="${iso(-3)}"]`)).toBeDisabled(); // the trip runs from iso(-1)
  await expect(panel.locator(`button[data-date="${iso(4)}"]`)).toBeFocused(); // opens on the latest city date
  await expect(panel.getByRole("button", { name: /^Start on / })).toBeVisible();
  await expect(panel.locator(".daterange-help")).toHaveText("Pick the first day");
  await p.keyboard.press("Enter"); // first day
  await p.keyboard.press("Enter"); // same day = one day
  await expect(p.getByRole("button", { name: /^Dates, \w{3}, \w{3} \d+, \d{4}$/ })).toBeVisible();
  await p.getByRole("button", { name: /^Dates, \w{3}, \w{3} \d+, \d{4}$/ }).click();
  await p.keyboard.press("ArrowLeft");
  await p.keyboard.press("Enter");
  await p.keyboard.press("ArrowRight");
  await p.keyboard.press("Enter");
  await shot(p, "14-city-form-dates");
  await p.setViewportSize({ width: 375, height: 760 });
  await p.getByRole("button", { name: /^Dates, \w{3}, \w{3} \d+, \d{4} to / }).click();
  await expect(panel.getByRole("grid")).toHaveCount(1);
  expect(await p.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await shot(p, "15-date-range-mobile");
  await p.keyboard.press("Escape");
  await expect(panel).toBeHidden();
  await p.setViewportSize({ width: 1100, height: 900 });
  await p.getByRole("button", { name: "Cancel" }).click();
});

test("empty Summary sections lead to the tab that adds the thing", async ({ request }) => {
  const p = annPage;
  const t = await call(request, ann, "POST", "/trips", { name: "Empty trip" });
  expect(t.status).toBe(201);
  await p.goto(`/trips/${t.body.id}/summary`);
  for (const n of ["Add a city", "Add trip dates", "Add lodging", "Add travel"]) await expect(p.getByRole("button", { name: n })).toBeVisible();
  await shot(p, "16-empty-summary");
  await p.setViewportSize({ width: 375, height: 800 });
  await shot(p, "17-empty-summary-mobile");
  expect(await p.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await p.setViewportSize({ width: 1100, height: 900 });
  await p.getByRole("button", { name: "Add lodging" }).click();
  await expect(p).toHaveURL(/\/lodging\?add=1/);
  await expect(p.getByLabel("Name")).toBeVisible(); // the add form is already open
  await p.goBack();
  await p.getByRole("button", { name: "Add travel" }).click();
  await expect(p).toHaveURL(/\/travel\?add=1/);
  await expect(p.getByRole("button", { name: "Add leg" })).toBeVisible();
  await p.goBack();
  await p.getByRole("button", { name: "Add trip dates" }).click();
  await expect(p.getByLabel("Trip name")).toBeVisible();
});

test("invite flow opens the trip", async ({ browser, request }) => {
  const inv = await call(request, ann, "POST", `/trips/${tripId}/invites`, { email: `${cat}@dev.local`, role: "viewer" });
  expect(inv.status).toBe(201);
  const c = await loginAs(browser, cat);
  await c.goto(`/invite/${inv.body.token}`);
  await expect(c).toHaveURL(new RegExp(`/trips/${tripId}/summary`));
  await expect(c.getByRole("heading", { name: "Japan spring" })).toBeVisible();
  await expect(c.getByRole("button", { name: "Add a city" })).toHaveCount(0); // viewer
});
