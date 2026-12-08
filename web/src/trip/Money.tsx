import { useEffect, useId, useState } from "react";
import type { S } from "../api/client";
import { fmtDate } from "../lib/dates";
import { Empty, SafeLink, Text } from "../ui";
import { track } from "../rum";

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

export function Payment({ p, country }: { p?: S["PaymentInfo"]; country?: string }) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  const failed = p?.status === "failed";
  useEffect(() => {
    if (failed) track("research_failed_shown");
  }, [failed]);
  if (!p) return <p className="muted">No payment research yet.</p>;
  const ready = p.status === "ready";
  const title = country ? `Payment tips: ${country}` : "Payment tips";
  return (
    <div className={`fold${ready && open ? " is-open" : ""}`}>
      <div className="fold-head">
        <button type="button" className="fold-toggle" aria-expanded={ready && open} aria-controls={bodyId} disabled={!ready} onClick={() => setOpen((o) => !o)}>
          <span className="fold-title">{title}</span>
          {p.status === "pending" && <span role="status" className="spinner-wrap"><span className="spinner" aria-hidden="true" /><span className="spinner-dot" aria-hidden="true" /> Researching…</span>}
          {p.status === "failed" && <span className="fold-failed">Research failed for now</span>}
          {ready && <span className="fold-chevron" aria-hidden="true">{open ? "▾" : "▸"}</span>}
        </button>
      </div>
      <div id={bodyId} className="fold-body" hidden={!(ready && open)}>
        {ready && (
          <>
            <p className="muted ai-note">{researchedLabel(p.researchedAt)}</p>
            {p.cashUsage && <><h5>Cash</h5><Text>{p.cashUsage}</Text></>}
            {p.cardAcceptance && (
              <>
                <h5>Cards</h5>
                <ul className="plain">
                  {(["visa", "mastercard", "amex"] as const).map((k) => p.cardAcceptance?.[k] && <li key={k}>{k === "amex" ? "Amex" : k[0].toUpperCase() + k.slice(1)}: {ACCEPT[p.cardAcceptance[k]!] ?? p.cardAcceptance[k]}</li>)}
                </ul>
                <Text>{p.cardAcceptance.notes}</Text>
              </>
            )}
            {p.tips && <><h5>Tips</h5><Text>{p.tips}</Text></>}
            {p.sources && p.sources.length > 0 && (
              <>
                <h5>Sources</h5>
                <ul className="plain">
                  {p.sources.map((s) => (
                    <li key={s.url}><SafeLink url={s.url}>{s.title || s.url}</SafeLink></li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}

export function DestinationCards({ list }: { list: S["DestinationList"] }) {
  if (!list.items.length) return <Empty>No foreign countries on this trip yet. Add a city with a country that is not your home country.</Empty>;
  return (
    <ul className="cards">
      {list.items.map((d) => (
        <li key={d.country} className="card">
          <h4>{d.countryName || d.country}</h4>
          <p>Currency: {d.currency}</p>
          {d.fx ? (
            <p>
              1 {d.fx.base} = {d.fx.rate.toFixed(d.fx.rate < 1 ? 4 : 2)} {d.fx.quote}
              <span className="muted"> (as of {fmtDate(d.fx.asOf.slice(0, 10))})</span>
              {d.fx.source && <> <InfoTip label="Exchange rate source"><Attribution text={d.fx.source} /></InfoTip></>}
            </p>
          ) : (
            <p className="muted">No exchange rate yet.</p>
          )}
          <Payment p={d.payments} country={d.countryName || d.country} />
        </li>
      ))}
    </ul>
  );
}
