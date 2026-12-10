import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";
import type { S } from "../api/client";
import { layoutTrip } from "../lib/shareLayout";
import { addTrip } from "../mocks/handlers";

const stop = (id: string, name: string, a: string, d: string): S["SharedStop"] => ({ id, name, arrivalDate: a, departureDate: d });
const stops = [stop("s2", "Kyoto", "2026-04-05", "2026-04-08"), stop("s1", "Tokyo", "2026-04-01", "2026-04-05"), stop("s3", "Osaka", "2026-04-08", "2026-04-10")];
const leg = (id: string, o: Partial<S["SharedLeg"]>): S["SharedLeg"] => ({ id, ...o });

describe("layoutTrip", () => {
  it("puts legs before the first city, between cities by departure time, and after the last", () => {
    const legs = [
      leg("out", { fromStopId: "s3", to: { name: "Home" }, departAt: "2026-04-10T18:00" }),
      leg("b2", { fromStopId: "s1", toStopId: "s2", departAt: "2026-04-05T12:00" }),
      leg("b1", { fromStopId: "s1", toStopId: "s2", departAt: "2026-04-05T08:00" }),
      leg("in", { from: { name: "Home" }, toStopId: "s1", departAt: "2026-03-31T20:00" }),
      leg("k-o", { fromStopId: "s2", toStopId: "s3", departAt: "2026-04-08T09:00" }),
    ];
    const { before, after } = layoutTrip(stops, legs);
    expect(before.map((b) => [b.stop!.name, b.legs.map((l) => l.id)])).toEqual([
      ["Tokyo", ["in"]],
      ["Kyoto", ["b1", "b2"]],
      ["Osaka", ["k-o"]],
    ]);
    expect(after.map((l) => l.id)).toEqual(["out"]);
  });

  it("places a leg with no matching city by its date", () => {
    const { before, after } = layoutTrip(stops, [leg("x", { departAt: "2026-04-06T10:00" }), leg("late", { departAt: "2026-05-01T10:00" })]);
    expect(before[2].legs.map((l) => l.id)).toEqual(["x"]); // after Kyoto started, before Osaka
    expect(after.map((l) => l.id)).toEqual(["late"]);
  });
});

describe("share page", () => {
  const open = () =>
    render(
      <MemoryRouter initialEntries={["/s/tok"]}>
        <App />
      </MemoryRouter>,
    );
  const trip = (sections: S["Section"][]) => {
    const t = addTrip({ name: "Japan", startDate: "2026-04-01", endDate: "2026-04-10" });
    t.stops.push({ id: "s1", version: 1, name: "Tokyo", arrivalDate: "2026-04-01", departureDate: "2026-04-05" }, { id: "s2", version: 1, name: "Kyoto", arrivalDate: "2026-04-05", departureDate: "2026-04-10" });
    t.lodgings.push({ id: "l1", version: 1, name: "Tokyo Inn", stopId: "s1", checkInDate: "2026-04-01", checkOutDate: "2026-04-05" });
    t.legs.push(
      { id: "g1", version: 1, mode: "flight", from: { name: "Home" }, to: { name: "tokyo", cityId: "JP-1850147" }, departAt: "2026-03-31T20:00", confirmation: "SECRET1" },
      { id: "g2", version: 1, mode: "train", from: { name: "Tokyo" }, to: { name: "Kyoto" }, departAt: "2026-04-05T09:00", carrier: "JR", number: "N700" },
      { id: "g3", version: 1, mode: "flight", from: { name: "Kyoto" }, to: { name: "Home" }, departAt: "2026-04-10T15:00" },
    );
    t.links.push({ id: "link_1", token: "tok", hint: "tok", sections, createdAt: "2026-01-01T00:00:00Z" });
    return t;
  };

  it("lists legs in order around the cities, with panes collapsed and keyboard operable", async () => {
    trip(["summary", "lodging", "legs", "briefing_plugs"]);
    open();
    await screen.findByRole("heading", { name: "Tokyo" });
    const order = screen.getAllByRole("heading").map((h) => h.textContent ?? "");
    const at = (re: RegExp) => order.findIndex((x) => re.test(x));
    expect([at(/Flight: Home to tokyo/i), at(/^Tokyo$/), at(/Train: Tokyo to Kyoto/), at(/^Kyoto$/), at(/Flight: Kyoto to Home/)].every((n, i, a) => n >= 0 && (i === 0 || n > a[i - 1]))).toBe(true);
    expect(screen.queryByText(/SECRET1/)).not.toBeInTheDocument();
    const pane = screen.getAllByRole("button", { name: "Lodging" })[0];
    expect(pane).toHaveAttribute("aria-expanded", "true"); // first pane of the first city
    const plugs = screen.getAllByRole("button", { name: "Plugs and voltage" })[1];
    expect(plugs).toHaveAttribute("aria-expanded", "false");
    plugs.focus();
    await userEvent.keyboard("{Enter}");
    expect(plugs).toHaveAttribute("aria-expanded", "true");
    expect(within(plugs.closest("section")!).getByText(/230 V/)).toBeVisible();
  });

  it("a city's day by day does not pick up days from other cities' legs", async () => {
    const t = trip(["summary", "legs", "days"]);
    // give Tokyo one planned day
    t.days.push({ version: 1, date: "2026-04-02", stopId: "s1", title: "Walk" });
    open();
    await screen.findByRole("heading", { name: "Tokyo" });
    const lists = document.querySelectorAll("ol.days");
    expect(lists).toHaveLength(1); // only Tokyo has a planned day
    const tokyo = lists[0] as HTMLElement;
    // Tokyo shows its own day only: no Mar 31 (the flight in) and no Apr 10 (the flight out of Kyoto)
    expect(within(tokyo).getAllByRole("listitem")).toHaveLength(1);
    expect(tokyo).not.toHaveTextContent(/Mar 31|Apr 10|Travel day/);
  });

  it("shows no legs or panes for sections the link does not list, and ignores an old money section", async () => {
    trip(["summary", "destinations" as never]);
    open();
    await screen.findByRole("heading", { name: "Tokyo" });
    expect(screen.queryByText(/Flight:/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Lodging" })).not.toBeInTheDocument();
    expect(screen.queryByText(/Money/)).not.toBeInTheDocument();
  });
});
