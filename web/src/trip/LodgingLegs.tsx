import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { api } from "../api/api";
import type { S } from "../api/client";
import { MODES } from "../lib/trip";
import { EntityForm, placeBody, toBody, type FieldSpec } from "../ui";
import { useTrip } from "./context";
import { LegList, LodgingList } from "./views";

const KEEP = ["checkInDate", "checkOutDate", "checkInTime", "checkOutTime", "stopId", "departAt", "arriveAt", "departTz", "arriveTz", "mode"];

export function Lodging() {
  const { trip, canEdit, mutate } = useTrip();
  const [params] = useSearchParams();
  const [adding, setAdding] = useState(params.get("add") === "1"); // from an empty Summary section
  const [editId, setEditId] = useState<string>();
  const stops = trip.stops ?? [];
  const fields: FieldSpec[] = [
    { key: "name", label: "Name", required: true },
    { key: "stopId", label: "City", type: "select", options: stops.map((s) => ({ value: s.id, label: s.name })) },
    { key: "checkInDate", key2: "checkOutDate", label: "Check in and out", type: "dateRange" },
    { key: "checkInTime", label: "Check in time", type: "time" },
    { key: "checkOutTime", label: "Check out time", type: "time" },
    { key: "address", label: "Address" },
    { key: "confirmation", label: "Confirmation number" },
    { key: "url", label: "Link", type: "url" },
    { key: "notes", label: "Notes", type: "textarea" },
  ];
  return (
    <div className="stack">
      <LodgingList
        lodgings={trip.lodgings ?? []}
        stops={stops}
        actions={(l) => {
          if (!canEdit) return null;
          const cur = (trip.lodgings ?? []).find((x) => x.id === l.id)!;
          return editId === l.id ? (
            <EntityForm
              fields={fields}
              initial={cur}
              onCancel={() => setEditId(undefined)}
              onSubmit={async (v) => {
                if (await mutate(() => api.updateLodging(trip.id, l.id, { ...toBody(v, { update: true, keep: KEEP }), version: cur.version } as S["LodgingUpdate"]))) setEditId(undefined);
              }}
            />
          ) : (
            <div className="row">
              {cur.confirmation && <span className="muted">Confirmation: {cur.confirmation}</span>}
              <button className="secondary small" onClick={() => setEditId(l.id)}>
                Edit
              </button>
              <button className="secondary small danger" onClick={() => window.confirm(`Delete ${l.name}?`) && void mutate(() => api.deleteLodging(trip.id, l.id))}>
                Delete
              </button>
            </div>
          );
        }}
      />
      {canEdit &&
        (adding ? (
          <EntityForm
            fields={fields}
            submitLabel="Add lodging"
            onCancel={() => setAdding(false)}
            onSubmit={async (v) => {
              if (await mutate(() => api.createLodging(trip.id, toBody(v) as S["LodgingInput"]))) setAdding(false);
            }}
          />
        ) : (
          <button onClick={() => setAdding(true)}>Add lodging</button>
        ))}
    </div>
  );
}

/** Form values to a leg body: `from` and `to` as `{name, cityId?}` (null clears one on update). */
function legBody(v: Record<string, string>, update: boolean) {
  const { from: _f, to: _t, fromCityId: _fc, toCityId: _tc, ...rest } = v;
  void [_f, _t, _fc, _tc];
  const body: Record<string, unknown> = toBody(rest, update ? { update: true, keep: KEEP } : {});
  for (const k of ["from", "to"]) {
    const p = placeBody(v, k);
    if (p || update) body[k] = p;
  }
  return body;
}

export function Legs() {
  const { trip, canEdit, mutate } = useTrip();
  const [params] = useSearchParams();
  const [adding, setAdding] = useState(params.get("add") === "1"); // from an empty Summary section
  const [editId, setEditId] = useState<string>();
  const fields: FieldSpec[] = [
    { key: "mode", label: "How", type: "select", options: MODES.map((m) => ({ value: m, label: m })) },
    { key: "from", label: "From", type: "place", hint: "Pick a city or type any place, such as an airport." },
    { key: "to", label: "To", type: "place", hint: "Pick a city or type any place, such as an airport." },
    { key: "departAt", label: "Departs (local time)", type: "datetime-local" },
    { key: "arriveAt", label: "Arrives (local time)", type: "datetime-local" },
    { key: "carrier", label: "Carrier" },
    { key: "number", label: "Flight or train number" },
    { key: "confirmation", label: "Confirmation number" },
    { key: "notes", label: "Notes", type: "textarea" },
  ];
  return (
    <div className="stack">
      <LegList
        legs={trip.legs ?? []}
        actions={(l) => {
          if (!canEdit) return null;
          const cur = (trip.legs ?? []).find((x) => x.id === l.id)!;
          return editId === l.id ? (
            <EntityForm
              fields={fields}
              initial={cur}
              onCancel={() => setEditId(undefined)}
              onSubmit={async (v) => {
                if (await mutate(() => api.updateLeg(trip.id, l.id, { ...legBody(v, true), version: cur.version } as S["LegUpdate"]))) setEditId(undefined);
              }}
            />
          ) : (
            <div className="row">
              {cur.confirmation && <span className="muted">Confirmation: {cur.confirmation}</span>}
              <button className="secondary small" onClick={() => setEditId(l.id)}>
                Edit
              </button>
              <button className="secondary small danger" onClick={() => window.confirm("Delete this leg?") && void mutate(() => api.deleteLeg(trip.id, l.id))}>
                Delete
              </button>
            </div>
          );
        }}
      />
      {canEdit &&
        (adding ? (
          <EntityForm
            fields={fields}
            submitLabel="Add leg"
            onCancel={() => setAdding(false)}
            onSubmit={async (v) => {
              if (await mutate(() => api.createLeg(trip.id, legBody(v, false) as S["LegInput"]))) setAdding(false);
            }}
          />
        ) : (
          <button onClick={() => setAdding(true)}>Add a travel leg</button>
        ))}
    </div>
  );
}
