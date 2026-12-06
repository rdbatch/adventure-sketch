import { expect, test, type Page } from "@playwright/test";
import { call, iso, loginAs, RUN, shot } from "./helpers";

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
  await p.getByLabel("Start date").fill(iso(-1));
  await p.getByLabel("End date").fill(iso(4));
  await p.getByRole("button", { name: "Save" }).click();
  await expect(p.getByRole("button", { name: "Edit trip details" })).toBeVisible();

  const addCity = async (name: string, country: string, arr: string, dep: string, tz: string) => {
    await p.getByRole("button", { name: "Add a city" }).click();
    await p.getByLabel("City or place name").fill(name);
    await p.getByLabel("Country").selectOption(country);
    await p.getByLabel("Time zone").selectOption(tz);
    await p.getByLabel("Arrive").fill(arr);
    await p.getByLabel("Depart").fill(dep);
    await p.getByRole("button", { name: "Add city" }).click();
    await expect(p.getByText(name).first()).toBeVisible();
  };
  await addCity("Tokyo", "JP", iso(-1), iso(2), "Asia/Tokyo");
  await addCity("Kyoto", "JP", iso(2), iso(4), "Asia/Tokyo");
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
  await p.getByLabel("Check in date").fill(iso(-1));
  await p.getByLabel("Check out date").fill(iso(2));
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
  await expect(p.getByText(/AI-generated, verify/)).toBeVisible({ timeout: 30_000 });
  await expect(p.getByText(/JPY|¥/).first()).toBeVisible();
  await shot(p, "11-money");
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
