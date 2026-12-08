import { useId, useState } from "react";
import { fmtDate } from "../lib/dates";
import { SafeLink } from "../ui";

/** The one wording for dated AI research. */
export const researchedLabel = (at?: string) => `AI-driven research performed on ${at ? fmtDate(at.slice(0, 10)) : "an unknown date"}`;

export const ACCEPT: Record<string, string> = { widespread: "Widely accepted", common: "Common", limited: "Limited", rare: "Rare", unknown: "Unknown" };

/** Source text with any URL in it turned into a safe link. The text itself is shown verbatim (attribution is a licence term). */
export function Attribution({ text }: { text: string }) {
  return (
    <>
      {text.split(/(https?:\/\/[^\s)]+)/).map((part, i) => (i % 2 ? <SafeLink key={i} url={part} /> : part))}
    </>
  );
}

/** An "i" button with a tooltip that opens on hover, focus and tap, stays open over its own content, and closes on Escape or when focus leaves. */
export function InfoTip({ label, children }: { label: string; children: React.ReactNode }) {
  const id = useId();
  const [open, setOpen] = useState(false);
  return (
    <span
      className="infotip"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOpen(false); }}
      onKeyDown={(e) => { if (e.key === "Escape" && open) { e.stopPropagation(); setOpen(false); } }}
    >
      <button type="button" className="infotip-btn" aria-label={label} aria-describedby={id} onClick={() => setOpen((o) => !o)}>i</button>
      <span role="tooltip" id={id} className="infotip-body" hidden={!open}>{children}</span>
    </span>
  );
}
