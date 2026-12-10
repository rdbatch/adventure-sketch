import { useState } from "react";
import { api } from "../api/api";
import type { S } from "../api/client";
import { eachDay } from "../lib/dates";
import { EntityForm, IconButton, toBody, type FieldSpec } from "../ui";
import { NotebookPen, Pencil, Plus, Trash2 } from "lucide-react";
import { useTrip } from "./context";
import { DayList } from "./days";

export function Plan() {
  const { trip, canEdit, mutate, todayDate } = useTrip();
  const [open, setOpen] = useState<{ kind: "entry" | "day" | "edit"; date: string; id?: string }>();
  const days = trip.days ?? [];
  const stops = trip.stops ?? [];
  const from = trip.startDate ?? stops.map((s) => s.arrivalDate).filter(Boolean).sort()[0];
  const to = trip.endDate ?? stops.map((s) => s.departureDate).filter(Boolean).sort().reverse()[0];
  // A leg outside the city dates (the day before the first city) still gets its own day. Only this screen does this:
  // the share page shows one city per pane and must not pick up other cities' legs.
  const legDates = (trip.legs ?? []).flatMap((l) => [l.departAt?.slice(0, 10), l.arriveAt?.slice(0, 10)]).filter((d): d is string => !!d);
  const dates = [...new Set([...(from && to ? eachDay(from, to) : []), ...legDates])].sort();

  const entryFields: FieldSpec[] = [
    { key: "time", label: "Time", type: "time" },
    { key: "title", label: "What", required: true },
    { key: "durationMin", label: "Minutes", type: "number" },
    { key: "itemId", label: "From your lists", type: "select", options: (trip.items ?? []).map((i) => ({ value: i.id, label: i.title })) },
    { key: "url", label: "Link", type: "url" },
    { key: "notes", label: "Notes", type: "textarea" },
  ];
  const dayFields: FieldSpec[] = [
    { key: "title", label: "Day title" },
    { key: "note", label: "Day note", type: "textarea" },
  ];

  return (
    <DayList
      days={days}
      dates={dates}
      stops={stops}
      lodgings={trip.lodgings ?? []}
      legs={trip.legs ?? []}
      summaryHref={`/trips/${trip.id}/summary`}
      todayDate={todayDate}
      dayActions={(date, day) => {
        if (!canEdit) return null;
        if (open?.date === date && open.kind === "entry")
          return (
            <EntityForm
              fields={entryFields}
              submitLabel="Add to plan"
              onCancel={() => setOpen(undefined)}
              onSubmit={async (v) => {
                if (await mutate(() => api.createEntry(trip.id, date, toBody(v) as S["DayEntryInput"]))) setOpen(undefined);
              }}
            />
          );
        if (open?.date === date && open.kind === "day")
          return (
            <EntityForm
              fields={dayFields}
              initial={day}
              onCancel={() => setOpen(undefined)}
              onSubmit={async (v) => {
                const full = days.find((d) => d.date === date);
                if (await mutate(() => api.putDay(trip.id, date, { title: v.title, note: v.note, ...(full ? { version: full.version } : {}) }))) setOpen(undefined);
              }}
            />
          );
        return (
          <div className="day-actions">
            <button className="ghost small" onClick={() => setOpen({ kind: "entry", date })}>
              <Plus size={15} aria-hidden="true" />
              Add entry
            </button>
            <button className="ghost small" onClick={() => setOpen({ kind: "day", date })}>
              <NotebookPen size={15} aria-hidden="true" />
              Day title and note
            </button>
          </div>
        );
      }}
      entryActions={(date, e) => {
        if (!canEdit) return null;
        const cur = days.find((d) => d.date === date)?.entries?.find((x) => x.id === e.id);
        if (!cur) return null;
        if (open?.kind === "edit" && open.id === e.id)
          return (
            <EntityForm
              fields={entryFields}
              initial={{ ...cur, durationMin: cur.durationMin?.toString() }}
              onCancel={() => setOpen(undefined)}
              onSubmit={async (v) => {
                if (await mutate(() => api.updateEntry(trip.id, date, e.id, { ...toBody(v, { update: true, keep: ["durationMin", "time", "itemId"] }), version: cur.version } as S["DayEntryUpdate"]))) setOpen(undefined);
              }}
            />
          );
        return (
          <div className="actions">
            <IconButton icon={Pencil} label="Edit" onClick={() => setOpen({ kind: "edit", date, id: e.id })} />
            <IconButton icon={Trash2} label="Delete" tone="danger" onClick={() => void mutate(() => api.deleteEntry(trip.id, date, e.id))} />
          </div>
        );
      }}
    />
  );
}
