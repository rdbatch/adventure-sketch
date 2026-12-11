import { useState } from "react";
import { api } from "../api/api";
import type { S } from "../api/client";
import type { Item, Stop } from "../api/types";
import { CATEGORIES, sortStops, STATUS_LABEL } from "../lib/trip";
import { EmptyState, EntityForm, IconButton, toBody, type FieldSpec } from "../ui";
import { Ban, CornerDownRight, ListChecks, MapPin, Pencil, Plus, Trash2, Undo2 } from "lucide-react";
import { Link } from "react-router-dom";
import { useTrip } from "./context";
import { ItemGroups, ItemLine } from "./views";

const itemFields: FieldSpec[] = [
  { key: "title", label: "Name", required: true },
  { key: "category", label: "Type", type: "select", options: CATEGORIES.map((c) => ({ value: c.value, label: c.label })) },
  { key: "status", label: "Status", type: "select", options: ["idea", "planned", "booked", "done", "skipped"].map((s) => ({ value: s, label: STATUS_LABEL[s] })) },
  { key: "address", label: "Address" },
  { key: "url", label: "Link", type: "url" },
  { key: "notes", label: "Notes", type: "textarea" },
];
const quickFields: FieldSpec[] = itemFields.slice(0, 2);

type Mode = { kind: "edit" | "skip" | "child"; id: string };

function StopList({ stop }: { stop: Stop }) {
  const { trip, canEdit, mutate } = useTrip();
  const [mode, setMode] = useState<Mode>();
  const [adding, setAdding] = useState(false);
  const all = (trip.items ?? []).filter((i) => i.stopId === stop.id);
  const active = all.filter((i) => i.status !== "skipped");
  const skipped = all.filter((i) => i.status === "skipped");
  const find = (id: string) => all.find((i) => i.id === id)!;
  const patch = (i: Item, body: Partial<S["ItemUpdate"]>) => mutate(() => api.updateItem(trip.id, stop.id, i.id, { ...body, version: i.version }));

  const toggle = (si: S["SharedItem"]) => {
    if (!canEdit) return undefined;
    const i = find(si.id);
    return () => void patch(i, { status: i.status === "done" ? "idea" : "done" });
  };

  const actions = (si: S["SharedItem"]) => {
    if (!canEdit) return null;
    const i = find(si.id);
    if (mode?.id === i.id && mode.kind === "edit")
      return (
        <EntityForm
          fields={itemFields}
          initial={i}
          onCancel={() => setMode(undefined)}
          onSubmit={async (v) => {
            if (await patch(i, toBody(v, { update: true, keep: ["category", "status"] }) as Partial<S["ItemUpdate"]>)) setMode(undefined);
          }}
        />
      );
    if (mode?.id === i.id && mode.kind === "skip")
      return (
        <EntityForm
          fields={[{ key: "skipReason", label: "Why skip it? (optional)" }]}
          submitLabel="Mark skipped"
          onCancel={() => setMode(undefined)}
          onSubmit={async (v) => {
            if (await patch(i, { status: "skipped", skipReason: v.skipReason })) setMode(undefined);
          }}
        />
      );
    if (mode?.id === i.id && mode.kind === "child")
      return (
        <EntityForm
          fields={quickFields}
          submitLabel="Add nested item"
          onCancel={() => setMode(undefined)}
          onSubmit={async (v) => {
            if (await mutate(() => api.createItem(trip.id, stop.id, { category: i.category, ...toBody(v), parentId: i.id } as S["ItemInput"]))) setMode(undefined);
          }}
        />
      );
    return (
      <div className="actions">
        {i.status === "skipped" ? (
          <IconButton icon={Undo2} label="Restore" onClick={() => void patch(i, { status: "idea", skipReason: "" })} />
        ) : (
          <IconButton icon={Ban} label="Skip" onClick={() => setMode({ kind: "skip", id: i.id })} />
        )}
        <IconButton icon={CornerDownRight} label="Add nested" onClick={() => setMode({ kind: "child", id: i.id })} />
        <IconButton icon={Pencil} label="Edit" onClick={() => setMode({ kind: "edit", id: i.id })} />
        <IconButton icon={Trash2} label="Delete" tone="danger" onClick={() => window.confirm(`Delete "${i.title}"?`) && void mutate(() => api.deleteItem(trip.id, stop.id, i.id))} />
      </div>
    );
  };

  return (
    <section className="card list-card" aria-label={`${stop.name} list`}>
      <div className="section-head">
        <h4 className="title-icon"><MapPin size={18} aria-hidden="true" />{stop.name}</h4>
        {all.length > 0 && <span className="muted">{all.filter((i) => i.status === "done").length} of {active.length} done</span>}
      </div>
      {all.length === 0 && <p className="empty">Nothing here yet. Add places, activities, food or transit.</p>}
      <ItemGroups items={active} actions={actions} toggle={toggle} />
      {skipped.length > 0 && (
        <section aria-label="Skipped">
          <h5><Ban size={14} aria-hidden="true" />Skipped</h5>
          <ul className="plain">
            {skipped.map((i) => (
              <li key={i.id}>
                <ItemLine item={i} actions={actions(i)} />
              </li>
            ))}
          </ul>
        </section>
      )}
      {canEdit &&
        (adding ? (
          <div className="editor" style={{ marginTop: ".75rem" }}>
          <EntityForm
            fields={itemFields}
            submitLabel="Add item"
            onCancel={() => setAdding(false)}
            onSubmit={async (v) => {
              if (await mutate(() => api.createItem(trip.id, stop.id, toBody(v) as S["ItemInput"]))) setAdding(false);
            }}
          />
          </div>
        ) : (
          <button className="add-btn" style={{ marginTop: ".75rem" }} onClick={() => setAdding(true)}><Plus size={18} aria-hidden="true" />Add to {stop.name}</button>
        ))}
    </section>
  );
}

export function Lists() {
  const { trip } = useTrip();
  const stops = sortStops(trip.stops ?? []);
  if (!stops.length)
    return (
      <EmptyState icon={ListChecks} title="No cities yet" action={<Link className="button" to={`/trips/${trip.id}/summary`}>Go to Summary</Link>}>
        Add a city on the Summary tab first, then fill in its lists.
      </EmptyState>
    );
  return (
    <div className="stack">
      {stops.map((s) => (
        <StopList key={s.id} stop={s} />
      ))}
    </div>
  );
}
