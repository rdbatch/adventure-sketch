import type { S } from "../api/client";

type StopLike = Pick<S["SharedStop"], "id" | "arrivalDate" | "departureDate" | "rank">;

export function sortStops<T extends StopLike>(stops: T[] = []): T[] {
  return [...stops].sort(
    (a, b) => (a.arrivalDate ?? "9999").localeCompare(b.arrivalDate ?? "9999") || (a.rank ?? "").localeCompare(b.rank ?? "") || a.id.localeCompare(b.id),
  );
}

/** The city for a date: arrival <= date < departure. On a tie the later stop wins, like the API. */
export function stopForDate<T extends StopLike>(stops: T[], date: string): T | undefined {
  const hits = sortStops(stops).filter((s) => s.arrivalDate && s.arrivalDate <= date && (!s.departureDate || date < s.departureDate));
  return hits[hits.length - 1];
}

type LodgingLike = Pick<S["SharedLodging"], "checkInDate" | "checkOutDate">;
export function lodgingForDate<T extends LodgingLike>(lodgings: T[], date: string): T | undefined {
  return lodgings.find((l) => l.checkInDate && l.checkInDate <= date && (!l.checkOutDate || date < l.checkOutDate));
}

export const CATEGORIES: { value: NonNullable<S["Item"]["category"]>; label: string }[] = [
  { value: "place", label: "Places" },
  { value: "activity", label: "Activities" },
  { value: "food_drink", label: "Food and drink" },
  { value: "transit", label: "Transit" },
  { value: "other", label: "Other" },
];

export const STATUS_LABEL: Record<string, string> = { idea: "Idea", planned: "Planned", booked: "Booked", skipped: "Skipped", done: "Done" };

export const MODES = ["flight", "train", "ferry", "bus", "car", "other"] as const;

export const SECTION_LABEL: Record<S["Section"], string> = {
  summary: "Summary (cities and dates)",
  lists: "Lists (places, activities, food, transit)",
  skipped: "Skipped items and reasons",
  lodging: "Lodging",
  legs: "Travel legs",
  days: "Day-by-day plan",
  briefing_transit: "Briefing: Transit",
  briefing_airport: "Briefing: Airport info",
  briefing_crime: "Briefing: Crime",
  briefing_plugs: "Briefing: Plugs and voltage",
  briefing_weather: "Briefing: Weather",
  briefing_customs: "Briefing: Customs",
  briefing_laws: "Briefing: Local laws",
  briefing_holidays: "Briefing: National holidays",
  briefing_dish: "Briefing: Local dish",
};

export const dayEntryOrder = <T extends { time?: string; rank?: string; id: string }>(a: T, b: T) =>
  (a.time ?? "99:99").localeCompare(b.time ?? "99:99") || (a.rank ?? "").localeCompare(b.rank ?? "") || a.id.localeCompare(b.id);

/** Lower case, no accents, every run of other characters as one space, padded: " sao paulo ". */
const words = (s: string) => ` ${s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim()} `;

/**
 * The stop whose city name appears as whole words in `text` (an address, say). The name before a comma counts too
 * ("Taipei" of "Taipei, Taiwan"). Several hits: the one whose dates hold `date`, else the longest name, else none.
 */
export function stopForPlace<T extends StopLike & { name: string }>(stops: T[], text: string, date?: string): T | undefined {
  const t = words(text);
  const hits = stops
    .map((s) => ({ s, len: Math.max(...[s.name, s.name.split(",")[0]].map((n) => (words(n).trim() && t.includes(words(n)) ? words(n).length : 0))) }))
    .filter((h) => h.len > 0);
  if (hits.length <= 1) return hits[0]?.s;
  const byDate = date ? stopForDate(hits.map((h) => h.s), date) : undefined;
  if (byDate) return byDate;
  const best = Math.max(...hits.map((h) => h.len));
  const top = hits.filter((h) => h.len === best);
  return top.length === 1 ? top[0].s : undefined;
}
