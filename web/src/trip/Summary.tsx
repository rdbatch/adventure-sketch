import { useState } from "react";
import { api } from "../api/api";
import { countryOptions, useCountries } from "../lib/countries";
import { fmtRange } from "../lib/dates";
import { Empty, EntityForm, toBody, Text, type FieldSpec } from "../ui";
import { useTrip } from "./context";
import { CityList, LegList, LodgingList, StayByDay, ItemLine } from "./views";
import type { S } from "../api/client";

const allZones = (): string[] => (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.("timeZone") ?? [];

/** Time zone choices: the country's zones first, then every zone, plus the current value (a picked city may use a zone the list lacks). */
export function zoneOptions(countries: S["CountryMeta"][], v: Record<string, string>) {
  const own = countries.find((c) => c.code === v.country)?.timezones ?? [];
  const zones = [...new Set([...own, ...(v.timezone ? [v.timezone] : []), ...allZones()])];
  return zones.map((z) => ({ value: z, label: z }));
}

export function stopFields(countries: S["CountryMeta"][], trip?: { startDate?: string; endDate?: string }): FieldSpec[] {
  return [
    { key: "name", label: "City or place name", type: "city", required: true, hint: "Start typing to pick a city. Any other place name works too." },
    { key: "country", label: "Country", type: "select", options: countryOptions(countries) },
    { key: "timezone", label: "Time zone", type: "select", options: (v) => zoneOptions(countries, v) },
    { key: "arrivalDate", key2: "departureDate", label: "Dates", type: "dateRange", min: () => trip?.startDate, max: () => trip?.endDate },
    { key: "notes", label: "Notes", type: "textarea" },
  ];
}

function TripHeader() {
  const { trip, canEdit, isOwner, mutate } = useTrip();
  const [editing, setEditing] = useState(false);
  const [isPrivate, setPrivate] = useState(trip.private);
  if (!editing)
    return (
      <div>
        <p className="muted">
          {fmtRange(trip.startDate, trip.endDate) || "No dates yet"}
          {trip.private ? " · Private" : ""}
        </p>
        <Text>{trip.description}</Text>
        {canEdit && (
          <button className="secondary small" onClick={() => setEditing(true)}>
            Edit trip details
          </button>
        )}
      </div>
    );
  return (
    <>
      <EntityForm
        initial={{ version: trip.version, name: trip.name, startDate: trip.startDate, endDate: trip.endDate, description: trip.description }}
        fields={[
          { key: "name", label: "Trip name", required: true },
          { key: "startDate", key2: "endDate", label: "Trip dates", type: "dateRange" },
          { key: "description", label: "Description", type: "textarea" },
        ]}
        onCancel={() => setEditing(false)}
        onSubmit={async (v) => {
          const body: S["TripUpdate"] = {
            version: trip.version,
            name: v.name,
            startDate: v.startDate || null,
            endDate: v.endDate || null,
            description: v.description || null,
          };
          if (isOwner && isPrivate !== trip.private) body.private = isPrivate;
          if (await mutate(() => api.updateTrip(trip.id, body))) setEditing(false);
        }}
      />
      {isOwner && (
        <label className="check">
          <input type="checkbox" checked={isPrivate} onChange={(e) => setPrivate(e.target.checked)} /> Private (travel companions are not added automatically)
          <small className="muted"> Applies when you press Save above.</small>
        </label>
      )}
    </>
  );
}

export function Summary() {
  const { trip, canEdit, mutate } = useTrip();
  const countries = useCountries();
  const [adding, setAdding] = useState(false);
  const [editId, setEditId] = useState<string>();
  const stops = trip.stops ?? [];
  const skipped = (trip.items ?? []).filter((i) => i.status === "skipped");

  return (
    <div className="stack">
      <section>
        <h3>Trip</h3>
        <TripHeader />
      </section>

      <section>
        <h3>Cities</h3>
        <CityList
          stops={stops}
          actions={(s) =>
            canEdit &&
            (editId === s.id ? (
              <EntityForm
                fields={stopFields(countries, trip)}
                initial={s}
                onCancel={() => setEditId(undefined)}
                onSubmit={async (v) => {
                  const cur = stops.find((x) => x.id === s.id)!;
                  if (await mutate(() => api.updateStop(trip.id, s.id, { ...toBody(v, { update: true, keep: ["arrivalDate", "departureDate", "country", "timezone"] }), version: cur.version } as S["StopUpdate"])))
                    setEditId(undefined);
                }}
              />
            ) : (
              <div className="row">
                <button className="secondary small" onClick={() => setEditId(s.id)}>
                  Edit
                </button>
                <button
                  className="secondary small danger"
                  onClick={() => window.confirm(`Delete ${s.name} and its list items?`) && void mutate(() => api.deleteStop(trip.id, s.id))}
                >
                  Delete
                </button>
              </div>
            ))
          }
        />
        {canEdit &&
          (adding ? (
            <EntityForm
              fields={stopFields(countries, trip)}
              submitLabel="Add city"
              onCancel={() => setAdding(false)}
              onSubmit={async (v) => {
                if (await mutate(() => api.createStop(trip.id, toBody(v) as S["StopInput"]))) setAdding(false);
              }}
            />
          ) : (
            <button onClick={() => setAdding(true)}>Add a city</button>
          ))}
      </section>

      <section>
        <h3>Where you stay</h3>
        <LodgingList lodgings={trip.lodgings ?? []} stops={stops} />
        <h4>Day by day</h4>
        <StayByDay stops={stops} lodgings={trip.lodgings ?? []} from={trip.startDate} to={trip.endDate} />
      </section>

      <section>
        <h3>Getting around</h3>
        <LegList legs={trip.legs ?? []} />
      </section>

      <section>
        <h3>Skipped</h3>
        {skipped.length ? (
          <ul className="plain">
            {skipped.map((i) => (
              <li key={i.id}>
                <ItemLine item={i} />
              </li>
            ))}
          </ul>
        ) : (
          <Empty>Nothing skipped.</Empty>
        )}
      </section>
    </div>
  );
}
