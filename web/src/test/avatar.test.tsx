import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Avatar } from "../ui";

describe("Avatar", () => {
  it("shows the initials without a picture", () => {
    const { container } = render(<Avatar name="Ada Lovelace" />);
    expect(container.querySelector("img")).toBeNull();
    expect(screen.getByText("AL")).toBeTruthy();
  });

  it("shows the picture, and the initials again when it fails to load", () => {
    const { container } = render(<Avatar name="Ada Lovelace" src="https://example.com/a.jpg" />);
    const img = container.querySelector("img")!;
    expect(img.getAttribute("src")).toBe("https://example.com/a.jpg");
    fireEvent.error(img);
    expect(container.querySelector("img")).toBeNull();
    expect(screen.getByText("AL")).toBeTruthy();
  });
});
