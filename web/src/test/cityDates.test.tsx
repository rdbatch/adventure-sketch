import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";
import { DateRange } from "../DateRange";
import { addTrip, db } from "../mocks/handlers";

function Harness({ min, max, init = ["", ""] }: { min?: string; max?: string; init?: [string, string] }) {
  const [r, setR] = useState<[string, string]>(init);
  return (
    <>
      <DateRange id="d" label="Dates" start={r[0]} end={r[1]} min={min} max={max} onChange={(a, b) => setR([a, b])} />
      <output data-testid="v">{`${r[0]}|${r[1]}`}</output>
    </>
  );
}
const day = (d: string) => screen.getByRole("gridcell", { name: new RegExp(`${new Date(`${d}T00:00:00Z`).toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric", year: "numeric", timeZone: "UTC" })}`) });
const val = () => screen.getByTestId("v").textContent;

describe("DateRange", () => {
  const openEmpty = async (user: ReturnType<typeof userEvent.setup>) => {
    render(<Harness init={["2026-03-10", "2026-03-10"]} />);
    await user.click(screen.getByRole("button", { name: /Mar 10/ }));
  };

  it("picks a start then an end and closes", async () => {
    const user = userEvent.setup();
    await openEmpty(user);
    await user.click(day("2026-03-11"));
    expect(val()).toBe("2026-03-11|");
    await user.click(day("2026-03-14"));
    expect(val()).toBe("2026-03-11|2026-03-14");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("allows the same day as start and end", async () => {
    const user = userEvent.setup();
    await openEmpty(user);
    await user.click(day("2026-03-12"));
    await user.click(day("2026-03-12"));
    expect(val()).toBe("2026-03-12|2026-03-12");
  });

  it("an end before the start starts a new range", async () => {
    const user = userEvent.setup();
    await openEmpty(user);
    await user.click(day("2026-03-12"));
    await user.click(day("2026-03-05"));
    expect(val()).toBe("2026-03-05|");
  });

  it("disables days outside min and max", async () => {
    const user = userEvent.setup();
    render(<Harness min="2026-03-05" max="2026-03-20" init={["2026-03-10", "2026-03-12"]} />);
    await user.click(screen.getByRole("button", { name: /Mar 10/ }));
    expect(day("2026-03-04")).toBeDisabled();
    expect(day("2026-03-21")).toBeDisabled();
    expect(day("2026-03-05")).toBeEnabled();
    expect(day("2026-03-20")).toBeEnabled();
  });

  it("works with the keyboard", async () => {
    const user = userEvent.setup();
    render(<Harness init={["2026-03-10", "2026-03-12"]} />);
    screen.getByRole("button", { name: /Mar 10/ }).focus();
    await user.keyboard("{Enter}");
    expect(day("2026-03-10")).toHaveFocus();
    await user.keyboard("{Enter}"); // start = 10
    await user.keyboard("{ArrowRight}{ArrowRight}{ArrowDown}");
    expect(day("2026-03-19")).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(val()).toBe("2026-03-10|2026-03-19");
    expect(screen.getByRole("button", { name: /Mar 10/ })).toHaveFocus();
    await user.keyboard("{Enter}{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("PageDown moves to the next month", async () => {
    const user = userEvent.setup();
    render(<Harness init={["2026-01-31", "2026-01-31"]} />);
    await user.click(screen.getByRole("button", { name: /Jan 31/ }));
    await user.keyboard("{PageDown}");
    expect(day("2026-02-28")).toHaveFocus();
  });
});

describe("add a city", () => {
  it("fills country and time zone from a suggestion, and allows free text", async () => {
    db.me.homeCountry = "US";
    db.me.homeCurrency = "USD";
    const t = addTrip({ name: "Japan" });
    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={[`/trips/${t.meta.id}`]}>
        <App />
      </MemoryRouter>,
    );
    await user.click(await screen.findByRole("button", { name: "Add a city" }));
    const name = screen.getByLabelText("City or place name");
    await user.type(name, "tok");
    const opt = await screen.findByRole("option", { name: /Tokyo, Japan/ });
    expect(opt).not.toHaveTextContent("Asia/Tokyo");
    await user.click(opt);
    expect(name).toHaveValue("Tokyo");
    expect(screen.getByLabelText("Country")).toHaveValue("JP");
    expect(screen.getByLabelText("Time zone")).toHaveValue("Asia/Tokyo");
    // country names only, no codes
    expect(within(screen.getByLabelText("Country")).getByRole("option", { name: "Japan" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Add city" }));
    expect(await screen.findByRole("heading", { name: "Tokyo" })).toBeInTheDocument();
    expect(await screen.findByRole("link", { name: "Destination Briefing" })).toHaveAttribute("href", expect.stringMatching(/\/stops\/.+\/briefing$/));
    expect(screen.queryByRole("link", { name: "Travel advisory" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "Add a city" }));
    await user.type(screen.getByLabelText("City or place name"), "Nowhereville");
    await user.click(screen.getByRole("button", { name: "Add city" }));
    expect(await screen.findByRole("heading", { name: "Nowhereville" })).toBeInTheDocument();
  });

  it("picks a suggestion with the keyboard", async () => {
    const t = addTrip({ name: "Japan" });
    const user = userEvent.setup();
    render(
      <MemoryRouter initialEntries={[`/trips/${t.meta.id}`]}>
        <App />
      </MemoryRouter>,
    );
    await user.click(await screen.findByRole("button", { name: "Add a city" }));
    await user.type(screen.getByLabelText("City or place name"), "syd");
    await screen.findByRole("option", { name: /Sydney/ });
    await user.keyboard("{ArrowDown}{Enter}");
    expect(screen.getByLabelText("Country")).toHaveValue("AU");
  });
});
