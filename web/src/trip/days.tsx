import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import type { S } from "../api/client";
import { dayParts, fmtDate, fmtLocal } from "../lib/dates";
import { BedDouble, Link2, Navigation, Sun } from "lucide-react";
import { MODE_ICON } from "./views";
import { dayEntryOrder, sortStops } from "../lib/trip";
import { Empty, SafeLink, Text } from "../ui";

// Day-by-day list and Today card. Cities are matched to a day inclusively
// (arrival <= day <= departure), so a travel day shows both cities.

type Role = "arriving" | "leaving" | "passing" | "staying";
export type DayStop = { stop: S["SharedStop"]; role: Role };

const ORDER: Record<Role, number> = { leaving: 0, staying: 1, passing: 1, arriving: 2 };

/** Every city on a date. A city with no dates never matches. A missing departure keeps the city open-ended. */
export function stopsOnDay(stops: S["SharedStop"][], date: string): DayStop[] {
  return sortStops(stops)
    .filter((s) => {
      const start = s.arrivalDate ?? s.departureDate;
      return !!start && start <= date && (!s.departureDate || date <= s.departureDate);
    })
    .map((stop) => {
      const arrives = stop.arrivalDate === date;
      const leaves = stop.departureDate === date;
      const role: Role = arrives && leaves ? "passing" : arrives ? "arriving" : leaves ? "leaving" : "staying";
      return { stop, role };
    })
    .sort((a, b) => ORDER[a.role] - ORDER[b.role]); // stable: leaving, then staying or passing, then arriving
}

const ROLE_TEXT: Record<Role, string> = { arriving: "arriving", leaving: "leaving", passing: "passing through", staying: "staying" };

/** Lodgings that cover a date, check-in and check-out days included, so a hotel change shows both. */
export function lodgingsOnDay(lodgings: S["SharedLodging"][], date: string) {
  return lodgings
    .filter((l) => l.checkInDate && l.checkInDate <= date && (!l.checkOutDate || date <= l.checkOutDate))
    .sort((a, b) => (a.checkInDate ?? "").localeCompare(b.checkInDate ?? ""));
}

const lodgingNote = (l: S["SharedLodging"], date: string) => (l.checkOutDate === date && l.checkInDate !== date ? "check out" : l.checkInDate === date ? "check in" : "");

/** Legs that depart or arrive on a date. Local times are read as written. */
export function legsOnDay(legs: S["SharedLeg"][], date: string) {
  return legs.filter((l) => l.departAt?.slice(0, 10) === date || l.arriveAt?.slice(0, 10) === date).sort((a, b) => (a.departAt ?? "").localeCompare(b.departAt ?? ""));
}

const cityHeading = (on: DayStop[]) => on.map((d) => d.stop.name).join(" → ");

function CityRoles({ on }: { on: DayStop[] }) {
  if (on.length < 2) return null;
  return (
    <ul className="plain muted" aria-label="Cities today">
      {on.map(({ stop, role }) => (
        <li key={stop.id}>
          {stop.name}: {ROLE_TEXT[role]}
        </li>
      ))}
    </ul>
  );
}

function Logistics({ lodgings, legs, stops, date, split }: { lodgings: S["SharedLodging"][]; legs: S["SharedLeg"][]; stops: S["SharedStop"][]; date: string; split: boolean }) {
  const city = (name?: string, id?: string) => name || stops.find((s) => s.id === id)?.name || "?";
  if (!lodgings.length && !legs.length) return null;
  return (
    <div className="logistics">
      {lodgings.map((l) => (
        <p key={l.id} className="muted">
          <BedDouble size={15} aria-hidden="true" />
          Stay: {l.name}
          {split && lodgingNote(l, date) ? ` (${lodgingNote(l, date)})` : ""}
        </p>
      ))}
      {legs.map((l) => {
        const Mode = MODE_ICON[l.mode ?? "other"] ?? Navigation;
        return (
        <p key={l.id} className="muted">
          <Mode size={15} aria-hidden="true" />
          Leg: {l.mode ?? "travel"} {city((l.from?.name ?? l.fromName), l.fromStopId)} to {city((l.to?.name ?? l.toName), l.toStopId)}
          {l.departAt?.slice(0, 10) === date && l.departAt ? `, departs ${fmtLocal(l.departAt)}` : ""}
          {l.arriveAt?.slice(0, 10) === date && l.arriveAt ? `, arrives ${fmtLocal(l.arriveAt)}` : ""}
        </p>
        );
      })}
    </div>
  );
}

export function DayList({
  days,
  dates,
  stops,
  lodgings = [],
  legs = [],
  todayDate,
  summaryHref,
  dayActions,
  entryActions,
}: {
  days: S["SharedDay"][];
  dates: string[];
  stops: S["SharedStop"][];
  lodgings?: S["SharedLodging"][];
  legs?: S["SharedLeg"][];
  todayDate?: string;
  /** Where cities are edited. Without it (shared view) the empty state names no link. */
  summaryHref?: string;
  dayActions?: (date: string, day?: S["SharedDay"]) => ReactNode;
  entryActions?: (date: string, e: S["SharedDayEntry"]) => ReactNode;
}) {
  // A travel day outside the city dates (a leg on the day before the first city) still gets its own day.
  const legDates = legs.flatMap((l) => [l.departAt?.slice(0, 10), l.arriveAt?.slice(0, 10)]).filter((d): d is string => !!d);
  const all = Array.from(new Set([...dates, ...days.map((d) => d.date), ...legDates])).sort();
  const undated = stops.filter((s) => !s.arrivalDate && !s.departureDate);
  const fix = summaryHref ? (
    <>
      {" "}
      <Link to={summaryHref}>Add dates on the Summary tab</Link>.
    </>
  ) : null;
  if (!all.length)
    return (
      <Empty>
        <strong>No days to show yet.</strong> Days appear once you add a start and end date to each city{summaryHref ? "" : " (the trip owner can do this)"}.{fix}
      </Empty>
    );
  return (
    <>
      {undated.length > 0 && (
        <p className="muted" role="note">
          {undated.length === stops.length
            ? "No city has dates yet, so days show no city. City names appear once each city has a start and end date."
            : `No dates yet for ${undated.map((s) => s.name).join(", ")}, so ${undated.length === 1 ? "it is" : "they are"} not on any day.`}
          {fix}
        </p>
      )}
      <ol className="days">
        {all.map((date) => {
          const day = days.find((d) => d.date === date);
          const isToday = date === todayDate;
          const on = stopsOnDay(stops, date);
          const stays = lodgingsOnDay(lodgings, date);
          const dayLegs = legsOnDay(legs, date);
          const p = dayParts(date);
          return (
            <li key={date} className={`card day${isToday ? " today" : ""}`} aria-current={isToday ? "date" : undefined} data-testid={isToday ? "today-day" : undefined}>
              <div className="day-date" aria-hidden="true">
                <span className="dow">{p.dow}</span>
                <span className="dnum">{p.day}</span>
                <span className="mon">{p.month}</span>
              </div>
              <div className="day-body">
              <h4>
                {fmtDate(date)}
                {isToday && <span className="badge today-badge">Today</span>}
                {on.length > 0 && <span className="muted"> · {cityHeading(on)}</span>}
                {on.length === 0 && dayLegs.length > 0 && <span className="muted"> · Travel day</span>}
              </h4>
              <CityRoles on={on} />
              <Logistics lodgings={stays} legs={dayLegs} stops={stops} date={date} split={on.length > 1 || stays.length > 1} />
              {day?.title && <p className="day-title">{day.title}</p>}
              <Text>{day?.note}</Text>
              {(day?.entries?.length ?? 0) > 0 && (
                <ul className="timeline">
                  {[...(day?.entries ?? [])].sort(dayEntryOrder).map((e) => (
                    <li key={e.id}>
                      <span className="time">{e.time ?? ""}</span>
                      <div className="entry-main">
                        <strong>{e.title}</strong>
                        {e.durationMin ? <span className="muted"> ({e.durationMin} min)</span> : null}
                        {e.url && <SafeLink url={e.url}><Link2 size={14} aria-hidden="true" /> Link</SafeLink>}
                        <Text>{e.notes}</Text>
                      </div>
                      {entryActions?.(date, e)}
                    </li>
                  ))}
                </ul>
              )}
              {dayActions?.(date, day)}
              </div>
            </li>
          );
        })}
      </ol>
    </>
  );
}

/**
 * The prominent "Today" card. Works for the member view and the shared view.
 * The API returns one stop and one lodging. Pass the trip's stops and lodgings to show every city on a boundary day.
 */
export function TodayCard({ today, stops, lodgings }: { today: S["TodayView"] | S["SharedTodayView"]; stops?: S["SharedStop"][]; lodgings?: S["SharedLodging"][] }) {
  const entries = [...(today.day?.entries ?? [])].sort(dayEntryOrder);
  const stateText =
    today.state === "before" ? "Your trip has not started yet." : today.state === "after" ? "This trip is over." : today.dayNumber ? `Day ${today.dayNumber}` : "";
  const on = stops ? stopsOnDay(stops, today.date) : [];
  const stays = lodgings ? lodgingsOnDay(lodgings, today.date) : [];
  const city: DayStop[] = on.length ? on : today.stop ? [{ stop: today.stop, role: "staying" }] : [];
  const lodgingList = stays.length ? stays : today.lodging ? [today.lodging] : [];
  return (
    <section className="today-card" aria-labelledby="today-h">
      <h3 id="today-h"><Sun size={20} aria-hidden="true" />Today · {fmtDate(today.date)}</h3>
      {stateText && <p className="muted">{stateText}</p>}
      {city.length === 1 && <p>You are in <strong>{city[0].stop.name}</strong>.</p>}
      {city.length > 1 && (
        <>
          <p>You are in <strong>{cityHeading(city)}</strong>.</p>
          <CityRoles on={city} />
        </>
      )}
      {lodgingList.map((l) => (
        <p key={l.id}>
          Staying at <strong>{l.name}</strong>
          {l.address ? `, ${l.address}` : ""}
          {lodgingList.length > 1 && lodgingNote(l, today.date) ? ` (${lodgingNote(l, today.date)})` : ""}.
        </p>
      ))}
      {today.day?.title && <p><strong>{today.day.title}</strong></p>}
      {entries.length ? (
        <ul className="plain">
          {entries.map((e) => (
            <li key={e.id}>
              <span className="time">{e.time ?? ""}</span> {e.title}
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">Nothing planned today.</p>
      )}
      {today.legs?.map((l) => (
        <p key={l.id}>
          Upcoming leg: {l.mode ?? "travel"} {(l.from?.name ?? l.fromName)} to {(l.to?.name ?? l.toName)}
          {l.departAt ? `, departs ${fmtLocal(l.departAt)}` : ""}
        </p>
      ))}
    </section>
  );
}
