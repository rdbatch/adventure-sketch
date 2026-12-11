import { expect, test } from "@playwright/test";
import { call, iso, loginAs, RUN, shot } from "./helpers";

// Every city in the list shows its country flag image (no emoji fallback), including China.
test("cities list shows a flag image for Shenzhen, Taipei, Macau and Hong Kong", async ({ browser, request }) => {
  const ann = `flag${RUN}`;
  const p = await loginAs(browser, ann);
  const stops = [
    { name: "Shenzhen", cityId: "CN-1795565", arrivalDate: iso(10), departureDate: iso(12) },
    { name: "Taipei", cityId: "TW-1668341", arrivalDate: iso(12), departureDate: iso(14) },
    { name: "Macau", cityId: "MO-1821274", arrivalDate: iso(14), departureDate: iso(16) },
    { name: "Hong Kong", cityId: "HK-1819729", arrivalDate: iso(16), departureDate: iso(18) },
  ];
  const t = (await call(request, ann, "POST", "/trips", { name: "Greater China", private: true, stops })).body;
  await p.goto(`/trips/${t.id}/summary`);
  await expect(p.getByRole("heading", { name: "Shenzhen" })).toBeVisible();
  const imgs = p.locator(".route img.flag-sm");
  await expect(imgs).toHaveCount(4);
  await expect.poll(() => imgs.evaluateAll((l) => l.every((i) => (i as HTMLImageElement).naturalWidth > 0))).toBe(true);
  await p.waitForTimeout(800); // page fade-in
  await imgs.first().scrollIntoViewIfNeeded();
  await shot(p, "24-flags-cities");
  await p.setViewportSize({ width: 375, height: 800 });
  await imgs.first().scrollIntoViewIfNeeded();
  await p.waitForTimeout(300);
  await shot(p, "24-flags-cities-375");
});
