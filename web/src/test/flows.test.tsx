import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { http, HttpResponse } from "msw";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";
import { addDays, localToday } from "../lib/dates";
import { addTrip, db } from "../mocks/handlers";
import { SafeLink } from "../ui";
import { server } from "./setup";

const open = (path: string) =>
  render(
    <MemoryRouter initialEntries={[path]}>
      <App />
    </MemoryRouter>,
  );

const seedTrip = () => {
  const t = addTrip({ name: "Australia", startDate: addDays(localToday(), -1), endDate: addDays(localToday(), 3) });
  t.stops.push({ id: "stop_a", version: 1, name: "Sydney", country: "AU", arrivalDate: addDays(localToday(), -1), departureDate: addDays(localToday(), 3) });
  return t;
};

describe("create trip", () => {
  it("needs only a name and shows that companions are added", async () => {
    db.companions.push({ id: "cmp_1", email: "pal@example.com", status: "active" });
    const user = userEvent.setup();
    open("/");
    expect(await screen.findByText(/No trips yet/)).toBeInTheDocument();
    await user.click(screen.getByRole("link", { name: "New trip" }));
    expect(await screen.findByText(/Your 1 travel companion will be added as editors/)).toBeInTheDocument();
    await user.type(screen.getByLabelText("Trip name"), "Japan");
    await user.click(screen.getByRole("button", { name: "Create trip" }));
    expect(await screen.findByRole("heading", { name: "Japan" })).toBeInTheDocument();
    expect([...db.trips.values()].map((t) => t.meta.name)).toEqual(["Japan"]);
  });

  it("says companions are skipped for a private trip", async () => {
    const user = userEvent.setup();
    open("/trips/new");
    await user.click(await screen.findByLabelText("Private trip"));
    expect(screen.getByText(/will not be added/)).toBeInTheDocument();
  });
});

describe("lodging from a screenshot", () => {
  it("fills the New lodging form from an image, picks the city from the address, keeps typed values and creates the lodging", async () => {
    const t = seedTrip();
    t.stops.push({ id: "stop_tokyo", version: 1, name: "Tokyo", country: "JP" });
    let near: string | null = "unset";
    server.use(
      http.post("*/extractions/:form", ({ request }) => {
        near = new URL(request.url).searchParams.get("near");
        return undefined; // fall through to the default mock
      }),
    );
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/lodging`);
    await user.click(await screen.findByRole("button", { name: "Add lodging" }));
    await user.type(screen.getByLabelText("Confirmation number"), "MINE-1");
    const shot = new File([new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0])], "booking.png", { type: "image/png" });
    await user.upload(screen.getByLabelText("Fill from screenshot"), shot);
    expect(await screen.findByText(/^Filled \d+ fields\.$/)).toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toHaveValue("Hotel Sakura");
    expect(screen.getByLabelText("City")).toHaveValue("stop_tokyo");
    expect(screen.getByLabelText("Confirmation number")).toHaveValue("MINE-1");
    expect(near).toBe(t.meta.startDate ?? null);
    await user.click(screen.getAllByRole("button", { name: "Add lodging" }).at(-1)!);
    expect(await screen.findAllByText("Hotel Sakura")).not.toHaveLength(0);
    expect(t.lodgings).toMatchObject([{ name: "Hotel Sakura", stopId: "stop_tokyo", address: "1-2-3 Shinjuku, Tokyo", checkInDate: "2026-04-02", checkOutDate: "2026-04-06", checkInTime: "15:00", checkOutTime: "11:00", confirmation: "MINE-1" }]);
  });
});

describe("lists", () => {
  it("adds an item to a city, nests one, and skips one with a reason", async () => {
    const t = seedTrip();
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/lists`);
    await user.click(await screen.findByRole("button", { name: "Add to Sydney" }));
    await user.type(screen.getByLabelText("Name"), "Opera House");
    await user.click(screen.getByRole("button", { name: "Add item" }));
    expect(await screen.findByText("Opera House")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Add nested" }));
    await user.type(screen.getByLabelText("Name"), "Harbour walk");
    await user.click(screen.getByRole("button", { name: "Add nested item" }));
    expect(await screen.findByText("Harbour walk")).toBeInTheDocument();
    expect(t.items.find((i) => i.title === "Harbour walk")?.parentId).toBe(t.items[0].id);

    await user.click(screen.getAllByRole("button", { name: "Skip" })[0]);
    await user.type(screen.getByLabelText(/Why skip it/), "closed");
    await user.click(screen.getByRole("button", { name: "Mark skipped" }));
    expect(await screen.findByText("Skipped: closed")).toBeInTheDocument();
  });

  it("offers a reload prompt on a 409", async () => {
    const t = seedTrip();
    t.items.push({ id: "item_1", version: 1, stopId: "stop_a", title: "Bridge climb" });
    server.use(http.patch("*/trips/:tripId/stops/:stopId/items/:itemId", () => HttpResponse.json({ code: "conflict", message: "stale" }, { status: 409 })));
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/lists`);
    await user.click(await screen.findByRole("button", { name: "Mark done" }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(/Someone else changed this/)).toBeInTheDocument();
    expect(within(alert).getByRole("button", { name: "Reload latest" })).toBeInTheDocument();
  });
});

describe("today", () => {
  it("shows a Today card and highlights today in the day list", async () => {
    const t = seedTrip();
    const today = localToday();
    t.days.push({ date: today, version: 1, entries: [{ id: "e1", version: 1, title: "Ferry to Manly", time: "09:30" }] });
    t.lodgings.push({ id: "l1", version: 1, name: "Harbour Hotel", checkInDate: addDays(today, -1), checkOutDate: addDays(today, 3) });
    open(`/trips/${t.meta.id}/plan`);
    const card = await screen.findByRole("region", { name: /Today/ });
    expect(within(card).getByText("Sydney")).toBeInTheDocument();
    expect(within(card).getByText("Harbour Hotel")).toBeInTheDocument();
    expect(within(card).getByText("Ferry to Manly")).toBeInTheDocument();
    const day = await screen.findByTestId("today-day");
    expect(day).toHaveAttribute("aria-current", "date");
    expect(within(day).getByText("Ferry to Manly")).toBeInTheDocument();
  });
});

describe("shared view", () => {
  const share = (sections: ("summary" | "lodging" | "days" | "lists")[]) => {
    const t = seedTrip();
    t.lodgings.push({ id: "l1", version: 1, name: "Secret Hotel", stopId: "stop_a", confirmation: "ABC123", checkInDate: addDays(localToday(), -1), checkOutDate: addDays(localToday(), 3) });
    t.days.push({ date: localToday(), version: 1, entries: [{ id: "e1", version: 1, title: "Private dinner" }] });
    t.links.push({ id: "link_1", token: "tok", hint: "tok", sections, createdAt: "2026-01-01T00:00:00Z" });
    return t;
  };

  it("hides sections that are not shared and needs no login", async () => {
    share(["summary"]);
    localStorage.clear();
    open("/s/tok");
    expect(await screen.findByRole("heading", { name: "Australia" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Sydney" })).toBeInTheDocument();
    expect(screen.queryByText("Secret Hotel")).not.toBeInTheDocument();
    expect(screen.queryByText("Private dinner")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Lodging/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Day by day/ })).not.toBeInTheDocument();
    expect(document.head.querySelector('meta[name="referrer"][content="no-referrer"]')).not.toBeNull();
  });

  it("ignores data for a section the link does not list, even if the server sent it", async () => {
    const t = share(["summary"]);
    server.use(
      http.get("*/shared/:token", () => HttpResponse.json({ name: "Australia", sections: ["summary"], stops: t.stops, lodgings: t.lodgings, days: t.days })),
    );
    open("/s/tok");
    expect(await screen.findByRole("heading", { name: "Sydney" })).toBeInTheDocument();
    expect(screen.queryByText("Secret Hotel")).not.toBeInTheDocument();
    expect(screen.queryByText("ABC123")).not.toBeInTheDocument();
  });

  it("shows shared sections, highlights today and never prints confirmation numbers", async () => {
    share(["summary", "lodging", "days"]);
    open("/s/tok");
    expect(await screen.findByRole("button", { name: "Lodging" })).toHaveAttribute("aria-expanded", "true");
    expect(await screen.findAllByText("Secret Hotel")).not.toHaveLength(0);
    expect(screen.queryByText(/ABC123/)).not.toBeInTheDocument();
    expect(await screen.findByTestId("today-day")).toHaveTextContent("Private dinner");
  });

  it("shows a plain message for a dead link", async () => {
    open("/s/nope");
    expect(await screen.findByText(/does not work/)).toBeInTheDocument();
  });
});

describe("share links", () => {
  it("shows the link once at creation, then only metadata", async () => {
    const t = seedTrip();
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/sharing`);
    await user.click(await screen.findByRole("button", { name: "Create share link" }));
    expect(await screen.findByText(/will not be shown again/)).toBeInTheDocument();
    expect(screen.getByText(/\/s\/share\d+/)).toBeInTheDocument();
    expect(screen.getByText(/Link ending in/)).toBeInTheDocument();
    expect(screen.getAllByText(/share\d+/)).toHaveLength(1); // only the one-time box carries the token
  });
});

describe("SafeLink", () => {
  it("does not turn a javascript: URL into a link", () => {
    render(<SafeLink url="javascript:alert(1)">bad</SafeLink>);
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    render(<SafeLink url="https://example.com">good</SafeLink>);
    expect(screen.getByRole("link", { name: "good" })).toHaveAttribute("rel", expect.stringContaining("noopener"));
  });
});
