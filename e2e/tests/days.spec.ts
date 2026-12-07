import { expect, test } from "@playwright/test";
import { call, iso, loginAs, RUN, shot } from "./helpers";

const dan = `dan-${RUN}`;

test("Days screen: empty state without city dates, both cities on a travel day", async ({ browser, request }) => {
  const p = await loginAs(browser, dan);
  const trip = (await call(request, dan, "POST", "/trips", { name: "Days check" })).body as any;
  const stopA = (await call(request, dan, "POST", `/trips/${trip.id}/stops`, { name: "Brisbane" })).body as any;
  const stopB = (await call(request, dan, "POST", `/trips/${trip.id}/stops`, { name: "Sydney" })).body as any;

  // No dates anywhere: a clear explanation and a way to fix it.
  await p.goto(`/trips/${trip.id}/plan`);
  await expect(p.getByText("No days to show yet.")).toBeVisible();
  await expect(p.getByText(/start and end date to each city/)).toBeVisible();
  await shot(p, "08-days-empty");
  await p.getByRole("link", { name: /Summary tab/ }).click();
  await expect(p).toHaveURL(new RegExp(`/trips/${trip.id}/summary`));

  // Two cities share the travel day (iso(2)): the day lists both with roles.
  await call(request, dan, "PATCH", `/trips/${trip.id}/stops/${stopA.id}`, { version: stopA.version, arrivalDate: iso(-1), departureDate: iso(2) });
  await call(request, dan, "PATCH", `/trips/${trip.id}/stops/${stopB.id}`, { version: stopB.version, arrivalDate: iso(2), departureDate: iso(4) });
  await p.goto(`/trips/${trip.id}/plan`);
  const boundary = p.getByRole("listitem").filter({ hasText: "Brisbane → Sydney" });
  await expect(boundary).toHaveCount(1);
  await expect(boundary).toContainText("Brisbane: leaving");
  await expect(boundary).toContainText("Sydney: arriving");
  await shot(p, "09-days-two-cities");

  await p.close();
});
