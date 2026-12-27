import { useRef, useState } from "react";
import { api } from "../api/api";
import { errorMessage } from "../api/client";
import { logout } from "../auth/auth";
import { countryOptions, useCountries } from "../lib/countries";
import { HomeCityPicker } from "../HomeCity";
import { MAX_PICTURE_INPUT, squareJpeg } from "../lib/picture";
import { Avatar, Banner, Empty, EntityForm, IconButton, Loading, SectionHead, useLoad } from "../ui";
import { Camera, LogOut, TriangleAlert, UserRound, Users, X } from "lucide-react";

export function Profile() {
  const countries = useCountries();
  const me = useLoad(api.me, []);
  const comps = useLoad(api.companions, []);
  const addedBy = useLoad(api.addedBy, []);
  const [msg, setMsg] = useState<{ kind: "error" | "info"; text: string }>();
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [email, setEmail] = useState("");
  const fileInput = useRef<HTMLInputElement>(null);

  const pick = async (file?: File) => {
    if (!file) return;
    if (!file.type.startsWith("image/")) return setMsg({ kind: "error", text: "Pick an image file." });
    if (file.size > MAX_PICTURE_INPUT) return setMsg({ kind: "error", text: "That file is too large." });
    await run(async () => api.setPicture(await squareJpeg(file)), me.reload, "Picture saved.");
  };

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
      <div className="profile-head">
        <Avatar name={u.displayName || u.email || u.id} size="lg" src={u.pictureUrl} />
        <div>
          <h2>Profile</h2>
          <p className="muted">{u.email}</p>
          <div className="pic-actions">
            <input ref={fileInput} type="file" accept="image/*" hidden aria-label="Profile picture file" onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; void pick(f); }} />
            <button type="button" className="secondary small" onClick={() => fileInput.current?.click()}><Camera size={15} aria-hidden="true" /> {u.pictureCustom ? "Change picture" : "Upload picture"}</button>
            {u.pictureCustom && <button type="button" className="secondary small" onClick={() => void run(api.deletePicture, me.reload, "Picture removed.")}>Remove picture</button>}
          </div>
        </div>
      </div>
      {msg && <Banner kind={msg.kind}>{msg.text}</Banner>}

      <section className="panel">
        <SectionHead icon={UserRound} title="About you" />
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
        <div style={{ maxWidth: 720, marginTop: "1rem" }}>
        <HomeCityPicker
          initial={u.homeCity ? `${u.homeCity.name}, ${u.homeCity.countryName}` : ""}
          onSaved={() => { setMsg({ kind: "info", text: "Home city saved." }); void me.reload(); }}
        />
        </div>
      </section>

      <section className="panel">
        <SectionHead icon={Users} title="Travel companions" count={comps.data?.length} />
        <p className="muted">Companions are added as editors to every new trip you create, unless the trip is private. Existing trips are not changed.</p>
        {comps.data?.length === 0 && <Empty>No companions yet.</Empty>}
        <ul className="cards">
          {comps.data?.map((c) => (
            <li key={c.id} className="person">
              <Avatar name={c.email} />
              <span className="who">
                <span>{c.email} {c.status === "pending" && <span className="badge">waiting for sign-in</span>}</span>
              </span>
              <IconButton icon={X} label="Remove" tone="danger" onClick={() => void run(() => api.removeCompanion(c.id), comps.reload)} />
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
        <section className="panel">
          <SectionHead icon={Users} title="People who add you to their trips" />
          <ul className="cards">
            {addedBy.data.map((a) => (
              <li key={a.ownerId} className="person">
                <Avatar name={a.displayName || a.ownerId} src={a.pictureUrl} />
                <span className="who">{a.displayName || a.ownerId}</span>
                <button className="secondary small" onClick={() => void run(() => api.stopAutoAddBy(a.ownerId), addedBy.reload, "You will not be added to their new trips.")}>
                  Stop adding me
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section className="panel danger-zone">
        <h3 className="title-icon"><TriangleAlert size={19} aria-hidden="true" />Account</h3>
        <div className="row wrap" style={{ marginBottom: ".75rem" }}>
          <button className="secondary" onClick={logout}><LogOut size={16} aria-hidden="true" />Sign out</button>
        </div>
        {confirmDelete ? (
          <div className="banner error" role="alert">
            <span>This deletes your account and every trip you own. Other people lose access to those trips. It cannot be undone.</span>
            <button className="danger solid" onClick={() => void run(() => api.deleteMe(), () => logout())}>Yes, delete everything</button>
            <button className="secondary" onClick={() => setConfirmDelete(false)}>Keep my account</button>
          </div>
        ) : (
          <button className="danger" onClick={() => setConfirmDelete(true)}>Delete my account</button>
        )}
      </section>
    </div>
  );
}
