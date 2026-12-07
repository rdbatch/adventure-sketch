import { useEffect, useId, useRef, useState } from "react";
import { track } from "./rum";
import { addDays, fmtDate, isDate, localToday } from "./lib/dates";

// One date range picker for every start/end pair (trip dates, city arrive/depart, lodging check in/out).
// Click or press Enter on a start day, then on an end day. The same day twice is a one-day range.
// Keys in the calendar: arrows move by day/week, Home/End go to the week start/end, PageUp/PageDown change month, Escape closes.

const pad = (n: number) => String(n).padStart(2, "0");
const monthOf = (d: string) => d.slice(0, 7); // YYYY-MM
const addMonths = (ym: string, n: number) => {
  const t = Number(ym.slice(0, 4)) * 12 + Number(ym.slice(5, 7)) - 1 + n;
  return `${Math.floor(t / 12)}-${pad((t % 12) + 1)}`;
};
const daysIn = (ym: string) => new Date(Date.UTC(Number(ym.slice(0, 4)), Number(ym.slice(5, 7)), 0)).getUTCDate();
const weekday = (d: string) => new Date(`${d}T00:00:00Z`).getUTCDay();
const monthTitle = (ym: string) => new Date(`${ym}-01T00:00:00Z`).toLocaleDateString(undefined, { month: "long", year: "numeric", timeZone: "UTC" });
const WEEKDAYS = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

export function shortRange(a?: string, b?: string) {
  const f = (d: string) => fmtDate(d);
  if (a && b) return a === b ? f(a) : `${f(a)} to ${f(b)}`;
  if (a) return `${f(a)} to …`;
  return "";
}

/** The month (YYYY-MM) the picker opens on: the start if set, else the suggested month, else the min day (if in the future), else today. */
export function initialViewMonth(start: string | undefined, suggested: string | undefined, min: string | undefined, today: string): string {
  if (isDate(start)) return monthOf(start);
  if (isDate(suggested)) return monthOf(suggested);
  return monthOf(min && isDate(min) && min > today ? min : today);
}

/** The latest arrival or departure over all dated stops, else the trip start, else undefined. */
export function suggestedMonthDate(stops: { arrivalDate?: string; departureDate?: string }[], tripStart?: string): string | undefined {
  const all = stops.flatMap((s) => [s.arrivalDate, s.departureDate]).filter(isDate);
  return all.length ? all.reduce((a, b) => (b > a ? b : a)) : isDate(tripStart) ? tripStart : undefined;
}

function useMonths() {
  const q = "(min-width: 760px)";
  const get = () => (typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia(q).matches ? 2 : 1);
  const [n, setN] = useState(get);
  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const m = window.matchMedia(q);
    const f = () => setN(m.matches ? 2 : 1);
    m.addEventListener?.("change", f);
    return () => m.removeEventListener?.("change", f);
  }, []);
  return n;
}

export function DateRange({
  id,
  label,
  start = "",
  end = "",
  onChange,
  min,
  max,
  initialMonth,
  suggestStart,
}: {
  id: string;
  label: string;
  start?: string;
  end?: string;
  /** Called with (start, "") after the first click and (start, end) after the second. Both "" when cleared. */
  onChange: (start: string, end: string) => void;
  min?: string;
  max?: string;
  /** A day whose month the picker opens on when no start is chosen. */
  initialMonth?: string;
  /** A day offered as a one-click "Start on" shortcut while no start is chosen. Never preselected. */
  suggestStart?: string;
}) {
  const [open, setOpen] = useState(false);
  const [hover, setHover] = useState<string>();
  const months = useMonths();
  const initial = isDate(start) ? start : isDate(initialMonth) ? initialMonth : min && isDate(min) && min > localToday() ? min : localToday();
  const [focus, setFocus] = useState(initial);
  const [view, setView] = useState(initialViewMonth(start, initialMonth, min, localToday()));
  const [nav, setNav] = useState(0); // bumps when keyboard moves focus, to move DOM focus
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const panelId = useId();
  const picking = isDate(start) && !isDate(end);
  const lo = isDate(min) ? min : undefined;
  const hi = isDate(max) ? max : undefined;
  const okDay = (d: string) => (!lo || d >= lo) && (!hi || d <= hi);
  const clamp = (d: string) => (lo && d < lo ? lo : hi && d > hi ? hi : d);

  const close = (refocus = true) => {
    setOpen(false);
    setHover(undefined);
    if (refocus) trigger.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) close(false);
    };
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open]);

  useEffect(() => {
    if (open && nav > 0) root.current?.querySelector<HTMLButtonElement>(`button[data-date="${focus}"]`)?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nav]);

  const openPanel = () => {
    const f = clamp(isDate(start) ? start : initial);
    setFocus(f);
    setView(initialViewMonth(start, initialMonth, min, localToday()));
    setOpen(true);
    setNav((n) => n + 1);
  };

  const pick = (d: string) => {
    if (!okDay(d)) return;
    if (picking && d >= start) {
      onChange(start, d);
      track("date_range_picked");
      close();
    } else onChange(d, "");
  };

  const moveFocus = (d: string) => {
    const f = clamp(d);
    setFocus(f);
    if (monthOf(f) < view) setView(monthOf(f));
    else if (monthOf(f) > addMonths(view, months - 1)) setView(addMonths(monthOf(f), -(months - 1)));
    setNav((n) => n + 1);
  };

  const onKey = (e: React.KeyboardEvent, d: string) => {
    const step: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7, Home: -weekday(d), End: 6 - weekday(d) };
    if (e.key in step) {
      e.preventDefault();
      moveFocus(addDays(d, step[e.key]));
    } else if (e.key === "PageUp" || e.key === "PageDown") {
      e.preventDefault();
      const m = addMonths(monthOf(d), e.key === "PageUp" ? -1 : 1);
      moveFocus(`${m}-${pad(Math.min(Number(d.slice(8)), daysIn(m)))}`);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  };

  const previewEnd = picking ? (hover && hover >= start ? hover : start) : isDate(end) ? end : undefined;
  const inRange = (d: string) => isDate(start) && !!previewEnd && d >= start && d <= previewEnd;

  const text = shortRange(start, end);
  return (
    <div className="daterange" ref={root}>
      <button
        type="button"
        id={id}
        ref={trigger}
        className="secondary daterange-trigger"
        aria-label={`${label}, ${text || "not set"}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={() => (open ? close(false) : openPanel())}
      >
        {text || "Choose dates"}
      </button>
      {open && (
        <div id={panelId} className="daterange-panel" role="dialog" aria-label={`${label}: choose dates`} onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), close())}>
          <p className="muted daterange-help" role="status">
            {picking ? "Pick the last day" : isDate(start) ? `${text}. Change dates` : "Pick the first day"}
          </p>
          {!isDate(start) && isDate(suggestStart) && okDay(suggestStart) && (
            <button
              type="button"
              className="secondary small daterange-suggest"
              onClick={() => {
                onChange(suggestStart, "");
                setFocus(suggestStart);
                setView(monthOf(suggestStart));
              }}
            >
              Start on {fmtDate(suggestStart)}
            </button>
          )}
          <div className="daterange-months">
            {Array.from({ length: months }, (_, i) => {
              const ym = addMonths(view, i);
              const lead = weekday(`${ym}-01`);
              return (
                <div key={ym} className="daterange-month">
                  <div className="daterange-head">
                    {i === 0 ? (
                      <button type="button" className="secondary small" aria-label="Previous month" onClick={() => setView(addMonths(view, -1))}>
                        ‹
                      </button>
                    ) : (
                      <span />
                    )}
                    <strong aria-live="polite">{monthTitle(ym)}</strong>
                    {i === months - 1 ? (
                      <button type="button" className="secondary small" aria-label="Next month" onClick={() => setView(addMonths(view, 1))}>
                        ›
                      </button>
                    ) : (
                      <span />
                    )}
                  </div>
                  <div className="daterange-grid" role="grid" aria-label={monthTitle(ym)}>
                    <div role="row" className="daterange-row">
                      {WEEKDAYS.map((w) => (
                        <span key={w} role="columnheader" className="daterange-dow">
                          {w}
                        </span>
                      ))}
                    </div>
                    <div className="daterange-days">
                      {Array.from({ length: lead }, (_, k) => (
                        <span key={`b${k}`} />
                      ))}
                      {Array.from({ length: daysIn(ym) }, (_, k) => {
                        const d = `${ym}-${pad(k + 1)}`;
                        const edge = d === start || d === end;
                        return (
                          <button
                            key={d}
                            type="button"
                            role="gridcell"
                            data-date={d}
                            className={`daterange-day${inRange(d) ? " in" : ""}${edge ? " edge" : ""}${d === localToday() ? " today" : ""}`}
                            tabIndex={d === focus ? 0 : -1}
                            disabled={!okDay(d)}
                            aria-selected={inRange(d)}
                            aria-label={`${fmtDate(d)}${d === start ? ", start" : d === end ? ", end" : ""}`}
                            onClick={() => pick(d)}
                            onMouseEnter={() => setHover(d)}
                            onFocus={() => setFocus(d)}
                            onKeyDown={(e) => onKey(e, d)}
                          >
                            {k + 1}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
          <div className="row">
            <button
              type="button"
              className="secondary small"
              onClick={() => {
                onChange("", "");
                setHover(undefined);
              }}
            >
              Clear dates
            </button>
            <button type="button" className="small" onClick={() => close()}>
              Done
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
