import { setupWorker } from "msw/browser";
import { addTrip, db, handlers } from "./handlers";

// Demo data so `npm run dev:mock` has something to look at.
db.me = { id: "dev-user", email: "dev@example.com", homeCountry: "US", homeCurrency: "USD" };
const t = addTrip({ name: "Australia", startDate: "2026-03-14", endDate: "2026-03-24" });
t.stops.push(
  { id: "stop_a", version: 1, name: "Sydney", country: "AU", timezone: "Australia/Sydney", arrivalDate: "2026-03-14", departureDate: "2026-03-18" },
  { id: "stop_b", version: 1, name: "Brisbane", country: "AU", timezone: "Australia/Brisbane", arrivalDate: "2026-03-18", departureDate: "2026-03-24" },
);

export const worker = setupWorker(...handlers);
