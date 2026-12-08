import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { S } from "../api/client";
import { DestinationCards } from "../trip/Money";

const ready: S["PaymentInfo"] = { status: "ready", cashUsage: "Carry cash.", tips: "Tap to pay.", researchedAt: "2026-03-01T00:00:00Z", sources: [{ url: "https://example.com/pay", title: "Guide" }] };
const SRC = "Rates By Exchange Rate API (https://www.exchangerate-api.com)";
const list = (payments?: S["PaymentInfo"]): S["DestinationList"] => ({ needsHomeCountry: false,
  items: [{ country: "JP", countryName: "Japan", currency: "JPY", fx: { base: "JPY", quote: "USD", rate: 0.0066, asOf: "2026-03-01T00:00:00Z", source: SRC }, payments } as S["DestinationInfo"]],
});
const toggle = () => screen.getByRole("button", { name: /Payment tips: Japan/ });

describe("payment panel", () => {
  it("is collapsed by default, and the FX lines stay visible", () => {
    render(<DestinationCards list={list(ready)} />);
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByText(/AI-driven research performed on/)).not.toBeVisible();
    expect(screen.getByText(/Currency: JPY/)).toBeVisible();
    expect(screen.getByText(/1 JPY = 0.0066 USD/)).toBeVisible();
  });
  it("opens and closes with the keyboard and keeps note, sources and date inside", async () => {
    const u = userEvent.setup();
    render(<DestinationCards list={list(ready)} />);
    toggle().focus();
    await u.keyboard("{Enter}");
    expect(toggle()).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText(/AI-driven research performed on/)).toBeVisible();
    expect(screen.getByText(/performed on .*2026/)).toBeVisible();
    expect(screen.getByRole("link", { name: "Guide" })).toBeVisible();
    await u.keyboard(" ");
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByText(/AI-driven research performed on/)).not.toBeVisible();
  });
  it("is disabled with a status spinner while pending", async () => {
    const u = userEvent.setup();
    render(<DestinationCards list={list({ status: "pending" })} />);
    expect(toggle()).toBeDisabled();
    expect(screen.getByRole("status")).toHaveTextContent("Researching");
    await u.click(toggle());
    expect(toggle()).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("button", { name: "Refresh research" })).toBeNull();
  });
  it("shows a short failure, no spinner, and no refresh button", () => {
    render(<DestinationCards list={list({ status: "failed" })} />);
    expect(screen.getByText("Research failed for now")).toBeVisible();
    expect(screen.queryByRole("status")).toBeNull();
    expect(toggle()).toBeDisabled();
    expect(screen.queryByRole("button", { name: "Refresh research" })).toBeNull();
  });
  it("is enabled when ready, with no refresh button", () => {
    render(<DestinationCards list={list(ready)} />);
    expect(toggle()).toBeEnabled();
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByRole("button", { name: "Refresh research" })).toBeNull();
  });
});

describe("rates tooltip", () => {
  const tip = () => screen.getByRole("button", { name: "Exchange rate source" });
  it("is closed, described by the tooltip, and has no separate source line", () => {
    render(<DestinationCards list={list(ready)} />);
    const t = screen.getByRole("tooltip", { hidden: true });
    expect(t).not.toBeVisible();
    expect(tip()).toHaveAttribute("aria-describedby", t.id);
  });
  it("opens on hover, stays open over the link, closes on leave", async () => {
    const u = userEvent.setup();
    render(<DestinationCards list={list(ready)} />);
    await u.hover(tip());
    const t = screen.getByRole("tooltip");
    expect(t).toHaveTextContent(SRC);
    const a = screen.getByRole("link", { name: "https://www.exchangerate-api.com" });
    expect(a).toHaveAttribute("href", "https://www.exchangerate-api.com");
    expect(a).toHaveAttribute("target", "_blank");
    expect(a).toHaveAttribute("rel", expect.stringContaining("noopener"));
    await u.hover(a);
    expect(t).toBeVisible();
    await u.unhover(a);
    expect(t).not.toBeVisible();
  });
  it("opens on keyboard focus, closes on Escape and on blur", async () => {
    const u = userEvent.setup();
    render(<DestinationCards list={list(ready)} />);
    await u.tab();
    expect(tip()).toHaveFocus();
    expect(screen.getByRole("tooltip")).toBeVisible();
    await u.keyboard("{Escape}");
    expect(screen.getByRole("tooltip", { hidden: true })).not.toBeVisible();
    await u.keyboard("{Enter}"); // tap/click toggles it again
    expect(screen.getByRole("tooltip")).toBeVisible();
    await u.tab(); // to the link inside, still open
    expect(screen.getByRole("tooltip")).toBeVisible();
    await u.tab(); // out of the tip
    expect(screen.getByRole("tooltip", { hidden: true })).not.toBeVisible();
  });
});
