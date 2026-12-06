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
