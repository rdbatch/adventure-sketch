import { Check, Wand2 } from "lucide-react";
import { hueOf } from "../ui";

/** Ready-made cover gradients: [start, end]. */
export const PRESETS: { name: string; colors: [string, string] }[] = [
  { name: "Ocean", colors: ["#0ea5e9", "#4f46e5"] },
  { name: "Lagoon", colors: ["#14b8a6", "#0e7490"] },
  { name: "Forest", colors: ["#16a34a", "#0f766e"] },
  { name: "Sunset", colors: ["#f97316", "#db2777"] },
  { name: "Desert", colors: ["#f59e0b", "#c2410c"] },
  { name: "Berry", colors: ["#c026d3", "#e11d48"] },
  { name: "Lavender", colors: ["#8b5cf6", "#6366f1"] },
  { name: "Night", colors: ["#334155", "#1e1b4b"] },
];

const hex = /^#[0-9a-fA-F]{6}$/;

/** A trip's cover gradient: its chosen colours, or a stable colour pair from its id. */
export function coverStyle(id: string, colors?: string[] | null): React.CSSProperties {
  const c = (colors ?? []).filter((x) => hex.test(x));
  if (c.length) return { background: `linear-gradient(135deg, ${c[0]} 0%, ${c[1] ?? c[0]} 100%)` };
  const h = hueOf(id);
  return { background: `linear-gradient(135deg, hsl(${h} 78% 56%) 0%, hsl(${(h + 48) % 360} 72% 52%) 100%)` };
}

const same = (a?: string[] | null, b?: string[] | null) => (a ?? []).join().toLowerCase() === (b ?? []).join().toLowerCase();

/** Pick the cover colours: a preset, two custom colours, or the automatic default (`null`). */
export function CoverPicker({ tripId, value, onChange }: { tripId: string; value: string[] | null; onChange: (v: string[] | null) => void }) {
  const custom: [string, string] = value && value.length ? [value[0], value[1] ?? value[0]] : ["#2f5bea", "#7c4dff"];
  const swatch = (label: string, colors: string[] | null) => {
    const on = colors === null ? !value?.length : same(value, colors);
    return (
      <button
        key={label}
        type="button"
        className={`swatch${on ? " on" : ""}`}
        style={coverStyle(tripId, colors)}
        aria-label={label}
        aria-pressed={on}
        data-tip={label}
        onClick={() => onChange(colors)}
      >
        {on ? <Check size={16} strokeWidth={3} aria-hidden="true" /> : colors === null ? <Wand2 size={15} aria-hidden="true" /> : null}
      </button>
    );
  };
  return (
    <fieldset className="cover-picker">
      <legend>Cover colours</legend>
      <div className="cover-preview" style={coverStyle(tripId, value)} aria-hidden="true" />
      <div className="swatches">
        {swatch("Automatic", null)}
        {PRESETS.map((p) => swatch(p.name, p.colors))}
      </div>
      <div className="row wrap custom-colors">
        <span className="muted">Custom</span>
        <label className="color-input">
          <input type="color" value={custom[0]} onChange={(e) => onChange([e.target.value, custom[1]])} />
          <span>Start</span>
        </label>
        <label className="color-input">
          <input type="color" value={custom[1]} onChange={(e) => onChange([custom[0], e.target.value])} />
          <span>End</span>
        </label>
      </div>
    </fieldset>
  );
}

export { same as sameColors };
