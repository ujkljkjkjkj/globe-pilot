// SPDX-License-Identifier: GPL-3.0-or-later
//
// Globe Pilot's window: the globe plus panels, all drawn from the backend's snapshots.

import './styles.css';

import { api, type City, onCities, onSnapshot, type Snapshot } from './api';
import { ConnectionState, GlobeView, type Highlights, loadMapData } from './globe/globe-view';
import { paletteFor, rgb } from './globe/palette';
import { Reveals } from './mask';
import { renderBanners, renderServiceNotice } from './ui/banners';
import { renderCard, renderTooltip } from './ui/card';
import type { Context } from './ui/context';
import { closeSettings, renderFooter } from './ui/footer';
import { renderModes } from './ui/modes';
import { createSearchBox } from './ui/searchbox';
import { renderStatus } from './ui/status';

const $ = (id: string) => document.getElementById(id)!;

let globe: GlobeView | undefined;
let errorTimer: ReturnType<typeof setTimeout> | undefined;

const ctx: Context = {
  cities: [],
  reveals: new Reveals(),
  render,
  async run(action) {
    try {
      await action();
    } catch (error) {
      showError(typeof error === 'string' ? error : error instanceof Error ? error.message : String(error));
    }
  },
  openCity: (key) => globe?.openCity(key),
  openCountry: (code) => globe?.openCountry(code),
};

function showError(text: string) {
  const toast = $('toast');
  toast.textContent = text;
  toast.hidden = false;
  clearTimeout(errorTimer);
  errorTimer = setTimeout(() => (toast.hidden = true), 8000);
}

/** The cities to light up. Nothing in streamer mode, so the globe doesn't show where you are. */
function highlights(snapshot: Snapshot | undefined): Highlights {
  if (!snapshot || snapshot.streamer.enabled || snapshot.service.kind !== 'ready') return {};
  const tunnel = snapshot.tunnel;
  const settings = snapshot.settings;
  const selected = settings?.exit?.cityKey ?? undefined;
  return {
    connected: tunnel?.state === 'connected' ? (tunnel.exit?.cityKey ?? undefined) : undefined,
    connecting: tunnel?.state === 'connecting' ? (tunnel.exit?.cityKey ?? selected) : undefined,
    error: tunnel?.state === 'error' ? selected : undefined,
    selected,
    entry: settings?.multihop === 'always' ? (settings.entry?.cityKey ?? undefined) : undefined,
  };
}

function updateGlobe(snapshot: Snapshot | undefined) {
  if (!globe || !snapshot) return;
  const modes = snapshot.modes;
  const accentMode = modes.display === 'active' || modes.display === 'waiting' || modes.display === 'switching' ? modes.mode : undefined;
  const palette = paletteFor(accentMode);
  globe.setPalette(palette);
  document.documentElement.style.setProperty('--accent', rgb(palette.accent));
  document.documentElement.style.setProperty('--accent-text', rgb(palette.accentText));
  document.documentElement.style.setProperty('--space', rgb(palette.space));
  document.documentElement.dataset.mode = accentMode ?? '';

  const lit = highlights(snapshot);
  globe.setHighlights(lit);

  // The "you are here" marker: only when the location isn't already a lit city, never in
  // streamer mode.
  const tunnel = snapshot.tunnel;
  const hasPlace = tunnel?.latitude != null && tunnel.longitude != null;
  if (!snapshot.streamer.enabled && hasPlace && tunnel && !lit.connected) {
    const state =
      tunnel.state === 'connected' ? ConnectionState.connected : tunnel.state === 'disconnected' ? ConnectionState.disconnected : ConnectionState.noMarker;
    globe.setMarker({ latitude: tunnel.latitude!, longitude: tunnel.longitude! }, state);
  } else {
    globe.setMarker(undefined, ConnectionState.noMarker);
  }
  globe.refreshCard();
}

function render() {
  renderServiceNotice(ctx, $('service'));
  renderBanners(ctx, $('banners'));
  renderStatus(ctx, $('status'));
  renderModes(ctx, $('modes'));
  renderFooter(ctx, $('footer'));
  updateGlobe(ctx.snapshot);
}

function setCities(cities: City[]) {
  ctx.cities = cities;
  globe?.setCities(cities);
}

function startCoordinate(snapshot: Snapshot | undefined, cities: City[]) {
  if (!snapshot || snapshot.streamer.enabled) return undefined;
  const key = snapshot.tunnel?.exit?.cityKey ?? snapshot.settings?.exit?.cityKey;
  const city = cities.find((c) => c.key === key);
  if (city) return { latitude: city.latitude, longitude: city.longitude };
  const tunnel = snapshot.tunnel;
  if (tunnel?.latitude != null && tunnel.longitude != null) return { latitude: tunnel.latitude, longitude: tunnel.longitude };
  return undefined;
}

async function main() {
  $('search-host').append(createSearchBox(ctx));

  globe = new GlobeView({
    renderTooltip,
    renderCard: (target, cities, close, choose) => renderCard(ctx, target, cities, close, choose),
    onFirstFrame: () => void api.firstFrame().catch(() => {}),
  });
  $('globe-host').append(globe.element);

  await onSnapshot((snapshot) => {
    const streamerTurnedOn = snapshot.streamer.enabled && !ctx.snapshot?.streamer.enabled;
    if (streamerTurnedOn) ctx.reveals.clear();
    ctx.snapshot = snapshot;
    render();
  });
  await onCities(setCities);

  const [snapshot, cities, mapData] = await Promise.all([api.snapshot(), api.cities(), loadMapData()]);
  ctx.snapshot = snapshot;
  setCities(cities);
  try {
    globe.start(mapData, startCoordinate(snapshot, cities));
  } catch (error) {
    showError(error instanceof Error ? error.message : String(error));
  }
  render();

  document.addEventListener('keydown', (event) => {
    const target = event.target as HTMLElement;
    const typing = target.tagName === 'INPUT' || target.tagName === 'TEXTAREA';
    if (event.key === '/' && !typing) {
      event.preventDefault();
      document.querySelector<HTMLInputElement>('.search-input')?.focus();
    } else if (event.key === 'Escape' && !typing && !document.querySelector('.backdrop')) {
      if (globe?.isCardOpen) globe.closeCard();
      else closeSettings(ctx);
    }
  });
}

main().catch((error) => showError(error instanceof Error ? error.message : String(error)));
