// SPDX-License-Identifier: GPL-3.0-or-later
// From the Globe Pilot prototype (a fork of the Mullvad VPN app), 2026. Unchanged.

// How far (in CSS pixels) the pointer may move while pressed and still count as a click.
export const DRAG_THRESHOLD_PX = 5;

// Only pointer movement this recent (in milliseconds) counts towards the release speed.
const VELOCITY_WINDOW_MS = 100;
// If the pointer rested this long before release, the globe shouldn't keep spinning.
const REST_BEFORE_RELEASE_MS = 60;

interface Sample {
  x: number;
  y: number;
  time: number;
}

// Follows one press of the pointer on the globe and decides whether it is a click or a drag.
// Once the pointer has moved past the threshold it is a drag for good, even if it comes back to
// where it started, so a drag can never be mistaken for a click.
export class PointerGesture {
  private startX: number;
  private startY: number;
  private last: Sample;
  private samples: Sample[];
  private dragged = false;

  public constructor(x: number, y: number, time: number) {
    this.startX = x;
    this.startY = y;
    this.last = { x, y, time };
    this.samples = [this.last];
  }

  public get isDrag(): boolean {
    return this.dragged;
  }

  // Records a pointer move. Returns how far to rotate the globe since the previous move, which is
  // nothing until the gesture has become a drag.
  public move(x: number, y: number, time: number): { dx: number; dy: number } {
    if (!this.dragged && Math.hypot(x - this.startX, y - this.startY) > DRAG_THRESHOLD_PX) {
      this.dragged = true;
    }

    const dx = this.dragged ? x - this.last.x : 0;
    const dy = this.dragged ? y - this.last.y : 0;

    if (this.dragged) {
      this.last = { x, y, time };
      this.samples.push(this.last);
      this.samples = this.samples.filter((sample) => time - sample.time <= VELOCITY_WINDOW_MS);
    }

    return { dx, dy };
  }

  // The pointer speed in CSS pixels per second at the moment of release.
  public releaseVelocity(time: number): { vx: number; vy: number } {
    if (!this.dragged || time - this.last.time > REST_BEFORE_RELEASE_MS) {
      return { vx: 0, vy: 0 };
    }

    const recent = this.samples.filter((sample) => time - sample.time <= VELOCITY_WINDOW_MS);
    const first = recent[0];
    const last = recent[recent.length - 1];
    if (!first || !last || last.time <= first.time) {
      return { vx: 0, vy: 0 };
    }

    const seconds = (last.time - first.time) / 1000;
    return { vx: (last.x - first.x) / seconds, vy: (last.y - first.y) / seconds };
  }
}
