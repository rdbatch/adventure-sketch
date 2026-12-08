import { Link } from "react-router-dom";
import { api } from "../api/api";
import type { S } from "../api/client";
import { useCountries } from "../lib/countries";
import { fmtDate } from "../lib/dates";
import { hoursPhrase, stayOffsetText } from "../lib/tz";
import { useLoad } from "../ui";

type Stop = Pick<S["Stop"], "id" | "country" | "timezone" | "arrivalDate" | "departureDate" | "cityId">;

/** Facts on a city card: country, language, currency and rate, time zone and difference from home, plus the briefing link. */
export function CityFacts({ tripId, stop, me }: { tripId: string; stop: Stop; me?: S["User"] }) {
  const countries = useCountries();
  // The header holds facts only; the sections are fetched (and polled) on the briefing page.
  const b = useLoad(async () => (stop.cityId ? api.briefing(tripId, stop.id) : undefined), [tripId, stop.id, stop.cityId]);
  const h = b.data?.header;
  const country = countries.find((c) => c.code === (stop.country ?? h?.country));
  const currency = h?.currency ?? country?.currencies[0];
  const zone = stop.timezone ?? h?.timezone;
  const homeName = me?.homeCity?.name;
  const homeZone = me?.homeCity?.timezone ?? h?.homeTimezone;
  const diff =
    stayOffsetText(zone, homeZone, homeName, stop.arrivalDate, stop.departureDate) ??
    (homeName && h?.hoursFromHome !== undefined ? hoursPhrase(h.hoursFromHome, homeName) : undefined);

  return (
    <div className="cityfacts">
      <dl className="facts">
        {h?.language && (<><dt>Language</dt><dd>{h.language.name}</dd></>)}
        {currency && (
          <>
            <dt>Currency</dt>
            <dd>
              {currency}
              {h?.fx && <> · 1 {h.fx.base} = {h.fx.rate.toFixed(h.fx.rate < 1 ? 4 : 2)} {h.fx.quote} <span className="muted">(as of {fmtDate(h.fx.asOf.slice(0, 10))})</span></>}
            </dd>
          </>
        )}
        {zone && (
          <>
            <dt>Time zone</dt>
            <dd>{zone}{diff && <> · <span data-testid="tz-diff">{diff}</span></>}</dd>
          </>
        )}
      </dl>
      <p><Link to={`/trips/${tripId}/stops/${stop.id}/briefing`}>Destination Briefing</Link></p>
    </div>
  );
}
