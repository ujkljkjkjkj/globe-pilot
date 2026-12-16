// SPDX-License-Identifier: GPL-3.0-or-later
//
// The bottom bar: streamer mode, and a small settings panel (screen capture, account, about).

import { getVersion } from '@tauri-apps/api/app';

import { api } from '../api';
import { formatAccountNumber } from '../mask';
import { type Context, sensitive } from './context';
import { fill, h } from './dom';

let settingsOpen = false;
let appVersion = '';
// The version from the app itself, so it can't go out of date here.
void getVersion().then((version) => (appVersion = version)).catch(() => {});

function settingsPanel(ctx: Context) {
  const snapshot = ctx.snapshot!;
  const account = snapshot.account;
  return h(
    'div',
    { class: 'settings-panel', role: 'dialog', 'aria-label': 'Settings' },
    h('div', { class: 'panel-title' }, 'Settings'),
    h(
      'label',
      { class: 'check' },
      h('input', {
        type: 'checkbox',
        checked: snapshot.streamer.hideFromCapture,
        onchange: (e: Event) => ctx.run(() => api.setHideFromCapture((e.target as HTMLInputElement).checked)),
      }),
      h('span', null, 'Hide this window from screen capture'),
    ),
    h(
      'p',
      { class: 'muted small' },
      'Screen recording and streaming apps then show a black or empty area instead of this window. This doesn’t work with every capture tool, and it doesn’t hide your IP address in other apps or on websites.',
    ),
    account?.loggedIn
      ? h(
          'dl',
          { class: 'facts' },
          h('dt', null, 'Device'),
          h('dd', null, sensitive(ctx, 'device', 'device', account.deviceName ?? '')),
          h('dt', null, 'Account'),
          h('dd', null, sensitive(ctx, 'account', 'account', formatAccountNumber(account.accountNumber ?? ''))),
          h('dt', null, 'Mullvad'),
          h('dd', null, snapshot.version ?? '?'),
        )
      : null,
    h(
      'p',
      { class: 'muted small' },
      'Keys on the globe: drag or arrow keys to spin, scroll or + and - to zoom, Home for the whole globe, Enter to open the city in the middle, / to search, Esc to close.',
    ),
    h(
      'p',
      { class: 'muted small' },
      `Globe Pilot ${appVersion}, experimental. Unofficial: not affiliated with or endorsed by Mullvad VPN AB. If your safety depends on the VPN, use the official Mullvad VPN app.`,
    ),
  );
}

export function renderFooter(ctx: Context, root: HTMLElement) {
  const snapshot = ctx.snapshot;
  if (!snapshot) {
    root.replaceChildren();
    return;
  }
  const streamer = snapshot.streamer;
  fill(
    root,
    h(
      'label',
      { class: `switch${streamer.enabled ? ' on' : ''}`, title: `Streamer mode (${streamer.hotkey})` },
      h('input', {
        type: 'checkbox',
        role: 'switch',
        checked: streamer.enabled,
        onchange: (e: Event) => {
          ctx.reveals.clear();
          ctx.run(() => api.setStreamerMode((e.target as HTMLInputElement).checked));
        },
      }),
      h('span', { class: 'switch-track', 'aria-hidden': 'true' }),
      h('span', null, 'Streamer mode'),
      h('kbd', null, streamer.hotkey),
    ),
    !streamer.hotkeyWorks ? h('span', { class: 'muted small' }, `(${streamer.hotkey} is used by another app)`) : null,
    h('span', { class: 'spacer' }),
    h(
      'button',
      {
        class: `button small${settingsOpen ? ' pressed' : ''}`,
        type: 'button',
        'aria-expanded': String(settingsOpen),
        onclick: () => {
          settingsOpen = !settingsOpen;
          ctx.render();
        },
      },
      'Settings',
    ),
    settingsOpen ? settingsPanel(ctx) : null,
  );
}

export function closeSettings(ctx: Context): boolean {
  if (!settingsOpen) return false;
  settingsOpen = false;
  ctx.render();
  return true;
}
