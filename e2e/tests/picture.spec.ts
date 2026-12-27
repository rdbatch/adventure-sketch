import { expect, test } from "@playwright/test";
import { RUN, call, loginAs, shot } from "./helpers";

// A wide image: the app crops the middle square and stores a JPEG.
const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200"><rect width="400" height="200" fill="#f59e0b"/><circle cx="200" cy="100" r="80" fill="#1d4ed8"/><circle cx="170" cy="80" r="12" fill="#fff"/><circle cx="230" cy="80" r="12" fill="#fff"/></svg>`;

test("a user uploads a profile picture, sees it on a trip, and removes it", async ({ browser, request }) => {
  const user = `pic${RUN}`;
  const page = await loginAs(browser, user);
  // The deployed page carries a Content Security Policy for images; hold the app to the same one here.
  await page.route("**/*", async (route) => {
    if (route.request().resourceType() !== "document") return route.continue();
    const res = await route.fetch();
    await route.fulfill({ response: res, headers: { ...res.headers(), "content-security-policy": "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; connect-src 'self' ws:" } });
  });
  const violations: string[] = [];
  page.on("console", (m) => { if (m.text().includes("Content Security Policy")) violations.push(m.text()); });
  await call(request, user, "POST", "/trips", { name: "Picture trip" });
  await page.goto("/profile");
  const head = page.locator(".profile-head");
  await expect(head.locator(".avatar img")).toHaveCount(0);

  await page.getByLabel("Profile picture file").setInputFiles({ name: "me.svg", mimeType: "image/svg+xml", buffer: Buffer.from(SVG) });
  await expect(page.getByText("Picture saved.")).toBeVisible();
  await expect(head.locator(".avatar img")).toBeVisible();
  const me = await call<{ pictureUrl: string; pictureCustom: boolean }>(request, user, "GET", "/me");
  expect(me.body.pictureCustom).toBe(true);
  expect(me.body.pictureUrl).toMatch(/^data:image\/jpeg;base64,/);
  await shot(page, "profile-picture");

  await page.goto("/");
  await page.getByText("Picture trip").first().click();
  await expect(page.locator(".hero .avatar img")).toBeVisible();
  await shot(page, "trip-picture");

  await page.goto("/profile");
  await page.getByRole("button", { name: "Remove picture" }).click();
  await expect(page.getByText("Picture removed.")).toBeVisible();
  await expect(head.locator(".avatar img")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Upload picture" })).toBeVisible();
  expect(violations).toEqual([]);
  await page.context().close();
});
