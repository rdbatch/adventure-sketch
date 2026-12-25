import { expect, test } from "@playwright/test";

test("the privacy policy is public, linked from sign-in", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 900 } });
  const page = await ctx.newPage();
  await page.goto("/login");
  await page.getByRole("link", { name: "Privacy policy" }).click();
  await expect(page).toHaveURL(/\/privacy$/);
  await expect(page.getByRole("heading", { name: "Adventure Sketch Privacy Policy" })).toBeVisible();
  await expect(page.getByText("Effective date: December 24, 2026")).toBeVisible();
  await expect(page.getByRole("link", { name: "ryan@rdbatch.dev" })).toHaveAttribute("href", "mailto:ryan@rdbatch.dev");
  await ctx.close();
});
