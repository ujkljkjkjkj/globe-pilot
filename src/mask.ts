// SPDX-License-Identifier: GPL-3.0-or-later
//
// What is hidden, and when. Streamer mode hides everything that tells where the user is connected
// or who they are: IP, location, server names, flags of the current servers, device name and
// account number. The IP is hidden even without streamer mode. Any hidden value can be shown for
// a moment by clicking it.

export type Sensitive = 'ip' | 'location' | 'server' | 'flag' | 'device' | 'account';

export const MASK_TEXT: Record<Sensitive, string> = {
  ip: 'IP hidden',
  location: 'Location hidden',
  server: 'Server hidden',
  flag: '',
  device: 'Device hidden',
  account: 'Account hidden',
};

/** Whether a kind of value is hidden right now (before any click to reveal). */
export function isMasked(kind: Sensitive, streamer: boolean): boolean {
  return kind === 'ip' || streamer;
}

/** How long a clicked value stays visible. */
export const REVEAL_MS = 10_000;

/** Remembers which hidden values the user clicked to see, for a short while. */
export class Reveals {
  private until = new Map<string, number>();

  public constructor(private now: () => number = () => Date.now()) {}

  public show(id: string) {
    this.until.set(id, this.now() + REVEAL_MS);
  }

  public hide(id: string) {
    this.until.delete(id);
  }

  public isShown(id: string): boolean {
    const until = this.until.get(id);
    if (until === undefined) return false;
    if (until <= this.now()) {
      this.until.delete(id);
      return false;
    }
    return true;
  }

  /** Forget everything, e.g. when streamer mode is turned on. */
  public clear() {
    this.until.clear();
  }
}

/** Groups an account number in fours, like Mullvad does. */
export function formatAccountNumber(number: string): string {
  return number.replace(/(\d{4})(?=\d)/g, '$1 ');
}
