// SPDX-License-Identifier: GPL-3.0-or-later
//
// What every part of the window shares.

import type { City, Snapshot } from '../api';
import { type Sensitive, isMasked, MASK_TEXT, Reveals, REVEAL_MS } from '../mask';
import { h } from './dom';

export interface Context {
  snapshot?: Snapshot;
  cities: City[];
  reveals: Reveals;
  /** Re-draws the panels from the current state. */
  render(): void;
  /** Runs a backend command and shows its error, if any. */
  run(action: () => Promise<unknown>): Promise<void>;
  openCity(key: string): void;
  openCountry(countryCode: string): void;
}

export function streamer(ctx: Context): boolean {
  return ctx.snapshot?.streamer.enabled ?? false;
}

/**
 * A value that may be hidden: shown as a "hidden" button that reveals it for a few seconds when
 * clicked. `id` must be unique per value, e.g. "ip" or "exit-place".
 */
export function sensitive(ctx: Context, id: string, kind: Sensitive, value: Node | string): HTMLElement {
  if (!isMasked(kind, streamer(ctx)) || ctx.reveals.isShown(id)) {
    const shown = h('span', { class: 'sensitive' }, value);
    if (isMasked(kind, streamer(ctx))) {
      shown.classList.add('revealed');
      shown.title = 'Click to hide again';
      shown.addEventListener('click', () => {
        ctx.reveals.hide(id);
        ctx.render();
      });
    }
    return shown;
  }
  return h(
    'button',
    {
      class: 'masked',
      type: 'button',
      title: 'Hidden. Click to show for a few seconds.',
      onclick: () => {
        ctx.reveals.show(id);
        ctx.render();
        setTimeout(() => ctx.render(), REVEAL_MS + 50);
      },
    },
    kind === 'flag' ? h('span', { class: 'flag flag-small flag-none' }) : MASK_TEXT[kind],
  );
}
