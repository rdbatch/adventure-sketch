import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";
import { addTrip } from "../mocks/handlers";

const open = (path: string) =>
  render(
    <MemoryRouter initialEntries={[path]}>
      <App />
    </MemoryRouter>,
  );

const tripWithCity = () => {
  const t = addTrip({ name: "Aus", startDate: "2026-02-28", endDate: "2026-03-10" });
  t.stops.push({ id: "s1", version: 1, name: "Brisbane", arrivalDate: "2026-03-01", departureDate: "2026-03-05" });
  return t;
};

describe("travel legs form and day by day", () => {
  it("day by day shows a travel day for a leg before the first city, and one after the last", async () => {
    const t = tripWithCity();
    t.meta.startDate = "2026-03-01"; // the trip window does not reach the leg days
    t.meta.endDate = "2026-03-05";
    t.legs.push(
      { id: "g1", version: 1, mode: "flight", from: { name: "Home" }, to: { name: "Brisbane" }, departAt: "2026-02-28T20:00", arriveAt: "2026-03-01T06:00" },
      { id: "g2", version: 1, mode: "flight", from: { name: "Brisbane" }, to: { name: "Home" }, departAt: "2026-03-07T09:00" },
    );
    open(`/trips/${t.meta.id}/plan`);
    const feb = (await screen.findAllByRole("listitem")).find((li) => li.textContent?.includes("Feb 28"))!;
    expect(feb).toHaveTextContent("Travel day");
    const mar7 = screen.getAllByRole("listitem").find((li) => li.textContent?.includes("Mar 7"))!;
    expect(mar7).toHaveTextContent("Travel day");
  });

  it("a time without a day is an error, not a silent drop", async () => {
    const t = tripWithCity();
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/travel`);
    await user.click(await screen.findByRole("button", { name: "Add a travel leg" }));
    await user.type(screen.getByLabelText("From", { exact: true }), "Home");
    await user.type(screen.getByLabelText("Departs (local time)"), "09:00");
    await user.click(screen.getByRole("button", { name: "Add leg" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/time needs a day/);
    expect(t.legs).toHaveLength(0);
  });

  it("a day without a time is saved as a bare date and shows no time", async () => {
    const t = tripWithCity();
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/travel`);
    await user.click(await screen.findByRole("button", { name: "Add a travel leg" }));
    await user.type(screen.getByLabelText("From", { exact: true }), "Home");
    await user.click(screen.getByRole("button", { name: /Travel dates/ }));
    const panel = screen.getByRole("dialog", { name: /Travel dates/ });
    // the picker opens on the trip start month and offers the days inside the trip window only
    expect(panel.querySelector('button[data-date="2026-02-28"]')).not.toBeNull();
    expect(panel.querySelector('button[data-date="2026-02-27"]')).toBeDisabled();
    await user.click(panel.querySelector('button[data-date="2026-02-28"]')!);
    await user.click(panel.querySelector('button[data-date="2026-02-28"]')!);
    await user.click(screen.getByRole("button", { name: "Add leg" }));
    await screen.findByText(/Departs/);
    expect(t.legs[0].departAt).toBe("2026-02-28");
    expect(t.legs[0].arriveAt).toBe("2026-02-28");
    const leg = screen.getAllByRole("listitem").find((li) => li.textContent?.includes("Feb 28"))!;
    expect(leg.querySelector(".t")).not.toHaveTextContent(/\d\d:\d\d/);
  });

  it("editing a leg outside the trip window, with seconds, keeps its days and time", async () => {
    const t = tripWithCity();
    t.legs.push({ id: "g1", version: 1, mode: "train", from: { name: "A" }, to: { name: "B" }, departAt: "2026-02-20T08:15:00", arriveAt: "2026-02-20T10:00" });
    const user = userEvent.setup();
    open(`/trips/${t.meta.id}/travel`);
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    expect(screen.getByLabelText("Departs (local time)")).toHaveValue("08:15");
    expect(screen.getByRole("button", { name: /Travel dates/ })).toHaveTextContent(/Feb 20/);
    await user.click(screen.getByRole("button", { name: "Save" }));
    await within(document.body).findByText(/Departs/);
    expect(t.legs[0].departAt).toBe("2026-02-20T08:15");
    expect(t.legs[0].arriveAt).toBe("2026-02-20T10:00");
  });
});
