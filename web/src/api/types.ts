import type { S } from "./client";

// openapi-typescript drops `required` names that an allOf part does not also declare under `properties`
// (Stop.name, Item.title, Lodging.name, DayEntry.title). The contract does require them, so restore them here.
// A contract request asks to declare them; once done, these aliases can shrink to the generated types.
export type Stop = S["Stop"] & { name: string };
export type Item = S["Item"] & { title: string };
export type Lodging = S["Lodging"] & { name: string };
export type DayEntry = S["DayEntry"] & { title: string };
export type Day = Omit<S["Day"], "entries"> & { entries?: DayEntry[] };
export type Detail = Omit<S["TripDetail"], "stops" | "items" | "lodgings" | "days"> & {
  stops?: Stop[];
  items?: Item[];
  lodgings?: Lodging[];
  days?: Day[];
};
