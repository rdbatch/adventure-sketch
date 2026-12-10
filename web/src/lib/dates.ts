// Dates are plain YYYY-MM-DD strings. Parsing as UTC keeps them from shifting with the viewer's zone.
const parse = (d: string) => new Date(`${d}T00:00:00Z`);
const iso = (d: Date) => d.toISOString().slice(0, 10);

export const isDate = (d?: string): d is string => !!d && /^\d{4}-\d{2}-\d{2}$/.test(d);
export const addDays = (d: string, n: number) => iso(new Date(parse(d).getTime() + n * 86400000));
export const diffDays = (a: string, b: string) => Math.round((parse(b).getTime() - parse(a).getTime()) / 86400000);

export function eachDay(from: string, to: string, cap = 120): string[] {
  const out: string[] = [];
  for (let d = from; d <= to && out.length < cap; d = addDays(d, 1)) out.push(d);
  return out;
}

export function fmtDate(d?: string): string {
  if (!isDate(d)) return d ?? "";
  return parse(d).toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });
}

export function fmtRange(a?: string, b?: string): string {
  if (a && b) return `${fmtDate(a)} to ${fmtDate(b)}`;
  return a ? `from ${fmtDate(a)}` : b ? `until ${fmtDate(b)}` : "";
}

/** Local-time legs are "YYYY-MM-DDTHH:MM". Shown as written, never converted. */
export function fmtLocal(dt?: string): string {
  if (!dt) return "";
  const [d, t] = dt.split("T");
  return `${fmtDate(d)}${t ? ` ${t.slice(0, 5)}` : ""}`;
}

export const nights = (a?: string, b?: string) => (isDate(a) && isDate(b) && b > a ? diffDays(a, b) : undefined);

export function localToday(): string {
  const n = new Date();
  return `${n.getFullYear()}-${String(n.getMonth() + 1).padStart(2, "0")}-${String(n.getDate()).padStart(2, "0")}`;
}

/** A compact range for cards: "Mar 20 – 30, 2027", "Mar 28 – Apr 2, 2027", "Dec 30, 2026 – Jan 4, 2027". */
export function fmtShortRange(a?: string, b?: string): string {
  const o = (d: string, opt: Intl.DateTimeFormatOptions) => parse(d).toLocaleDateString(undefined, { ...opt, timeZone: "UTC" });
  if (!isDate(a)) return isDate(b) ? `until ${o(b, { month: "short", day: "numeric", year: "numeric" })}` : "";
  if (!isDate(b)) return `from ${o(a, { month: "short", day: "numeric", year: "numeric" })}`;
  const [ya, ma] = [a.slice(0, 4), a.slice(5, 7)];
  const [yb, mb] = [b.slice(0, 4), b.slice(5, 7)];
  if (ya !== yb) return `${o(a, { month: "short", day: "numeric", year: "numeric" })} – ${o(b, { month: "short", day: "numeric", year: "numeric" })}`;
  if (ma !== mb) return `${o(a, { month: "short", day: "numeric" })} – ${o(b, { month: "short", day: "numeric" })}, ${yb}`;
  return `${o(a, { month: "short", day: "numeric" })} – ${o(b, { day: "numeric" })}, ${yb}`;
}

/** Where a trip sits relative to today: "In 3 days", "Tomorrow", "Happening now", "Ended", or "" without dates. */
export function tripWhen(a?: string, b?: string, today = localToday()): string {
  if (!isDate(a)) return "";
  if (today < a) {
    const n = diffDays(today, a);
    return n === 1 ? "Tomorrow" : n < 60 ? `In ${n} days` : n < 365 ? `In ${Math.round(n / 30)} months` : "In over a year";
  }
  if (!isDate(b) || today <= b) return "Happening now";
  return "Ended";
}

/** Weekday, day of month and month of a date, for the day badge. */
export function dayParts(d: string) {
  const dt = parse(d);
  const f = (opt: Intl.DateTimeFormatOptions) => dt.toLocaleDateString(undefined, { ...opt, timeZone: "UTC" });
  return { dow: f({ weekday: "short" }), day: f({ day: "numeric" }), month: f({ month: "short" }) };
}
