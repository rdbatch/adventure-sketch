import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, NavLink, useParams } from "react-router-dom";
import { api } from "../api/api";
import { ApiError, errorMessage, type S } from "../api/client";
import type { Detail } from "../api/types";
import { TripContext, type TripCtx } from "../trip/context";
import { Legs, Lodging } from "../trip/LodgingLegs";
import { Lists } from "../trip/Lists";
import { Plan } from "../trip/Plan";
import { Sharing } from "../trip/Sharing";
import { Summary } from "../trip/Summary";
import { TodayCard } from "../trip/days";
import { Avatar, Banner, Loading } from "../ui";
import { ArrowLeft, BedDouble, CalendarDays, LayoutDashboard, ListChecks, Lock, MapPin, Moon, Route, Share2 } from "lucide-react";
import { fmtShortRange, nights, tripWhen } from "../lib/dates";
import { sortStops } from "../lib/trip";
import { coverStyle } from "../trip/cover";

const TABS = [
  { id: "summary", label: "Summary", icon: LayoutDashboard, el: <Summary /> },
  { id: "lists", label: "Lists", icon: ListChecks, el: <Lists /> },
  { id: "lodging", label: "Lodging", icon: BedDouble, el: <Lodging /> },
  { id: "travel", label: "Travel", icon: Route, el: <Legs /> },
  { id: "plan", label: "Day by day", icon: CalendarDays, el: <Plan /> },
  { id: "sharing", label: "Sharing", icon: Share2, el: <Sharing /> },
];

function Hero({ trip }: { trip: Detail }) {
  const stops = sortStops(trip.stops ?? []);
  const n = nights(trip.startDate, trip.endDate);
  const when = tripWhen(trip.startDate, trip.endDate);
  const members = (trip.members ?? []).map((m) => ({ name: m.displayName || m.email || m.id, src: m.pictureUrl }));
  const people = members.map((m) => m.name);
  return (
    <header className="hero" style={coverStyle(trip.id, trip.coverColors)}>
      <Link className="back" to="/"><ArrowLeft size={16} aria-hidden="true" />All trips</Link>
      <h2>{trip.name}</h2>
      <div className="hero-row">
        <div className="meta">
          <span><CalendarDays size={16} aria-hidden="true" />{fmtShortRange(trip.startDate, trip.endDate) || "No dates yet"}</span>
          {n ? <span><Moon size={16} aria-hidden="true" />{n} night{n === 1 ? "" : "s"}</span> : null}
          {stops.length > 0 && <span><MapPin size={16} aria-hidden="true" />{stops.length} {stops.length === 1 ? "city" : "cities"}</span>}
          {when && <span className="chip">{when}</span>}
          {trip.private && <span className="chip"><Lock size={13} aria-hidden="true" />Private</span>}
        </div>
        {people.length > 0 && (
          <div className="avatars" title={people.join(", ")} aria-label={`${people.length} ${people.length === 1 ? "person" : "people"} on this trip`} role="img">
            {members.slice(0, 5).map((p, i) => <Avatar key={i} name={p.name} src={p.src} />)}
          </div>
        )}
      </div>
    </header>
  );
}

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
      <Hero trip={trip} />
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
            <t.icon size={16} aria-hidden="true" />
            {t.label}
          </NavLink>
        ))}
      </nav>
      <div role="region" aria-label={active.label} className="fade-in" key={active.id}>{active.el}</div>
    </TripContext.Provider>
  );
}
