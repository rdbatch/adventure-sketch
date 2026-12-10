import { useEffect } from "react";
import { useParams } from "react-router-dom";
import { api } from "../api/api";
import type { S } from "../api/client";
import { fmtRange } from "../lib/dates";
import { layoutTrip } from "../lib/shareLayout";
import { useCountries } from "../lib/countries";
import { SHARED_BRIEFING_TITLE, SharedSectionContent } from "../trip/Briefing";
import { DayList, TodayCard } from "../trip/days";
import { ItemGroups, ItemLine, LegList, LodgingList } from "../trip/views";
import { Banner, Loading, Pane, Text, useLoad } from "../ui";
import { CalendarDays, Eye, MapPin } from "lucide-react";
import { fmtShortRange } from "../lib/dates";
import { coverStyle } from "../trip/cover";
import { Flag } from "../trip/views";

const BRIEFING_ORDER = ["transit", "airport", "crime", "plugs", "weather", "customs", "laws", "holidays", "dish"] as const;

function City({ stop, trip, briefing, first, todayDate }: { stop: S["SharedStop"]; trip: S["SharedTrip"]; briefing?: S["SharedBriefing"]; first: boolean; todayDate?: string }) {
  const countries = useCountries();
  const has = (s: string) => trip.sections.includes(s as never);
  const country = countries.find((c) => c.code === stop.country)?.name ?? stop.country;
  const items = (trip.items ?? []).filter((i) => i.stopId === stop.id);
  const active = has("lists") ? items.filter((i) => i.status !== "skipped") : [];
  const skipped = has("skipped") ? items.filter((i) => i.status === "skipped") : [];
  const days = has("days") ? (trip.days ?? []).filter((d) => d.stopId === stop.id) : [];
  const dayDates = new Set(days.map((d) => d.date));
  const lodgings = has("lodging") ? (trip.lodgings ?? []).filter((l) => l.stopId === stop.id) : [];
  const dayLegs = has("legs")
    ? (trip.legs ?? []).filter((l) => dayDates.has(l.departAt?.slice(0, 10) ?? "") || dayDates.has(l.arriveAt?.slice(0, 10) ?? ""))
    : [];
  const panes: { id: string; title: string; body: React.ReactNode; open?: boolean }[] = [];
  if (lodgings.length) panes.push({ id: "lodging", title: "Lodging", body: <LodgingList lodgings={lodgings} stops={[stop]} /> });
  if (active.length) panes.push({ id: "lists", title: "Lists", body: <ItemGroups items={active} /> });
  if (skipped.length)
    panes.push({
      id: "skipped",
      title: "Skipped",
      body: (
        <ul className="plain">
          {skipped.map((i) => (
            <li key={i.id}><ItemLine item={i} /></li>
          ))}
        </ul>
      ),
    });
  if (days.length)
    panes.push({ id: "days", title: "Day by day", open: days.some((d) => d.date === todayDate), body: <DayList days={days} dates={days.map((d) => d.date)} stops={[stop]} lodgings={lodgings} legs={dayLegs} todayDate={todayDate} /> });
  for (const k of BRIEFING_ORDER) {
    if (!has(`briefing_${k}`)) continue;
    const sec = (briefing?.sections as Record<string, S["BriefingSectionMeta"] & { data?: unknown }> | undefined)?.[k];
    panes.push({ id: k, title: SHARED_BRIEFING_TITLE[k], body: briefing?.needsCity ? <p className="muted">This city has no briefing yet.</p> : <SharedSectionContent id={k} sec={sec} /> });
  }
  return (
    <article className="city" aria-labelledby={`city-${stop.id}`}>
      <h3 id={`city-${stop.id}`} className="title-icon"><MapPin size={20} aria-hidden="true" />{stop.name}</h3>
      <p className="muted row wrap"><Flag country={stop.country} />{[country, fmtRange(stop.arrivalDate, stop.departureDate)].filter(Boolean).join(" · ")}</p>
      {has("summary") && <Text>{stop.notes}</Text>}
      {panes.map((p, i) => (
        <Pane key={`${p.id}-${!!p.open}`} id={p.id} title={p.title} defaultOpen={(first && i === 0) || p.open}>{p.body}</Pane>
      ))}
    </article>
  );
}

function Legs({ legs }: { legs: S["SharedLeg"][] }) {
  if (!legs.length) return null;
  return (
    <div className="between-legs" role="group" aria-label="Travel">
      <LegList legs={legs} />
    </div>
  );
}

/** Public read-only page. It shows only the sections the link lists, even if the response carried more. */
export function Shared() {
  const { token = "" } = useParams();

  useEffect(() => {
    // Keep the token out of Referer headers and search indexes. The host also sends the header for /s/*.
    const meta = [["referrer", "no-referrer"], ["robots", "noindex, nofollow"]].map(([name, content]) => {
      const m = document.createElement("meta");
      m.name = name;
      m.content = content;
      document.head.appendChild(m);
      return m;
    });
    return () => meta.forEach((m) => m.remove());
  }, []);

  const trip = useLoad(() => api.shared(token), [token]);
  const sections = trip.data?.sections ?? [];
  const has = (s: string) => sections.includes(s as never);
  const hasBriefing = sections.some((s) => s.startsWith("briefing_"));
  const today = useLoad(async () => (trip.data && has("days") ? api.sharedToday(token) : undefined), [trip.data]);
  const briefing = useLoad(async () => (trip.data && hasBriefing ? api.sharedBriefing(token) : undefined), [trip.data]);

  if (trip.loading && !trip.data) return <Loading />;
  if (trip.error || !trip.data) return <Banner>This link does not work. It may have expired or been turned off.</Banner>;
  const t = trip.data;
  const { before, after } = layoutTrip(t.stops ?? [], has("legs") ? (t.legs ?? []) : []);
  const showLegs = has("legs");
  const todayDate = today.data?.state === "during" ? today.data.date : undefined;
  const orphanDays = has("days") ? (t.days ?? []).filter((d) => !(t.stops ?? []).some((s) => s.id === d.stopId)) : [];

  return (
    <div className="stack share">
      <header className="hero share-hero" style={coverStyle(token, t.coverColors)}>
        <h2>{t.name}</h2>
        <div className="meta">
          {has("summary") && (t.startDate || t.endDate) && <span><CalendarDays size={16} aria-hidden="true" />{fmtShortRange(t.startDate, t.endDate)}</span>}
          <span className="chip shared-badge"><Eye size={14} aria-hidden="true" />Read-only shared view</span>
        </div>
      </header>

      {today.data && has("days") && <TodayCard today={today.data} stops={t.stops} lodgings={t.lodgings} />}
      {hasBriefing && briefing.error && <Banner kind="warn">The destination briefing could not be loaded.</Banner>}

      {before.map(({ stop, legs }, i) => (
        <div key={stop!.id} className="stack">
          {showLegs && <Legs legs={legs} />}
          <City stop={stop!} trip={t} briefing={briefing.data?.find((b) => b.stopId === stop!.id)} first={i === 0} todayDate={todayDate} />
        </div>
      ))}
      {showLegs && <Legs legs={after} />}
      {orphanDays.length > 0 && (
        <section>
          <h3>Other days</h3>
          <DayList days={orphanDays} dates={orphanDays.map((d) => d.date)} stops={t.stops ?? []} lodgings={t.lodgings ?? []} legs={t.legs ?? []} todayDate={todayDate} />
        </section>
      )}
      {before.length === 0 && !showLegs && <p className="empty">Nothing is shared on this link yet.</p>}
    </div>
  );
}
