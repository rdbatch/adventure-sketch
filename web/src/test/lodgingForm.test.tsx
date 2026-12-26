import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";
import { addTrip } from "../mocks/handlers";

describe("lodging form", () => {
  it("opens the calendar on the trip and only allows trip days", async () => {
    const t = addTrip({ name: "Far", startDate: "2031-05-10", endDate: "2031-05-14" });
    const user = userEvent.setup();
    render(<MemoryRouter initialEntries={[`/trips/${t.meta.id}/lodging?add=1`]}><App /></MemoryRouter>);
    await user.click(await screen.findByRole("button", { name: /Check in and out/ }));
    expect(screen.getByRole("gridcell", { name: /May 10, 2031/ })).toBeEnabled();
    expect(screen.getByRole("gridcell", { name: /May 14, 2031/ })).toBeEnabled();
    expect(screen.getByRole("gridcell", { name: /May 9, 2031/ })).toBeDisabled();
    expect(screen.getByRole("gridcell", { name: /May 15, 2031/ })).toBeDisabled();
  });

  it("times offer every hour and quarter-hour minutes, defaulting to :00", async () => {
    const t = addTrip({ name: "Far", startDate: "2031-05-10", endDate: "2031-05-14" });
    const user = userEvent.setup();
    render(<MemoryRouter initialEntries={[`/trips/${t.meta.id}/lodging?add=1`]}><App /></MemoryRouter>);
    const hour = await screen.findByLabelText("Check in time");
    const minutes = screen.getByLabelText("Check in time, minutes");
    expect(minutes).toBeDisabled();
    expect(hour.querySelectorAll("option")).toHaveLength(25); // blank plus 24 hours
    expect([...minutes.querySelectorAll("option")].map((o) => o.textContent)).toEqual([":00", ":15", ":30", ":45"]);
    await user.selectOptions(hour, "15");
    expect(minutes).toBeEnabled();
    expect(minutes).toHaveValue("00");
    await user.selectOptions(minutes, ":30".slice(1));
    expect(minutes).toHaveValue("30");
  });
});
