import { describe, expect, it } from "vitest";
import { authHeader, devLogin, pkceChallenge } from "../auth/auth";
import { stopForDate } from "../lib/trip";

describe("auth", () => {
  it("makes the PKCE S256 challenge from RFC 7636 appendix B", async () => {
    expect(await pkceChallenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")).toBe("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
  });

  it("sends dev users as Bearer dev:<id>", async () => {
    devLogin("  ana ");
    expect(await authHeader()).toBe("Bearer dev:ana");
  });
});

describe("stopForDate", () => {
  const stops = [
    { id: "a", arrivalDate: "2026-03-01", departureDate: "2026-03-05" },
    { id: "b", arrivalDate: "2026-03-05", departureDate: "2026-03-09" },
  ];
  it("picks the later stop on a travel day", () => {
    expect(stopForDate(stops, "2026-03-05")?.id).toBe("b");
    expect(stopForDate(stops, "2026-03-04")?.id).toBe("a");
    expect(stopForDate(stops, "2026-03-09")).toBeUndefined();
  });
});
