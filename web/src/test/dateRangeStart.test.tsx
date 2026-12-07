import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { DateRange, initialViewMonth, suggestedMonthDate } from "../DateRange";
import { previousDeparture } from "../trip/Summary";

describe("initial month rule", () => {
  const today = "2026-05-15";
  const stops = [
    { arrivalDate: "2026-08-01", departureDate: "2026-08-10" },
    { arrivalDate: "2026-07-01", departureDate: "2026-07-03" }, // latest is not the last added
    { name: "undated" },
    { arrivalDate: "", departureDate: undefined },
  ];
  const month = (start: string | undefined, stops_: typeof stops, tripStart?: string) => initialViewMonth(start, suggestedMonthDate(stops_, tripStart), undefined, today);

  it("1: a selected start wins", () => expect(month("2026-02-20", stops, "2026-03-01")).toBe("2026-02"));
  it("2: the latest city date, ignoring undated stops and add order", () => expect(month(undefined, stops, "2026-03-01")).toBe("2026-08"));
  it("2b: a departure after every arrival counts", () => expect(suggestedMonthDate([{ arrivalDate: "2026-09-28", departureDate: "2026-10-02" }])).toBe("2026-10-02"));
  it("2c: the last day of a month stays in that month", () => expect(month(undefined, [{ arrivalDate: "2026-08-20", departureDate: "2026-08-31" }])).toBe("2026-08"));
  it("3: the trip start when no stop has dates", () => expect(month(undefined, [{ name: "x" } as never], "2026-03-01")).toBe("2026-03"));
  it("4: today otherwise", () => expect(month(undefined, [])).toBe("2026-05"));
});

describe("previousDeparture", () => {
  it("is the last stop that has a departure", () => {
    expect(previousDeparture([{ departureDate: "2026-07-03" }, { departureDate: "2026-08-10" }, {}])).toBe("2026-08-10");
    expect(previousDeparture([{}])).toBeUndefined();
  });
});

const help = () => document.querySelector(".daterange-help") as HTMLElement;

function Harness({ init = ["", ""], ...rest }: { init?: [string, string]; initialMonth?: string; suggestStart?: string }) {
  const [r, setR] = useState<[string, string]>(init);
  return (
    <>
      <DateRange id="d" label="Dates" start={r[0]} end={r[1]} onChange={(a, b) => setR([a, b])} {...rest} />
      <output data-testid="v">{`${r[0]}|${r[1]}`}</output>
    </>
  );
}

describe("DateRange opening", () => {
  it("opens on the suggested month and shows the shortcut without selecting", async () => {
    const user = userEvent.setup();
    render(<Harness initialMonth="2026-08-31" suggestStart="2026-08-31" />);
    await user.click(screen.getByRole("button", { name: /Dates, not set/ }));
    expect(screen.getByText("August 2026")).toBeInTheDocument();
    expect(help()).toHaveTextContent("Pick the first day");
    expect(screen.getByTestId("v").textContent).toBe("|");
    await user.click(screen.getByRole("button", { name: /Start on .*Aug 31, 2026/ }));
    expect(screen.getByTestId("v").textContent).toBe("2026-08-31|");
    expect(help()).toHaveTextContent("Pick the last day");
    expect(screen.queryByRole("button", { name: /Start on/ })).toBeNull();
  });

  it("has no shortcut without a suggestion", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(screen.getByRole("button", { name: /Dates, not set/ }));
    expect(screen.queryByRole("button", { name: /Start on/ })).toBeNull();
  });

  it("shows the range and 'Change dates' when a full range is set", async () => {
    const user = userEvent.setup();
    render(<Harness init={["2026-03-10", "2026-03-14"]} suggestStart="2026-03-01" />);
    await user.click(screen.getByRole("button", { name: /Mar 10/ }));
    expect(help()).toHaveTextContent(/Mar 10, 2026 to .*Mar 14, 2026\. Change dates/);
    expect(screen.queryByRole("button", { name: /Start on/ })).toBeNull();
  });
});
