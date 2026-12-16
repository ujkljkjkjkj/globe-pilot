// SPDX-License-Identifier: GPL-3.0-or-later
//
// The hover tooltip and the city card on the globe, with flags.

import { api, type City } from '../api';
import type { CardTarget } from '../globe/globe-view';
import { serverCountLabel } from '../search';
import { type Context, streamer } from './context';
import { h } from './dom';
import { flag } from './flag';

export function renderTooltip(cities: City[]): Node {
  if (cities.length === 1) {
    const [city] = cities;
    return h(
      'div',
      null,
      h('div', { class: 'tooltip-title' }, flag(city.countryCode), h('span', null, city.cityName)),
      h('div', { class: 'muted small' }, `${city.countryName} · ${serverCountLabel(city.activeServers, city.totalServers)}`),
    );
  }
  const shown = cities.slice(0, 4);
  return h(
    'div',
    null,
    h('div', { class: 'tooltip-title' }, `${cities.length} cities`),
    shown.map((city) => h('div', { class: 'tooltip-row' }, flag(city.countryCode), city.cityName)),
    cities.length > shown.length ? h('div', { class: 'muted small' }, `and ${cities.length - shown.length} more`) : null,
  );
}

/** What this city is to the current connection. Never shown in streamer mode. */
function cityState(ctx: Context, city: City): string | undefined {
  const snapshot = ctx.snapshot;
  if (!snapshot || streamer(ctx)) return undefined;
  const tunnel = snapshot.tunnel;
  if (tunnel?.state === 'connected' && tunnel.exit?.cityKey === city.key) return 'Connected here';
  if (tunnel?.state === 'connected' && tunnel.entry?.cityKey === city.key) return 'Entry server here';
  if (tunnel?.state === 'connecting' && tunnel.exit?.cityKey === city.key) return 'Connecting…';
  if (snapshot.settings?.exit?.cityKey === city.key) return 'Selected';
  if (snapshot.settings?.multihop === 'always' && snapshot.settings.entry?.cityKey === city.key) return 'Selected as entry';
  return undefined;
}

function cityCard(ctx: Context, city: City, close: () => void): Node {
  const snapshot = ctx.snapshot;
  const settings = snapshot?.settings;
  const ready = snapshot?.service.kind === 'ready' && settings && !settings.customEndpoint;
  const online = city.activeServers > 0;
  const multihop = settings?.multihop === 'always';
  const inGhost = snapshot?.modes.chosen === 'ghost' && multihop;
  const sameCountryAsExit = settings?.exit?.countryCode === city.countryCode;
  const state = cityState(ctx, city);

  const pick = (role: 'exit' | 'entry') =>
    ctx.run(async () => {
      await api.selectCity(city.countryCode, city.cityCode, role);
      close();
    });

  return h(
    'div',
    { class: 'card', 'aria-label': `${city.cityName}, ${city.countryName}` },
    h(
      'div',
      { class: 'card-head' },
      flag(city.countryCode, 'large'),
      h('div', null, h('div', { class: 'card-title' }, city.cityName), h('div', { class: 'muted' }, city.countryName)),
      h('button', { class: 'icon-button', type: 'button', 'aria-label': 'Close', onclick: close }, '✕'),
    ),
    h(
      'div',
      { class: 'card-facts' },
      serverCountLabel(city.activeServers, city.totalServers),
      city.daitaServers > 0 ? h('span', { class: 'chip' }, `DAITA on ${city.daitaServers}`) : null,
      state ? h('span', { class: 'chip chip-state' }, state) : null,
    ),
    h(
      'div',
      { class: 'card-actions' },
      h(
        'button',
        { class: 'button primary', type: 'button', disabled: !ready || !online, onclick: () => pick('exit') },
        multihop ? 'Use as exit' : 'Connect here',
      ),
      // In streamer mode Ghost's entry isn't offered here: a button disabled only in the exit's
      // country would show viewers where that is.
      multihop && !(inGhost && streamer(ctx))
        ? h(
            'button',
            {
              class: 'button',
              type: 'button',
              disabled: !ready || !online || (inGhost && (sameCountryAsExit || city.daitaServers === 0)),
              title: !inGhost
                ? undefined
                : sameCountryAsExit
                  ? 'In Ghost the entry must be in another country than the exit.'
                  : city.daitaServers === 0
                    ? 'No DAITA servers online here, and Ghost’s entry needs one.'
                    : undefined,
              onclick: () => pick('entry'),
            },
            'Use as entry',
          )
        : null,
    ),
    inGhost ? h('p', { class: 'muted small' }, 'Ghost keeps the two servers in different countries: if you pick an exit in the entry’s country, the entry moves first.') : null,
  );
}

function groupCard(target: Extract<CardTarget, { kind: 'group' }>, cities: City[], close: () => void, choose: (city: City) => void): Node {
  return h(
    'div',
    { class: 'card' },
    h(
      'div',
      { class: 'card-head' },
      target.title ? flag(cities[0]?.countryCode, 'large') : null,
      h('div', { class: 'card-title' }, target.title ?? 'Pick a city'),
      h('button', { class: 'icon-button', type: 'button', 'aria-label': 'Close', onclick: close }, '✕'),
    ),
    h(
      'ul',
      { class: 'card-list' },
      cities
        .slice()
        .sort((a, b) => a.cityName.localeCompare(b.cityName))
        .map((city) =>
          h(
            'li',
            null,
            h(
              'button',
              { class: 'list-button', type: 'button', onclick: () => choose(city) },
              flag(city.countryCode),
              h('span', null, city.cityName),
              h('span', { class: 'muted small' }, serverCountLabel(city.activeServers, city.totalServers)),
            ),
          ),
        ),
    ),
  );
}

export function renderCard(ctx: Context, target: CardTarget, cities: City[], close: () => void, choose: (city: City) => void): Node {
  if (target.kind === 'city' && cities[0]) return cityCard(ctx, cities[0], close);
  if (target.kind === 'group') return groupCard(target, cities, close, choose);
  return h('div');
}
