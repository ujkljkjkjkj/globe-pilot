// SPDX-License-Identifier: GPL-3.0-or-later
//
// Questions that must be answered before a switch. Texts from the Globe Pilot prototype (2026).

import type { ModeName } from '../api';
import { h } from './dom';

const LABELS: Record<ModeName, string> = { gaming: 'Gaming', browsing: 'Browsing', ghost: 'Ghost' };

function ask(title: string, paragraphs: string[], confirm: string): Promise<boolean> {
  return new Promise((resolve) => {
    const previous = document.activeElement as HTMLElement | null;
    const app = document.getElementById('app');
    const close = (answer: boolean) => {
      document.removeEventListener('keydown', onKey, true);
      if (app) app.inert = false;
      backdrop.remove();
      // The button that opened the question may have been redrawn meanwhile.
      if (previous?.isConnected) previous.focus();
      resolve(answer);
    };
    const confirmButton = h('button', { class: 'button primary', type: 'button', onclick: () => close(true) }, confirm);
    const cancelButton = h('button', { class: 'button', type: 'button', onclick: () => close(false) }, 'Cancel');
    const dialog = h(
      'div',
      { class: 'dialog', role: 'alertdialog', 'aria-modal': 'true', 'aria-labelledby': 'dialog-title' },
      h('h2', { id: 'dialog-title' }, title),
      paragraphs.map((text) => h('p', null, text)),
      h('div', { class: 'dialog-actions' }, cancelButton, confirmButton),
    );
    const backdrop = h('div', { class: 'backdrop' }, dialog);
    // Keys are handled for the whole page while the question is open, wherever the focus is
    // (e.g. after clicking its text), and the rest of the window can't be reached.
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        close(false);
      } else if (event.key === 'Tab') {
        event.preventDefault();
        (document.activeElement === confirmButton ? cancelButton : confirmButton).focus();
      }
    };
    document.addEventListener('keydown', onKey, true);
    if (app) app.inert = true;
    document.body.append(backdrop);
    cancelButton.focus();
  });
}

/** Lockdown mode is explained before Ghost turns it on the first time. */
export function explainGhost(): Promise<boolean> {
  return ask(
    'Before you turn on Ghost',
    [
      'Ghost turns on Lockdown mode. While it is on, your internet is blocked whenever the VPN is off, even when Globe Pilot is closed and after the computer restarts.',
      'To undo it: switch to Gaming or Browsing (Lockdown mode goes back to how you had it), press “Restore my old settings”, or turn off Lockdown mode in the Mullvad VPN app (Settings → VPN settings → Lockdown mode).',
      'Ghost also uses two servers in different countries and DAITA, which makes browsing slower, and it turns off local network sharing, so printers and other devices on your network can’t be reached while it’s on.',
    ],
    'Turn on Ghost',
  );
}

export function askCustomDns(mode: ModeName, addresses: string[]): Promise<boolean> {
  return ask(
    'Replace your own DNS servers?',
    [
      `You use your own DNS servers (${addresses.join(', ') || 'custom'}). The modes use Mullvad’s DNS with content blocking instead.`,
      'You can get your own DNS servers back with “Restore my old settings”.',
    ],
    `Switch to ${LABELS[mode]}`,
  );
}
