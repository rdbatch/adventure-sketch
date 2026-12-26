import { expect, test } from "@playwright/test";
import { call, loginAs, RUN, shot } from "./helpers";

const eve = `eve-${RUN}`;

// The local API reads any body with a PNG, JPEG or WebP signature and returns fixed lodging values (a stub extractor).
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
