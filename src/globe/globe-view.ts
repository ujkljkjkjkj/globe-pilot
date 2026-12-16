// SPDX-License-Identifier: GPL-3.0-or-later
//
// The interactive globe: drawing, dragging, zooming, keyboard control, the hover tooltip and the
// city card. Ported from the Globe Pilot prototype's Map.tsx (2026, itself based on the Mullvad
// VPN app's map) to plain TypeScript on 2026-12-16. Changed: no React, no idle spin (frames are
// only drawn while something changes), and the tooltip and card contents come from the caller.

import GlMap, { ConnectionState, type Coordinate, type GlobeDot, type MapData, type ScreenPoint } from './3dmap';
import { angularDistance, type Cluster, clusterLocations, clusterSpread } from './cluster';
import type { GlobePalette } from './palette';
import { PointerGesture } from './pointer-gesture';
import type { City } from '../api';

export interface GlobeCity extends City {
  weight: number;
}

/** Which cities are special right now. Empty in streamer mode. */
export interface Highlights {
  connected?: string;
  connecting?: string;
  error?: string;
  selected?: string;
  entry?: string;
}

/** What the card shows: one city, or a list of cities too close together to click apart. */
export type CardTarget =
  | { kind: 'city'; key: string }
  | { kind: 'group'; keys: string[]; latitude: number; longitude: number; title?: string };

export interface GlobeViewOptions {
  renderTooltip(cities: City[]): Node;
  renderCard(target: CardTarget, cities: City[], close: () => void, choose: (city: City) => void): Node;
  onFirstFrame?(): void;
}

// Dots closer to each other than this on screen (CSS pixels) are grouped into one. Big enough
// that the discs of neighbouring groups don't touch.
const CLUSTER_RADIUS_PX = 22;
// The groups are recomputed when the height above the surface has changed by more than this
// fraction, or the globe has turned more than this angle.
const RECLUSTER_ZOOM_CHANGE = 0.08;
const RECLUSTER_TURN_RADIANS = (4 * Math.PI) / 180;
// Group counts are written only on groups facing the viewer at least this much (1 = straight on).
const BADGE_MIN_FACING = 0.35;
// A connection change doesn't move the camera if the user moved it this recently.
const RECENT_INTERACTION_MS = 5_000;
// Default view when nothing is known: Europe.
const DEFAULT_LOCATION: Coordinate = { latitude: 50, longitude: 10 };

type DotState = 'connected' | 'connecting' | 'error' | 'selected' | 'entry' | 'active' | 'inactive';

const DOT_PRIORITY: DotState[] = ['connected', 'connecting', 'error', 'selected', 'entry', 'active', 'inactive'];

const DOT_COLORS: Record<DotState, GlobeDot['color']> = {
  connected: [0.27, 0.86, 0.37, 1.0],
  connecting: [1.0, 0.78, 0.25, 1.0],
  error: [0.95, 0.3, 0.27, 1.0],
  selected: [0.92, 0.96, 1.0, 1.0],
  // Pink, so it stands apart from Ghost's purple dots.
  entry: [1.0, 0.5, 0.76, 1.0],
  active: [0.38, 0.8, 1.0, 0.95],
  inactive: [0.5, 0.56, 0.62, 0.3],
};

function cityDotState(city: GlobeCity, h: Highlights): DotState {
  if (city.key === h.connected) return 'connected';
  if (city.key === h.connecting) return 'connecting';
  if (city.key === h.error) return 'error';
  if (city.key === h.selected) return 'selected';
  if (city.key === h.entry) return 'entry';
  if (city.activeServers === 0) return 'inactive';
  return 'active';
}

function clusterDotState(cluster: Cluster<GlobeCity>, h: Highlights): DotState {
  let best = DOT_PRIORITY.length - 1;
  for (const city of cluster.members) best = Math.min(best, DOT_PRIORITY.indexOf(cityDotState(city, h)));
  return DOT_PRIORITY[best];
}

function dotSize(cluster: Cluster<GlobeCity>, state: DotState, hovered: boolean): number {
  const servers = cluster.members.reduce((sum, city) => sum + city.activeServers, 0);
  let size =
    cluster.members.length > 1
      ? 22 + Math.min(10, 3 * Math.log2(cluster.members.length))
      : 12 + Math.min(6, 1.5 * Math.log2(servers + 1));
  if (state !== 'active' && state !== 'inactive') size += 4;
  return hovered ? size * 1.35 : size;
}

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), Math.max(min, max));

export class GlobeView {
  public readonly element: HTMLDivElement;
  private canvas: HTMLCanvasElement;
  private tooltip: HTMLDivElement;
  private card: HTMLDivElement;
  private pulse: HTMLDivElement;
  private badgeLayer: HTMLDivElement;
  private badges = new Map<string, HTMLDivElement>();
  private pulsedKey?: string;
  /** Groups drawn as discs, i.e. the ones whose count is written on them. */
  private discs = new Set<string>();

  private map?: GlMap;
  private mapData?: MapData;
  private paused = false;
  private restoreAt?: Coordinate;
  private frame?: number;
  private firstFrameDone = false;

  private cities: GlobeCity[] = [];
  private highlights: Highlights = {};
  private palette?: GlobePalette;
  private marker: { coordinate?: Coordinate; state: ConnectionState } = { state: ConnectionState.noMarker };

  private clusters: Array<Cluster<GlobeCity>> = [];
  private clusterZoom?: number;
  private clusterView?: Coordinate;
  private needsRecluster = true;
  private dotsDirty = true;

  private gesture?: PointerGesture;
  private lastInteraction?: number;
  private hovered?: Cluster<GlobeCity>;
  private cardTarget?: CardTarget;
  private readonly allowMotion = !window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  public constructor(private options: GlobeViewOptions) {
    this.canvas = document.createElement('canvas');
    this.canvas.className = 'globe-canvas';
    this.canvas.tabIndex = 0;
    this.canvas.setAttribute('role', 'application');
    this.canvas.setAttribute(
      'aria-label',
      'Globe with server cities. Drag or use the arrow keys to spin, scroll or press + and - to zoom, Enter to open the city in the middle, Home to see the whole globe.',
    );
    this.badgeLayer = this.div('globe-badges');
    this.pulse = this.div('globe-pulse');
    this.tooltip = this.div('globe-tooltip');
    this.card = this.div('globe-card');
    this.card.setAttribute('role', 'dialog');
    this.element = this.div('globe');
    this.element.append(this.canvas, this.badgeLayer, this.pulse, this.tooltip, this.card);

    this.canvas.addEventListener('pointerdown', (e) => this.onPointerDown(e));
    this.canvas.addEventListener('pointermove', (e) => this.onPointerMove(e));
    this.canvas.addEventListener('pointerup', (e) => this.onPointerUp(e));
    this.canvas.addEventListener('pointercancel', () => this.onPointerCancel());
    this.canvas.addEventListener('pointerleave', () => !this.gesture && this.setHover(undefined));
    this.canvas.addEventListener('wheel', (e) => this.onWheel(e), { passive: false });
    this.canvas.addEventListener('keydown', (e) => this.onKeyDown(e));
    // A graphics driver update or reset can take the drawing context away: rebuild the globe
    // when it comes back, instead of staying black until restart.
    this.canvas.addEventListener('webglcontextlost', (event) => {
      event.preventDefault();
      if (this.frame !== undefined) cancelAnimationFrame(this.frame);
      this.frame = undefined;
      this.restoreAt = this.map?.getCoordinate();
      this.map = undefined;
    });
    this.canvas.addEventListener('webglcontextrestored', () => {
      if (this.mapData) this.start(this.mapData, this.restoreAt);
    });
    new ResizeObserver(() => this.resize()).observe(this.element);
    // Moving the window to a screen with other scaling changes the pixel ratio but not the size.
    const watchPixelRatio = () =>
      window
        .matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`)
        .addEventListener('change', () => (this.resize(), watchPixelRatio()), { once: true });
    watchPixelRatio();
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        if (this.frame !== undefined) cancelAnimationFrame(this.frame);
        this.frame = undefined;
      } else {
        this.wake();
      }
    });
  }

  private div(className: string) {
    const element = document.createElement('div');
    element.className = className;
    return element;
  }

  /** Starts drawing once the map data has loaded. */
  public start(data: MapData, start?: Coordinate) {
    this.mapData = data;
    const gl = this.canvas.getContext('webgl2', { antialias: true });
    if (!gl) throw new Error('This computer can’t draw the globe (WebGL 2 is not available).');
    this.resize(false);
    this.map = new GlMap(gl, data, start ?? DEFAULT_LOCATION, this.marker.state);
    this.map.setLocation(this.marker.coordinate ?? start ?? DEFAULT_LOCATION, this.marker.state);
    if (this.palette) this.map.setPalette(this.palette);
    this.map.updateViewport();
    this.needsRecluster = true;
    this.wake();
  }

  public focus() {
    this.canvas.focus();
  }

  public setCities(cities: City[]) {
    this.cities = cities.map((city) => ({ ...city, weight: city.activeServers }));
    this.needsRecluster = true;
    if (this.cardTarget && this.cardCities(this.cardTarget).length === 0) this.closeCard();
    this.refreshCard();
    this.wake();
  }

  public setHighlights(highlights: Highlights) {
    const before = JSON.stringify(this.highlights);
    this.highlights = highlights;
    if (before !== JSON.stringify(highlights)) {
      this.dotsDirty = true;
      const follow = highlights.connected ?? highlights.connecting;
      if (follow && follow !== (JSON.parse(before) as Highlights).connected) this.followConnection(follow);
      this.wake();
    }
  }

  public setPalette(palette: GlobePalette) {
    this.palette = palette;
    this.map?.setPalette(palette);
    this.dotsDirty = true;
    this.wake();
  }

  /** Shows the whole globe from a neutral spot, e.g. so streamer mode doesn't stay centred on
   * the connected city. */
  public showNeutralOverview() {
    const map = this.map;
    this.closeCard();
    if (!map) return;
    map.flyTo(DEFAULT_LOCATION, map.overviewZoom(), performance.now() / 1000, this.allowMotion);
    this.wake();
  }

  /** The "you are here" marker, used when the connection's city isn't a dot on the globe. */
  public setMarker(coordinate: Coordinate | undefined, state: ConnectionState) {
    this.marker = { coordinate, state: coordinate ? state : ConnectionState.noMarker };
    this.map?.setLocation(coordinate ?? DEFAULT_LOCATION, this.marker.state);
    this.wake();
  }

  /** Re-renders the card's contents, e.g. after the connection changed. */
  public refreshCard() {
    if (!this.cardTarget) {
      this.card.replaceChildren();
      this.card.classList.remove('open');
      return;
    }
    const cities = this.cardCities(this.cardTarget);
    this.card.replaceChildren(
      this.options.renderCard(
        this.cardTarget,
        cities,
        () => this.closeCard(),
        (city) => this.setCard({ kind: 'city', key: city.key }),
      ),
    );
    this.card.classList.add('open');
    this.wake();
  }

  public closeCard() {
    this.setCard(undefined);
  }

  public get isCardOpen() {
    return this.cardTarget !== undefined;
  }

  private setCard(target: CardTarget | undefined) {
    this.cardTarget = target;
    this.refreshCard();
  }

  private cardCities(target: CardTarget): City[] {
    const keys = target.kind === 'city' ? [target.key] : target.keys;
    return this.cities.filter((city) => keys.includes(city.key));
  }

  /** Flies to a city and opens its card, like clicking its dot. */
  public openCity(key: string) {
    const map = this.map;
    const city = this.cities.find((c) => c.key === key);
    if (!map || !city) return;
    const focusZoom = Math.min(map.getTargetZoom(), 1 + (map.overviewZoom() - 1) * 0.45);
    this.setCard({ kind: 'city', key });
    map.flyTo(city, focusZoom, performance.now() / 1000, this.allowMotion);
    this.markInteraction();
    this.wake();
  }

  /** Flies to a country, zoomed so all its cities fit, and lists them in the card. */
  public openCountry(countryCode: string) {
    const map = this.map;
    const cities = this.cities.filter((c) => c.countryCode === countryCode);
    if (!map || cities.length === 0) return;
    if (cities.length === 1) {
      this.openCity(cities[0].key);
      return;
    }
    const [country] = clusterLocations(cities, Math.PI);
    const unitScale = map.worldUnitsPerPixel() / Math.max(map.getZoom() - 1, 0.0001);
    const fitZoom = 1 + (3 * clusterSpread(country)) / (this.canvas.clientHeight * unitScale);
    const zoom = clamp(fitZoom, map.getMinZoom() * 1.05, map.overviewZoom());
    this.setCard({
      kind: 'group',
      keys: cities.map((c) => c.key),
      latitude: country.latitude,
      longitude: country.longitude,
      title: cities[0].countryName,
    });
    map.flyTo(country, zoom, performance.now() / 1000, this.allowMotion);
    this.markInteraction();
    this.wake();
  }

  private followConnection(key: string) {
    const map = this.map;
    if (!map || (this.cardTarget?.kind === 'city' && this.cardTarget.key === key)) return;
    if (this.lastInteraction !== undefined && performance.now() - this.lastInteraction < RECENT_INTERACTION_MS) return;
    const city = this.cities.find((c) => c.key === key);
    if (city) {
      map.flyTo(city, undefined, performance.now() / 1000, this.allowMotion);
      this.wake();
    }
  }

  // ----- Drawing --------------------------------------------------------------------------------

  private resize(update = true) {
    const ratio = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.floor(this.canvas.clientWidth * ratio));
    const height = Math.max(1, Math.floor(this.canvas.clientHeight * ratio));
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
      if (update) {
        this.map?.updateViewport();
        this.needsRecluster = true;
        this.wake();
      }
    }
  }

  /** Stops drawing while the window is hidden to the tray, and catches up when it's shown. */
  public setPaused(paused: boolean) {
    this.paused = paused;
    if (paused && this.frame !== undefined) {
      cancelAnimationFrame(this.frame);
      this.frame = undefined;
    }
    if (!paused) this.wake();
  }

  private wake() {
    if (this.frame === undefined && !document.hidden && !this.paused && this.map) {
      this.frame = requestAnimationFrame((time) => this.onFrame(time));
    }
  }

  private onFrame(time: number) {
    this.frame = undefined;
    const map = this.map;
    if (!map || document.hidden) return;
    map.setIdleSpin(false);
    this.updateDots(map);
    map.draw(time / 1000);
    this.positionOverlays(map);
    if (!this.firstFrameDone) {
      this.firstFrameDone = true;
      this.options.onFirstFrame?.();
    }
    // Keep drawing only while the globe moves by itself. When it comes to rest, regroup once more
    // for exactly where it stopped.
    if (map.isMoving()) this.wake();
    else if (this.clusterZoom !== map.getZoom() || this.clusterView?.latitude !== map.getCoordinate().latitude || this.clusterView?.longitude !== map.getCoordinate().longitude) {
      this.needsRecluster = true;
      this.wake();
    }
  }

  private updateDots(map: GlMap) {
    const zoom = map.getZoom();
    const last = this.clusterZoom;
    const view = map.getCoordinate();
    const turned = this.clusterView ? angularDistance(view, this.clusterView) > RECLUSTER_TURN_RADIANS : true;
    // On-screen distances follow the height above the surface (zoom - 1), not the zoom itself.
    const zoomed = last === undefined || Math.abs(zoom - last) / Math.max(last - 1, 0.0001) > RECLUSTER_ZOOM_CHANGE;
    if (this.needsRecluster || zoomed || turned) {
      // Near the edge the curve squeezes places together on screen, so they group sooner there.
      const base = CLUSTER_RADIUS_PX * map.worldUnitsPerPixel();
      this.clusters = clusterLocations(this.cities, (city) => base / Math.max(map.projectToScreen(city).facing, 0.3));
      this.clusterZoom = zoom;
      this.clusterView = view;
      this.needsRecluster = false;
      this.dotsDirty = true;
      if (this.hovered) {
        // The hovered group may have gained or lost cities: show its new list.
        const before = this.hovered.members.map((c) => c.key).join();
        this.hovered = this.clusters.find((c) => c.key === this.hovered?.key);
        if (!this.hovered) this.tooltip.replaceChildren();
        else if (this.hovered.members.map((c) => c.key).join() !== before) {
          this.tooltip.replaceChildren(this.options.renderTooltip(this.hovered.members));
        }
      }
    }
    if (this.dotsDirty) {
      const accent = this.palette?.accent ?? [97, 204, 255];
      const accentColor: GlobeDot['color'] = [accent[0] / 255, accent[1] / 255, accent[2] / 255, 0.95];
      // A group is drawn as a disc with its count only where the count can be shown; near the
      // edge it looks like any other dot.
      this.discs.clear();
      map.setDots(
        this.clusters.map((cluster) => {
          const state = clusterDotState(cluster, this.highlights);
          const disc = cluster.members.length > 1 && map.projectToScreen(cluster).facing >= BADGE_MIN_FACING;
          if (disc) this.discs.add(cluster.key);
          return {
            coordinate: cluster,
            color: state === 'active' ? accentColor : DOT_COLORS[state],
            size: dotSize(cluster, state, cluster.key === this.hovered?.key),
            group: disc,
          };
        }),
      );
      this.dotsDirty = false;
    }
  }

  private positionOverlays(map: GlMap) {
    const width = this.canvas.clientWidth;
    const height = this.canvas.clientHeight;

    const cardKeys = this.cardTarget ? (this.cardTarget.kind === 'city' ? [this.cardTarget.key] : this.cardTarget.keys) : [];
    const tooltipCluster =
      this.hovered && !this.hovered.members.some((city) => cardKeys.includes(city.key)) ? this.hovered : undefined;
    place(this.tooltip, tooltipCluster && map.projectToScreen(tooltipCluster), 0.1, (point, el) => {
      const lift = dotSize(tooltipCluster!, 'active', true) / 2 + 8;
      return [clamp(point.x - el.offsetWidth / 2, 8, width - el.offsetWidth - 8), Math.max(point.y - lift - el.offsetHeight, 8)];
    });

    const anchor: Coordinate | undefined = !this.cardTarget
      ? undefined
      : this.cardTarget.kind === 'city'
        ? this.cities.find((c) => c.key === (this.cardTarget as { key: string }).key)
        : this.cardTarget;
    place(this.card, anchor && map.projectToScreen(anchor), 0.05, (point, el) => {
      const gap = 22;
      const right = point.x + gap;
      const x = right + el.offsetWidth <= width - 12 ? right : point.x - gap - el.offsetWidth;
      return [clamp(x, 12, width - el.offsetWidth - 12), clamp(point.y - el.offsetHeight / 2, 76, height - el.offsetHeight - 12)];
    });

    const pulseKey = this.highlights.connected ?? this.highlights.connecting ?? this.highlights.error;
    const pulseCluster = pulseKey ? this.clusters.find((c) => c.members.some((city) => city.key === pulseKey)) : undefined;
    const variant = this.highlights.connected ? 'connected' : this.highlights.connecting ? 'connecting' : 'error';
    if (pulseKey !== this.pulsedKey || variant !== this.pulse.dataset.variant) {
      // Play the pulse again for every new connection, not only the first one.
      this.pulsedKey = pulseKey;
      this.pulse.dataset.variant = variant;
      this.pulse.classList.remove('play');
      void this.pulse.offsetWidth;
      this.pulse.classList.add('play');
    }
    place(this.pulse, pulseCluster && map.projectToScreen(pulseCluster), 0.1, (point) => [point.x, point.y]);

    // The number of cities in a group, written on the group's disc. Only on groups that face the
    // viewer: near the edge the discs shrink and fade, and numbers there would pile up.
    const used = new Set<string>();
    for (const cluster of this.clusters) {
      if (!this.discs.has(cluster.key)) continue;
      const point = map.projectToScreen(cluster);
      // Between regroupings a disc can turn a little towards the edge: fade its count there.
      if (point.facing < BADGE_MIN_FACING - 0.1) continue;
      let badge = this.badges.get(cluster.key);
      if (!badge) {
        badge = this.div('globe-badge');
        badge.setAttribute('aria-hidden', 'true');
        this.badgeLayer.append(badge);
        this.badges.set(cluster.key, badge);
      }
      const text = String(cluster.members.length);
      if (badge.textContent !== text) badge.textContent = text;
      badge.style.transform = `translate(${point.x.toFixed(1)}px, ${point.y.toFixed(1)}px) translate(-50%, -50%)`;
      badge.style.opacity = String(clamp((point.facing - (BADGE_MIN_FACING - 0.1)) / 0.1, 0, 1));
      badge.classList.toggle('hovered', cluster.key === this.hovered?.key);
      used.add(cluster.key);
    }
    for (const [key, badge] of this.badges) {
      if (!used.has(key)) {
        badge.remove();
        this.badges.delete(key);
      }
    }
  }

  // ----- Input ----------------------------------------------------------------------------------

  private hitTest(map: GlMap, x: number, y: number): Cluster<GlobeCity> | undefined {
    let best: Cluster<GlobeCity> | undefined;
    let bestDistance = Infinity;
    for (const cluster of this.clusters) {
      const point = map.projectToScreen(cluster);
      if (point.facing < 0.1) continue;
      const radius = Math.max(10, dotSize(cluster, 'active', false) * 0.45);
      const distance = Math.hypot(point.x - x, point.y - y);
      if (distance <= radius && distance < bestDistance) {
        best = cluster;
        bestDistance = distance;
      }
    }
    return best;
  }

  private nearestCluster(map: GlMap, x: number, y: number, maxDistance: number) {
    let best: Cluster<GlobeCity> | undefined;
    let bestDistance = maxDistance;
    for (const cluster of this.clusters) {
      const point = map.projectToScreen(cluster);
      const distance = Math.hypot(point.x - x, point.y - y);
      if (point.facing >= 0.1 && distance <= bestDistance) {
        best = cluster;
        bestDistance = distance;
      }
    }
    return best;
  }

  private markInteraction() {
    this.lastInteraction = performance.now();
  }

  private setHover(cluster?: Cluster<GlobeCity>) {
    if (cluster?.key === this.hovered?.key) return;
    this.hovered = cluster;
    if (cluster) this.tooltip.replaceChildren(this.options.renderTooltip(cluster.members));
    else this.tooltip.replaceChildren();
    this.dotsDirty = true;
    this.wake();
  }

  private setCursor(cursor: string) {
    if (this.canvas.style.cursor !== cursor) this.canvas.style.cursor = cursor;
  }

  private local(event: PointerEvent | MouseEvent): [number, number] {
    const rect = this.canvas.getBoundingClientRect();
    return [event.clientX - rect.left, event.clientY - rect.top];
  }

  private handleClick(map: GlMap, x: number, y: number) {
    const hit = this.hitTest(map, x, y);
    const now = performance.now() / 1000;
    if (!hit) {
      this.setCard(undefined);
      return;
    }
    // Flying to a city zooms in a bit, but never out.
    const focusZoom = Math.min(map.getZoom(), map.getTargetZoom(), 1 + (map.overviewZoom() - 1) * 0.45);
    if (hit.members.length > 1) {
      const unitScale = map.worldUnitsPerPixel() / Math.max(map.getZoom() - 1, 0.0001);
      const separatingZoom = 1 + (clusterSpread(hit) * 0.45) / (CLUSTER_RADIUS_PX * unitScale);
      if (separatingZoom >= map.getMinZoom()) {
        // Zoom in towards the group until its cities separate.
        const zoom = Math.min(separatingZoom, 1 + (map.getZoom() - 1) * 0.6);
        this.setCard(undefined);
        map.flyTo(hit, Math.max(zoom, map.getMinZoom()), now, this.allowMotion);
      } else {
        // Too close together to ever show apart (e.g. New York and Secaucus): pick from a list.
        this.setCard({ kind: 'group', keys: hit.members.map((c) => c.key), latitude: hit.latitude, longitude: hit.longitude });
        map.flyTo(hit, focusZoom, now, this.allowMotion);
      }
      return;
    }
    const city = hit.members[0];
    this.setCard({ kind: 'city', key: city.key });
    map.flyTo(city, focusZoom, now, this.allowMotion);
  }

  private onKeyDown(event: KeyboardEvent) {
    const map = this.map;
    if (!map || event.altKey || event.ctrlKey || event.metaKey) return;
    const step = 60;
    const now = performance.now() / 1000;
    switch (event.key) {
      case 'ArrowLeft':
        map.dragBy(step, 0);
        break;
      case 'ArrowRight':
        map.dragBy(-step, 0);
        break;
      case 'ArrowUp':
        map.dragBy(0, step);
        break;
      case 'ArrowDown':
        map.dragBy(0, -step);
        break;
      case '+':
      case '=':
        map.zoomBy(-1);
        break;
      case '-':
      case '_':
        map.zoomBy(1);
        break;
      case 'Home':
        map.flyTo(map.getCoordinate(), map.overviewZoom(), now, this.allowMotion);
        break;
      case 'Enter':
      case ' ': {
        const target = this.nearestCluster(map, this.canvas.clientWidth / 2, this.canvas.clientHeight / 2, 120);
        if (target) {
          const point = map.projectToScreen(target);
          this.handleClick(map, point.x, point.y);
        }
        break;
      }
      default:
        return;
    }
    event.preventDefault();
    this.markInteraction();
    this.wake();
  }

  private onPointerDown(event: PointerEvent) {
    const map = this.map;
    if (event.button !== 0 || !map) return;
    this.canvas.setPointerCapture(event.pointerId);
    const [x, y] = this.local(event);
    this.gesture = new PointerGesture(x, y, event.timeStamp);
    map.beginDrag();
    this.markInteraction();
    this.wake();
  }

  private onPointerMove(event: PointerEvent) {
    const map = this.map;
    if (!map) return;
    const [x, y] = this.local(event);
    if (this.gesture) {
      const { dx, dy } = this.gesture.move(x, y, event.timeStamp);
      if (this.gesture.isDrag) {
        this.setCursor('grabbing');
        this.setHover(undefined);
        if (dx !== 0 || dy !== 0) {
          map.dragBy(dx, dy);
          this.wake();
        }
      }
      return;
    }
    const hit = this.hitTest(map, x, y);
    this.setHover(hit);
    this.setCursor(hit ? 'pointer' : 'grab');
    if (hit) this.wake();
  }

  private onPointerUp(event: PointerEvent) {
    const map = this.map;
    const gesture = this.gesture;
    this.gesture = undefined;
    if (!map || !gesture) return;
    if (this.canvas.hasPointerCapture(event.pointerId)) this.canvas.releasePointerCapture(event.pointerId);
    const [x, y] = this.local(event);
    if (gesture.isDrag) {
      const { vx, vy } = gesture.releaseVelocity(event.timeStamp);
      map.endDrag(vx, vy, this.allowMotion);
    } else {
      map.endDrag(0, 0, false);
      this.handleClick(map, x, y);
    }
    this.setCursor(this.hitTest(map, x, y) ? 'pointer' : 'grab');
    this.markInteraction();
    this.wake();
  }

  private onPointerCancel() {
    this.gesture = undefined;
    this.map?.endDrag(0, 0, false);
    this.setCursor('grab');
    this.wake();
  }

  private onWheel(event: WheelEvent) {
    const map = this.map;
    if (!map) return;
    event.preventDefault();
    const pixels = event.deltaMode === 1 ? event.deltaY * 33 : event.deltaMode === 2 ? event.deltaY * 400 : event.deltaY;
    map.zoomBy(clamp(pixels / 100, -1.5, 1.5));
    this.markInteraction();
    this.wake();
  }
}

/** Moves an overlay to a point, or hides it when the point is on the far side (or missing). */
function place(
  element: HTMLElement,
  point: ScreenPoint | undefined,
  minFacing: number,
  position: (point: ScreenPoint, element: HTMLElement) => [number, number],
) {
  if (!point || point.facing < minFacing || element.childElementCount === 0 && !element.classList.contains('globe-pulse')) {
    if (element.style.visibility !== 'hidden') element.style.visibility = 'hidden';
    return;
  }
  const [x, y] = position(point, element);
  element.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
  element.style.visibility = 'visible';
}

/** Loads the map shapes (Mullvad's geo data) bundled with the app. */
export async function loadMapData(): Promise<MapData> {
  const read = async (name: string) => {
    const response = await fetch(`/geo/${name}`);
    if (!response.ok) throw new Error(`Couldn't load the map (${name}).`);
    return response.arrayBuffer();
  };
  const [landContourIndices, landPositions, landTriangleIndices, oceanIndices, oceanPositions] = await Promise.all([
    read('land_contour_indices.gl'),
    read('land_positions.gl'),
    read('land_triangle_indices.gl'),
    read('ocean_indices.gl'),
    read('ocean_positions.gl'),
  ]);
  return { landContourIndices, landPositions, landTriangleIndices, oceanIndices, oceanPositions };
}

export { ConnectionState };
