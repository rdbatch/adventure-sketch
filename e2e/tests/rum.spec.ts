import { expect, test } from "@playwright/test";

// RUM is not configured in the dev server: the app must load, show no errors and call no AWS endpoint.
test("app loads with RUM unconfigured and sends nothing to RUM", async ({ page }) => {
  const aws: string[] = [];
  const errors: string[] = [];
  page.on("request", (r) => /amazonaws\.com/.test(r.url()) && aws.push(r.url()));
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto("/login");
  await expect(page.getByLabel("User id")).toBeVisible();
  await page.waitForTimeout(1500); // idle callback would have started RUM by now
  expect(aws).toEqual([]);
  expect(errors).toEqual([]);
});
