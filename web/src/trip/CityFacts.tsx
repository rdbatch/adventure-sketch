import { Link } from "react-router-dom";
import { api } from "../api/api";
import type { S } from "../api/client";
import { hoursPhrase, stayOffsetText } from "../lib/tz";
import { useLoad } from "../ui";
import { Clock, Languages, Sparkles } from "lucide-react";

type Stop = Pick<S["Stop"], "id" | "country" | "timezone" | "arrivalDate" | "departureDate" | "cityId">;

/** Facts on a city card: language, time zone and difference from home, plus the briefing link. */
export function CityFacts({ tripId, stop, me }: { tripId: string; stop: Stop; me?: S["User"] }) {
  // The header holds facts only; the sections are fetched (and polled) on the briefing page.
  const b = useLoad(async () => (stop.cityId ? api.briefing(tripId, stop.id) : undefined), [tripId, stop.id, stop.cityId]);
  const h = b.data?.header;
  const zone = stop.timezone ?? h?.timezone;
  const homeName = me?.homeCity?.name;
  const homeZone = me?.homeCity?.timezone ?? h?.homeTimezone;
  const diff =
    stayOffsetText(zone, homeZone, homeName, stop.arrivalDate, stop.departureDate) ??
    (homeName && h?.hoursFromHome !== undefined ? hoursPhrase(h.hoursFromHome, homeName) : undefined);

  return (
    <div className="cityfacts">
      <dl className="facts tiles">
        {h?.language && (<div><dt><Languages size={12} aria-hidden="true" />Language</dt><dd>{h.language.name}</dd></div>)}
        {zone && (
          <div>
            <dt><Clock size={12} aria-hidden="true" />Time zone</dt>
            <dd>{zone}{diff && <> · <span data-testid="tz-diff">{diff}</span></>}</dd>
          </div>
        )}
      </dl>
      <p><Link className="pill-link" to={`/trips/${tripId}/stops/${stop.id}/briefing`}><Sparkles size={15} aria-hidden="true" />Destination Briefing</Link></p>
    </div>
  );
}
