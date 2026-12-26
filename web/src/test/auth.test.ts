import { describe, expect, it } from "vitest";
import { authHeader, devLogin, pkceChallenge } from "../auth/auth";
import { stopForDate, stopForPlace } from "../lib/trip";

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

describe("stopForPlace", () => {
  const s = (id: string, name: string, country?: string, arrivalDate?: string, departureDate?: string) => ({ id, name, country, arrivalDate, departureDate });
  const countries = [{ code: "TW", name: "Taiwan" }, { code: "FR", name: "France" }, { code: "US", name: "United States" }, { code: "BR", name: "Brazil" }, { code: "DE", name: "Germany" }, { code: "IT", name: "Italy" }];
  const stops = [s("tpe", "Taipei", "TW", "2027-03-01", "2027-03-06"), s("sp", "São Paulo", "BR"), s("ny", "New York, USA", "US"), s("par", "Paris", "FR"), s("rom", "Rome", "IT")];
  const id = (address: string, name?: string, date?: string, list = stops) => stopForPlace(list, { address, name }, date, countries)?.id;
  it("finds the city named in an address, as whole words, ignoring case and accents", () => {
    expect(id("No.88 Minquan Rd., Banqiao District New Taipei City, 22050 Taiwan")).toBe("tpe");
    expect(id("Av. Paulista 1000, SAO PAULO - SP")).toBe("sp");
    expect(id("350 5th Ave, New York, NY")).toBe("ny");
    expect(id("Taipeistrasse 3, Berlin")).toBeUndefined();
    expect(id("")).toBeUndefined();
  });
  it("skips the street part and stops in another country", () => {
    expect(id("Rome Street 5, Berlin, Germany")).toBeUndefined();
    expect(id("12 Main St, Paris, TX 75460, USA")).toBeUndefined();
    expect(id("12 Rue de Rivoli, 75001 Paris, France")).toBe("par");
  });
  it("uses the hotel name only when the address names no stop", () => {
    expect(id("", "Hilton Taipei Sinban")).toBe("tpe");
    expect(id("12 Rue de Rivoli, Paris", "Hotel Roma Rome")).toBe("par");
  });
  it("with several matches: the stop holding the date, else the longest name, else none", () => {
    const two = [s("tpe", "Taipei", "TW", "2027-03-01", "2027-03-06"), s("ntp", "New Taipei", "TW", "2027-03-06", "2027-03-09")];
    expect(id("x, New Taipei City", undefined, "2027-03-02", two)).toBe("tpe");
    expect(id("x, New Taipei City", undefined, undefined, two)).toBe("ntp");
    expect(id("x, Taipei", undefined, undefined, [s("a", "Taipei"), s("b", "Taipei")])).toBeUndefined();
  });
});
