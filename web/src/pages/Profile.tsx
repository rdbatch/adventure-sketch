import { useState } from "react";
import { api } from "../api/api";
import { errorMessage } from "../api/client";
import { logout } from "../auth/auth";
import { countryOptions, useCountries } from "../lib/countries";
import { HomeCityPicker } from "../HomeCity";
import { Banner, Empty, EntityForm, Loading, useLoad } from "../ui";

export function Profile() {
  const countries = useCountries();
  const me = useLoad(api.me, []);
  const comps = useLoad(api.companions, []);
  const addedBy = useLoad(api.addedBy, []);
  const [msg, setMsg] = useState<{ kind: "error" | "info"; text: string }>();
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [email, setEmail] = useState("");

  const run = async (fn: () => Promise<unknown>, after: () => Promise<unknown> | void, ok?: string) => {
    try {
      await fn();
      await after();
      setMsg(ok ? { kind: "info", text: ok } : undefined);
    } catch (e) {
      setMsg({ kind: "error", text: errorMessage(e) });
    }
  };

  if (me.loading && !me.data) return <Loading />;
  if (me.error) return <Banner>{me.error}</Banner>;
  const u = me.data!;
  return (
    <div className="stack">
      <h2>Profile</h2>
      <p className="muted">{u.email}</p>
      {msg && <Banner kind={msg.kind}>{msg.text}</Banner>}

      <section>
        <h3>About you</h3>
        <EntityForm
          initial={{ displayName: u.displayName, homeCountry: u.homeCountry }}
          fields={[
            { key: "displayName", label: "Display name" },
            { key: "homeCountry", label: "Home country", type: "select", options: countryOptions(countries) },
          ]}
          onSubmit={(v) => {
            const c = countries.find((x) => x.code === v.homeCountry);
            return run(
              () => api.updateMe({ displayName: v.displayName, ...(c ? { homeCountry: c.code, homeCurrency: c.currencies[0] } : {}) }),
              me.reload,
              "Saved.",
            );
          }}
        />
        {u.homeCurrency && <p className="muted">Home currency: {u.homeCurrency}</p>}
        <HomeCityPicker
          initial={u.homeCity ? `${u.homeCity.name}, ${u.homeCity.countryName}` : ""}
          onSaved={() => { setMsg({ kind: "info", text: "Home city saved." }); void me.reload(); }}
        />
      </section>

      <section>
        <h3>Travel companions</h3>
        <p className="muted">Companions are added as editors to every new trip you create, unless the trip is private. Existing trips are not changed.</p>
        {comps.data?.length === 0 && <Empty>No companions yet.</Empty>}
        <ul className="cards">
          {comps.data?.map((c) => (
            <li key={c.id} className="card row between">
              <span>
                {c.email} {c.status === "pending" && <span className="badge">waiting for sign-in</span>}
              </span>
              <button className="secondary small danger" onClick={() => void run(() => api.removeCompanion(c.id), comps.reload)}>
                Remove
              </button>
            </li>
          ))}
        </ul>
        <form
          className="form row"
          onSubmit={(e) => {
            e.preventDefault();
            if (email.trim()) void run(() => api.addCompanion(email.trim()), comps.reload, "Companion added.").then(() => setEmail(""));
          }}
        >
          <div className="field">
            <label htmlFor="comp-email">Companion email</label>
            <input id="comp-email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} maxLength={200} />
          </div>
          <button type="submit">Add companion</button>
        </form>
      </section>

      {addedBy.data && addedBy.data.length > 0 && (
        <section>
          <h3>People who add you to their trips</h3>
          <ul className="cards">
            {addedBy.data.map((a) => (
              <li key={a.ownerId} className="card row between">
                <span>{a.displayName || a.ownerId}</span>
                <button className="secondary small" onClick={() => void run(() => api.stopAutoAddBy(a.ownerId), addedBy.reload, "You will not be added to their new trips.")}>
                  Stop adding me
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section>
        <h3>Account</h3>
        <div className="row">
          <button className="secondary" onClick={logout}>Sign out</button>
        </div>
        {confirmDelete ? (
          <div className="banner error" role="alert">
            <span>This deletes your account and every trip you own. Other people lose access to those trips. It cannot be undone.</span>
            <button className="danger" onClick={() => void run(() => api.deleteMe(), () => logout())}>Yes, delete everything</button>
            <button className="secondary" onClick={() => setConfirmDelete(false)}>Keep my account</button>
          </div>
        ) : (
          <button className="danger" onClick={() => setConfirmDelete(true)}>Delete my account</button>
        )}
      </section>
    </div>
  );
}
