import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { api } from "../api/api";
import { errorMessage } from "../api/client";
import { fmtRange } from "../lib/dates";
import { Banner, Empty, Loading, useLoad } from "../ui";

export function TripList() {
  const { data, error, loading } = useLoad(api.trips, []);
  return (
    <div className="stack">
      <div className="row between">
        <h2>Your trips</h2>
        <Link className="button" to="/trips/new">New trip</Link>
      </div>
      {error && <Banner>{error}</Banner>}
      {loading && !data && <Loading what="Loading trips" />}
      {data && data.items.length === 0 && <Empty>No trips yet. Create one to start planning.</Empty>}
      <ul className="cards">
        {data?.items.map((t) => (
          <li key={t.id} className="card">
            <h3>
              <Link to={`/trips/${t.id}`}>{t.name}</Link>
            </h3>
            <p className="muted">
              {fmtRange(t.startDate, t.endDate) || "No dates yet"}
              {t.cities?.length ? ` · ${t.cities.join(", ")}` : ""}
            </p>
            <p>
              <span className="badge">{t.role}</span>
              {t.private && <span className="badge"> private</span>}
            </p>
          </li>
        ))}
      </ul>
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
    <form
      className="form"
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
      <div className="field">
        <label htmlFor="trip-name">Trip name</label>
        <input id="trip-name" required maxLength={200} value={name} onChange={(e) => setName(e.target.value)} autoFocus />
        <small className="muted">Everything else is optional. You can add cities and dates later.</small>
      </div>
      <label className="check">
        <input type="checkbox" checked={priv} onChange={(e) => setPriv(e.target.checked)} /> Private trip
      </label>
      <p className="muted" role="note">
        {priv
          ? "Private: your travel companions will not be added."
          : count > 0
            ? `Your ${count} travel companion${count === 1 ? "" : "s"} will be added as editors.`
            : "Your travel companions will be added as editors. You have none yet."}{" "}
        <Link to="/profile">Manage companions</Link>
      </p>
      <button type="submit" disabled={busy || !name.trim()}>
        Create trip
      </button>
    </form>
  );
}
