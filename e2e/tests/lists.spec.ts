import { expect, test } from "@playwright/test";
import { call, loginAs, RUN, shot } from "./helpers";

// Nested list items stay under their parent whatever their category, and the Booked status.

const user = `lst-${RUN}`;

test("nested items sit under their parent three levels deep, Booked shows in the plan and on the share page", async ({ browser, request }) => {
  const page = await loginAs(browser, user);
  const trip = (await call(request, user, "POST", "/trips", { name: "Nesting", startDate: "2027-05-01", endDate: "2027-05-05" })).body.id;
  const stop = (await call(request, user, "POST", `/trips/${trip}/stops`, { name: "Kyoto", arrivalDate: "2027-05-01", departureDate: "2027-05-05" })).body.id;
  const item = (body: object) => call(request, user, "POST", `/trips/${trip}/stops/${stop}/items`, body).then((r) => r.body.id as string);
  const a = await item({ title: "Ramen street", category: "food_drink" });
  const b = await item({ title: "Ichiran", category: "other", parentId: a }); // child with another category than its parent
  await item({ title: "Table for two", category: "activity", parentId: b });
  await item({ title: "Plain place", category: "place" });

  await page.goto(`/trips/${trip}/lists`);
  const ramen = page.locator("li").filter({ has: page.getByText("Ramen street", { exact: true }) }).first();
  const ichiran = ramen.locator("li").filter({ has: page.getByText("Ichiran", { exact: true }) }).first();
  await expect(ichiran.getByText("Table for two", { exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "Other" })).toHaveCount(0); // nothing was hoisted into another group

  // nest one more level through the UI, then set Booked on the deepest item
  await ichiran.getByRole("button", { name: "Add nested" }).first().click();
  await page.getByLabel("Name").fill("Counter seat");
  await page.getByRole("button", { name: "Add nested item" }).click();
  await expect(ichiran.getByText("Counter seat")).toBeVisible();
  const seat = ichiran.locator("li").filter({ has: page.getByText("Counter seat") }).last();
  await seat.getByRole("button", { name: "Edit" }).click();
  await page.getByLabel("Status").selectOption("booked");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(seat.locator(".badge.booked")).toHaveText("Booked");
  await shot(page, "30-lists-nested-booked");
  await page.setViewportSize({ width: 375, height: 800 });
  await shot(page, "31-lists-nested-booked-375");
  await page.setViewportSize({ width: 1100, height: 900 });

  const link = await call(request, user, "POST", `/trips/${trip}/share-links`, { sections: ["summary", "lists"] });
  expect(link.status).toBe(201);
  const anon = await (await browser.newContext({ viewport: { width: 1100, height: 900 } })).newPage();
  await anon.goto(`/s/${link.body.token}`);
  const pane = anon.getByRole("button", { name: "Lists" });
  if ((await pane.getAttribute("aria-expanded")) === "false") await pane.click();
  const sRamen = anon.locator("li").filter({ has: anon.getByText("Ramen street", { exact: true }) }).first();
  const sIchiran = sRamen.locator("li").filter({ has: anon.getByText("Ichiran", { exact: true }) }).first();
  await expect(sIchiran.getByText("Table for two", { exact: true })).toBeVisible();
  await expect(sIchiran.locator(".badge.booked")).toHaveText("Booked");
  await shot(anon, "32-share-nested-booked");
  await anon.setViewportSize({ width: 375, height: 800 });
  await shot(anon, "33-share-nested-booked-375");

  // dark mode
  await anon.emulateMedia({ colorScheme: "dark" });
  await shot(anon, "34-share-nested-booked-dark");
});
