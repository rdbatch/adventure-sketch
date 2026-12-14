---
inclusion: always
---
# Product: Adventure Sketch

Adventure Sketch is a collaborative trip itinerary planner. It replaces the shared Google Doc a group uses to plan a trip. Product name: Adventure Sketch. Resource prefix: `adventure-sketch`.

## Users
- Trip owners and travel companions (members) who sign in with Google through Cognito.
- Anyone with a share link (`/s/<token>`), read-only, no login.

## Features
- Trips with a cover colour and members (travel companions).
- Cities (stops) with dates, validated against an embedded GeoNames table (`cityId` is `<ISO2>-<GeoNames id>`).
- Per-city lists (places, activities, food and drink, transit) with nested items and a Booked status.
- Lodging, travel legs between cities, and a day-by-day plan.
- Share links: the owner ticks which sections to expose. The share page shows one collapsible pane per section for each city, with legs between cities. All text is plain text.
- Destination Briefing per city: country-level money, plugs, customs, laws and holidays, and city-level transit, airport, crime, weather and dish. Written by AI research with sources.
- Profile with a home country and home city. Money, customs and laws are framed for the viewer's home country.
- Currency conversion (FX rates from open.er-api.com).

## Non-goals
- No mobile app, no offline mode, no booking or payments.
- No user tracking beyond the documented CloudWatch RUM (see `docs/RUM.md`).
- Research is guidance. Crime and laws always tell the reader to check official sources.

Full contract: `docs/DESIGN.md` and `docs/openapi.yaml`.
