import { api } from "../api/api";
import type { S } from "../api/client";
import { useLoad } from "../ui";

let cache: Promise<S["CountryMeta"][]> | undefined;

/** The country table is static and public, so fetch it once per page load. */
export function loadCountries() {
  cache ??= api.countries().catch((e) => {
    cache = undefined;
    throw e;
  });
  return cache;
}

export function useCountries(): S["CountryMeta"][] {
  return useLoad(loadCountries, []).data ?? [];
}

export const countryOptions = (cs: S["CountryMeta"][]) => cs.map((c) => ({ value: c.code, label: `${c.name} (${c.code})` }));
