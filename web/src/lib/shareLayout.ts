import type { S } from "../api/client";
import { sortStops } from "./trip";

export type Slot = { stop?: S["SharedStop"]; legs: S["SharedLeg"][] };

/**
 * The share page order: legs that arrive at the first city or start outside the trip come before it, a leg goes between
 * the city it leaves and the next one, and a leg that leaves the last city comes after it. `legs[]` of one gap are
 * ordered by departure time. The server sets `fromStopId` / `toStopId` when an end matches a trip stop by `cityId` or name;
 * a leg with neither is placed by its departure date.
 * Returns one entry per stop (in date order) with the legs that go before it, plus `after` for the legs after the last stop.
 */
export function layoutTrip(stopsIn: S["SharedStop"][], legs: S["SharedLeg"][]): { before: Slot[]; after: S["SharedLeg"][] } {
  const stops = sortStops(stopsIn);
  const gaps: S["SharedLeg"][][] = Array.from({ length: stops.length + 1 }, () => []);
  for (const l of legs) {
    const from = stops.findIndex((s) => s.id === l.fromStopId);
    const to = stops.findIndex((s) => s.id === l.toStopId);
    let gap: number;
    if (from >= 0) gap = from + 1;
    else if (to >= 0) gap = to;
    else {
      const day = l.departAt?.slice(0, 10);
      gap = day ? stops.filter((s) => s.arrivalDate && s.arrivalDate <= day).length : stops.length;
    }
    gaps[gap].push(l);
  }
  const byTime = (a: S["SharedLeg"], b: S["SharedLeg"]) => (a.departAt ?? "9999").localeCompare(b.departAt ?? "9999") || a.id.localeCompare(b.id);
  gaps.forEach((g) => g.sort(byTime));
  return { before: stops.map((s, i) => ({ stop: s, legs: gaps[i] })), after: gaps[stops.length] };
}
