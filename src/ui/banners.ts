// SPDX-License-Identifier: GPL-3.0-or-later
//
// Messages across the top of the window, and the full-window notice when the Mullvad service
// can't be used.

import { api } from '../api';
import type { Context } from './context';
import { h } from './dom';

let versionWarningDismissed = false;
let shownKey: string | undefined;

export function renderBanners(ctx: Context, root: HTMLElement) {
  const snapshot = ctx.snapshot;
  // Only rebuild when something shown changes, so screen readers don't announce alerts again.
  const key = JSON.stringify([
    snapshot?.service.kind,
    snapshot?.lockdownBlocking,
    snapshot?.versionTested,
    snapshot?.version,
    versionWarningDismissed,
    snapshot?.account?.loggedIn,
    snapshot?.account?.revoked,
    snapshot?.message,
  ]);
  if (key === shownKey) return;
  shownKey = key;
  const banners: HTMLElement[] = [];
  if (snapshot?.service.kind === 'ready') {
    if (snapshot.lockdownBlocking) {
      banners.push(
        h(
          'div',
          { class: 'banner banner-lockdown', role: 'alert' },
          h('div', { class: 'banner-title' }, 'Why is my internet off?'),
          h(
            'p',
            null,
            'Lockdown mode is on and the VPN isn’t connected, so Mullvad blocks all internet traffic to keep it from leaking outside the VPN. This is on purpose.',
          ),
          h('p', null, 'Reconnect to get back online through the VPN, or turn off Lockdown mode to use the internet without the VPN.'),
          h(
            'div',
            { class: 'banner-actions' },
            h('button', { class: 'button primary', type: 'button', onclick: () => ctx.run(api.reconnect) }, 'Reconnect'),
            h('button', { class: 'button', type: 'button', onclick: () => ctx.run(api.turnOffLockdown) }, 'Turn off Lockdown mode'),
          ),
        ),
      );
    }
    if (!snapshot.versionTested && snapshot.version && !versionWarningDismissed) {
      banners.push(
        h(
          'div',
          { class: 'banner banner-warning', role: 'status' },
          h(
            'p',
            null,
            `Globe Pilot hasn’t been tested with Mullvad ${snapshot.version} (tested: ${snapshot.testedVersions.join(', ')}). It may still work. If something looks wrong, use the official Mullvad VPN app.`,
          ),
          h(
            'button',
            {
              class: 'icon-button',
              type: 'button',
              'aria-label': 'Dismiss the version warning',
              onclick: () => {
                versionWarningDismissed = true;
                ctx.render();
              },
            },
            '✕',
          ),
        ),
      );
    }
    const account = snapshot.account;
    if (account && !account.loggedIn) {
      banners.push(
        h(
          'div',
          { class: 'banner banner-warning', role: 'status' },
          h('p', null, account.revoked
            ? 'This device was removed from your Mullvad account. Log in again in the Mullvad VPN app.'
            : 'Mullvad isn’t logged in. Log in with the Mullvad VPN app first.'),
        ),
      );
    }
    if (snapshot.message) {
      banners.push(
        h(
          'div',
          { class: `banner banner-${snapshot.message.tone}`, role: snapshot.message.tone === 'error' ? 'alert' : 'status' },
          h('p', null, snapshot.message.text),
          h('button', { class: 'icon-button', type: 'button', 'aria-label': 'Dismiss', onclick: () => ctx.run(api.dismissMessage) }, '✕'),
        ),
      );
    }
  }
  root.replaceChildren(...banners);
}

const SERVICE_TEXT: Record<string, { title: string; lines: string[] }> = {
  starting: { title: 'Connecting to Mullvad…', lines: [] },
  notInstalled: {
    title: 'Mullvad VPN isn’t installed',
    lines: [
      'Globe Pilot is only a different window for the official Mullvad VPN app. It needs Mullvad VPN to be installed on this PC.',
      'Install Mullvad VPN from mullvad.net, log in, then open Globe Pilot again.',
    ],
  },
  notRunning: {
    title: 'The Mullvad service isn’t running',
    lines: [
      'Mullvad VPN is installed, but its background service isn’t running.',
      'Open the Mullvad VPN app once, or restart your PC. Globe Pilot keeps checking and connects by itself.',
    ],
  },
  untrusted: {
    title: 'Globe Pilot couldn’t verify the Mullvad service',
    lines: [
      'The Mullvad connection point on this PC isn’t owned by Windows’ administrators, so Globe Pilot won’t use it: something else could be pretending to be Mullvad.',
      'Restart your PC. If this keeps happening, reinstall Mullvad VPN from mullvad.net.',
    ],
  },
  unreachable: {
    title: 'Can’t reach the Mullvad service',
    lines: ['Globe Pilot keeps trying. If this doesn’t go away, restart the Mullvad VPN app or your PC.'],
  },
  incompatible: {
    title: 'This Mullvad version isn’t supported',
    lines: [],
  },
};

let noticeKey: string | undefined;

export function renderServiceNotice(ctx: Context, root: HTMLElement) {
  const kind = ctx.snapshot?.service.kind ?? 'starting';
  const key = `${kind}|${ctx.snapshot?.service.detail ?? ''}`;
  if (key === noticeKey) return;
  noticeKey = key;
  if (kind === 'ready') {
    root.hidden = true;
    root.replaceChildren();
    return;
  }
  const text = SERVICE_TEXT[kind];
  root.hidden = false;
  root.className = `service-notice service-${kind}`;
  root.replaceChildren(
    h(
      'div',
      { class: 'service-card', role: kind === 'starting' ? 'status' : 'alert' },
      h('h1', null, text.title),
      text.lines.map((line) => h('p', null, line)),
      kind === 'unreachable' && ctx.snapshot?.service.detail ? h('p', { class: 'muted small' }, ctx.snapshot.service.detail) : null,
      kind === 'incompatible' && ctx.snapshot?.service.detail ? h('p', null, ctx.snapshot.service.detail) : null,
    ),
  );
}
