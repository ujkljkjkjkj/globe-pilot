// SPDX-License-Identifier: GPL-3.0-or-later
//
// The Gaming / Browsing / Ghost panel. Texts and icons from the Globe Pilot prototype
// (ModePanel.tsx and ModeIcons.tsx, 2026), rebuilt without React on 2026-12-16.

import { api, type ModeName, type Snapshot } from '../api';
import type { Context } from './context';
import { askCustomDns, explainGhost } from './dialogs';
import { fill, h } from './dom';

export const MODE_LABELS: Record<ModeName, string> = { gaming: 'Gaming', browsing: 'Browsing', ghost: 'Ghost' };
const MODES: ModeName[] = ['gaming', 'browsing', 'ghost'];

const ABOUT: Record<ModeName, { short: string; lines: string[] }> = {
  gaming: {
    short: 'Lowest ping for games',
    lines: [
      'Your chosen games skip the VPN for the lowest ping. Everything else stays protected.',
      'Blocks malware. Quantum-resistant encryption.',
    ],
  },
  browsing: {
    short: 'Everyday privacy',
    lines: ['Everything goes through the VPN.', 'Blocks ads, trackers and malware. Quantum-resistant encryption.'],
  },
  ghost: {
    short: 'Maximum privacy',
    lines: [
      'Two servers in different countries, and DAITA to hide your traffic patterns.',
      'Lockdown mode blocks the internet whenever the VPN is off, and local network sharing (printers, other PCs) is turned off. Slower.',
    ],
  },
};

const ICONS: Record<ModeName, string> = {
  gaming:
    '<path d="M7 8h10a4 4 0 0 1 4 4v1.5a3 3 0 0 1-5.4 1.8L14.5 14h-5l-1.1 1.3A3 3 0 0 1 3 13.5V12a4 4 0 0 1 4-4z"/><path d="M7.5 10.5v3M6 12h3"/><circle cx="15.5" cy="11" r="0.6" fill="currentColor"/><circle cx="17.5" cy="13" r="0.6" fill="currentColor"/>',
  browsing:
    '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.6 2.4 3.8 5.2 3.8 8.5s-1.2 6.1-3.8 8.5c-2.6-2.4-3.8-5.2-3.8-8.5S9.4 5.9 12 3.5z"/>',
  ghost:
    '<path d="M5 20V11a7 7 0 0 1 14 0v9l-2.3-1.6L14.3 20 12 18.4 9.7 20l-2.4-1.6z"/><circle cx="9.5" cy="11" r="1" fill="currentColor"/><circle cx="14.5" cy="11" r="1" fill="currentColor"/>',
};

function icon(mode: ModeName) {
  const span = h('span', { class: 'mode-icon', 'aria-hidden': 'true' });
  span.innerHTML = `<svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICONS[mode]}</svg>`;
  return span;
}

/** The mode whose details are shown. Follows the active mode unless the user picked a tab. */
let shown: ModeName | undefined;

function stateLine(snapshot: Snapshot): string {
  const m = snapshot.modes;
  const label = m.mode ? MODE_LABELS[m.mode] : undefined;
  switch (m.display) {
    case 'unavailable':
      return snapshot.settings?.customEndpoint
        ? 'Modes can’t be used while a custom server is set in the Mullvad app.'
        : 'Modes become available once Globe Pilot is connected to Mullvad.';
    case 'switching':
      return label ? `Switching to ${label}…` : 'Putting your old settings back…';
    case 'active':
      return `${label} is on.`;
    case 'waiting':
      return `${label}: settings are in place, waiting for the VPN to connect with two servers in different countries.`;
    case 'custom':
      return `Custom: a setting was changed by hand, so ${MODE_LABELS[m.chosen!]} isn’t fully on.`;
    default:
      return 'Pick a mode to change several Mullvad settings at once.';
  }
}

async function turnOn(ctx: Context, mode: ModeName) {
  await ctx.run(async () => {
    let confirmDns = false;
    let confirmGhost = false;
    for (;;) {
      const answer = await api.switchMode(mode, confirmDns, confirmGhost);
      if (answer.kind === 'confirmCustomDns') {
        if (!(await askCustomDns(mode, answer.addresses))) return;
        confirmDns = true;
      } else if (answer.kind === 'explainGhost') {
        if (!(await explainGhost())) return;
        confirmGhost = true;
      } else {
        return;
      }
    }
  });
}

function gamingDetails(ctx: Context, snapshot: Snapshot) {
  const games = snapshot.settings?.games ?? [];
  const gamesThroughVpn = snapshot.modes.gamesThroughVpn;
  return [
    snapshot.modes.needsGamingCity
      ? h('p', { class: 'note' }, 'Pick a city near you on the globe: the closer the server, the lower your ping.')
      : null,
    h('div', { class: 'subhead' }, 'Games that skip the VPN'),
    games.length === 0
      ? h('p', { class: 'muted' }, 'No games added yet.')
      : h(
          'ul',
          { class: 'games' },
          games.map((game) =>
            h(
              'li',
              // The full path can contain the Windows user name: not in streamer mode.
              { title: snapshot.streamer.enabled ? undefined : game.path },
              h('span', null, game.name),
              h('button', { class: 'icon-button', type: 'button', 'aria-label': `Remove ${game.name}`, onclick: () => ctx.run(() => api.removeGame(game.path)) }, '✕'),
            ),
          ),
        ),
    h('button', { class: 'button small', type: 'button', onclick: () => ctx.run(api.addGame) }, 'Add a game (.exe)…'),
    !gamesThroughVpn && games.length > 0
      ? h('p', { class: 'note warning' }, '⚠ These games don’t use the VPN: they use your real IP address, and the game servers and other players can see it.')
      : null,
    h(
      'label',
      { class: 'check' },
      h('input', {
        type: 'checkbox',
        checked: gamesThroughVpn,
        onchange: (e: Event) => ctx.run(() => api.setGamesThroughVpn((e.target as HTMLInputElement).checked)),
      }),
      h('span', null, 'Send games through the VPN too'),
    ),
  ];
}

function ghostDetails() {
  return [
    h(
      'p',
      { class: 'note' },
      'To undo Ghost: switch to Gaming or Browsing (Lockdown mode goes back to how you had it), or press “Restore my old settings”.',
    ),
  ];
}

export function renderModes(ctx: Context, root: HTMLElement) {
  const snapshot = ctx.snapshot;
  if (!snapshot || snapshot.service.kind !== 'ready') {
    root.hidden = true;
    return;
  }
  root.hidden = false;
  const m = snapshot.modes;
  const busy = m.display === 'switching';
  const unavailable = m.display === 'unavailable';
  const current = m.display === 'active' || m.display === 'waiting' ? m.mode : undefined;
  const showing = shown ?? current ?? m.chosen ?? 'browsing';

  fill(
    root,
    h('div', { class: 'panel-title' }, 'Modes'),
    h('div', { class: `mode-state mode-state-${m.display}` }, stateLine(snapshot)),
    h(
      'div',
      { class: 'mode-tabs', role: 'tablist' },
      MODES.map((mode) =>
        h(
          'button',
          {
            class: `mode-tab${mode === showing ? ' shown' : ''}${mode === current ? ' on' : ''}`,
            type: 'button',
            role: 'tab',
            'aria-selected': String(mode === showing),
            'data-mode': mode,
            onclick: () => {
              shown = mode;
              ctx.render();
            },
          },
          icon(mode),
          h('span', { class: 'mode-name' }, MODE_LABELS[mode]),
          h('span', { class: 'mode-short' }, ABOUT[mode].short),
        ),
      ),
    ),
    h(
      'section',
      { class: 'mode-details', 'aria-label': `About ${MODE_LABELS[showing]}` },
      ABOUT[showing].lines.map((line) => h('p', null, line)),
      h(
        'button',
        {
          class: `button ${showing === current ? '' : 'primary'} wide`,
          type: 'button',
          disabled: busy || unavailable || showing === current,
          onclick: () => turnOn(ctx, showing),
        },
        showing === current ? `${MODE_LABELS[showing]} is on` : `Turn on ${MODE_LABELS[showing]}`,
      ),
      showing === 'gaming' ? gamingDetails(ctx, snapshot) : null,
      showing === 'ghost' ? ghostDetails() : null,
    ),
    snapshot.settings?.lockdownMode && m.mode !== 'ghost'
      ? h('p', { class: 'note' }, 'Lockdown mode is on: your internet is blocked whenever the VPN is off.')
      : null,
    m.canRestore
      ? h(
          'button',
          { class: 'button link', type: 'button', disabled: busy, onclick: () => ctx.run(api.restoreSettings) },
          'Restore my old settings',
        )
      : null,
    m.restoreUnreadable
      ? h('p', { class: 'note' }, 'Your old settings were saved by another Mullvad version and can’t be restored here. Check them in the Mullvad VPN app.')
      : null,
  );
}
