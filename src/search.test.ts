// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { City } from './api';
import { normalizeSearchText, searchGlobe, serverCountLabel } from './search';

const city = (countryCode: string, countryName: string, cityCode: string, cityName: string): City => ({
  key: `${countryCode}/${cityCode}`,
  countryCode,
  countryName,
  cityCode,
  cityName,
  latitude: 0,
  longitude: 0,
  totalServers: 2,
  activeServers: 2,
  daitaServers: 1,
});

const cities = [
  city('se', 'Sweden', 'got', 'Gothenburg'),
  city('se', 'Sweden', 'mma', 'Malmö'),
  city('se', 'Sweden', 'sto', 'Stockholm'),
  city('br', 'Brazil', 'sao', 'São Paulo'),
  city('us', 'USA', 'nyc', 'New York, NY'),
];

describe('search', () => {
  it('ignores accents and case', () => {
    expect(normalizeSearchText('  São MALMÖ ')).toBe('sao malmo');
    expect(searchGlobe(cities, 'malmo')).toEqual([{ kind: 'city', city: cities[1] }]);
    expect(searchGlobe(cities, 'sao')[0]).toEqual({ kind: 'city', city: cities[3] });
  });

  it('lists a country before its cities', () => {
    // "Sweden" and "Stockholm" both start with "s": the country comes first.
    const results = searchGlobe(cities, 's');
    expect(results[0]).toMatchObject({ kind: 'country', countryCode: 'se' });
    expect(results).toContainEqual({ kind: 'city', city: cities[2] });
    // Names that only contain the query come last ("USA").
    expect(results[results.length - 1]).toMatchObject({ kind: 'country', countryCode: 'us' });
  });

  it('finds a word inside a name and a country by its code', () => {
    expect(searchGlobe(cities, 'york')[0]).toEqual({ kind: 'city', city: cities[4] });
    expect(searchGlobe(cities, 'us')[0]).toMatchObject({ kind: 'country', countryCode: 'us' });
  });

  it('returns nothing for an empty query', () => {
    expect(searchGlobe(cities, '   ')).toEqual([]);
  });

  it('labels server counts', () => {
    expect(serverCountLabel(3, 3)).toBe('3 servers');
    expect(serverCountLabel(1, 1)).toBe('1 server');
    expect(serverCountLabel(2, 3)).toBe('2 of 3 servers online');
    expect(serverCountLabel(0, 3)).toBe('No servers online');
  });
});
