import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "../api/api";
import { errorMessage, type S } from "../api/client";
import { fmtDate } from "../lib/dates";
import { SECTION_LABEL } from "../lib/trip";
import { Avatar, Banner, CopyButton, Empty, EntityForm, IconButton, Loading, SectionHead, useLoad } from "../ui";
import { Eye, Link2, Mail, TriangleAlert, Users, X } from "lucide-react";
import { useTrip } from "./context";

const SECTIONS = Object.keys(SECTION_LABEL) as S["Section"][];
const TRIP_SECTIONS = SECTIONS.filter((s) => !s.startsWith("briefing_"));
const BRIEFING_SECTIONS = SECTIONS.filter((s) => s.startsWith("briefing_"));
const shareUrl = (c: S["ShareLinkCreated"]) => c.url ?? `${window.location.origin}/s/${c.token}`;
const inviteUrl = (token: string) => `${window.location.origin}/invite/${token}`;

function Members() {
  const { trip, isOwner, mutate, reload } = useTrip();
  const members = trip.members ?? [];
  return (
    <section className="panel">
      <SectionHead icon={Users} title="Collaborators" count={members.length} />
      {members.length === 0 && <Empty>Only you so far.</Empty>}
      <ul className="cards">
        {members.map((m) => (
          <li key={m.id} className="person">
            <Avatar name={m.displayName || m.email || m.id} src={m.pictureUrl} />
            <span className="who">
              <strong>{m.displayName || m.email || m.id}</strong>
              {m.email && m.displayName ? <span className="muted"> {m.email}</span> : null}
              {m.status === "pending" && <span><span className="badge"> Waiting for first sign-in</span></span>}
            </span>
            {m.role === "owner" || !isOwner ? (
              <span className="badge role">{m.role}</span>
            ) : (
              <>
                <label>
                  <span className="sr-only">Role for {m.email || m.displayName}</span>
                  <select value={m.role} onChange={(e) => void mutate(() => api.updateMember(trip.id, m.id, e.target.value as "editor" | "viewer"))}>
                    <option value="editor">Editor</option>
                    <option value="viewer">Viewer</option>
                  </select>
                </label>
                <IconButton icon={X} label="Remove" tone="danger" onClick={() => window.confirm("Remove this person?") && void mutate(() => api.removeMember(trip.id, m.id))} />
              </>
            )}
          </li>
        ))}
      </ul>
      {isOwner && (
        <EntityForm
          fields={[
            { key: "email", label: "Add by email", required: true },
            { key: "role", label: "Role", type: "select", options: [{ value: "editor", label: "Editor" }, { value: "viewer", label: "Viewer" }] },
          ]}
          initial={{ role: "editor" }}
          submitLabel="Add person"
          onSubmit={async (v) => {
            await mutate(() => api.addMember(trip.id, { email: v.email, role: (v.role || "editor") as "editor" | "viewer" }));
            void reload();
          }}
        />
      )}
    </section>
  );
}

function Invites() {
  const { trip } = useTrip();
  const { data, error, loading, reload } = useLoad(() => api.invites(trip.id), [trip.id]);
  const [fresh, setFresh] = useState<string>();
  const [err, setErr] = useState<string>();
  return (
    <section className="panel">
      <SectionHead icon={Mail} title="Invite links" />
      <p className="muted">An invite link works once, for the email you enter, for 7 days.</p>
      {(err || error) && <Banner>{err || error}</Banner>}
      {loading && !data && <Loading />}
      <ul className="cards">
        {(data ?? []).map((i) => (
          <li key={i.id} className="person">
            <Avatar name={i.email} />
            <span className="who">
              <strong>{i.email}</strong>
              <span className="muted">{i.role} · expires {fmtDate(i.expiresAt.slice(0, 10))}</span>
            </span>
            <button
              className="secondary small danger"
              onClick={() => void api.revokeInvite(trip.id, i.id).then(reload, (e) => setErr(errorMessage(e)))}
            >
              Revoke
            </button>
          </li>
        ))}
      </ul>
      {fresh && (
        <div role="status" className="card fresh-link row wrap">
          <span>Invite link:</span> <code className="url">{fresh}</code> <CopyButton text={fresh} />
        </div>
      )}
      <EntityForm
        fields={[
          { key: "email", label: "Invite email", required: true },
          { key: "role", label: "Role", type: "select", options: [{ value: "editor", label: "Editor" }, { value: "viewer", label: "Viewer" }] },
        ]}
        initial={{ role: "editor" }}
        submitLabel="Create invite link"
        onSubmit={async (v) => {
          try {
            const inv = await api.createInvite(trip.id, { email: v.email, role: (v.role || "editor") as "editor" | "viewer" });
            if (inv.token) setFresh(inviteUrl(inv.token));
            await reload();
          } catch (e) {
            setErr(errorMessage(e));
          }
        }}
      />
    </section>
  );
}

function ShareLinks() {
  const { trip } = useTrip();
  const { data, error, loading, reload } = useLoad(() => api.shareLinks(trip.id), [trip.id]);
  const [sections, setSections] = useState<S["Section"][]>(["summary"]);
  const [label, setLabel] = useState("");
  const [expires, setExpires] = useState("");
  const [err, setErr] = useState<string>();
  // The server keeps only a hash of the token, so the link exists in the browser only until the next action.
  const [fresh, setFresh] = useState<string>();
  return (
    <section className="panel">
      <SectionHead icon={Link2} title="Share links" />
      <p className="muted">Anyone with a link can read the sections you choose, without signing in. Notes are shared exactly as written, so check them first.</p>
      {(err || error) && <Banner>{err || error}</Banner>}
      {loading && !data && <Loading />}
      {fresh && (
        <div role="status" className="card fresh-link">
          <p>
            <strong>Copy this link now. It will not be shown again.</strong>
          </p>
          <div className="row wrap">
            <code className="url">{fresh}</code>
            <CopyButton text={fresh} />
          </div>
        </div>
      )}
      {data && data.length === 0 && <Empty>No share links yet.</Empty>}
      <ul className="cards">
        {(data ?? []).map((l) => (
          <li key={l.id} className="card entity">
            <span className="lead" aria-hidden="true"><Eye size={19} /></span>
            <div className="entity-body">
              <h4>{l.label || "Share link"}</h4>
              <div className="meta">
                <span>Link ending in …{l.hint}</span>
                <span>{l.expiresAt ? `expires ${fmtDate(l.expiresAt.slice(0, 10))}` : "no expiry"}</span>
              </div>
              <div className="chips" style={{ marginTop: ".4rem" }}>
                {l.sections.map((s) => <span key={s} className="chip">{SECTION_LABEL[s]?.replace(/^Briefing: /, "") ?? s}</span>)}
              </div>
            </div>
            <div className="actions">
              <button className="secondary small danger" onClick={() => void api.revokeShareLink(trip.id, l.id).then(() => (setFresh(undefined), reload()), (e) => setErr(errorMessage(e)))}>
                Revoke
              </button>
            </div>
          </li>
        ))}
      </ul>
      <form
        className="form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!sections.length) return setErr("Pick at least one section to share.");
          try {
            const created = await api.createShareLink(trip.id, {
              sections,
              ...(label ? { label } : {}),
              ...(expires ? { expiresAt: `${expires}T23:59:59Z` } : {}),
            });
            setFresh(shareUrl(created));
            setErr(undefined);
            setLabel("");
            await reload();
          } catch (x) {
            setErr(errorMessage(x));
          }
        }}
      >
        {[
          ["Sections to share", TRIP_SECTIONS],
          ["Destination briefing for each city", BRIEFING_SECTIONS],
        ].map(([legend, list]) => (
          <fieldset key={legend as string}>
            <legend>{legend as string}</legend>
            <div className="chip-group">
              {(list as S["Section"][]).map((s) => (
                <label key={s} className="check">
                  <input type="checkbox" checked={sections.includes(s)} onChange={(e) => setSections((p) => (e.target.checked ? [...p, s] : p.filter((x) => x !== s)))} />{" "}
                  {SECTION_LABEL[s]}
                </label>
              ))}
            </div>
            {list === BRIEFING_SECTIONS && <small className="muted">Viewers see the saved research only. Opening the link never starts research.</small>}
          </fieldset>
        ))}
        <div className="field">
          <label htmlFor="sl-label">Label (only you see it)</label>
          <input id="sl-label" value={label} maxLength={200} onChange={(e) => setLabel(e.target.value)} />
        </div>
        <div className="field">
          <label htmlFor="sl-exp">Expires on (optional)</label>
          <input id="sl-exp" type="date" value={expires} onChange={(e) => setExpires(e.target.value)} />
        </div>
        <div><button type="submit"><Link2 size={16} aria-hidden="true" />Create share link</button></div>
      </form>
    </section>
  );
}

export function Sharing() {
  const { trip, isOwner, canEdit, mutate } = useTrip();
  const nav = useNavigate();
  return (
    <div className="stack">
      <Members />
      {isOwner && <Invites />}
      {canEdit ? <ShareLinks /> : <Empty>Viewers cannot create share links.</Empty>}
      <section className="panel danger-zone">
        <h3 className="title-icon"><TriangleAlert size={19} aria-hidden="true" />{isOwner ? "Delete trip" : "Leave trip"}</h3>
        <p className="muted">{isOwner ? "Deletes the trip and everything in it for every member." : "You lose access until someone adds you again."}</p>
        {isOwner ? (
          <button
            className="danger"
            onClick={async () => {
              if (window.confirm(`Delete "${trip.name}" for everyone? This cannot be undone.`) && (await mutate(() => api.deleteTrip(trip.id)))) nav("/");
            }}
          >
            Delete this trip
          </button>
        ) : (
          <button
            className="danger"
            onClick={async () => {
              if (window.confirm("Leave this trip?") && (await mutate(() => api.leaveTrip(trip.id)))) nav("/");
            }}
          >
            Leave this trip
          </button>
        )}
      </section>
    </div>
  );
}
