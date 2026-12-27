import { expect, test } from "@playwright/test";
import { call, loginAs, RUN, shot } from "./helpers";

const eve = `eve-${RUN}`;

// The local API reads any body with a PNG or JPEG signature and returns fixed lodging values (a stub extractor).
const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0]);

test("New lodging: fill from a screenshot, keep typed values, save", async ({ browser, request }) => {
  const p = await loginAs(browser, eve);
  const trip = (await call(request, eve, "POST", "/trips", { name: "Screenshot fill" })).body as any;
  await p.goto(`/trips/${trip.id}/lodging`);
  await p.getByRole("button", { name: "Add lodging" }).click();

  await p.getByLabel("Confirmation number").fill("MINE-1");
  // hold the answer back so the locked form can be seen
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await p.route("**/extractions/**", async (route) => {
    await held;
    await route.continue();
  });
  await p.getByLabel("Fill from screenshot").setInputFiles({ name: "booking.png", mimeType: "image/png", buffer: PNG_SIGNATURE });
  await expect(p.getByText("Reading image…").last()).toBeVisible();
  await expect(p.getByLabel("Name")).toBeDisabled();
  await expect(p.getByRole("button", { name: "Add lodging" }).last()).toBeDisabled();
  await shot(p, "13-lodging-image-reading");
  release();
  await expect(p.getByLabel("Name")).toBeEnabled();
  await p.unroute("**/extractions/**");
  await expect(p.getByText(/^Filled \d+ fields\.$/)).toBeVisible();
  await expect(p.getByLabel("Name")).toHaveValue("Hotel Sakura");
  await expect(p.getByLabel("Address")).toHaveValue("1-2-3 Shinjuku, Tokyo");
  await expect(p.getByLabel("Check in time", { exact: true })).toHaveValue("15");
  await expect(p.getByLabel("Check in time, minutes")).toHaveValue("00");
  await expect(p.getByLabel("Confirmation number")).toHaveValue("MINE-1");
  await shot(p, "13-lodging-image-fill");

  await p.getByRole("button", { name: "Add lodging" }).last().click();
  await expect(p.getByText("Hotel Sakura").first()).toBeVisible();
  const saved = (await call(request, eve, "GET", `/trips/${trip.id}`)).body.lodgings;
  expect(saved).toMatchObject([{ name: "Hotel Sakura", checkInDate: "2026-04-02", checkOutDate: "2026-04-06", confirmation: "MINE-1" }]);
  // the edit form has the button too and fills only what is empty
  await p.getByRole("button", { name: "Edit" }).first().click();
  await p.getByLabel("Address").fill("");
  await p.getByLabel("Name").fill("Mine");
  await p.getByLabel("Fill from screenshot").setInputFiles({ name: "booking.png", mimeType: "image/png", buffer: PNG_SIGNATURE });
  await expect(p.getByLabel("Address")).toHaveValue("1-2-3 Shinjuku, Tokyo");
  await expect(p.getByLabel("Name")).toHaveValue("Mine");
  await p.close();
});

test("New lodging: a file that is not an image shows an error and fills nothing", async ({ browser, request }) => {
  const p = await loginAs(browser, `${eve}-b`);
  const trip = (await call(request, `${eve}-b`, "POST", "/trips", { name: "Bad file" })).body as any;
  await p.goto(`/trips/${trip.id}/lodging`);
  await p.getByRole("button", { name: "Add lodging" }).click();
  await p.getByLabel("Fill from screenshot").setInputFiles({ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("hello") });
  await expect(p.getByRole("alert")).toContainText("Use a PNG, JPEG or WebP image.");
  await expect(p.getByLabel("Name")).toHaveValue("");
  await p.close();
});

test("New lodging: a large image is shrunk in the page under the deployed image policy", async ({ browser, request }) => {
  const user = `${eve}-c`;
  const p = await loginAs(browser, user);
  const trip = (await call(request, user, "POST", "/trips", { name: "Large image" })).body as any;
  // the deployed page only allows 'self', data: and https: images
  await p.route("**/*", async (route) => {
    if (route.request().resourceType() !== "document") return route.continue();
    const res = await route.fetch();
    await route.fulfill({ response: res, headers: { ...res.headers(), "content-security-policy": "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; connect-src 'self' ws:" } });
  });
  const violations: string[] = [];
  p.on("console", (m) => { if (m.text().includes("Content Security Policy")) violations.push(m.text()); });
  await p.goto(`/trips/${trip.id}/lodging`);
  // random pixels do not compress: the PNG is over 1 MB, so the page has to shrink it
  const b64 = await p.evaluate(() => {
    const c = document.createElement("canvas");
    c.width = c.height = 800;
    const ctx = c.getContext("2d")!;
    const d = ctx.createImageData(800, 800);
    for (let i = 0; i < d.data.length; i++) d.data[i] = i % 4 === 3 ? 255 : Math.floor(Math.random() * 256);
    ctx.putImageData(d, 0, 0);
    return c.toDataURL("image/png").split(",")[1];
  });
  const buffer = Buffer.from(b64, "base64");
  expect(buffer.length).toBeGreaterThan(1_000_000);
  await p.getByRole("button", { name: "Add lodging" }).click();
  await p.getByLabel("Fill from screenshot").setInputFiles({ name: "big.png", mimeType: "image/png", buffer });
  await expect(p.getByText(/^Filled \d+ fields\.$/)).toBeVisible();
  await expect(p.getByLabel("Name")).toHaveValue("Hotel Sakura");
  expect(violations).toEqual([]);
  await p.close();
});
