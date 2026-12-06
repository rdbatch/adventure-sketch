import { useState } from "react";
import { api } from "../api/api";
import type { S } from "../api/client";
import type { Item, Stop } from "../api/types";
import { CATEGORIES, sortStops } from "../lib/trip";
import { Empty, EntityForm, toBody, type FieldSpec } from "../ui";
import { useTrip } from "./context";
import { ItemGroups, ItemLine } from "./views";

const itemFields: FieldSpec[] = [
  { key: "title", label: "Name", required: true },
  { key: "category", label: "Type", type: "select", options: CATEGORIES.map((c) => ({ value: c.value, label: c.label })) },
  { key: "status", label: "Status", type: "select", options: ["idea", "planned", "done", "skipped"].map((s) => ({ value: s, label: s })) },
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
            if (await mutate(() => api.createItem(trip.id, stop.id, { ...toBody(v), parentId: i.id } as S["ItemInput"]))) setMode(undefined);
          }}
        />
      );
    return (
      <div className="row wrap">
        <button className="secondary small" onClick={() => setMode({ kind: "edit", id: i.id })}>
          Edit
        </button>
        {i.status === "skipped" ? (
          <button className="secondary small" onClick={() => void patch(i, { status: "idea", skipReason: "" })}>
            Restore
          </button>
        ) : (
          <>
            <button className="secondary small" onClick={() => void patch(i, { status: i.status === "done" ? "idea" : "done" })}>
              {i.status === "done" ? "Not done" : "Mark done"}
            </button>
            <button className="secondary small" onClick={() => setMode({ kind: "skip", id: i.id })}>
              Skip
            </button>
          </>
        )}
        <button className="secondary small" onClick={() => setMode({ kind: "child", id: i.id })}>
          Add nested
        </button>
        <button
          className="secondary small danger"
          onClick={() => window.confirm(`Delete "${i.title}"?`) && void mutate(() => api.deleteItem(trip.id, stop.id, i.id))}
        >
          Delete
        </button>
      </div>
    );
  };

  return (
    <section className="card" aria-label={`${stop.name} list`}>
      <h4>{stop.name}</h4>
      {all.length === 0 && <Empty>Nothing here yet. Add places, activities, food or transit.</Empty>}
      <ItemGroups items={active} actions={actions} />
      {skipped.length > 0 && (
        <section aria-label="Skipped">
          <h5>Skipped</h5>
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
          <EntityForm
            fields={itemFields}
            submitLabel="Add item"
            onCancel={() => setAdding(false)}
            onSubmit={async (v) => {
              if (await mutate(() => api.createItem(trip.id, stop.id, toBody(v) as S["ItemInput"]))) setAdding(false);
            }}
          />
        ) : (
          <button onClick={() => setAdding(true)}>Add to {stop.name}</button>
        ))}
    </section>
  );
}

export function Lists() {
  const { trip } = useTrip();
  const stops = sortStops(trip.stops ?? []);
  if (!stops.length) return <Empty>Add a city on the Summary tab first, then fill in its lists.</Empty>;
  return (
    <div className="stack">
      {stops.map((s) => (
        <StopList key={s.id} stop={s} />
      ))}
    </div>
  );
}
