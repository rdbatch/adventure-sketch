import { useState, type ReactNode } from "react";
import { BedDouble, Bus, CalendarDays, Car, Check, Clock, Link2, MapPin, Navigation, Plane, Shapes, Ship, Ticket, TrainFront, TramFront, UtensilsCrossed, type LucideIcon } from "lucide-react";
import type { S } from "../api/client";
import { config } from "../config";
import { eachDay, fmtDate, fmtRange, nights } from "../lib/dates";
import { CATEGORIES, lodgingForDate, sortStops, STATUS_LABEL, stopForDate } from "../lib/trip";
import { useCountries } from "../lib/countries";
import { Empty, SafeLink, Text } from "../ui";

// Read-only building blocks shared by the member workspace and the public /s/<token> page.
// Every string is rendered as React text, never as HTML.

type CityStop = S["SharedStop"];

export const MODE_ICON: Record<string, LucideIcon> = { flight: Plane, train: TrainFront, ferry: Ship, bus: Bus, car: Car, other: Navigation };
export const CATEGORY_ICON: Record<string, LucideIcon> = { place: MapPin, activity: Ticket, food_drink: UtensilsCrossed, transit: TramFront, other: Shapes };

/** A small country flag from the API. Falls back to the emoji flag if the image is missing or fails. */
export function Flag({ country }: { country?: string }) {
  const [bad, setBad] = useState(false);
  if (!country || !/^[A-Z]{2}$/.test(country)) return null;
  if (bad) return <span aria-hidden="true">{String.fromCodePoint(...[...country].map((c) => 0x1f1a5 + c.charCodeAt(0)))} </span>;
  return <img className="flag-sm" src={`${config.apiBase}/meta/flags/${country}.svg`} alt="" width={22} height={15} loading="lazy" onError={() => setBad(true)} />;
}

export function CityList({ stops, actions, facts }: { stops: CityStop[]; actions?: (s: CityStop) => ReactNode; facts?: (s: CityStop) => ReactNode }) {
  const countries = useCountries();
  const countryName = (code?: string) => countries.find((c) => c.code === code)?.name ?? code;
  if (!stops.length) return <Empty>No cities yet.</Empty>;
  const n = (s: CityStop) => nights(s.arrivalDate, s.departureDate);
  return (
    <ol className="cards route">
      {sortStops(stops).map((s, i) => (
        <li key={s.id} className="card entity">
          <span className="lead num" aria-hidden="true">{i + 1}</span>
          <div className="entity-body">
            <h4>{s.name}</h4>
            <div className="meta">
              {s.country && <span><Flag country={s.country} />{countryName(s.country)}</span>}
              {(s.arrivalDate || s.departureDate) && <span><CalendarDays size={15} aria-hidden="true" />{fmtRange(s.arrivalDate, s.departureDate)}</span>}
              {n(s) ? <span className="chip">{n(s)} night{n(s) === 1 ? "" : "s"}</span> : null}
            </div>
          </div>
          {facts && <div className="entity-extra">{facts(s)}</div>}
          {s.notes && <div className="entity-extra"><Text>{s.notes}</Text></div>}
          {actions?.(s)}
        </li>
      ))}
    </ol>
  );
}

export function LodgingList({ lodgings, stops, actions, emptyAction }: { lodgings: S["SharedLodging"][]; stops: S["SharedStop"][]; actions?: (l: S["SharedLodging"]) => ReactNode; emptyAction?: ReactNode }) {
  if (!lodgings.length) return <Empty>No lodging yet. {emptyAction}</Empty>;
  const sorted = [...lodgings].sort((a, b) => (a.checkInDate ?? "9999").localeCompare(b.checkInDate ?? "9999"));
  return (
    <ul className="cards">
      {sorted.map((l) => {
        const n = nights(l.checkInDate, l.checkOutDate);
        const city = stops.find((s) => s.id === l.stopId)?.name;
        return (
          <li key={l.id} className="card entity">
            <span className="lead lodge" aria-hidden="true"><BedDouble size={20} /></span>
            <div className="entity-body">
              <h4>{l.name}</h4>
              <div className="meta">
                {city && <span><MapPin size={15} aria-hidden="true" />{city}</span>}
                {(l.checkInDate || l.checkOutDate) && <span><CalendarDays size={15} aria-hidden="true" />{fmtRange(l.checkInDate, l.checkOutDate)}</span>}
                {n ? <span className="chip">{n} night{n === 1 ? "" : "s"}</span> : null}
              </div>
              {(l.checkInTime || l.checkOutTime) && (
                <div className="meta">
                  <span>
                    <Clock size={15} aria-hidden="true" />
                    {l.checkInTime && `Check in ${l.checkInTime}`}
                    {l.checkInTime && l.checkOutTime && " · "}
                    {l.checkOutTime && `Check out ${l.checkOutTime}`}
                  </span>
                </div>
              )}
              <Text>{l.address}</Text>
              {l.url && <p><SafeLink url={l.url}>Link</SafeLink></p>}
              <Text>{l.notes}</Text>
            </div>
            {actions?.(l)}
          </li>
        );
      })}
    </ul>
  );
}

const timeOf = (dt?: string) => dt?.split("T")[1]?.slice(0, 5) ?? "";
const dateOf = (dt?: string) => (dt ? fmtDate(dt.split("T")[0]) : "");

export function LegList({ legs, actions, emptyAction }: { legs: S["SharedLeg"][]; actions?: (l: S["SharedLeg"]) => ReactNode; emptyAction?: ReactNode }) {
  if (!legs.length) return <Empty>No travel legs yet. {emptyAction}</Empty>;
  const sorted = [...legs].sort((a, b) => (a.departAt ?? "9999").localeCompare(b.departAt ?? "9999"));
  return (
    <ul className="cards">
      {sorted.map((l) => {
        const Mode = MODE_ICON[l.mode ?? "other"] ?? Navigation;
        return (
          <li key={l.id} className="card entity">
            <span className="lead go" aria-hidden="true"><Mode size={20} /></span>
            <div className="entity-body">
              <h4>
                {(l.mode ?? "other").replace(/^./, (c) => c.toUpperCase())}: {(l.from?.name ?? l.fromName) || "?"} to {(l.to?.name ?? l.toName) || "?"}
              </h4>
              {(l.carrier || l.number) && <div className="meta"><span>{[l.carrier, l.number].filter(Boolean).join(" ")}</span></div>}
              {(l.departAt || l.arriveAt) && (
                <div className="leg-times">
                  <div className="t">
                    <small>Departs</small>
                    <b>{timeOf(l.departAt) || "–"}</b>
                    <span className="muted">{dateOf(l.departAt)}</span>
                  </div>
                  <span className="line" aria-hidden="true"><Mode size={16} /></span>
                  <div className="t">
                    <small>Arrives</small>
                    <b>{timeOf(l.arriveAt) || "–"}</b>
                    <span className="muted">{dateOf(l.arriveAt)}</span>
                  </div>
                </div>
              )}
              <Text>{l.notes}</Text>
            </div>
            {actions?.(l)}
          </li>
        );
      })}
    </ul>
  );
}

const legFrom = (l: S["SharedLeg"]) => (l.from?.name ?? l.fromName) || "?";
const legTo = (l: S["SharedLeg"]) => (l.to?.name ?? l.toName) || "?";

/** A leg as a small pill: mode icon and "From → To". */
export function LegPill({ leg }: { leg: S["SharedLeg"] }) {
  const Mode = MODE_ICON[leg.mode ?? "other"] ?? Navigation;
  const time = timeOf(leg.departAt);
  return (
    <span className="leg-pill" title={time ? `Departs ${time}` : undefined}>
      <Mode size={13} aria-hidden="true" />
      <span className="sr-only">{leg.mode ?? "travel"}: </span>
      {legFrom(leg)} → {legTo(leg)}
    </span>
  );
}

/** The legs to show on a day: by departure date, or by arrival date when the departure is outside the table. */
function legsForDay(legs: S["SharedLeg"][], date: string, from: string, to: string) {
  return legs
    .filter((l) => {
      const d = l.departAt?.slice(0, 10);
      const a = l.arriveAt?.slice(0, 10);
      return d === date || (a === date && (!d || d < from || d > to));
    })
    .sort((x, y) => (x.departAt ?? "").localeCompare(y.departAt ?? ""));
}

export function StayByDay({ stops, lodgings, legs = [], from, to, emptyAction }: { stops: S["SharedStop"][]; lodgings: S["SharedLodging"][]; legs?: S["SharedLeg"][]; from?: string; to?: string; emptyAction?: ReactNode }) {
  if (!from || !to || to < from) return <Empty>Add trip dates to see your lodging for each day. {emptyAction}</Empty>;
  return (
    <div className="tablewrap">
      <table className="stay">
        <caption className="sr-only">Lodging for each day</caption>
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
              <th scope="row">
                <span className="day-cell">
                  {fmtDate(d)}
                  {legsForDay(legs, d, from, to).map((l) => <LegPill key={l.id} leg={l} />)}
                </span>
              </th>
              <td>{stopForDate(stops, d)?.name ?? ""}</td>
              <td>{lodgingForDate(lodgings, d)?.name ?? <span className="muted">—</span>}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** One list item. With `onToggle`, the status circle is a button that marks the item done or not done. */
export function ItemLine({ item, actions, onToggle }: { item: S["SharedItem"]; actions?: ReactNode; onToggle?: () => void }) {
  const status = item.status ?? "idea";
  const done = status === "done";
  const dot = `done-dot${done ? " on" : ""}${status === "skipped" ? " skip" : ""}`;
  return (
    <div className="item">
      {onToggle && status !== "skipped" ? (
        <button type="button" className={`icon-btn ${dot}`} aria-label={done ? "Not done" : "Mark done"} data-tip={done ? "Mark not done" : "Mark done"} aria-pressed={done} onClick={onToggle}>
          <Check size={13} strokeWidth={3} aria-hidden="true" />
        </button>
      ) : (
        <span className={dot} aria-hidden="true"><Check size={13} strokeWidth={3} /></span>
      )}
      <div className="item-main">
        <div className="row wrap">
          <strong className={status === "skipped" ? "struck" : undefined}>{item.title}</strong>
          {status !== "idea" && <span className={`badge ${status}`}>{STATUS_LABEL[status]}</span>}
          {item.url && <SafeLink url={item.url}><Link2 size={14} aria-hidden="true" /> Link</SafeLink>}
        </div>
        {item.address && <p className="muted">{item.address}</p>}
        <Text>{item.notes}</Text>
        {item.skipReason && <p className="muted">Skipped: {item.skipReason}</p>}
      </div>
      {actions}
    </div>
  );
}

type Toggle = (i: S["SharedItem"]) => (() => void) | undefined;

/** `roots` are the items to list at the top; with none given, the items whose parent is `parent`. */
function Tree({ items, roots, parent, actions, toggle, depth }: { items: S["SharedItem"][]; roots?: S["SharedItem"][]; parent?: string; actions?: (i: S["SharedItem"]) => ReactNode; toggle?: Toggle; depth: number }) {
  const kids = (roots ?? items.filter((i) => (i.parentId ?? undefined) === parent)).sort((a, b) => (a.rank ?? "").localeCompare(b.rank ?? "") || a.id.localeCompare(b.id));
  if (!kids.length || depth > 6) return null;
  return (
    <ul className="tree">
      {kids.map((i) => (
        <li key={i.id}>
          <ItemLine item={i} actions={actions?.(i)} onToggle={toggle?.(i)} />
          <Tree items={items} parent={i.id} actions={actions} toggle={toggle} depth={depth + 1} />
        </li>
      ))}
    </ul>
  );
}

/** Items of one city grouped by the category of their top-level item, nested by parentId. Skipped items are shown by the caller. */
export function ItemGroups({ items, actions, toggle }: { items: S["SharedItem"][]; actions?: (i: S["SharedItem"]) => ReactNode; toggle?: Toggle }) {
  // Only top-level items pick a category group. A nested item stays under its parent whatever its own category.
  // An item whose parent is not in this list (skipped or not shared) is top-level.
  const ids = new Set(items.map((i) => i.id));
  const top = items.filter((i) => !i.parentId || !ids.has(i.parentId));
  return (
    <>
      {CATEGORIES.map((c) => {
        const inCat = top.filter((i) => (i.category ?? "other") === c.value);
        if (!inCat.length) return null;
        const Icon = CATEGORY_ICON[c.value] ?? Shapes;
        return (
          <section key={c.value} aria-label={c.label}>
            <h5><Icon size={14} aria-hidden="true" />{c.label}</h5>
            <Tree items={items} roots={inCat} actions={actions} toggle={toggle} depth={0} />
          </section>
        );
      })}
    </>
  );
}
