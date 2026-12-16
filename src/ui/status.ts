// SPDX-License-Identifier: GPL-3.0-or-later
//
// The connection status panel: state, current servers with flags, IP, and Connect/Disconnect.

import { api, type Place, type Snapshot } from '../api';
import { type Context, sensitive, streamer } from './context';
import { fill, h } from './dom';
import { flag } from './flag';

const TITLES: Record<string, string> = {
  connected: 'Connected',
  connecting: 'Connecting…',
  disconnecting: 'Disconnecting…',
  disconnected: 'Disconnected',
  error: 'Couldn’t connect',
};

function subtitle(snapshot: Snapshot): string {
  const tunnel = snapshot.tunnel!;
  switch (tunnel.state) {
    case 'connected':
      return 'Your traffic goes through the VPN.';
    case 'connecting':
      return 'Internet is blocked until the VPN is up.';
    case 'disconnecting':
      return '';
    case 'error':
      return tunnel.blocking
        ? `Internet is blocked to keep you safe. ${tunnel.error ?? ''}`.trim()
        : `You are NOT protected. ${tunnel.error ?? ''}`.trim();
    default:
      return tunnel.blocking ? 'Internet is blocked (Lockdown mode).' : 'You are not protected by the VPN.';
  }
}

function placeLine(ctx: Context, id: string, label: string, place: Place | null | undefined) {
  if (!place) return null;
  const name = [place.cityName, place.countryName].filter(Boolean).join(', ') || place.hostname || 'Unknown';
  return line(
    label,
    sensitive(ctx, `${id}-flag`, 'flag', flag(place.countryCode)),
    sensitive(ctx, `${id}-place`, 'location', name),
    place.hostname ? sensitive(ctx, `${id}-server`, 'server', h('span', { class: 'hostname' }, place.hostname)) : null,
  );
}

/** A labelled line; the values wrap under each other, not under the label. */
function line(label: string, ...values: Array<Node | null>) {
  return h('div', { class: 'place-line' }, h('span', { class: 'place-label' }, label), h('span', { class: 'place-value' }, values));
}

export function renderStatus(ctx: Context, root: HTMLElement) {
  const snapshot = ctx.snapshot;
  if (!snapshot?.tunnel) {
    root.replaceChildren();
    root.hidden = true;
    return;
  }
  root.hidden = false;
  const tunnel = snapshot.tunnel;
  const settings = snapshot.settings;
  const active = tunnel.state === 'connected' || tunnel.state === 'connecting';
  const ips = [tunnel.ipv4, tunnel.ipv6].filter(Boolean).join(' · ');
  const multihop = settings?.multihop === 'always';

  const selected =
    !active && settings?.exit
      ? line(
          'Server',
          sensitive(ctx, 'selected-flag', 'flag', flag(settings.exit.countryCode)),
          sensitive(ctx, 'selected-place', 'location', settings.exit.label),
        )
      : null;

  fill(
    root,
    h(
      'div',
      { class: `status-head status-${tunnel.state}${tunnel.blocking ? ' status-blocking' : ''}` },
      h('span', { class: 'status-dot', 'aria-hidden': 'true' }),
      h('div', null, h('div', { class: 'status-title' }, TITLES[tunnel.state] ?? tunnel.state), h('div', { class: 'status-sub' }, subtitle(snapshot))),
      settings?.lockdownMode
        ? h('span', { class: 'chip chip-lockdown', title: 'Your internet is blocked whenever the VPN is off.' }, 'Lockdown')
        : null,
    ),
    active ? placeLine(ctx, 'exit', multihop ? 'Exit' : 'Server', tunnel.exit) : null,
    active && tunnel.entry ? placeLine(ctx, 'entry', 'Entry', tunnel.entry) : null,
    selected,
    ips ? line('IP', sensitive(ctx, 'ip', 'ip', h('span', { class: 'ip' }, ips))) : null,
    h(
      'div',
      { class: 'status-actions' },
      // In the error state Mullvad keeps trying (and usually blocks the internet): Disconnect is
      // the way out, next to trying again.
      tunnel.state === 'error'
        ? [
            h('button', { class: 'button primary', type: 'button', onclick: () => ctx.run(api.reconnect) }, 'Try again'),
            h('button', { class: 'button danger', type: 'button', onclick: () => ctx.run(api.disconnect) }, 'Disconnect'),
          ]
        : active || tunnel.state === 'disconnecting'
          ? h('button', { class: 'button danger', type: 'button', onclick: () => ctx.run(api.disconnect) }, tunnel.state === 'connecting' ? 'Cancel' : 'Disconnect')
          : h('button', { class: 'button primary', type: 'button', onclick: () => ctx.run(api.connect) }, 'Connect'),
    ),
    streamer(ctx) ? h('div', { class: 'streamer-note' }, 'Streamer mode is on: location, servers, IP and account are hidden.') : null,
  );
}
