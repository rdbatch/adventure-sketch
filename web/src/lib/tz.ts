import { isDate, localToday } from "./dates";

const fmtCache = new Map<string, Intl.DateTimeFormat>();

/** UTC offset of an IANA zone at an instant, in minutes. undefined for a zone this browser does not know. */
export function utcOffsetMinutes(zone: string, at: Date): number | undefined {
  try {
    let f = fmtCache.get(zone);
    if (!f) {
      f = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" });
      fmtCache.set(zone, f);
    }
    const p = Object.fromEntries(f.formatToParts(at).map((x) => [x.type, x.value]));
    const asUtc = Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute, +p.second);
    return Math.round((asUtc - Math.floor(at.getTime() / 1000) * 1000) / 60000);
  } catch {
    return undefined;
  }
}

/**
 * City offset minus home offset in minutes, on a calendar date (YYYY-MM-DD). Both zones are read at 12:00 UTC of that
 * date, so DST is the one in force that day. Without a date: today.
 */
export function minutesFromHome(zone: string | undefined, homeZone: string | undefined, date?: string): number | undefined {
  if (!zone || !homeZone) return undefined;
  const d = isDate(date) ? date : localToday();
  const at = new Date(`${d}T12:00:00Z`);
  const a = utcOffsetMinutes(zone, at);
  const b = utcOffsetMinutes(homeZone, at);
  return a === undefined || b === undefined ? undefined : a - b;
}

const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;

/** "9 hours ahead of Seattle", "5 hours 30 minutes behind Seattle", "same time as Seattle". */
export function offsetPhrase(mins: number, home: string): string {
  if (mins === 0) return `same time as ${home}`;
  const a = Math.abs(mins);
  const h = Math.floor(a / 60);
  const m = a % 60;
  const amount = [h && plural(h, "hour"), m && plural(m, "minute")].filter(Boolean).join(" ");
  return `${amount} ${mins > 0 ? "ahead of" : "behind"} ${home}`;
}

/** Offset text for a stay. When a DST change inside the stay moves the offset, the departure value is added. */
export function stayOffsetText(zone: string | undefined, homeZone: string | undefined, home: string | undefined, arrival?: string, departure?: string): string | undefined {
  if (!home) return undefined;
  const at = minutesFromHome(zone, homeZone, arrival);
  if (at === undefined) return undefined;
  const text = offsetPhrase(at, home);
  const dep = isDate(departure) && isDate(arrival) && departure > arrival ? minutesFromHome(zone, homeZone, departure) : undefined;
  if (dep === undefined || dep === at) return text;
  return `${text} on arrival, ${offsetPhrase(dep, home)} on departure`;
}

/** Same, from the contract's hours (BriefingHeader.hoursFromHome), used when the browser cannot compute the offset. */
export function hoursPhrase(hours: number, home: string): string {
  return offsetPhrase(Math.round(hours * 60), home);
}
