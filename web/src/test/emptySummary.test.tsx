import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";
import { addTrip } from "../mocks/handlers";

const open = (id: string, tab = "summary") =>
  render(
    <MemoryRouter initialEntries={[`/trips/${id}/${tab}`]}>
      <App />
    </MemoryRouter>,
  );

describe("empty Summary sections", () => {
  it("offer a button to the tab that adds the thing, and open its form", async () => {
    const t = addTrip({ name: "Empty" });
    const user = userEvent.setup();
    open(t.meta.id);
    expect(await screen.findByText(/No lodging yet/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add a city" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add trip dates" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Add travel" }));
    expect(await screen.findByRole("button", { name: "Add leg" })).toBeInTheDocument(); // form is open
    expect(screen.getByRole("link", { name: "Travel" })).toHaveAttribute("aria-current", "page");
  });

  it("Add lodging opens the Lodging tab with the form", async () => {
    const t = addTrip({ name: "Empty" });
    const user = userEvent.setup();
    open(t.meta.id);
    await user.click(await screen.findByRole("button", { name: "Add lodging" }));
    expect(await screen.findByRole("button", { name: "Add lodging" })).toBeInTheDocument(); // submit button of the open form
    expect(screen.getByLabelText("Name")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Lodging" })).toHaveAttribute("aria-current", "page");
  });

  it("Add trip dates opens the trip details form", async () => {
    const t = addTrip({ name: "Empty" });
    const user = userEvent.setup();
    open(t.meta.id);
    await user.click(await screen.findByRole("button", { name: "Add trip dates" }));
    expect(screen.getByLabelText("Trip name")).toBeInTheDocument();
  });

  it("shows no add buttons to a viewer", async () => {
    const t = addTrip({ name: "Viewer", role: "viewer" });
    open(t.meta.id);
    expect(await screen.findByText(/No lodging yet/)).toBeInTheDocument();
    for (const n of ["Add lodging", "Add travel", "Add trip dates", "Add a city"]) expect(screen.queryByRole("button", { name: n })).toBeNull();
  });
});
