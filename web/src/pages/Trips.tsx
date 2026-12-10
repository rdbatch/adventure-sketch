import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { ArrowLeft, CalendarDays, Compass, Lock, MapPin, Plus, Users } from "lucide-react";
import { api } from "../api/api";
import { errorMessage } from "../api/client";
import { fmtShortRange, tripWhen } from "../lib/dates";
import { Banner, EmptyState, hueOf, Loading, useLoad } from "../ui";

/** A trip's cover colours, stable per trip. */
export const coverStyle = (id: string): React.CSSProperties => {
  const h = hueOf(id);
  return { background: `linear-gradient(135deg, hsl(${h} 78% 56%) 0%, hsl(${(h + 48) % 360} 72% 52%) 100%)` };
};

export function TripList() {
  const { data, error, loading } = useLoad(api.trips, []);
  const items = data?.items ?? [];
  return (
    <div className="fade-in">
      <div className="page-head">
        <div>
          <h2>Your trips</h2>
          <p className="muted">Plan together, see the key facts, and share a read-only view.</p>
        </div>
        {items.length > 0 && <Link className="button" to="/trips/new"><Plus size={18} aria-hidden="true" />New trip</Link>}
      </div>
      {error && <Banner>{error}</Banner>}
      {loading && !data && <Loading what="Loading trips" />}
      {data && items.length === 0 && (
        <EmptyState icon={Compass} title="Start your first adventure" action={<Link className="button" to="/trips/new"><Plus size={18} aria-hidden="true" />New trip</Link>}>
          No trips yet. Create one to start planning.
        </EmptyState>
      )}
      {items.length > 0 && (
        <ul className="cards trip-grid">
          {items.map((t) => {
            const when = tripWhen(t.startDate, t.endDate);
            return (
              <li key={t.id} className="card trip-card">
                <div className="trip-cover" style={coverStyle(t.id)} aria-hidden="true">
                  <span className="cover-icon"><Compass size={26} strokeWidth={1.5} /></span>
                  {when && <span className="when">{when}</span>}
                </div>
                <div className="trip-body">
                  <h3>
                    <Link to={`/trips/${t.id}`}>{t.name}</Link>
                  </h3>
                  <div className="meta">
                    <span><CalendarDays size={15} aria-hidden="true" />{fmtShortRange(t.startDate, t.endDate) || "No dates yet"}</span>
                  </div>
                  {t.cities?.length ? (
                    <div className="meta"><span><MapPin size={15} aria-hidden="true" />{t.cities.join(" · ")}</span></div>
                  ) : null}
                  <div className="foot">
                    <span className="badge role">{t.role}</span>
                    {t.private && <span className="badge"><Lock size={11} aria-hidden="true" /> private</span>}
                  </div>
                </div>
              </li>
            );
          })}
          <li>
            <Link to="/trips/new" className="new-card" aria-label="Plan a new trip">
              <span>
                <span className="plus" aria-hidden="true"><Plus size={22} /></span>
              </span>
              <span>Plan a new trip</span>
            </Link>
          </li>
        </ul>
      )}
    </div>
  );
}

export function CreateTrip() {
  const nav = useNavigate();
  const [name, setName] = useState("");
  const [priv, setPriv] = useState(false);
  const [err, setErr] = useState<string>();
  const [busy, setBusy] = useState(false);
  const { data: companions } = useLoad(api.companions, []);
  const count = companions?.length ?? 0;
  return (
    <div className="narrow fade-in">
      <Link className="back" to="/"><ArrowLeft size={16} aria-hidden="true" />All trips</Link>
      <form
        className="panel form"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          try {
            const t = await api.createTrip({ name: name.trim(), private: priv });
            nav(`/trips/${t.id}`);
          } catch (x) {
            setErr(errorMessage(x));
            setBusy(false);
          }
        }}
      >
        <h2>New trip</h2>
        {err && <Banner>{err}</Banner>}
        <div className="field wide">
          <label htmlFor="trip-name">Trip name</label>
          <input id="trip-name" required maxLength={200} value={name} placeholder="Summer in Portugal" onChange={(e) => setName(e.target.value)} autoFocus />
          <small className="muted">Everything else is optional. You can add cities and dates later.</small>
        </div>
        <label className="switch">
          <input type="checkbox" checked={priv} onChange={(e) => setPriv(e.target.checked)} />
          <span className="switch-text">
            <span>Private trip</span>
          </span>
        </label>
        <p className="muted row" role="note">
          <Users size={16} aria-hidden="true" />
          <span>
            {priv
              ? "Private: your travel companions will not be added."
              : count > 0
                ? `Your ${count} travel companion${count === 1 ? "" : "s"} will be added as editors.`
                : "Your travel companions will be added as editors. You have none yet."}{" "}
            <Link to="/profile">Manage companions</Link>
          </span>
        </p>
        <button type="submit" disabled={busy || !name.trim()}>
          Create trip
        </button>
      </form>
    </div>
  );
}
