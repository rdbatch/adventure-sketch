import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";
import type { S } from "../api/client";
import { minutesFromHome, offsetPhrase, stayOffsetText } from "../lib/tz";
import { addTrip } from "../mocks/handlers";
import { BriefingPage, pollDelayMs, WeatherBody } from "../trip/Briefing";
import { server } from "./setup";

describe("time difference", () => {
  const SYD = "Australia/Sydney";
  const SEA = "America/Los_Angeles";
  it("words", () => {
    expect(offsetPhrase(540, "Seattle")).toBe("9 hours ahead of Seattle");
    expect(offsetPhrase(-180, "Seattle")).toBe("3 hours behind Seattle");
    expect(offsetPhrase(60, "Seattle")).toBe("1 hour ahead of Seattle");
    expect(offsetPhrase(0, "Seattle")).toBe("same time as Seattle");
    expect(offsetPhrase(330, "Seattle")).toBe("5 hours 30 minutes ahead of Seattle");
    expect(offsetPhrase(-345, "Seattle")).toBe("5 hours 45 minutes behind Seattle");
    expect(offsetPhrase(30, "Seattle")).toBe("30 minutes ahead of Seattle");
  });
  it("follows DST in both zones: Sydney vs Seattle across March and April 2027", () => {
    // Sydney AEDT +11 / Seattle PST -8; US switches 13 March, Sydney 4 April.
    expect(minutesFromHome(SYD, SEA, "2027-03-01")).toBe(19 * 60);
    expect(minutesFromHome(SYD, SEA, "2027-03-12")).toBe(19 * 60);
    expect(minutesFromHome(SYD, SEA, "2027-03-14")).toBe(18 * 60);
    expect(minutesFromHome(SYD, SEA, "2027-04-03")).toBe(18 * 60);
    expect(minutesFromHome(SYD, SEA, "2027-04-05")).toBe(17 * 60);
  });
  it("handles half-hour and 45-minute zones and the same zone", () => {
    expect(minutesFromHome("Asia/Kolkata", "UTC", "2027-06-01")).toBe(330);
    expect(minutesFromHome("Asia/Kathmandu", "UTC", "2027-06-01")).toBe(345);
    expect(minutesFromHome("Europe/London", "Europe/London", "2027-06-01")).toBe(0);
    expect(minutesFromHome("Not/AZone", "UTC", "2027-06-01")).toBeUndefined();
    expect(minutesFromHome(SYD, undefined, "2027-06-01")).toBeUndefined();
  });
  it("adds the departure value only when a DST change inside the stay moves it", () => {
    expect(stayOffsetText(SYD, SEA, "Seattle", "2027-03-01", "2027-03-05")).toBe("19 hours ahead of Seattle");
    expect(stayOffsetText(SYD, SEA, "Seattle", "2027-03-10", "2027-03-16")).toBe("19 hours ahead of Seattle on arrival, 18 hours ahead of Seattle on departure");
    expect(stayOffsetText("Asia/Kolkata", "UTC", "London", "2027-06-01")).toBe("5 hours 30 minutes ahead of London");
    expect(stayOffsetText(SYD, SEA, undefined, "2027-03-01")).toBeUndefined();
  });
});

describe("polling", () => {
  it("backs off to a cap of 30 s", () => {
    expect([0, 1, 2, 3, 4, 5, 6, 30].map(pollDelayMs)).toEqual([5000, 5000, 5000, 8000, 12000, 20000, 30000, 30000]);
  });
});

describe("weather", () => {
  const months = Array.from({ length: 12 }, (_, i) => ({ month: i + 1, avgHighC: 10 + i, avgLowC: i, rainyDays: 5 }));
  it("shows the trip months first and all 12 in a table", () => {
    render(<WeatherBody d={{ months, tripMonths: [7, 8] }} />);
    expect(screen.getByText("During your trip")).toBeInTheDocument();
    expect(screen.getAllByRole("row")).toHaveLength(13);
    expect(screen.getByText("July")).toBeInTheDocument();
    expect(screen.getByText("High 16°C (61°F)")).toBeInTheDocument();
  });
  it("asks for dates when the stop has none", () => {
    render(<WeatherBody d={{ months, tripMonths: [] }} />);
    expect(screen.getByText(/Add dates/)).toBeInTheDocument();
  });
});

const ok = (over: Partial<S["BriefingSections"]> = {}): S["CityBriefing"] => {
  const done = { status: "complete", origin: "research", researchedAt: "2026-03-01T00:00:00Z", sources: [{ url: "https://example.com/a", title: "Guide" }, { url: "javascript:alert(1)", title: "bad" }, { url: "http://example.com/plain", title: "plain http" }] } as const;
  const sections = {
    money: { ...done, data: { cashUsage: "<b>Carry</b> cash [x](https://evil.example)", tips: "No tipping." } },
    transit: { status: "pending", origin: "research" },
    airport: { status: "failed", origin: "research", failureReason: "no_sources" },
    crime: { ...done, checkOfficialSources: true, data: { summary: "Safe." } },
    plugs: { status: "complete", origin: "static", researchedAt: "2026-03-01T00:00:00Z", data: { plugTypes: ["A", "B"], voltage: 100, frequencyHz: 50 } },
    weather: { status: "pending", origin: "research" },
    customs: { status: "pending", origin: "research" },
    laws: { status: "pending", origin: "research" },
    holidays: { status: "complete", origin: "dataset", researchedAt: "2026-03-01T00:00:00Z", data: { years: [2027], items: [] } },
    dish: { status: "pending", origin: "research" },
    ...over,
  } as S["BriefingSections"];
  return { stopId: "stop_a", needsCity: false, needsHomeCity: true, header: { country: "JP", countryName: "Japan", cityName: "Tokyo", currency: "JPY", flagEmoji: "🇯🇵" }, sections };
};

describe("briefing page", () => {
  const view = async (b: S["CityBriefing"]) => {
    const t = addTrip({ name: "Japan" });
    t.stops.push({ id: "stop_a", version: 1, name: "Tokyo", country: "JP" });
    server.use(http.get("*/trips/:t/stops/:s/briefing", () => HttpResponse.json(b)));
    render(
      <MemoryRouter initialEntries={[`/trips/${t.meta.id}/stops/stop_a/briefing`]}>
        <Routes><Route path="/trips/:tripId/stops/:stopId/briefing" element={<BriefingPage />} /></Routes>
      </MemoryRouter>,
    );
    await screen.findByText("Tokyo, Japan");
  };
  const sec = (id: string) => document.querySelector(`[data-section="${id}"]`) as HTMLElement;

  it("shows each section's own state and the dated AI label", async () => {
    await view(ok());
    expect(within(sec("transit")).getByRole("status")).toHaveTextContent("Researching, this takes a few minutes");
    expect(within(sec("airport")).getByText("Research failed for now")).toBeInTheDocument();
    expect(within(sec("money")).getByText(/AI-driven research performed on .*2026/)).toBeInTheDocument();
    expect(within(sec("holidays")).queryByText(/AI-driven/)).toBeNull();
    expect(within(sec("holidays")).getByText("No public holidays during your stay.")).toBeInTheDocument();
    expect(within(sec("crime")).getByText(/Check official sources/)).toBeInTheDocument();
    expect(within(sec("laws")).getByText(/Check official sources/)).toBeInTheDocument();
    expect(screen.queryByText(/Refresh research/)).toBeNull();
  });

  it("renders model text as plain text and links only https sources safely", async () => {
    await view(ok());
    const money = sec("money");
    expect(within(money).getByText(/<b>Carry<\/b> cash \[x\]\(https:\/\/evil.example\)/)).toBeInTheDocument();
    expect(money.querySelector("b")).toBeNull();
    const links = within(money).getAllByRole("link");
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["https://example.com/a"]);
    expect(links[0]).toHaveAttribute("target", "_blank");
    expect(links[0]).toHaveAttribute("rel", expect.stringContaining("noopener"));
    expect(links[0]).toHaveAttribute("rel", expect.stringContaining("noreferrer"));
  });

  it("collapses a section with the keyboard", async () => {
    const u = userEvent.setup();
    await view(ok());
    const btn = within(sec("money")).getByRole("button", { name: /Money and Payments/ });
    expect(btn).toHaveAttribute("aria-expanded", "true");
    btn.focus();
    await u.keyboard("{Enter}");
    expect(btn).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByText(/No tipping/)).not.toBeVisible();
    await u.keyboard(" ");
    expect(screen.getByText(/No tipping/)).toBeVisible();
  });

  it("keeps stale data visible", async () => {
    await view(ok({ money: { status: "pending", origin: "research", stale: true, researchedAt: "2025-01-01T00:00:00Z", data: { tips: "Old tip text" } } }));
    expect(within(sec("money")).getByText("Old tip text")).toBeInTheDocument();
    expect(within(sec("money")).getByText(/more than a year old/)).toBeInTheDocument();
  });
});
