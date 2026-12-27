import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Check, ChevronDown, Copy, type LucideIcon } from "lucide-react";
import type { ExtractionForm } from "./api/api";
import { errorMessage } from "./api/client";
import { CityInput } from "./CityInput";
import { DateRange } from "./DateRange";
import { ImageFill } from "./extract/ImageFill";

export function useLoad<T>(fn: () => Promise<T>, deps: unknown[]) {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);
  const fnRef = useRef(fn);
  fnRef.current = fn;
  const reload = useCallback(async () => {
    try {
      setData(await fnRef.current());
      setError(undefined);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    setLoading(true);
    void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  return { data, error, loading, reload };
}

export function Banner({ kind = "error", children, action }: { kind?: "error" | "warn" | "info"; children: ReactNode; action?: ReactNode }) {
  return (
    <div className={`banner ${kind}`} role={kind === "info" ? "status" : "alert"}>
      <span>{children}</span>
      {action}
    </div>
  );
}

export function Loading({ what = "Loading" }: { what?: string }) {
  return <p role="status" className="muted">{what}…</p>;
}

export function Empty({ children }: { children: ReactNode }) {
  return <p className="empty">{children}</p>;
}

/** A centred empty state with an illustration tile, a title and an optional call to action. */
export function EmptyState({ icon: I, title, children, action }: { icon: LucideIcon; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="card empty-state">
      <div className="art" aria-hidden="true"><I size={30} strokeWidth={1.75} /></div>
      <h3>{title}</h3>
      {children && <p className="muted">{children}</p>}
      {action}
    </div>
  );
}

/** A compact icon-only button. `label` is its accessible name and tooltip. */
export function IconButton({ icon: I, label, onClick, tone, pressed }: { icon: LucideIcon; label: string; onClick: () => void; tone?: "danger"; pressed?: boolean }) {
  return (
    <button type="button" className={`icon-btn${tone ? ` ${tone}` : ""}${pressed ? " on" : ""}`} aria-label={label} data-tip={label} onClick={onClick}>
      <I size={17} strokeWidth={2} aria-hidden="true" />
    </button>
  );
}

const HUES = [222, 262, 330, 12, 32, 152, 190, 288];
/** A stable hue for a name or id, so the same person or trip keeps its colour. */
export function hueOf(s: string) {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return HUES[h % HUES.length];
}

/** A round picture of a person. Shows their initials when there is no picture or it fails to load. */
export function Avatar({ name, size, src }: { name: string; size?: "lg"; src?: string }) {
  const [broken, setBroken] = useState(false);
  const letters = name.replace(/@.*/, "").split(/[\s._-]+/).filter(Boolean).slice(0, 2).map((w) => w[0]).join("") || "?";
  const shown = src && !broken;
  return (
    <span className={`avatar${size ? ` ${size}` : ""}`} style={{ "--a": `hsl(${hueOf(name)} 62% 52%)` } as React.CSSProperties} aria-hidden="true">
      {shown ? <img src={src} alt="" referrerPolicy="no-referrer" onError={() => setBroken(true)} /> : letters}
    </span>
  );
}

/** Section title with an icon and optional count and trailing action. */
export function SectionHead({ icon: I, title, count, action, as: H = "h3" }: { icon?: LucideIcon; title: string; count?: number; action?: ReactNode; as?: "h3" | "h4" }) {
  return (
    <div className="section-head">
      <H className="title-icon">
        {I && <I size={19} aria-hidden="true" />}
        {title}
        {count !== undefined && <span className="count" aria-hidden="true">{count}</span>}
      </H>
      {action}
    </div>
  );
}

/** Only http(s) links are clickable: a stored `javascript:` URL must never become an href. `https` narrows that to https only (research sources). */
export function SafeLink({ url, children, https }: { url?: string; children?: ReactNode; https?: boolean }) {
  if (!url) return null;
  let ok = false;
  try {
    const u = new URL(url);
    ok = u.protocol === "https:" || (!https && u.protocol === "http:");
  } catch {
    ok = false;
  }
  if (!ok) return <span>{children ?? url}</span>;
  return (
    <a href={url} target="_blank" rel="noopener noreferrer nofollow">
      {children ?? url}
    </a>
  );
}

export function Text({ children }: { children?: string }) {
  return children ? <p className="text">{children}</p> : null;
}

export type Option = { value: string; label: string };
export type FieldSpec = {
  key: string;
  label: string;
  type?: "text" | "city" | "place" | "dateRange" | "date" | "time" | "quarterTime" | "datetime-local" | "textarea" | "select" | "number" | "url";
  options?: Option[] | ((values: Record<string, string>) => Option[]);
  required?: boolean;
  hint?: string;
  /** dateRange: `key` is the start, `key2` the end. */
  key2?: string;
  /** dateRange: the days that can be picked. */
  min?: (values: Record<string, string>) => string | undefined;
  max?: (values: Record<string, string>) => string | undefined;
  /** dateRange: a day whose month the picker opens on, and a day offered as a "Start on" shortcut. */
  initialMonth?: string;
  suggestStart?: string;
  /** "Fill from screenshot": works out this field's value from the extracted fields when the image has no value for
   * it (a city picked from the address). Used only while the field is empty. */
  fromFill?: (found: Record<string, string>) => string | undefined;
};

const HOURS = Array.from({ length: 24 }, (_, i) => String(i).padStart(2, "0"));
const QUARTERS = ["00", "15", "30", "45"];

/** A time of day as two selects: any hour, minutes in quarter hours. Picking an hour sets :00. Value is "HH:MM" or "". */
export function QuarterTime({ id, label, value, onChange }: { id: string; label: string; value: string; onChange: (v: string) => void }) {
  const [h = "", m = ""] = /^\d{2}:\d{2}/.test(value) ? value.slice(0, 5).split(":") : [];
  // Older data may hold other minutes: keep that one choice so it is not silently changed.
  const mins = m && !QUARTERS.includes(m) ? [...QUARTERS, m].sort() : QUARTERS;
  return (
    <span className="row">
      <select id={id} value={h} onChange={(e) => onChange(e.target.value ? `${e.target.value}:${m || "00"}` : "")}>
        <option value="">--</option>
        {HOURS.map((x) => (
          <option key={x} value={x}>{x}</option>
        ))}
      </select>
      <select aria-label={`${label}, minutes`} value={h ? m || "00" : "00"} disabled={!h} onChange={(e) => onChange(`${h}:${e.target.value}`)}>
        {mins.map((x) => (
          <option key={x} value={x}>{`:${x}`}</option>
        ))}
      </select>
    </span>
  );
}

/** A small form driven by a field list. Empty fields are returned as "" so callers decide how to clear. */
export function EntityForm({
  fields,
  initial = {},
  submitLabel = "Save",
  onSubmit,
  onCancel,
  children,
  extractForm,
  extractNear,
}: {
  fields: FieldSpec[];
  /** Adds "Fill from screenshot" for this server-side form id (see `POST /extractions/{form}`). */
  extractForm?: ExtractionForm;
  /** A day the image's dates are expected near (the trip start), so a date shown without a year gets the right one. */
  extractNear?: string;
  /** Extra controls shown after the fields, before the buttons. */
  children?: ReactNode;
  initial?: object;
  submitLabel?: string;
  onSubmit: (values: Record<string, string>) => Promise<unknown> | unknown;
  onCancel?: () => void;
}) {
  const init = initial as Record<string, unknown>;
  const fromInitial = () =>
    Object.fromEntries(
      fields.flatMap((f) =>
        f.type === "place"
          ? [[f.key, String((init[f.key] as { name?: string } | undefined)?.name ?? "")], [`${f.key}CityId`, String((init[f.key] as { cityId?: string } | undefined)?.cityId ?? "")]]
          : [f.key, f.key2].filter((k): k is string => !!k).map((k) => [k, String(init[k] ?? "")]),
      ),
    );
  const [values, setValues] = useState<Record<string, string>>(fromInitial);
  // After "Reload latest" the entity has a new version: show the fresh values instead of the stale draft.
  const version = (initial as { version?: number }).version;
  const seen = useRef(version);
  useEffect(() => {
    if (seen.current !== version) {
      seen.current = version;
      setValues(fromInitial());
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version]);
  const [busy, setBusy] = useState(false);
  // While an image is read the fields are locked, so nothing typed meanwhile is lost or mixed with the result.
  const [reading, setReading] = useState(false);
  // `fill` runs after an await, so it must see what the user typed meanwhile, not the values of the render that started it.
  const latest = useRef(values);
  latest.current = values;
  // Extracted values fill only fields the user left empty: anything already typed or picked is kept, unknown keys are
  // ignored, and a date range is filled as a whole only when both of its dates are empty. Returns how many fields changed.
  const fill = (found: Record<string, string>) => {
    const patch: Record<string, string> = {};
    let n = 0;
    for (const f of fields) {
      if (f.type === "place" || f.type === "city") continue;
      if (f.fromFill && !found[f.key]) {
        const v = latest.current[f.key] ? undefined : f.fromFill(found);
        if (v) {
          patch[f.key] = v;
          n++;
        }
        continue;
      }
      const keys = [f.key, f.key2].filter((k): k is string => !!k);
      if (keys.some((k) => latest.current[k]) || !keys.some((k) => found[k])) continue;
      for (const k of keys) if (found[k]) patch[k] = found[k];
      n++;
    }
    if (n) setValues((p) => ({ ...p, ...patch }));
    return n;
  };
  return (
    <form
      className="form"
      onSubmit={async (e) => {
        e.preventDefault();
        setBusy(true);
        try {
          await onSubmit(values);
        } finally {
          setBusy(false);
        }
      }}
    >
      {extractForm && <ImageFill form={extractForm} near={extractNear} onFill={fill} onBusy={setReading} />}
      <fieldset className="form-fields" disabled={reading} aria-busy={reading || undefined}>
      {reading && (
        <div className="form-overlay">
          <span className="form-overlay-pill" role="status">
            <span className="spinner" aria-hidden="true" />
            <span className="spinner-dot" aria-hidden="true" />
            Reading image…
          </span>
        </div>
      )}
      {fields.map((f) => {
        const id = `f-${f.key}`;
        const opts = typeof f.options === "function" ? f.options(values) : f.options;
        const set = (v: string) => setValues((p) => ({ ...p, [f.key]: v }));
        return (
          <div className={f.type === "textarea" || f.type === "city" ? "field wide" : "field"} key={f.key}>
            <label htmlFor={id}>{f.label}</label>
            {f.type === "city" ? (
              <CityInput
                id={id}
                value={values[f.key]}
                required={f.required}
                onText={(v) => setValues((p) => ({ ...p, [f.key]: v, cityId: "" }))}
                onPick={(c) => setValues((p) => ({ ...p, [f.key]: c.name, country: c.country, timezone: c.timezone, cityId: c.cityId ?? "" }))}
              />
            ) : f.type === "place" ? (
              <CityInput
                id={id}
                value={values[f.key]}
                required={f.required}
                onText={(v) => setValues((p) => ({ ...p, [f.key]: v, [`${f.key}CityId`]: "" }))}
                onPick={(c) => setValues((p) => ({ ...p, [f.key]: c.name, [`${f.key}CityId`]: c.cityId ?? "" }))}
              />
            ) : f.type === "dateRange" && f.key2 ? (
              <DateRange
                id={id}
                label={f.label}
                start={values[f.key]}
                end={values[f.key2]}
                min={f.min?.(values)}
                max={f.max?.(values)}
                initialMonth={f.initialMonth}
                suggestStart={f.suggestStart}
                onChange={(a, b) => setValues((p) => ({ ...p, [f.key]: a, [f.key2!]: b }))}
              />
            ) : f.type === "quarterTime" ? (
              <QuarterTime id={id} label={f.label} value={values[f.key]} onChange={set} />
            ) : f.type === "textarea" ? (
              <textarea id={id} value={values[f.key]} rows={3} maxLength={5000} onChange={(e) => set(e.target.value)} />
            ) : f.type === "select" ? (
              <select id={id} value={values[f.key]} onChange={(e) => set(e.target.value)}>
                <option value="">None</option>
                {(opts ?? []).map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            ) : (
              <input
                id={id}
                type={f.type ?? "text"}
                value={values[f.key]}
                required={f.required}
                maxLength={f.type === "url" ? 2048 : 200}
                onChange={(e) => set(e.target.value)}
              />
            )}
            {f.hint && <small className="muted">{f.hint}</small>}
          </div>
        );
      })}
      {children}
      </fieldset>
      <div className="form-actions">
        <button type="submit" disabled={busy || reading}>
          {submitLabel}
        </button>
        {onCancel && (
          <button type="button" className="ghost" onClick={onCancel}>
            Cancel
          </button>
        )}
      </div>
    </form>
  );
}

/** Turns form values into an API body: empty create fields are dropped, empty update fields clear text. */
export function toBody(values: Record<string, string>, opts: { update?: boolean; keep?: string[] } = {}) {
  const out: Record<string, string | number | null> = {};
  for (const [k, v] of Object.entries(values)) {
    if (k === "cityId" && v === "") {
      if (opts.update) out[k] = null; // free text after a pick (or an edited name) drops the city link
    } else if (v !== "") out[k] = k === "durationMin" ? Number(v) : v;
    else if (opts.update && !opts.keep?.includes(k)) out[k] = ""; // empty string clears a text field
  }
  return out;
}

export function CopyButton({ text, label = "Copy link" }: { text: string; label?: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      className="secondary small"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text);
          setDone(true);
          setTimeout(() => setDone(false), 2000);
        } catch {
          window.prompt("Copy this link", text);
        }
      }}
    >
      {done ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
      {done ? "Copied" : label}
    </button>
  );
}

/** The `{name, cityId?}` body value of a "place" field (see `EntityForm`), or `null` to clear it on update. */
export function placeBody(values: Record<string, string>, key: string) {
  const name = values[key]?.trim();
  if (!name) return null;
  return values[`${key}CityId`] ? { name, cityId: values[`${key}CityId`] } : { name };
}

/** A collapsible pane: the title is a button, so Enter and Space toggle it. Collapsed unless `defaultOpen`. */
export function Pane({ title, defaultOpen = false, children, id }: { title: string; defaultOpen?: boolean; children: ReactNode; id?: string }) {
  const [open, setOpen] = useState(defaultOpen);
  const body = useId();
  return (
    <section className="bsec" data-pane={id}>
      <h4>
        <button type="button" className="bsec-toggle" aria-expanded={open} aria-controls={body} onClick={() => setOpen((o) => !o)}>
          <span className="bsec-title">{title}</span>
          <span className="fold-chevron" aria-hidden="true"><ChevronDown size={18} /></span>
        </button>
      </h4>
      <div id={body} className="bsec-body" hidden={!open}>{children}</div>
    </section>
  );
}
