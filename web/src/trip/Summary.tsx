import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "../api/api";
import { countryOptions, useCountries } from "../lib/countries";
import { fmtRange, isDate, nights } from "../lib/dates";
import { suggestedMonthDate } from "../DateRange";
import { Empty, EntityForm, IconButton, SectionHead, toBody, Text, useLoad, type FieldSpec } from "../ui";
import { Ban, BedDouble, MapPin, Pencil, Plus, Route, Trash2 } from "lucide-react";
import { useTrip } from "./context";
import { CityFacts } from "./CityFacts";
import { CityList, LegList, LodgingList, StayByDay, ItemLine } from "./views";
import type { S } from "../api/client";

const allZones = (): string[] => (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.("timeZone") ?? [];

/** Time zone choices: the country's zones first, then every zone, plus the current value (a picked city may use a zone the list lacks). */
export function zoneOptions(countries: S["CountryMeta"][], v: Record<string, string>) {
  const own = countries.find((c) => c.code === v.country)?.timezones ?? [];
  const zones = [...new Set([...own, ...(v.timezone ? [v.timezone] : []), ...allZones()])];
  return zones.map((z) => ({ value: z, label: z }));
}

/** When adding a city: the previous city's departure (travel days are shared), taken from the last stop that has one. */
export function previousDeparture(stops: { departureDate?: string }[]): string | undefined {
  return [...stops].reverse().find((s) => isDate(s.departureDate))?.departureDate;
}

export function stopFields(countries: S["CountryMeta"][], trip?: { startDate?: string; endDate?: string }, adding?: { stops: S["Stop"][] }): FieldSpec[] {
  return [
    { key: "name", label: "City or place name", type: "city", required: true, hint: "Start typing to pick a city. Any other place name works too." },
    { key: "country", label: "Country", type: "select", options: countryOptions(countries) },
    { key: "timezone", label: "Time zone", type: "select", options: (v) => zoneOptions(countries, v) },
    { key: "arrivalDate", key2: "departureDate", label: "Dates", type: "dateRange", min: () => trip?.startDate, max: () => trip?.endDate, ...(adding && { initialMonth: suggestedMonthDate(adding.stops, trip?.startDate), suggestStart: previousDeparture(adding.stops) }) },
    { key: "notes", label: "Notes", type: "textarea" },
  ];
}

function TripHeader({ editing, setEditing }: { editing: boolean; setEditing: (v: boolean) => void }) {
  const { trip, canEdit, isOwner, mutate } = useTrip();
  const [isPrivate, setPrivate] = useState(trip.private);
  if (!editing)
    return (
      <div className="row between wrap">
        <div className="grow">
          <p className="muted">
            {fmtRange(trip.startDate, trip.endDate) || "No dates yet"}
            {trip.private ? " · Private" : ""}
          </p>
          <Text>{trip.description}</Text>
        </div>
        {canEdit && (
          <button className="secondary small" onClick={() => setEditing(true)}>
            <Pencil size={14} aria-hidden="true" />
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
        <label className="switch">
          <input type="checkbox" checked={isPrivate} onChange={(e) => setPrivate(e.target.checked)} />
          <span className="switch-text">
            <span>Private (travel companions are not added automatically)</span>
            <small className="muted"> Applies when you press Save above.</small>
          </span>
        </label>
      )}
    </>
  );
}

export function Summary() {
  const { trip, canEdit, mutate } = useTrip();
  const countries = useCountries();
  const nav = useNavigate();
  const [adding, setAdding] = useState(false);
  const [editingTrip, setEditingTrip] = useState(false);
  const [editId, setEditId] = useState<string>();
  const me = useLoad(api.me, []).data;
  const stops = trip.stops ?? [];
  // Empty-state buttons for people who can edit. They open the add form on the tab that owns it.
  const goAdd = (tab: string, label: string) => canEdit && <button className="small" onClick={() => nav(`/trips/${trip.id}/${tab}?add=1`)}>{label}</button>;
  const skipped = (trip.items ?? []).filter((i) => i.status === "skipped");

  return (
    <div className="stack">
      <section className="panel">
        <h3>Trip</h3>
        <TripHeader editing={editingTrip} setEditing={setEditingTrip} />
      </section>

      <div className="stats" aria-label="Trip at a glance" role="group">
        <div className="stat"><b>{stops.length}</b><span>{stops.length === 1 ? "City" : "Cities"}</span></div>
        <div className="stat"><b>{nights(trip.startDate, trip.endDate) ?? "–"}</b><span>Nights</span></div>
        <div className="stat"><b>{(trip.lodgings ?? []).length}</b><span>Places to stay</span></div>
        <div className="stat"><b>{(trip.items ?? []).filter((i) => i.status !== "skipped").length}</b><span>Ideas and plans</span></div>
      </div>

      <section>
        <SectionHead icon={MapPin} title="Cities" count={stops.length} />
        <CityList
          stops={stops}
          facts={(s) => <CityFacts tripId={trip.id} stop={s as S["Stop"]} me={me} />}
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
              <div className="actions">
                <IconButton icon={Pencil} label="Edit" onClick={() => setEditId(s.id)} />
                <IconButton icon={Trash2} label="Delete" tone="danger" onClick={() => window.confirm(`Delete ${s.name} and its list items?`) && void mutate(() => api.deleteStop(trip.id, s.id))} />
              </div>
            ))
          }
        />
        {canEdit &&
          (adding ? (
            <div className="editor">
            <EntityForm
              fields={stopFields(countries, trip, { stops })}
              submitLabel="Add city"
              onCancel={() => setAdding(false)}
              onSubmit={async (v) => {
                if (await mutate(() => api.createStop(trip.id, toBody(v) as S["StopInput"]))) setAdding(false);
              }}
            />
            </div>
          ) : (
            <button className="add-btn" onClick={() => setAdding(true)}><Plus size={18} aria-hidden="true" />Add a city</button>
          ))}
      </section>

      <section>
        <SectionHead icon={BedDouble} title="Lodging" count={(trip.lodgings ?? []).length} />
        <LodgingList lodgings={trip.lodgings ?? []} stops={stops} emptyAction={goAdd("lodging", "Add lodging")} />
        <h4 className="title-icon" style={{ margin: "1.25rem 0 .6rem" }}>Day by day</h4>
        <StayByDay stops={stops} lodgings={trip.lodgings ?? []} from={trip.startDate} to={trip.endDate} emptyAction={canEdit && <button className="small" onClick={() => { setEditingTrip(true); window.scrollTo({ top: 0 }); }}>Add trip dates</button>} />
      </section>

      <section>
        <SectionHead icon={Route} title="Getting around" count={(trip.legs ?? []).length} />
        <LegList legs={trip.legs ?? []} emptyAction={goAdd("travel", "Add travel")} />
      </section>

      <section>
        <SectionHead icon={Ban} title="Skipped" />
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
