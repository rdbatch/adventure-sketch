import { expect, type APIRequestContext, type Browser, type Page } from "@playwright/test";

const API = `http://localhost:${process.env.E2E_API_PORT || 3101}`;
export const RUN = Date.now().toString(36); // unique ids per run so a reused server never collides

export const iso = (offsetDays = 0) => new Date(Date.now() + offsetDays * 864e5).toISOString().slice(0, 10);

/** Direct API call as a dev user. Used to seed data and to check what the UI did. */
export async function call<T = any>(request: APIRequestContext, user: string, method: string, path: string, data?: unknown): Promise<{ status: number; body: T }> {
  const r = await request.fetch(`${API}${path}`, {
    method,
    headers: { Authorization: `Bearer dev:${user}`, "content-type": "application/json" },
    data: data === undefined ? undefined : JSON.stringify(data),
  });
  const text = await r.text();
  return { status: r.status(), body: (text ? JSON.parse(text) : undefined) as T };
}

/** A fresh browser context signed in through the real dev sign-in form. */
export async function loginAs(browser: Browser, user: string): Promise<Page> {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 900 } });
  const page = await ctx.newPage();
  await page.goto("/login");
  await page.getByLabel("User id").fill(user);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Your trips" })).toBeVisible();
  return page;
}

export const shot = (page: Page, name: string) => page.screenshot({ path: `screenshots/${name}.png`, scale: "css" });
