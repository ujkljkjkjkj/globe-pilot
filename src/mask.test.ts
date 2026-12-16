// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { formatAccountNumber, isMasked, REVEAL_MS, Reveals } from './mask';

describe('masking', () => {
  it('hides the IP even without streamer mode', () => {
    expect(isMasked('ip', false)).toBe(true);
    expect(isMasked('location', false)).toBe(false);
    expect(isMasked('account', false)).toBe(false);
  });

  it('hides everything sensitive in streamer mode', () => {
    for (const kind of ['ip', 'location', 'server', 'flag', 'device', 'account'] as const) {
      expect(isMasked(kind, true)).toBe(true);
    }
  });

  it('shows a clicked value for a short while only', () => {
    let now = 1000;
    const reveals = new Reveals(() => now);
    reveals.show('ip');
    expect(reveals.isShown('ip')).toBe(true);
    expect(reveals.isShown('account')).toBe(false);
    now += REVEAL_MS + 1;
    expect(reveals.isShown('ip')).toBe(false);

    reveals.show('ip');
    reveals.clear();
    expect(reveals.isShown('ip')).toBe(false);
  });

  it('groups account numbers in fours', () => {
    expect(formatAccountNumber('0000111122223333')).toBe('0000 1111 2222 3333');
  });
});
