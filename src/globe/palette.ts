// SPDX-License-Identifier: GPL-3.0-or-later
//
// Colours of the globe and the accent of each mode. From the Globe Pilot prototype
// (globe-theme.ts, 2026): the "deep space" theme and the mode accents; trimmed to what Globe
// Pilot uses on 2026-12-16.

import type { ModeName } from '../api';

export type Rgb = [number, number, number];

export interface GlobePalette {
  space: Rgb;
  ocean: Rgb;
  land: Rgb;
  accent: Rgb;
  accentText: Rgb;
}

const BASE: GlobePalette = {
  space: [7, 14, 22],
  ocean: [16, 30, 46],
  land: [33, 60, 88],
  accent: [97, 204, 255],
  accentText: [150, 220, 255],
};

const MODE_ACCENTS: Record<ModeName, { accent: Rgb; accentText: Rgb; darken: number }> = {
  gaming: { accent: [0, 255, 157], accentText: [120, 255, 200], darken: 1 },
  browsing: { accent: [64, 156, 255], accentText: [150, 200, 255], darken: 1 },
  ghost: { accent: [150, 92, 255], accentText: [200, 170, 255], darken: 0.7 },
};

const darken = ([r, g, b]: Rgb, factor: number): Rgb => [
  Math.round(r * factor),
  Math.round(g * factor),
  Math.round(b * factor),
];

/** The palette for the mode that is active (or being switched to); the base one otherwise. */
export function paletteFor(mode: ModeName | undefined | null): GlobePalette {
  if (!mode) return BASE;
  const { accent, accentText, darken: factor } = MODE_ACCENTS[mode];
  return {
    space: darken(BASE.space, factor),
    ocean: darken(BASE.ocean, factor),
    land: darken(BASE.land, factor),
    accent,
    accentText,
  };
}

export const rgb = ([r, g, b]: Rgb) => `rgb(${r}, ${g}, ${b})`;
