// SPDX-License-Identifier: GPL-3.0-or-later
// From the Globe Pilot prototype (a fork of the Mullvad VPN app), 2026. Changed 2026-12-16: the
// import path, and per-item grouping distances.

import type { Coordinate } from './3dmap';

export interface ClusterItem extends Coordinate {
  key: string;
  // Heavier items (e.g. cities with more servers) become the visible "seed" of their group.
  weight: number;
}

export interface Cluster<T extends ClusterItem> extends Coordinate {
  // Stable while the same seed leads the group, so hover and selection survive re-clustering.
  key: string;
  members: T[];
}

const DEGREES_TO_RADIANS = Math.PI / 180;

// The angle in radians between two coordinates on a sphere (haversine formula).
export function angularDistance(a: Coordinate, b: Coordinate): number {
  const lat1 = a.latitude * DEGREES_TO_RADIANS;
  const lat2 = b.latitude * DEGREES_TO_RADIANS;
  const dLat = lat2 - lat1;
  const dLon = (b.longitude - a.longitude) * DEGREES_TO_RADIANS;
  const h = Math.sin(dLat / 2) ** 2 + Math.cos(lat1) * Math.cos(lat2) * Math.sin(dLon / 2) ** 2;
  return 2 * Math.asin(Math.min(1, Math.sqrt(h)));
}

// The weighted center of a group of coordinates, computed in 3D so it works across the
// 180th meridian.
function centerOf(items: ReadonlyArray<ClusterItem>): Coordinate {
  let x = 0;
  let y = 0;
  let z = 0;
  for (const item of items) {
    const weight = Math.max(item.weight, 1);
    const lat = item.latitude * DEGREES_TO_RADIANS;
    const lon = item.longitude * DEGREES_TO_RADIANS;
    x += Math.cos(lat) * Math.cos(lon) * weight;
    y += Math.cos(lat) * Math.sin(lon) * weight;
    z += Math.sin(lat) * weight;
  }
  return {
    latitude: Math.atan2(z, Math.hypot(x, y)) / DEGREES_TO_RADIANS,
    longitude: Math.atan2(y, x) / DEGREES_TO_RADIANS,
  };
}

// Groups items that are closer to each other than the threshold (in radians). The heaviest items
// are placed first and everything within the threshold of them joins their group. The threshold
// may differ per item (the larger of the two counts), e.g. larger near the globe's edge where the
// curve squeezes places together on screen. Changed 2026-12-16: per-item thresholds.
export function clusterLocations<T extends ClusterItem>(
  items: ReadonlyArray<T>,
  threshold: number | ((item: T) => number),
): Array<Cluster<T>> {
  const thresholdOf = typeof threshold === 'number' ? () => threshold : threshold;
  const sorted = [...items].sort((a, b) => b.weight - a.weight || a.key.localeCompare(b.key));
  const groups: Array<{ seed: T; seedThreshold: number; members: T[] }> = [];

  for (const item of sorted) {
    const itemThreshold = thresholdOf(item);
    const group = groups.find(({ seed, seedThreshold }) => {
      const limit = Math.max(seedThreshold, itemThreshold);
      return limit > 0 && angularDistance(seed, item) <= limit;
    });

    if (group) {
      group.members.push(item);
    } else {
      groups.push({ seed: item, seedThreshold: itemThreshold, members: [item] });
    }
  }

  return groups.map(({ seed, members }) => {
    if (members.length === 1) {
      return { key: seed.key, latitude: seed.latitude, longitude: seed.longitude, members };
    }
    return { key: `group:${seed.key}`, ...centerOf(members), members };
  });
}

// The largest angle between a group's center and any of its members.
export function clusterSpread(cluster: Cluster<ClusterItem>): number {
  return cluster.members.reduce(
    (spread, member) => Math.max(spread, angularDistance(cluster, member)),
    0,
  );
}
