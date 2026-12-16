// SPDX-License-Identifier: GPL-3.0-or-later
//
// Finding countries and cities by name. From the Globe Pilot prototype (globe-city-data.ts, 2026);
// changed 2026-12-16 to work on the backend's city list.

import type { City } from './api';

export type SearchResult =
  | { kind: 'country'; countryCode: string; countryName: string; cities: City[] }
  | { kind: 'city'; city: City };

/** Lower case without accents, so "malmo" finds "Malmö" and "sao" finds "São Paulo". */
export function normalizeSearchText(text: string): string {
  return text.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase().trim();
}

/**
 * Countries and cities whose names match the query. Names starting with the query come first,
 * then names with a word starting with it, then names containing it. Countries come before their
 * cities.
 */
export function searchGlobe(cities: ReadonlyArray<City>, query: string, limit = 8): SearchResult[] {
  const needle = normalizeSearchText(query);
  if (needle.length === 0) return [];

  const rank = (name: string): number | undefined => {
    const haystack = normalizeSearchText(name);
    if (haystack.startsWith(needle)) return 0;
    if (haystack.split(/[\s,.-]+/).some((word) => word.startsWith(needle))) return 1;
    if (haystack.includes(needle)) return 2;
    return undefined;
  };

  const countries = new Map<string, City[]>();
  for (const city of cities) {
    const list = countries.get(city.countryCode) ?? [];
    list.push(city);
    countries.set(city.countryCode, list);
  }

  const ranked: Array<{ rank: number; order: number; name: string; result: SearchResult }> = [];
  for (const [countryCode, countryCities] of countries) {
    const countryName = countryCities[0].countryName;
    const countryRank = rank(countryName) ?? (normalizeSearchText(countryCode) === needle ? 0 : undefined);
    if (countryRank !== undefined) {
      ranked.push({
        rank: countryRank,
        order: 0,
        name: countryName,
        result: { kind: 'country', countryCode, countryName, cities: countryCities },
      });
    }
  }
  for (const city of cities) {
    const cityRank = rank(city.cityName);
    if (cityRank !== undefined) {
      ranked.push({ rank: cityRank, order: 1, name: city.cityName, result: { kind: 'city', city } });
    }
  }

  return ranked
    .sort((a, b) => a.rank - b.rank || a.order - b.order || a.name.localeCompare(b.name))
    .slice(0, limit)
    .map(({ result }) => result);
}

export function serverCountLabel(active: number, total: number): string {
  if (total === 0 || active === 0) return 'No servers online';
  const noun = total === 1 ? 'server' : 'servers';
  return active === total ? `${total} ${noun}` : `${active} of ${total} ${noun} online`;
}
