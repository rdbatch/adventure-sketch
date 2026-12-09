import { expect, test } from "@playwright/test";
import { loginAs, RUN, shot } from "./helpers";

const OLD = /tri\s*-?plan|trippy/i;

test("the site says Adventure Sketch: title, header, manifest, favicon, no old name", async ({ browser, request }) => {
  const page = await loginAs(browser, `brand-${RUN}`);
  for (const [label, size] of [["desktop", { width: 1100, height: 900 }], ["375", { width: 375, height: 800 }]] as const) {
    await page.setViewportSize(size);
    for (const [name, path] of [["trips", "/"], ["new", "/trips/new"], ["profile", "/profile"], ["missing", "/nope"]] as const) {
      await page.goto(path);
      await expect(page).toHaveTitle("Adventure Sketch");
      await expect(page.locator("a.brand")).toHaveText("Adventure Sketch");
      expect(await page.locator("body").innerText()).not.toMatch(OLD);
      await shot(page, `brand-${label}-${name}`);
    }
  }
  await expect(page.locator('link[rel="icon"]')).toHaveAttribute("href", "/favicon.svg");
  const m = await request.get("/manifest.webmanifest");
  expect((await m.json()).name).toBe("Adventure Sketch");
  expect((await request.get("/favicon.svg")).status()).toBe(200);
  expect(await (await request.get("/")).text()).not.toMatch(OLD); // served index.html
  await page.close();
});
