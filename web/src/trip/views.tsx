import type { ReactNode } from "react";
import type { S } from "../api/client";
import { eachDay, fmtDate, fmtLocal, fmtRange, nights } from "../lib/dates";
import { CATEGORIES, dayEntryOrder, lodgingForDate, sortStops, STATUS_LABEL, stopForDate } from "../lib/trip";
import { Empty, SafeLink, Text } from "../ui";

// Read-only building blocks shared by the member workspace and the public /s/<token> page.
// Every string is rendered as React text, never as HTML.

export function CityList({ stops, actions }: { stops: S["SharedStop"][]; actions?: (s: S["SharedStop"]) => ReactNode }) {
  if (!stops.length) return <Empty>No cities yet.</Empty>;
  return (
    <ol className="cards">
      {sortStops(stops).map((s) => (
        <li key={s.id} className="card">
          <h4>{s.name}</h4>
          <p className="muted">
            {[s.region, s.country].filter(Boolean).join(", ")}
            {s.country && (s.arrivalDate || s.departureDate) ? " · " : ""}
            {fmtRange(s.arrivalDate, s.departureDate)}
          </p>
          <Text>{s.notes}</Text>
          {actions?.(s)}
        </li>
      ))}
    </ol>
  );
}

export function LodgingList({ lodgings, stops, actions }: { lodgings: S["SharedLodging"][]; stops: S["SharedStop"][]; actions?: (l: S["SharedLodging"]) => ReactNode }) {
  if (!lodgings.length) return <Empty>No lodging yet.</Empty>;
  const sorted = [...lodgings].sort((a, b) => (a.checkInDate ?? "9999").localeCompare(b.checkInDate ?? "9999"));
  return (
    <ul className="cards">
      {sorted.map((l) => {
        const n = nights(l.checkInDate, l.checkOutDate);
        const city = stops.find((s) => s.id === l.stopId)?.name;
        return (
          <li key={l.id} className="card">
            <h4>{l.name}</h4>
            <p className="muted">
              {city && `${city} · `}
              {fmtRange(l.checkInDate, l.checkOutDate)}
              {n ? ` · ${n} night${n === 1 ? "" : "s"}` : ""}
            </p>
            <p className="muted">
              {l.checkInTime && `Check in ${l.checkInTime}`}
              {l.checkInTime && l.checkOutTime && " · "}
              {l.checkOutTime && `Check out ${l.checkOutTime}`}
            </p>
            <Text>{l.address}</Text>
            <SafeLink url={l.url}>Link</SafeLink>
            <Text>{l.notes}</Text>
            {actions?.(l)}
          </li>
        );
      })}
    </ul>
  );
}

export function LegList({ legs, actions }: { legs: S["SharedLeg"][]; actions?: (l: S["SharedLeg"]) => ReactNode }) {
  if (!legs.length) return <Empty>No travel legs yet.</Empty>;
  const sorted = [...legs].sort((a, b) => (a.departAt ?? "9999").localeCompare(b.departAt ?? "9999"));
  return (
    <ul className="cards">
      {sorted.map((l) => (
        <li key={l.id} className="card">
          <h4>
            {(l.mode ?? "other").replace(/^./, (c) => c.toUpperCase())}: {l.fromName || "?"} to {l.toName || "?"}
          </h4>
          <p className="muted">
            {[l.carrier, l.number].filter(Boolean).join(" ")}
            {(l.carrier || l.number) && l.departAt ? " · " : ""}
            {l.departAt && `Departs ${fmtLocal(l.departAt)}`}
            {l.arriveAt && ` · Arrives ${fmtLocal(l.arriveAt)}`}
          </p>
          <Text>{l.notes}</Text>
          {actions?.(l)}
        </li>
      ))}
    </ul>
  );
}

export function StayByDay({ stops, lodgings, from, to }: { stops: S["SharedStop"][]; lodgings: S["SharedLodging"][]; from?: string; to?: string }) {
  if (!from || !to || to < from) return <Empty>Add trip dates to see where you stay each day.</Empty>;
  return (
    <table className="stay">
      <caption className="sr-only">Where you stay each day</caption>
      <thead>
        <tr>
          <th scope="col">Day</th>
          <th scope="col">City</th>
          <th scope="col">Staying</th>
        </tr>
      </thead>
      <tbody>
        {eachDay(from, to).map((d) => (
          <tr key={d}>
            <th scope="row">{fmtDate(d)}</th>
            <td>{stopForDate(stops, d)?.name ?? ""}</td>
            <td>{lodgingForDate(lodgings, d)?.name ?? ""}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function ItemLine({ item, actions }: { item: S["SharedItem"]; actions?: ReactNode }) {
  const status = item.status ?? "idea";
  return (
    <div className="item">
      <div className="row wrap">
        <strong className={status === "skipped" ? "struck" : undefined}>{item.title}</strong>
        {status !== "idea" && <span className={`badge ${status}`}>{STATUS_LABEL[status]}</span>}
        <SafeLink url={item.url}>Link</SafeLink>
      </div>
      {item.address && <p className="muted">{item.address}</p>}
      <Text>{item.notes}</Text>
      {item.skipReason && <p className="muted">Skipped: {item.skipReason}</p>}
      {actions}
    </div>
  );
}

function Tree({ items, parent, actions, depth }: { items: S["SharedItem"][]; parent?: string; actions?: (i: S["SharedItem"]) => ReactNode; depth: number }) {
  const kids = items.filter((i) => (i.parentId ?? undefined) === parent).sort((a, b) => (a.rank ?? "").localeCompare(b.rank ?? "") || a.id.localeCompare(b.id));
  if (!kids.length || depth > 6) return null;
  return (
    <ul className="tree">
      {kids.map((i) => (
        <li key={i.id}>
          <ItemLine item={i} actions={actions?.(i)} />
          <Tree items={items} parent={i.id} actions={actions} depth={depth + 1} />
        </li>
      ))}
    </ul>
  );
}

/** Items of one city grouped by category, nested by parentId. Skipped items are shown by the caller. */
export function ItemGroups({ items, actions }: { items: S["SharedItem"][]; actions?: (i: S["SharedItem"]) => ReactNode }) {
  return (
    <>
      {CATEGORIES.map((c) => {
        const inCat = items.filter((i) => (i.category ?? "other") === c.value);
        const catIds = new Set(inCat.map((i) => i.id));
        // A child whose parent is in another list is shown at the top of its own category.
        const roots = inCat.map((i) => (i.parentId && catIds.has(i.parentId) ? i : { ...i, parentId: undefined }));
        if (!inCat.length) return null;
        return (
          <section key={c.value} aria-label={c.label}>
            <h5>{c.label}</h5>
            <Tree items={roots} actions={actions} depth={0} />
          </section>
        );
      })}
    </>
  );
}

export function DayList({
  days,
  dates,
  stops,
  todayDate,
  dayActions,
  entryActions,
}: {
  days: S["SharedDay"][];
  dates: string[];
  stops: S["SharedStop"][];
  todayDate?: string;
  dayActions?: (date: string, day?: S["SharedDay"]) => ReactNode;
  entryActions?: (date: string, e: S["SharedDayEntry"]) => ReactNode;
}) {
  const all = Array.from(new Set([...dates, ...days.map((d) => d.date)])).sort();
  if (!all.length) return <Empty>No days planned yet.</Empty>;
  return (
    <ol className="days">
      {all.map((date) => {
        const day = days.find((d) => d.date === date);
        const isToday = date === todayDate;
        const city = stopForDate(stops, date)?.name;
        return (
          <li key={date} className={`card day${isToday ? " today" : ""}`} aria-current={isToday ? "date" : undefined} data-testid={isToday ? "today-day" : undefined}>
            <h4>
              {fmtDate(date)}
              {isToday && <span className="badge today-badge">Today</span>}
              {city && <span className="muted"> · {city}</span>}
            </h4>
            {day?.title && <p><strong>{day.title}</strong></p>}
            <Text>{day?.note}</Text>
            <ul className="plain">
              {[...(day?.entries ?? [])].sort(dayEntryOrder).map((e) => (
                <li key={e.id}>
                  <span className="time">{e.time ?? ""}</span> <strong>{e.title}</strong>
                  {e.durationMin ? <span className="muted"> ({e.durationMin} min)</span> : null} <SafeLink url={e.url}>Link</SafeLink>
                  <Text>{e.notes}</Text>
                  {entryActions?.(date, e)}
                </li>
              ))}
            </ul>
            {dayActions?.(date, day)}
          </li>
        );
      })}
    </ol>
  );
}

/** The prominent "Today" card. Works for the member view and the shared view. */
export function TodayCard({ today }: { today: S["TodayView"] | S["SharedTodayView"] }) {
  const entries = [...(today.day?.entries ?? [])].sort(dayEntryOrder);
  const stateText =
    today.state === "before" ? "Your trip has not started yet." : today.state === "after" ? "This trip is over." : today.dayNumber ? `Day ${today.dayNumber}` : "";
  return (
    <section className="today-card" aria-labelledby="today-h">
      <h3 id="today-h">Today · {fmtDate(today.date)}</h3>
      {stateText && <p className="muted">{stateText}</p>}
      {today.stop && <p>You are in <strong>{today.stop.name}</strong>.</p>}
      {today.lodging && <p>Staying at <strong>{today.lodging.name}</strong>{today.lodging.address ? `, ${today.lodging.address}` : ""}.</p>}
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
          Upcoming leg: {l.mode ?? "travel"} {l.fromName} to {l.toName}
          {l.departAt ? `, departs ${fmtLocal(l.departAt)}` : ""}
        </p>
      ))}
    </section>
  );
}
