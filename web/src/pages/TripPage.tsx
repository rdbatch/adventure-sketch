import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, NavLink, useParams } from "react-router-dom";
import { api } from "../api/api";
import { ApiError, errorMessage, type S } from "../api/client";
import type { Detail } from "../api/types";
import { TripContext, type TripCtx } from "../trip/context";
import { Legs, Lodging } from "../trip/LodgingLegs";
import { Lists } from "../trip/Lists";
import { Money } from "../trip/Money";
import { Plan } from "../trip/Plan";
import { Sharing } from "../trip/Sharing";
import { Summary } from "../trip/Summary";
import { TodayCard } from "../trip/days";
import { Banner, Loading } from "../ui";

const TABS = [
  { id: "summary", label: "Summary", el: <Summary /> },
  { id: "lists", label: "Lists", el: <Lists /> },
  { id: "lodging", label: "Lodging", el: <Lodging /> },
  { id: "travel", label: "Travel", el: <Legs /> },
  { id: "plan", label: "Day by day", el: <Plan /> },
  { id: "money", label: "Money", el: <Money /> },
  { id: "sharing", label: "Sharing", el: <Sharing /> },
];

export function TripPage() {
  const { tripId = "", tab = "summary" } = useParams();
  const [trip, setTrip] = useState<Detail>();
  const [today, setToday] = useState<S["TodayView"]>();
  const [loadError, setLoadError] = useState<string>();
  const [notice, setNotice] = useState<{ kind: "conflict" | "error"; text: string }>();

  const load = useCallback(async () => {
    const t = (await api.trip(tripId)) as Detail;
    setTrip(t);
    setLoadError(undefined);
    // The Today card is a nicety: a failure here must not hide the trip.
    api.today(tripId).then(setToday, () => setToday(undefined));
  }, [tripId]);

  useEffect(() => {
    setTrip(undefined);
    load().catch((e) => setLoadError(errorMessage(e)));
  }, [load]);

  const ctx = useMemo<TripCtx | null>(() => {
    if (!trip) return null;
    return {
      trip,
      today,
      todayDate: today?.state === "during" ? today.date : undefined,
      canEdit: trip.role !== "viewer",
      isOwner: trip.role === "owner",
      reload: () => load().catch((e) => setLoadError(errorMessage(e))),
      mutate: async (fn) => {
        try {
          await fn();
        } catch (e) {
          if (e instanceof ApiError && e.status === 409) setNotice({ kind: "conflict", text: "Someone else changed this at the same time." });
          else setNotice({ kind: "error", text: errorMessage(e) });
          return false;
        }
        setNotice(undefined);
        await load().catch(() => undefined); // the trip may be gone after a delete or leave
        return true;
      },
    };
  }, [trip, today, load]);

  if (loadError) return <Banner>{loadError} <Link to="/">Back to trips</Link></Banner>;
  if (!trip || !ctx) return <Loading what="Loading trip" />;
  const active = TABS.find((t) => t.id === tab) ?? TABS[0];

  return (
    <TripContext.Provider value={ctx}>
      <p><Link to="/">All trips</Link></p>
      <h2>{trip.name}</h2>
      {notice?.kind === "conflict" ? (
        <Banner
          kind="warn"
          action={
            <button
              onClick={() => {
                setNotice(undefined);
                void load().catch((e) => setLoadError(errorMessage(e)));
              }}
            >
              Reload latest
            </button>
          }
        >
          {notice.text} Reload to see their changes, then make your change again.
        </Banner>
      ) : (
        notice && <Banner>{notice.text}</Banner>
      )}
      {today && today.state === "during" && <TodayCard today={today} stops={trip.stops} lodgings={trip.lodgings} />}
      <nav aria-label="Trip sections" className="tabs">
        {TABS.map((t) => (
          <NavLink key={t.id} to={`/trips/${tripId}/${t.id}`} className={t.id === active.id ? "active" : undefined} aria-current={t.id === active.id ? "page" : undefined}>
            {t.label}
          </NavLink>
        ))}
      </nav>
      <div role="region" aria-label={active.label}>{active.el}</div>
    </TripContext.Provider>
  );
}
