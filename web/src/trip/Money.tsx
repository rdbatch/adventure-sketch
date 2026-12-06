import { useEffect, useState } from "react";
import { api } from "../api/api";
import { errorMessage, type S } from "../api/client";
import { countryOptions, useCountries } from "../lib/countries";
import { fmtDate } from "../lib/dates";
import { Banner, Empty, EntityForm, Loading, SafeLink, Text, useLoad } from "../ui";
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

export function Payment({ p, onRefresh, canRefresh }: { p?: S["PaymentInfo"]; onRefresh?: () => void; canRefresh?: boolean }) {
  if (!p) return <p className="muted">No payment research yet.</p>;
  return (
    <div>
      {p.status === "pending" && <p role="status">Researching payment tips… this can take a minute.</p>}
      {p.status === "failed" && <Banner kind="warn" action={canRefresh && onRefresh ? <button className="small" onClick={onRefresh}>Try again</button> : undefined}>Research failed for now.</Banner>}
      {p.status === "ready" && (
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
          {canRefresh && onRefresh && <button className="secondary small" onClick={onRefresh}>Refresh research</button>}
        </>
      )}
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
              {d.fx.source && <small className="muted"> {d.fx.source}</small>}
            </p>
          ) : (
            <p className="muted">No exchange rate yet.</p>
          )}
          <Payment p={d.payments} canRefresh={canRefresh} onRefresh={() => onRefresh?.(d.country)} />
          {d.advisoryUrl && <p><SafeLink url={d.advisoryUrl}>Official travel advisory</SafeLink></p>}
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
