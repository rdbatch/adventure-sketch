import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import App from "../App";

describe("privacy page", () => {
  it("is public and shows the policy", async () => {
    render(<MemoryRouter initialEntries={["/privacy"]}><App /></MemoryRouter>);
    expect(await screen.findByRole("heading", { name: "Adventure Sketch Privacy Policy" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Your choices" })).toBeInTheDocument();
  });

  it("is linked from the footer of the sign-in page", async () => {
    render(<MemoryRouter initialEntries={["/login"]}><App /></MemoryRouter>);
    expect(await screen.findByRole("link", { name: "Privacy policy" })).toHaveAttribute("href", "/privacy");
  });
});
