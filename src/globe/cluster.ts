// SPDX-License-Identifier: GPL-3.0-or-later
// From the Globe Pilot prototype (a fork of the Mullvad VPN app), 2026. Unchanged except the
// import path (2026-12-16).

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

// Groups items that are closer to each other than `thresholdRadians`. The heaviest items are
// placed first and everything within the threshold of them joins their group. The grouping
// only depends on the threshold (i.e. the zoom level), not on how the globe is rotated, so the
// dots don't jump around while spinning.
export function clusterLocations<T extends ClusterItem>(
  items: ReadonlyArray<T>,
  thresholdRadians: number,
): Array<Cluster<T>> {
  const sorted = [...items].sort((a, b) => b.weight - a.weight || a.key.localeCompare(b.key));
  const groups: Array<{ seed: T; members: T[] }> = [];

  for (const item of sorted) {
    const group =
      thresholdRadians > 0
        ? groups.find(({ seed }) => angularDistance(seed, item) <= thresholdRadians)
        : undefined;

    if (group) {
      group.members.push(item);
    } else {
      groups.push({ seed: item, members: [item] });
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
