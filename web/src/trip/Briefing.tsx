import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Link, useParams } from "react-router-dom";
import { ArrowLeft, ChevronDown } from "lucide-react";
import { api } from "../api/api";
import { errorMessage, type S } from "../api/client";
import type { Detail } from "../api/types";
import { CityInput } from "../CityInput";
import { config } from "../config";
import { fmtDate } from "../lib/dates";
import { hoursPhrase, stayOffsetText } from "../lib/tz";
import { Banner, Loading, SafeLink, Text, useLoad } from "../ui";
import { ACCEPT, Attribution, InfoTip, researchedLabel } from "./Money";
import { PlugTypeIcon } from "./PlugTypeIcon";

type Header = S["BriefingHeader"];
type Sections = S["BriefingSections"];
type Meta = S["BriefingSectionMeta"];

/** Seconds until the next poll: 5 s at first, then slower, never more than 30 s. */
export const pollDelayMs = (attempt: number) => Math.min(30, [5, 5, 5, 8, 12, 20][attempt] ?? 30) * 1000;
/** Stop polling after this many polls (about 15 minutes); the page still has a Reload button. */
export const MAX_POLLS = 40;

export const anyPending = (s?: Sections) => !!s && Object.values(s).some((x) => (x as Meta).status === "pending");

/** Loads the briefing and polls while any section is pending, with backoff. */
export function useBriefing(tripId: string, stopId: string) {
  const [data, setData] = useState<S["CityBriefing"]>();
  const [error, setError] = useState<string>();
  const [gaveUp, setGaveUp] = useState(false);
  const attempt = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout>>();

  const load = useCallback(async () => {
    clearTimeout(timer.current);
    try {
      const b = await api.briefing(tripId, stopId);
      setData(b);
      setError(undefined);
      if (anyPending(b.sections)) {
        if (attempt.current >= MAX_POLLS) {
          setGaveUp(true);
          return;
        }
        setGaveUp(false);
        timer.current = setTimeout(() => void load(), pollDelayMs(attempt.current++));
      } else {
        attempt.current = 0;
        setGaveUp(false);
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [tripId, stopId]);

  useEffect(() => {
    setData(undefined);
    attempt.current = 0;
    void load();
    return () => clearTimeout(timer.current);
  }, [load]);

  return { data, error, gaveUp, reload: () => { attempt.current = 0; return load(); } };
}

/* ---------- small pieces (plain text only) ---------- */

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const cap = (s: string) => s.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase());
const f = (c: number) => Math.round((c * 9) / 5 + 32);
const temp = (c: number) => `${Math.round(c)}°C (${f(c)}°F)`;

function Spinner() {
  return (
    <span role="status" className="spinner-wrap">
      <span className="spinner" aria-hidden="true" />
      <span className="spinner-dot" aria-hidden="true" /> Researching, this takes a few minutes
    </span>
  );
}

function Sources({ sources }: { sources?: S["BriefingSource"][] }) {
  const ok = (sources ?? []).filter((s) => /^https:\/\//i.test(s.url));
  if (!ok.length) return null;
  return (
    <>
      <h5>Sources</h5>
      <ul className="plain">
        {ok.map((s) => (
          <li key={s.url}><SafeLink https url={s.url}>{s.title || s.url}</SafeLink></li>
        ))}
      </ul>
    </>
  );
}

function Provenance({ meta }: { meta: Meta }) {
  if (!meta.researchedAt) return null;
  const day = meta.researchedAt.slice(0, 10);
  const text = meta.origin === "research" ? researchedLabel(meta.researchedAt) : meta.origin === "dataset" ? `Public data as of ${fmtDate(day)}` : `Reference data as of ${fmtDate(day)}`;
  return (
    <p className="muted ai-note">
      {text}
      {meta.stale ? ". This is more than a year old and is being updated." : ""}
    </p>
  );
}

function Official({ advisoryUrl }: { advisoryUrl?: string }) {
  return (
    <p className="official">
      Check official sources before you rely on this.
      {advisoryUrl && <> <SafeLink https url={advisoryUrl}>US State Department travel advisory</SafeLink></>}
    </p>
  );
}

/** A collapsible section. The heading is a button, so Enter and Space toggle it. */
function Collapsible({ id, title, status, children }: { id: string; title: string; status?: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState(true);
  const body = useId();
  return (
    <section className="bsec" id={`sec-${id}`} data-section={id}>
      <h3>
        <button type="button" className="bsec-toggle" aria-expanded={open} aria-controls={body} onClick={() => setOpen((o) => !o)}>
          <span className="bsec-title">{title}</span>
          {status}
          <span className="fold-chevron" aria-hidden="true"><ChevronDown size={18} /></span>
        </button>
      </h3>
      <div id={body} className="bsec-body" hidden={!open}>{children}</div>
    </section>
  );
}

/** Shared frame: status chip, spinner or failure note, the data, then sources and the date line. */
function Frame<T>({ id, title, sec, header, official, children }: { id: string; title: string; sec?: Meta & { data?: T }; header: Header; official?: boolean; children: (d: T) => ReactNode }) {
  const hasData = !!sec?.data;
  let status: ReactNode = null;
  if (!sec || (sec.status === "pending" && !hasData)) status = <Spinner />;
  else if (sec.status === "failed" && !hasData) status = <span className="fold-failed">Research failed for now</span>;
  else if (sec.status === "pending") status = <span className="muted">Updating…</span>;
  return (
    <Collapsible id={id} title={title} status={status}>
      {!sec || (sec.status === "pending" && !hasData) ? (
        <p className="muted">Researching, this takes a few minutes. This page updates by itself.</p>
      ) : !hasData ? (
        <p className="muted">We could not research this section right now. It will be tried again later.</p>
      ) : (
        <>
          {children(sec.data as T)}
          {(official || sec.checkOfficialSources) && <Official advisoryUrl={header.advisoryUrl} />}
          <Sources sources={sec.sources} />
          <Provenance meta={sec} />
        </>
      )}
      {official && !hasData && <Official advisoryUrl={header.advisoryUrl} />}
    </Collapsible>
  );
}

/* ---------- section bodies ---------- */

function MoneyBody({ d, header }: { d: S["MoneyData"]; header: Header }) {
  const ca = d.cardAcceptance;
  return (
    <>
      {d.cashUsage && <><h5>Cash</h5><Text>{d.cashUsage}</Text></>}
      {ca && (
        <>
          <h5>Cards</h5>
          <ul className="plain">
            {(["visa", "mastercard", "amex"] as const).map((k) => ca[k] && <li key={k}>{k === "amex" ? "Amex" : cap(k)}: {ACCEPT[ca[k]!] ?? ca[k]}</li>)}
          </ul>
          <Text>{ca.notes}</Text>
        </>
      )}
      {d.tips && <><h5>Tipping</h5><Text>{d.tips}</Text></>}
      {header.advisoryUrl && <p><SafeLink https url={header.advisoryUrl}>US State Department travel advisory</SafeLink></p>}
    </>
  );
}

function TransitBody({ d }: { d: S["TransitData"] }) {
  return (
    <>
      <Text>{d.summary}</Text>
      <ul className="plain">
        {d.services.map((s, i) => (
          <li key={i}>
            <strong>{cap(s.mode)}: {s.name}</strong>
            {s.hours && <div className="muted">{s.hours}</div>}
            {s.notes && <div>{s.notes}</div>}
          </li>
        ))}
      </ul>
      {d.farePayment && (
        <>
          <h5>Paying fares</h5>
          <p>{d.farePayment.methods.map(cap).join(", ")}</p>
          <Text>{d.farePayment.notes}</Text>
        </>
      )}
    </>
  );
}

function AirportBody({ d }: { d: S["AirportData"] }) {
  return (
    <>
      {!d.hasInternationalAirport && <p>This city has no major international airport.</p>}
      {d.airport && (
        <p>
          <strong>{d.airport.name}</strong>
          {d.airport.iataCode ? ` (${d.airport.iataCode})` : ""}
          {d.airport.distanceToCenterKm !== undefined ? `, ${d.airport.distanceToCenterKm} km from the centre` : ""}
        </p>
      )}
      <h5>Getting to the city</h5>
      <ul className="plain">
        {d.options.map((o, i) => (
          <li key={i}>
            <strong>{cap(o.mode)}</strong>
            {o.durationMinutes ? ` · about ${o.durationMinutes} min` : ""}
            <div>{o.description}</div>
          </li>
        ))}
      </ul>
      <Text>{d.notes}</Text>
    </>
  );
}

function CrimeBody({ d }: { d: S["CrimeData"] }) {
  return (
    <>
      <Text>{d.summary}</Text>
      {d.pickpocketing && (
        <>
          <h5>Pickpocketing</h5>
          <p>Risk: {d.pickpocketing.risk}</p>
          {d.pickpocketing.hotspots && d.pickpocketing.hotspots.length > 0 && <p>Hotspots: {d.pickpocketing.hotspots.join(", ")}</p>}
          <Text>{d.pickpocketing.tips}</Text>
        </>
      )}
      {d.areasToAvoid && d.areasToAvoid.length > 0 && (
        <>
          <h5>Areas to take care in</h5>
          <ul className="plain">{d.areasToAvoid.map((a, i) => <li key={i}><strong>{a.name}</strong>: {a.reason}</li>)}</ul>
        </>
      )}
      {d.scams && d.scams.length > 0 && (
        <>
          <h5>Common scams</h5>
          <ul className="plain">{d.scams.map((a, i) => <li key={i}><strong>{a.name}</strong>: {a.description}</li>)}</ul>
        </>
      )}
    </>
  );
}

function PlugsBody({ d }: { d: S["PlugsData"] }) {
  return (
    <>
      <p>Plug {d.plugTypes.length > 1 ? "types" : "type"}: <strong>{d.plugTypes.join(", ")}</strong></p>
      {d.plugTypes.length > 0 && (
        <ul className="plug-types">
          {d.plugTypes.map((t) => (
            <li key={t} className="plug-type">
              <PlugTypeIcon type={t} />
              <span>Type {t}</span>
            </li>
          ))}
        </ul>
      )}
      <p>{d.voltage} V, {d.frequencyHz} Hz</p>
      <Text>{d.notes}</Text>
    </>
  );
}

/** Trip months first and large, then all 12 months as a table. */
export function WeatherBody({ d }: { d: S["WeatherData"] }) {
  const trip = d.months.filter((m) => d.tripMonths.includes(m.month));
  return (
    <>
      {trip.length > 0 ? (
        <>
          <h5>During your trip</h5>
          <ul className="plain monthcards">
            {trip.map((m) => (
              <li key={m.month} className="card monthcard">
                <strong>{MONTHS[m.month - 1]}</strong>
                <div>High {temp(m.avgHighC)}</div>
                <div>Low {temp(m.avgLowC)}</div>
                <div className="muted">{Math.round(m.rainyDays)} rainy days</div>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <p className="muted">Add dates to this city to see the weather for your trip.</p>
      )}
      <h5>All year</h5>
      <div className="tablewrap">
        <table className="stay weather">
          <caption className="sr-only">Average weather by month</caption>
          <thead>
            <tr><th scope="col">Month</th><th scope="col">High</th><th scope="col">Low</th><th scope="col">Rainy days</th></tr>
          </thead>
          <tbody>
            {d.months.map((m) => (
              <tr key={m.month} className={d.tripMonths.includes(m.month) ? "trip-month" : undefined}>
                <th scope="row">{MONTHS[m.month - 1].slice(0, 3)}{d.tripMonths.includes(m.month) && <span className="sr-only"> (your trip)</span>}</th>
                <td>{Math.round(m.avgHighC)}°C</td>
                <td>{Math.round(m.avgLowC)}°C</td>
                <td>{Math.round(m.rainyDays)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

function NotesBody({ summary, items }: { summary?: string; items: (S["BriefingNote"] & { severity?: string })[] }) {
  return (
    <>
      <Text>{summary}</Text>
      <ul className="plain">
        {items.map((n, i) => (
          <li key={i}>
            <strong>{n.topic}</strong>
            {n.severity && n.severity !== "notice" && <span className={`badge sev-${n.severity}`}>{n.severity === "serious" ? "Serious" : "Important"}</span>}
            <div>{n.advice}</div>
          </li>
        ))}
      </ul>
    </>
  );
}

function HolidaysBody({ d }: { d: S["HolidaysData"] }) {
  if (!d.items.length) return <p>No public holidays during your stay.</p>;
  return (
    <ul className="plain">
      {d.items.map((h, i) => (
        <li key={i}>
          <span className="time">{fmtDate(h.date)}</span> {h.name}
          {h.localName && h.localName !== h.name ? <span className="muted"> ({h.localName})</span> : null}
          {h.scope === "regional" && <span className="badge">Some regions only</span>}
        </li>
      ))}
    </ul>
  );
}

function DishBody({ d }: { d: S["DishData"] }) {
  return (
    <ul className="plain">
      {d.dishes.map((x, i) => (
        <li key={i}>
          <strong>{x.name}</strong>
          {x.localName && x.localName !== x.name ? <span className="muted"> ({x.localName})</span> : null}
          <div>{x.description}</div>
        </li>
      ))}
    </ul>
  );
}

/** Pane titles of the briefing sections a share link can include, keyed by briefing section name. */
export const SHARED_BRIEFING_TITLE: Record<string, string> = {
  transit: "Transit", airport: "Airport info", crime: "Crime", plugs: "Plugs and voltage", weather: "Weather",
  customs: "Customs", laws: "Local laws", holidays: "National holidays", dish: "Local dish",
};

/** One briefing section as a share page shows it: plain text, stored data only, never a spinner or a trigger. */
export function SharedSectionContent({ id, sec }: { id: string; sec?: Meta & { data?: unknown } }) {
  if (!sec?.data) return <p className="muted">{sec?.status === "failed" ? "This section is not available." : "This section has not been researched yet."}</p>;
  const d = sec.data;
  return (
    <>
      {id === "transit" && <TransitBody d={d as S["TransitData"]} />}
      {id === "airport" && <AirportBody d={d as S["AirportData"]} />}
      {id === "crime" && <CrimeBody d={d as S["CrimeData"]} />}
      {id === "plugs" && <PlugsBody d={d as S["PlugsData"]} />}
      {id === "weather" && <WeatherBody d={d as S["WeatherData"]} />}
      {(id === "customs" || id === "laws") && <NotesBody summary={(d as S["CustomsData"]).summary} items={(d as S["CustomsData"]).items} />}
      {id === "holidays" && <HolidaysBody d={d as S["HolidaysData"]} />}
      {id === "dish" && <DishBody d={d as S["DishData"]} />}
      {(id === "crime" || id === "laws" || sec.checkOfficialSources) && <Official />}
      <Sources sources={sec.sources} />
      <Provenance meta={sec} />
    </>
  );
}

/* ---------- header ---------- */

function FlagImg({ h }: { h: Header }) {
  const [bad, setBad] = useState(false);
  if (h.flag && !bad && /^\/meta\/flags\/[A-Z]{2}\.svg$/.test(h.flag.path))
    return <img className="flag" src={`${config.apiBase}${h.flag.path}`} alt={`Flag of ${h.countryName}`} width={64} height={43} onError={() => setBad(true)} />;
  return h.flagEmoji ? <span className="flag-emoji" role="img" aria-label={`Flag of ${h.countryName}`}>{h.flagEmoji}</span> : null;
}

export function BriefingHeader({ h, homeName, arrival, departure }: { h: Header; homeName?: string; arrival?: string; departure?: string }) {
  const place = [h.cityName, h.countryName].filter(Boolean).join(", ");
  // The browser computes the offset for the stay; the server's hours are the fallback.
  const home = homeName ?? "your home city";
  const diff =
    stayOffsetText(h.timezone, h.homeTimezone, homeName, arrival, departure) ??
    (h.hoursFromHome !== undefined
      ? hoursPhrase(h.hoursFromHome, home) + (h.hoursFromHomeAtDeparture !== undefined ? `, ${hoursPhrase(h.hoursFromHomeAtDeparture, home)} on departure` : "")
      : undefined);
  return (
    <header className="bhead card">
      <FlagImg h={h} />
      <div>
        <h2>{place}</h2>
        <dl className="facts">
          {h.language && (<><dt>Language</dt><dd>{h.language.name}</dd></>)}
          {h.currency && (
            <>
              <dt>Currency</dt>
              <dd>
                {h.currency}
                {h.fx && (
                  <>
                    {" · "}1 {h.fx.base} = {h.fx.rate.toFixed(h.fx.rate < 1 ? 4 : 2)} {h.fx.quote}
                    <span className="muted"> (as of {fmtDate(h.fx.asOf.slice(0, 10))})</span>
                    {h.fx.source && <> <InfoTip label="Exchange rate source"><Attribution text={h.fx.source} /></InfoTip></>}
                  </>
                )}
              </dd>
            </>
          )}
          {h.timezone && (
            <>
              <dt>Time zone</dt>
              <dd>{h.timezone}{diff && <> · <span data-testid="tz-diff">{diff}</span></>}</dd>
            </>
          )}
        </dl>
      </div>
    </header>
  );
}

function FlagCredit({ f }: { f: S["FlagInfo"] }) {
  return (
    <footer className="muted flag-credit">
      Flag: {f.license}
      {f.author ? `, ${f.author}` : ""}. <SafeLink https url={f.sourceUrl}>Wikimedia Commons</SafeLink>
    </footer>
  );
}

/* ---------- page ---------- */

function CityPicker({ trip, stopId, onDone }: { trip: Detail; stopId: string; onDone: () => void }) {
  const stop = trip.stops?.find((s) => s.id === stopId);
  const [text, setText] = useState(stop?.name ?? "");
  const [err, setErr] = useState<string>();
  const id = useId();
  if (!stop) return null;
  const canEdit = trip.role !== "viewer";
  return (
    <div className="card">
      <p>Pick the city from the list to get its briefing. {!canEdit && "Ask an editor of this trip to do this."}</p>
      {err && <Banner>{err}</Banner>}
      {canEdit && (
        <div className="field">
          <label htmlFor={id}>City</label>
          <CityInput
            id={id}
            value={text}
            onText={setText}
            onPick={(c) => {
              setText(c.name);
              if (!c.cityId) return;
              api.updateStop(trip.id, stop.id, { version: stop.version, name: c.name, cityId: c.cityId }).then(onDone, (e) => setErr(errorMessage(e)));
            }}
          />
        </div>
      )}
    </div>
  );
}

export function BriefingPage() {
  const { tripId = "", stopId = "" } = useParams();
  const trip = useLoad(() => api.trip(tripId) as Promise<Detail>, [tripId, stopId]);
  const me = useLoad(api.me, []);
  const { data, error, gaveUp, reload } = useBriefing(tripId, stopId);
  const stop = trip.data?.stops?.find((s) => s.id === stopId);

  if (error && !data) return <Banner>{error} <Link to={`/trips/${tripId}`}>Back to the trip</Link></Banner>;
  if (!data) return <Loading what="Loading briefing" />;
  const h = data.header;
  const s = data.sections;
  const homeName = me.data?.homeCity?.name;
  return (
    <div className="stack briefing">
      <Link className="back" to={`/trips/${tripId}`}><ArrowLeft size={16} aria-hidden="true" />Back to {trip.data?.name ?? "the trip"}</Link>
      <h2 className="sr-only">Destination Briefing{stop ? `: ${stop.name}` : ""}</h2>
      {error && <Banner>{error}</Banner>}
      {h && <BriefingHeader h={h} homeName={homeName} arrival={stop?.arrivalDate} departure={stop?.departureDate} />}
      {!h && stop && <h2>{stop.name}</h2>}
      {data.needsHomeCity && (
        <p className="muted">Set your home city in your <Link to="/profile">profile</Link> to see the time difference.</p>
      )}
      {data.needsCity && trip.data && <CityPicker trip={trip.data} stopId={stopId} onDone={() => { void trip.reload(); void reload(); }} />}
      {s && h && (
        <>
          {gaveUp && <Banner kind="warn" action={<button onClick={() => void reload()}>Check again</button>}>Some sections are still being researched.</Banner>}
          <Frame id="money" title="Money and Payments" sec={s.money} header={h}>{(d) => <MoneyBody d={d} header={h} />}</Frame>
          <Frame id="transit" title="Transit" sec={s.transit} header={h}>{(d) => <TransitBody d={d} />}</Frame>
          <Frame id="airport" title="Airport Info" sec={s.airport} header={h}>{(d) => <AirportBody d={d} />}</Frame>
          <Frame id="crime" title="Crime" sec={s.crime} header={h} official>{(d) => <CrimeBody d={d} />}</Frame>
          <Frame id="plugs" title="Plugs and voltage" sec={s.plugs} header={h}>{(d) => <PlugsBody d={d} />}</Frame>
          <Frame id="weather" title="Weather" sec={s.weather} header={h}>{(d) => <WeatherBody d={d} />}</Frame>
          <Frame id="customs" title="Customs" sec={s.customs} header={h}>{(d) => <NotesBody summary={d.summary} items={d.items} />}</Frame>
          <Frame id="laws" title="Local laws" sec={s.laws} header={h} official>{(d) => <NotesBody summary={d.summary} items={d.items} />}</Frame>
          <Frame id="holidays" title="National holidays" sec={s.holidays} header={h}>{(d) => <HolidaysBody d={d} />}</Frame>
          <Frame id="dish" title="Local dish" sec={s.dish} header={h}>{(d) => <DishBody d={d} />}</Frame>
        </>
      )}
      {h?.flag && <FlagCredit f={h.flag} />}
    </div>
  );
}
