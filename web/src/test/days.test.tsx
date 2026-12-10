import { render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import type { S } from "../api/client";
import { DayList, stopsOnDay, TodayCard } from "../trip/days";

const stop = (id: string, name: string, arrivalDate?: string, departureDate?: string): S["SharedStop"] => ({ id, name, arrivalDate, departureDate });
const show = (ui: React.ReactElement) => render(<MemoryRouter>{ui}</MemoryRouter>);

describe("stopsOnDay", () => {
  const stops = [stop("a", "Brisbane", "2026-03-01", "2026-03-05"), stop("b", "Sydney", "2026-03-05", "2026-03-09")];
  it("returns both cities on the boundary day with roles", () => {
    expect(stopsOnDay(stops, "2026-03-05").map((d) => [d.stop.name, d.role])).toEqual([["Brisbane", "leaving"], ["Sydney", "arriving"]]);
    expect(stopsOnDay(stops, "2026-03-04").map((d) => d.stop.name)).toEqual(["Brisbane"]);
    expect(stopsOnDay(stops, "2026-03-10")).toEqual([]);
  });
  it("handles three cities on one day and a same-day stop", () => {
    const three = [...stops, stop("c", "Hobart", "2026-03-05", "2026-03-05")];
    expect(stopsOnDay(three, "2026-03-05").map((d) => [d.stop.name, d.role])).toEqual([["Brisbane", "leaving"], ["Hobart", "passing"], ["Sydney", "arriving"]]);
  });
  it("ignores undated cities and keeps overlapping ranges", () => {
    const mixed = [stop("a", "Brisbane", "2026-03-01", "2026-03-06"), stop("b", "Sydney", "2026-03-04", "2026-03-09"), stop("u", "Perth")];
    expect(stopsOnDay(mixed, "2026-03-05").map((d) => d.stop.name)).toEqual(["Brisbane", "Sydney"]);
  });
});

describe("DayList", () => {
  it("explains the empty state and links to the Summary tab", () => {
    show(<DayList days={[]} dates={[]} stops={[stop("u", "Perth")]} summaryHref="/trips/t1/summary" />);
    expect(screen.getByText(/start and end date to each city/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Summary tab/ })).toHaveAttribute("href", "/trips/t1/summary");
  });

  it("with trip dates but undated cities shows the days and a note", () => {
    show(<DayList days={[]} dates={["2026-03-01", "2026-03-02"]} stops={[stop("u", "Perth")]} summaryHref="/trips/t1/summary" />);
    expect(screen.getAllByRole("heading", { level: 4 })).toHaveLength(2);
    expect(screen.getByRole("note")).toHaveTextContent(/No city has dates yet/);
    expect(screen.getByRole("link", { name: /Summary tab/ })).toBeInTheDocument();
  });

  it("labels a day that has a leg but no city as a travel day", () => {
    const leg = { id: "l1", mode: "flight", from: { name: "Home" }, to: { name: "Brisbane" }, departAt: "2026-02-28T20:00", arriveAt: "2026-03-01T06:00" } as S["SharedLeg"];
    show(<DayList days={[]} dates={["2026-02-28", "2026-03-01", "2026-03-02"]} stops={[stop("a", "Brisbane", "2026-03-01", "2026-03-05")]} legs={[leg]} />);
    const day = screen.getAllByRole("listitem").find((li) => li.textContent?.includes("Feb"))!;
    expect(day).toHaveTextContent("Travel day");
    expect(day).toHaveTextContent("Leg: flight Home to Brisbane");
  });
  it("names undated cities that are mixed with dated ones", () => {
    show(<DayList days={[]} dates={["2026-03-01"]} stops={[stop("a", "Brisbane", "2026-03-01", "2026-03-02"), stop("u", "Perth")]} />);
    expect(screen.getByRole("note")).toHaveTextContent("No dates yet for Perth, so it is not on any day.");
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("shows both cities, roles, lodging and leg on a boundary day", () => {
    const lodgings = [
      { id: "l1", name: "Hotel Bris", checkInDate: "2026-03-01", checkOutDate: "2026-03-05" },
      { id: "l2", name: "Hotel Syd", checkInDate: "2026-03-05", checkOutDate: "2026-03-09" },
    ] as S["SharedLodging"][];
    const legs = [{ id: "g1", mode: "flight", fromName: "Brisbane", toName: "Sydney", departAt: "2026-03-05T09:00", arriveAt: "2026-03-05T11:00" }] as S["SharedLeg"][];
    show(
      <DayList
        days={[]}
        dates={["2026-03-04", "2026-03-05"]}
        stops={[stop("a", "Brisbane", "2026-03-01", "2026-03-05"), stop("b", "Sydney", "2026-03-05", "2026-03-09")]}
        lodgings={lodgings}
        legs={legs}
      />,
    );
    const items = screen.getAllByRole("listitem").filter((li) => li.classList.contains("day"));
    expect(items[0]).toHaveTextContent("Brisbane");
    expect(items[0]).not.toHaveTextContent("Sydney");
    const b = within(items[1]);
    expect(items[1].querySelector("h4")).toHaveTextContent("Brisbane → Sydney");
    expect(b.getByText("Brisbane: leaving")).toBeInTheDocument();
    expect(b.getByText("Sydney: arriving")).toBeInTheDocument();
    expect(b.getByText("Stay: Hotel Bris (check out)")).toBeInTheDocument();
    expect(b.getByText("Stay: Hotel Syd (check in)")).toBeInTheDocument();
    expect(b.getByText(/Leg: flight Brisbane to Sydney, departs/)).toBeInTheDocument();
  });
});

describe("TodayCard", () => {
  it("shows both cities when stops are given, one when the API stop is all there is", () => {
    const today = { date: "2026-03-05", state: "during", dayNumber: 5, stop: stop("b", "Sydney") } as S["TodayView"];
    const { unmount } = show(<TodayCard today={today} stops={[stop("a", "Brisbane", "2026-03-01", "2026-03-05"), stop("b", "Sydney", "2026-03-05", "2026-03-09")]} />);
    expect(screen.getByText("Brisbane → Sydney")).toBeInTheDocument();
    expect(screen.getByText("Brisbane: leaving")).toBeInTheDocument();
    unmount();
    show(<TodayCard today={today} />);
    expect(screen.getByText("Sydney")).toBeInTheDocument();
    expect(screen.queryByText(/→/)).toBeNull();
  });
});
