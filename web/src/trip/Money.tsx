import { useEffect, useId, useState } from "react";
import { api } from "../api/api";
import { errorMessage, type S } from "../api/client";
import { countryOptions, useCountries } from "../lib/countries";
import { fmtDate } from "../lib/dates";
import { Banner, Empty, EntityForm, Loading, SafeLink, Text, useLoad } from "../ui";
import { track } from "../rum";
import { useTrip } from "./context";

export function HomeCountryPrompt({ onSaved }: { onSaved: () => void }) {
  const countries = useCountries();
  const [err, setErr] = useState<string>();
  return (
    <div className="card">
      <p>Pick your home country so we can show prices and payment tips in your currency.</p>
      {err && <Banner>{err}</Banner>}
      <EntityForm
        fields={[{ key: "homeCountry", label: "Home country", type: "select", options: countryOptions(countries), required: true }]}
        submitLabel="Save home country"
        onSubmit={async (v) => {
          const c = countries.find((x) => x.code === v.homeCountry);
          if (!c) return;
          try {
            await api.updateMe({ homeCountry: c.code, homeCurrency: c.currencies[0] });
            onSaved();
          } catch (e) {
            setErr(errorMessage(e));
          }
        }}
      />
    </div>
  );
}

const ACCEPT: Record<string, string> = { widespread: "Widely accepted", common: "Common", limited: "Limited", rare: "Rare", unknown: "Unknown" };

/** Source text with any URL in it turned into a safe link. The text itself is shown verbatim (attribution is a licence term). */
function Attribution({ text }: { text: string }) {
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

export function Payment({ p, country, onRefresh, canRefresh }: { p?: S["PaymentInfo"]; country?: string; onRefresh?: () => void; canRefresh?: boolean }) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  const failed = p?.status === "failed";
  useEffect(() => {
    if (failed) track("research_failed_shown");
  }, [failed]);
  if (!p) return <p className="muted">No payment research yet.</p>;
  const ready = p.status === "ready";
  const title = country ? `Payment tips: ${country}` : "Payment tips";
  const refresh = canRefresh && onRefresh && (p.status !== "pending") ? <button className="secondary small" onClick={() => { track("research_refresh_clicked"); onRefresh(); }}>Refresh research</button> : null;
  return (
    <div className={`fold${ready && open ? " is-open" : ""}`}>
      <div className="fold-head">
        <button type="button" className="fold-toggle" aria-expanded={ready && open} aria-controls={bodyId} disabled={!ready} onClick={() => setOpen((o) => !o)}>
          <span className="fold-title">{title}</span>
          {p.status === "pending" && <span role="status" className="spinner-wrap"><span className="spinner" aria-hidden="true" /><span className="spinner-dot" aria-hidden="true" /> Researching…</span>}
          {p.status === "failed" && <span className="fold-failed">Research failed for now</span>}
          {ready && <span className="fold-chevron" aria-hidden="true">{open ? "▾" : "▸"}</span>}
        </button>
        {refresh}
      </div>
      <div id={bodyId} className="fold-body" hidden={!(ready && open)}>
        {ready && (
          <>
            <p className="muted ai-note">AI-generated, verify before you rely on it.{p.researchedAt ? ` Researched ${fmtDate(p.researchedAt.slice(0, 10))}.` : ""}</p>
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

export function DestinationCards({ list, onRefresh, canRefresh }: { list: S["DestinationList"]; onRefresh?: (country: string) => void; canRefresh?: boolean }) {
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
          <Payment p={d.payments} country={d.countryName || d.country} canRefresh={canRefresh} onRefresh={() => onRefresh?.(d.country)} />
        </li>
      ))}
    </ul>
  );
}

export function Money() {
  const { trip, canEdit, mutate } = useTrip();
  const { data, error, loading, reload } = useLoad(() => api.destinations(trip.id), [trip.id, trip.version, trip.stops?.length]);
  const pending = data?.items.some((i) => i.payments?.status === "pending");
  useEffect(() => {
    if (!pending) return;
    const t = setTimeout(() => void reload(), 4000);
    return () => clearTimeout(t);
  }, [pending, data, reload]);

  if (loading && !data) return <Loading />;
  if (error) return <Banner>{error}</Banner>;
  if (!data) return null;
  if (data.needsHomeCountry) return <HomeCountryPrompt onSaved={() => void reload()} />;
  return (
    <div className="stack">
      {data.homeCurrency && <p className="muted">Amounts are shown in {data.homeCurrency}.</p>}
      <DestinationCards
        list={data}
        canRefresh={canEdit}
        onRefresh={(c) => void mutate(() => api.refreshResearch(trip.id, c)).then(() => reload())}
      />
    </div>
  );
}
