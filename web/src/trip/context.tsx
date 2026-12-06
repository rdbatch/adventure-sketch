import { createContext, useContext } from "react";
import type { S } from "../api/client";
import type { Detail } from "../api/types";

export type { Detail };

export type TripCtx = {
  trip: Detail;
  canEdit: boolean;
  isOwner: boolean;
  /** The date the trip is "in progress" on, or undefined before/after the trip. */
  todayDate?: string;
  today?: S["TodayView"];
  reload: () => Promise<void>;
  /** Runs a write, then reloads. Returns false when it failed (409 shows the reload prompt). */
  mutate: (fn: () => Promise<unknown>) => Promise<boolean>;
};

export const TripContext = createContext<TripCtx | null>(null);

export function useTrip(): TripCtx {
  const c = useContext(TripContext);
  if (!c) throw new Error("useTrip outside TripPage");
  return c;
}
