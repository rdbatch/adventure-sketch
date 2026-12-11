import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { S } from "../api/client";
import { ItemGroups } from "../trip/views";

const item = (id: string, title: string, o: Partial<S["SharedItem"]> = {}): S["SharedItem"] => ({ id, stopId: "s", title, ...o });

describe("ItemGroups nesting", () => {
  it("keeps a child under its parent across categories, three levels deep, and shows Booked", () => {
    render(
      <ItemGroups
        items={[
          item("a", "Ramen street", { category: "food_drink" }),
          item("b", "Ichiran", { parentId: "a", category: "other" }),
          item("c", "Table for two", { parentId: "b", category: "activity", status: "booked" }),
          item("d", "Alone", { parentId: "gone" }),
        ]}
      />,
    );
    const food = within(screen.getByRole("region", { name: "Food and drink" }));
    const ramen = food.getByText("Ramen street").closest("li")!;
    const ichiran = within(ramen).getByText("Ichiran").closest("li")!;
    expect(within(ichiran).getByText("Table for two")).toBeInTheDocument();
    expect(within(ichiran).getByText("Booked")).toHaveClass("badge", "booked");
    expect(screen.getAllByText("Table for two")).toHaveLength(1);
    expect(within(screen.getByRole("region", { name: "Other" })).getByText("Alone")).toBeInTheDocument();
  });
});
