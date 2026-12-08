import type { ReactNode } from "react";
import type { S } from "../api/client";
import { eachDay, fmtDate, fmtLocal, fmtRange, nights } from "../lib/dates";
import { CATEGORIES, lodgingForDate, sortStops, STATUS_LABEL, stopForDate } from "../lib/trip";
import { useCountries } from "../lib/countries";
import { Empty, SafeLink, Text } from "../ui";

// Read-only building blocks shared by the member workspace and the public /s/<token> page.
// Every string is rendered as React text, never as HTML.

type CityStop = S["SharedStop"];

export function CityList({ stops, actions, facts }: { stops: CityStop[]; actions?: (s: CityStop) => ReactNode; facts?: (s: CityStop) => ReactNode }) {
  const countries = useCountries();
  const countryName = (code?: string) => countries.find((c) => c.code === code)?.name ?? code;
  if (!stops.length) return <Empty>No cities yet.</Empty>;
  return (
    <ol className="cards">
      {sortStops(stops).map((s) => (
        <li key={s.id} className="card">
          <h4>{s.name}</h4>
          <p className="muted">
            {countryName(s.country)}
            {s.country && (s.arrivalDate || s.departureDate) ? " · " : ""}
            {fmtRange(s.arrivalDate, s.departureDate)}
          </p>
          {facts?.(s)}
          <Text>{s.notes}</Text>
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

export function LegList({ legs, actions, emptyAction }: { legs: S["SharedLeg"][]; actions?: (l: S["SharedLeg"]) => ReactNode; emptyAction?: ReactNode }) {
  if (!legs.length) return <Empty>No travel legs yet. {emptyAction}</Empty>;
  const sorted = [...legs].sort((a, b) => (a.departAt ?? "9999").localeCompare(b.departAt ?? "9999"));
  return (
    <ul className="cards">
      {sorted.map((l) => (
        <li key={l.id} className="card">
          <h4>
            {(l.mode ?? "other").replace(/^./, (c) => c.toUpperCase())}: {(l.from?.name ?? l.fromName) || "?"} to {(l.to?.name ?? l.toName) || "?"}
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

export function StayByDay({ stops, lodgings, from, to, emptyAction }: { stops: S["SharedStop"][]; lodgings: S["SharedLodging"][]; from?: string; to?: string; emptyAction?: ReactNode }) {
  if (!from || !to || to < from) return <Empty>Add trip dates to see your lodging for each day. {emptyAction}</Empty>;
  return (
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
