// SPDX-License-Identifier: GPL-3.0-or-later
//
// Tests for the globe's grouping and pointer handling (from the Globe Pilot prototype's
// globe.spec.ts ideas, rewritten 2026-12-16).

import { describe, expect, it } from 'vitest';

import { angularDistance, clusterLocations, clusterSpread } from './cluster';
import { paletteFor } from './palette';
import { DRAG_THRESHOLD_PX, PointerGesture } from './pointer-gesture';

const item = (key: string, latitude: number, longitude: number, weight = 1) => ({ key, latitude, longitude, weight });

describe('clusters', () => {
  it('groups nearby cities and keeps far ones apart', () => {
    const newYork = item('us/nyc', 40.71, -74.0, 5);
    const secaucus = item('us/uyk', 40.79, -74.06, 2);
    const london = item('gb/lon', 51.5, -0.13, 3);
    const clusters = clusterLocations([newYork, secaucus, london], 0.01);
    expect(clusters).toHaveLength(2);
    const group = clusters.find((c) => c.members.length === 2)!;
    // The heaviest city leads the group, so its key is stable.
    expect(group.key).toBe('group:us/nyc');
    expect(clusterSpread(group)).toBeLessThan(0.01);
  });

  it('groups sooner where an item asks for a larger distance (near the globe edge)', () => {
    const a = item('a', 0, 0, 2);
    const b = item('b', 0, 2, 1);
    const twoDegrees = (2 * Math.PI) / 180;
    expect(clusterLocations([a, b], twoDegrees * 0.9)).toHaveLength(2);
    // b sits near the edge and asks for a larger distance: they group.
    expect(clusterLocations([a, b], (x) => (x.key === 'b' ? twoDegrees * 1.5 : twoDegrees * 0.9))).toHaveLength(1);
  });

  it('works across the 180th meridian', () => {
    expect(angularDistance({ latitude: 0, longitude: 179.5 }, { latitude: 0, longitude: -179.5 })).toBeCloseTo((Math.PI / 180) * 1, 5);
    const clusters = clusterLocations([item('a', 0, 179.9), item('b', 0, -179.9)], 0.01);
    expect(clusters).toHaveLength(1);
    expect(Math.abs(clusters[0].longitude)).toBeGreaterThan(179);
  });
});

describe('pointer gestures', () => {
  it('is a click until the pointer moves past the threshold, then a drag for good', () => {
    const gesture = new PointerGesture(100, 100, 0);
    expect(gesture.move(100 + DRAG_THRESHOLD_PX - 1, 100, 10)).toEqual({ dx: 0, dy: 0 });
    expect(gesture.isDrag).toBe(false);
    // The first drag step counts from where the press started.
    expect(gesture.move(120, 100, 20).dx).toBe(20);
    gesture.move(100, 100, 30);
    expect(gesture.isDrag).toBe(true);
  });

  it('keeps no speed after the pointer rested', () => {
    const gesture = new PointerGesture(0, 0, 0);
    gesture.move(50, 0, 16);
    gesture.move(100, 0, 32);
    expect(gesture.releaseVelocity(40).vx).toBeGreaterThan(0);
    expect(gesture.releaseVelocity(500)).toEqual({ vx: 0, vy: 0 });
  });
});

describe('palette', () => {
  it('gives each mode its own accent and darkens the globe for Ghost', () => {
    expect(paletteFor('gaming').accent).not.toEqual(paletteFor('browsing').accent);
    expect(paletteFor('ghost').ocean[2]).toBeLessThan(paletteFor(undefined).ocean[2]);
  });
});
