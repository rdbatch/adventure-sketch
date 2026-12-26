import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { api } from "../api/api";
import type { S } from "../api/client";
import { useCountries } from "../lib/countries";
import { MODES, stopForPlace } from "../lib/trip";
import { EntityForm, IconButton, placeBody, toBody, type FieldSpec } from "../ui";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { useTrip } from "./context";
import { LegList, LodgingList } from "./views";

const KEEP = ["checkInDate", "checkOutDate", "checkInTime", "checkOutTime", "stopId", "departAt", "arriveAt", "departTz", "arriveTz", "mode"];

const earliest = (...d: (string | undefined)[]) => d.filter((x): x is string => !!x).sort()[0];
const latest = (...d: (string | undefined)[]) => d.filter((x): x is string => !!x).sort().reverse()[0];

export function Lodging() {
  const { trip, canEdit, mutate } = useTrip();
  const [params] = useSearchParams();
  const [adding, setAdding] = useState(params.get("add") === "1"); // from an empty Summary section
  const [editId, setEditId] = useState<string>();
  const stops = trip.stops ?? [];
  const countries = useCountries();
  const fields: FieldSpec[] = [
    { key: "name", label: "Name", required: true },
    { key: "stopId", label: "City", type: "select", options: stops.map((s) => ({ value: s.id, label: s.name })),
      fromFill: (found) => stopForPlace(stops, found, found.checkInDate, countries)?.id },
    { key: "checkInDate", key2: "checkOutDate", label: "Check in and out", type: "dateRange",
      // The trip window, widened to the stay's own days so an older stay outside it can still be edited.
      min: (v) => (trip.startDate ? earliest(trip.startDate, v.checkInDate, v.checkOutDate) : undefined), max: (v) => (trip.endDate ? latest(trip.endDate, v.checkInDate, v.checkOutDate) : undefined), initialMonth: trip.startDate, suggestStart: trip.startDate },
    { key: "checkInTime", label: "Check in time", type: "quarterTime" },
    { key: "checkOutTime", label: "Check out time", type: "quarterTime" },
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
              extractForm="lodging"
              extractNear={trip.startDate}
              initial={cur}
              onCancel={() => setEditId(undefined)}
              onSubmit={async (v) => {
                if (await mutate(() => api.updateLodging(trip.id, l.id, { ...toBody(v, { update: true, keep: KEEP }), version: cur.version } as S["LodgingUpdate"]))) setEditId(undefined);
              }}
            />
          ) : (
            <>
              <div className="actions">
                <IconButton icon={Pencil} label="Edit" onClick={() => setEditId(l.id)} />
                <IconButton icon={Trash2} label="Delete" tone="danger" onClick={() => window.confirm(`Delete ${l.name}?`) && void mutate(() => api.deleteLodging(trip.id, l.id))} />
              </div>
              {cur.confirmation && <p className="entity-extra muted">Confirmation: <code>{cur.confirmation}</code></p>}
            </>
          );
        }}
      />
      {canEdit &&
        (adding ? (
          <div className="editor">
          <h3>New lodging</h3>
          <EntityForm
            fields={fields}
            extractForm="lodging"
            extractNear={trip.startDate}
            submitLabel="Add lodging"
            onCancel={() => setAdding(false)}
            onSubmit={async (v) => {
              if (await mutate(() => api.createLodging(trip.id, toBody(v) as S["LodgingInput"]))) setAdding(false);
            }}
          />
          </div>
        ) : (
          <button className="add-btn" onClick={() => setAdding(true)}><Plus size={18} aria-hidden="true" />Add lodging</button>
        ))}
    </div>
  );
}

/** Form values to a leg body: `from` and `to` as `{name, cityId?}` (null clears one on update). */
function legBody(v: Record<string, string>, update: boolean) {
  const { from: _f, to: _t, fromCityId: _fc, toCityId: _tc, departDate, arriveDate, departTime, arriveTime, ...rest } = v;
  void [_f, _t, _fc, _tc];
  // The form picks dates with the range picker and times apart; the API wants "YYYY-MM-DDTHH:MM" (local, as written),
  // or a bare date when the time is not known.
  const at = (d?: string, t?: string) => (d ? (t ? `${d}T${t}` : d) : "");
  rest.departAt = at(departDate, departTime);
  rest.arriveAt = at(arriveDate, arriveTime);
  const body: Record<string, unknown> = toBody(rest, update ? { update: true, keep: KEEP } : {});
  for (const k of ["from", "to"]) {
    const p = placeBody(v, k);
    if (p || update) body[k] = p;
  }
  return body;
}

/** The leg as form values: departAt and arriveAt split into a date and a time. */
function legInitial(l: S["Leg"]) {
  // Older data may carry seconds or an offset: keep only the date and HH:MM.
  const split = (x?: string) => ({ date: x?.slice(0, 10) ?? "", time: x && x.length > 10 ? x.slice(11, 16) : "" });
  const d = split(l.departAt);
  const a = split(l.arriveAt);
  return { ...l, departDate: d.date, departTime: d.time, arriveDate: a.date, arriveTime: a.time };
}

/** A time needs a day: say so instead of dropping it. */
const legFormError = (v: Record<string, string>) =>
  (v.departTime && !v.departDate) || (v.arriveTime && !v.arriveDate) ? "Pick the travel dates first: a time needs a day." : undefined;

export function Legs() {
  const { trip, canEdit, mutate } = useTrip();
  const [params] = useSearchParams();
  const [adding, setAdding] = useState(params.get("add") === "1"); // from an empty Summary section
  const [editId, setEditId] = useState<string>();
  const [formError, setFormError] = useState<string>();
  const fields: FieldSpec[] = [
    { key: "mode", label: "How", type: "select", options: MODES.map((m) => ({ value: m, label: m.replace(/^./, (c) => c.toUpperCase()) })) },
    { key: "from", label: "From", type: "place", hint: "Pick a city or type any place, such as an airport." },
    { key: "to", label: "To", type: "place", hint: "Pick a city or type any place, such as an airport." },
    // Same picker as the city dates, limited to the trip window and opening on the trip start.
    { key: "departDate", key2: "arriveDate", label: "Travel dates", type: "dateRange", hint: "Click the departure day, then the arrival day. Click the same day twice for a same-day trip.",
      // The window is the trip, widened to the leg's own days so an older leg outside it can still be edited.
      min: (v) => (trip.startDate ? earliest(trip.startDate, v.departDate, v.arriveDate) : undefined), max: (v) => (trip.endDate ? latest(trip.endDate, v.departDate, v.arriveDate) : undefined), initialMonth: trip.startDate, suggestStart: trip.startDate },
    { key: "departTime", label: "Departs (local time)", type: "time" },
    { key: "arriveTime", label: "Arrives (local time)", type: "time" },
    { key: "carrier", label: "Carrier" },
    { key: "number", label: "Flight or train number" },
    { key: "confirmation", label: "Confirmation number" },
    { key: "notes", label: "Notes", type: "textarea" },
  ];
  return (
    <div className="stack">
      {formError && <div className="banner error" role="alert">{formError}</div>}
      <LegList
        legs={trip.legs ?? []}
        actions={(l) => {
          if (!canEdit) return null;
          const cur = (trip.legs ?? []).find((x) => x.id === l.id)!;
          return editId === l.id ? (
            <EntityForm
              fields={fields}
              initial={legInitial(cur)}
              onCancel={() => setEditId(undefined)}
              onSubmit={async (v) => {
                const err = legFormError(v);
                setFormError(err);
                if (err) return;
                if (await mutate(() => api.updateLeg(trip.id, l.id, { ...legBody(v, true), version: cur.version } as S["LegUpdate"]))) setEditId(undefined);
              }}
            />
          ) : (
            <>
              <div className="actions">
                <IconButton icon={Pencil} label="Edit" onClick={() => setEditId(l.id)} />
                <IconButton icon={Trash2} label="Delete" tone="danger" onClick={() => window.confirm("Delete this leg?") && void mutate(() => api.deleteLeg(trip.id, l.id))} />
              </div>
              {cur.confirmation && <p className="entity-extra muted">Confirmation: <code>{cur.confirmation}</code></p>}
            </>
          );
        }}
      />
      {canEdit &&
        (adding ? (
          <div className="editor">
          <h3>New travel leg</h3>
          <EntityForm
            fields={fields}
            initial={{ mode: "flight" }}
            submitLabel="Add leg"
            onCancel={() => setAdding(false)}
            onSubmit={async (v) => {
              const err = legFormError(v);
              setFormError(err);
              if (err) return;
              if (await mutate(() => api.createLeg(trip.id, legBody(v, false) as S["LegInput"]))) setAdding(false);
            }}
          />
          </div>
        ) : (
          <button className="add-btn" onClick={() => setAdding(true)}><Plus size={18} aria-hidden="true" />Add a travel leg</button>
        ))}
    </div>
  );
}
