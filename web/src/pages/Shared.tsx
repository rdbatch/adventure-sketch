import { useEffect } from "react";
import { useParams } from "react-router-dom";
import { api } from "../api/api";
import { fmtRange } from "../lib/dates";
import { sortStops } from "../lib/trip";
import { DestinationCards } from "../trip/Money";
import { DayList, TodayCard } from "../trip/days";
import { CityList, ItemGroups, ItemLine, LegList, LodgingList, StayByDay } from "../trip/views";
import { Banner, Empty, Loading, useLoad } from "../ui";
import { eachDay } from "../lib/dates";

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
  const today = useLoad(async () => (trip.data && has("days") ? api.sharedToday(token) : undefined), [trip.data]);
  const dest = useLoad(async () => (trip.data && has("destinations") ? api.sharedDestinations(token) : undefined), [trip.data]);

  if (trip.loading && !trip.data) return <Loading />;
  if (trip.error || !trip.data) return <Banner>This link does not work. It may have expired or been turned off.</Banner>;
  const t = trip.data;
  const stops = t.stops ?? [];
  const items = t.items ?? [];
  const todayDate = today.data?.state === "during" ? today.data.date : undefined;
  const showLists = has("lists") || has("skipped");
  const skipped = has("skipped") ? items.filter((i) => i.status === "skipped") : [];
  const active = has("lists") ? items.filter((i) => i.status !== "skipped") : [];
  const dates = t.startDate && t.endDate ? eachDay(t.startDate, t.endDate) : [];

  return (
    <div className="stack">
      <h2>{t.name}</h2>
      <p className="muted">{[fmtRange(t.startDate, t.endDate), "Read-only shared view"].filter(Boolean).join(" · ")}</p>

      {today.data && has("days") && <TodayCard today={today.data} stops={t.stops} lodgings={t.lodgings} />}

      {has("summary") && (
        <section>
          <h3>Cities</h3>
          <CityList stops={stops} />
          {has("lodging") && <StayByDay stops={stops} lodgings={t.lodgings ?? []} from={t.startDate} to={t.endDate} />}
        </section>
      )}

      {has("lodging") && (
        <section>
          <h3>Lodging</h3>
          <LodgingList lodgings={t.lodgings ?? []} stops={stops} />
        </section>
      )}

      {has("legs") && (
        <section>
          <h3>Travel</h3>
          <LegList legs={t.legs ?? []} />
        </section>
      )}

      {showLists && (
        <section>
          <h3>Lists</h3>
          {sortStops(stops).map((s) => {
            const mine = active.filter((i) => i.stopId === s.id);
            const mineSkipped = skipped.filter((i) => i.stopId === s.id);
            if (!mine.length && !mineSkipped.length) return null;
            return (
              <div key={s.id} className="card">
                <h4>{s.name}</h4>
                <ItemGroups items={mine} />
                {mineSkipped.length > 0 && (
                  <section aria-label="Skipped">
                    <h5>Skipped</h5>
                    <ul className="plain">
                      {mineSkipped.map((i) => (
                        <li key={i.id}><ItemLine item={i} /></li>
                      ))}
                    </ul>
                  </section>
                )}
              </div>
            );
          })}
          {!active.length && !skipped.length && <Empty>Nothing on the lists yet.</Empty>}
        </section>
      )}

      {has("days") && (
        <section>
          <h3>Day by day</h3>
          <DayList days={t.days ?? []} dates={dates} stops={stops} lodgings={t.lodgings ?? []} legs={t.legs ?? []} todayDate={todayDate} />
        </section>
      )}

      {has("destinations") && dest.data && (
        <section>
          <h3>Money</h3>
          <DestinationCards list={dest.data} />
        </section>
      )}
    </div>
  );
}
