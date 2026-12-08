import { expect, test } from "@playwright/test";
import { call, loginAs, RUN, iso } from "./helpers";

// Briefing backend in stub mode (RESEARCH_MODE=stub): a city added in the browser gets a briefing
// through the backfill on read (the web app does not send cityId yet), and a second user's trip to
// the same city reads the shared results.
test("briefing: city added in the browser, shared by two users", async ({ browser, request }) => {
  const ann = `bann${RUN}`, bob = `bbob${RUN}`;
  const p = await loginAs(browser, ann);
  expect((await call(request, ann, "PUT", "/me", { homeCityId: "US-5128581" })).body.homeCity.name).toBe("New York City");
  await p.goto("/trips/new");
  await p.getByLabel("Trip name").fill("Briefing trip");
  await p.getByLabel("Private trip").check();
  await p.getByRole("button", { name: "Create trip" }).click();
  await expect(p.getByRole("heading", { name: "Briefing trip" })).toBeVisible();
  const tid = p.url().match(/trips\/([^/]+)/)![1];
  await p.goto(`/trips/${tid}/summary`);
  await p.getByRole("button", { name: "Add a city" }).click();
  await p.getByLabel("City or place name").fill("tok");
  await p.getByRole("option", { name: /^Tokyo, Japan/ }).first().click();
  await p.getByRole("button", { name: "Add city" }).click();
  await expect(p.getByRole("heading", { name: "Tokyo" })).toBeVisible();

  const stop = (await call(request, ann, "GET", `/trips/${tid}/stops`)).body[0];
  const read = async () => (await call(request, ann, "GET", `/trips/${tid}/stops/${stop.id}/briefing`)).body;
  let b = await read();
  expect(b.needsCity).toBe(false);
  expect(b.header).toMatchObject({ cityId: "JP-1850147", countryName: "Japan", currency: "JPY", timezone: "Asia/Tokyo", homeTimezone: "America/New_York" });
  expect(b.header.language.name).toBe("Japanese");
  expect(b.header.flag.path).toBe("/meta/flags/JP.svg");
  await expect.poll(async () => Object.values((b = await read()).sections).filter((s: any) => s.status !== "complete").length).toBe(0);
  expect(b.sections.weather.data.months).toHaveLength(12);
  expect(b.sections.plugs.data.plugTypes).toEqual(["A", "B"]);
  const flag = await request.get(`${p.url().split("/trips")[0]}/api/meta/flags/JP.svg`);
  expect(flag.headers()["content-type"]).toContain("image/svg+xml");

  // bob, another trip, same city: complete at once
  const t2 = (await call(request, bob, "POST", "/trips", { name: "Also Tokyo", private: true, stops: [{ name: "Tokyo", cityId: "JP-1850147", arrivalDate: iso(30), departureDate: iso(33) }] })).body;
  const s2 = (await call(request, bob, "GET", `/trips/${t2.id}/stops`)).body[0];
  const b2 = (await call(request, bob, "GET", `/trips/${t2.id}/stops/${s2.id}/briefing`)).body;
  expect(b2.sections.dish.researchedAt).toBe(b.sections.dish.researchedAt);
  // not a member: 404
  expect((await call(request, bob, "GET", `/trips/${tid}/stops/${stop.id}/briefing`)).status).toBe(404);
  await p.context().close();
});
