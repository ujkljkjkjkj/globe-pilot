// SPDX-License-Identifier: GPL-3.0-or-later
//
// What the backend sends and the commands it accepts. Mirrors src-tauri/src/view.rs and hub.rs.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type ModeName = 'gaming' | 'browsing' | 'ghost';

export interface City {
  key: string;
  countryCode: string;
  countryName: string;
  cityCode: string;
  cityName: string;
  latitude: number;
  longitude: number;
  totalServers: number;
  activeServers: number;
  daitaServers: number;
}

export interface Place {
  countryCode?: string | null;
  countryName?: string | null;
  cityName?: string | null;
  hostname?: string | null;
  cityKey?: string | null;
}

export interface Tunnel {
  state: 'disconnected' | 'connecting' | 'connected' | 'disconnecting' | 'error';
  blocking: boolean;
  error?: string | null;
  ipv4?: string | null;
  ipv6?: string | null;
  latitude?: number | null;
  longitude?: number | null;
  exit?: Place | null;
  entry?: Place | null;
}

export interface Selection {
  kind: 'any' | 'country' | 'city' | 'hostname' | 'customList';
  countryCode?: string | null;
  cityKey?: string | null;
  hostname?: string | null;
  label: string;
}

export interface Game {
  path: string;
  name: string;
}

export interface SettingsView {
  lockdownMode: boolean;
  allowLan: boolean;
  multihop: 'always' | 'auto' | 'never';
  daita: boolean;
  splitTunneling: boolean;
  customEndpoint: boolean;
  customDns: boolean;
  exit?: Selection | null;
  entry?: Selection | null;
  games: Game[];
}

export interface Account {
  loggedIn: boolean;
  revoked: boolean;
  deviceName?: string | null;
  accountNumber?: string | null;
}

export interface ModesView {
  chosen?: ModeName | null;
  display: 'none' | 'unavailable' | 'switching' | 'active' | 'waiting' | 'custom';
  mode?: ModeName | null;
  canRestore: boolean;
  restoreUnreadable: boolean;
  gamesThroughVpn: boolean;
  ghostExplained: boolean;
  needsGamingCity: boolean;
}

export interface Snapshot {
  /** Goes up with every change; snapshots can arrive out of order. */
  revision: number;
  service: {
    kind: 'starting' | 'notInstalled' | 'notRunning' | 'untrusted' | 'unreachable' | 'incompatible' | 'ready';
    detail?: string | null;
  };
  version?: string | null;
  versionTested: boolean;
  testedVersions: string[];
  tunnel?: Tunnel | null;
  settings?: SettingsView | null;
  account?: Account | null;
  modes: ModesView;
  streamer: { enabled: boolean; hideFromCapture: boolean; hotkey: string; hotkeyWorks: boolean };
  message?: { tone: 'info' | 'error'; text: string } | null;
  lockdownBlocking: boolean;
}

export type SwitchAnswer =
  | { kind: 'done' }
  | { kind: 'failed' }
  | { kind: 'confirmCustomDns'; addresses: string[] }
  | { kind: 'explainGhost' };

export const api = {
  snapshot: () => invoke<Snapshot>('get_snapshot'),
  cities: () => invoke<City[]>('get_cities'),
  connect: () => invoke<void>('connect'),
  disconnect: () => invoke<void>('disconnect'),
  reconnect: () => invoke<void>('reconnect'),
  selectCity: (country: string, city: string, role: 'exit' | 'entry') =>
    invoke<void>('select_city', { country, city, role }),
  switchMode: (mode: ModeName, confirmCustomDns = false, confirmGhost = false) =>
    invoke<SwitchAnswer>('switch_mode', { mode, confirmCustomDns, confirmGhost }),
  restoreSettings: () => invoke<void>('restore_settings'),
  setGamesThroughVpn: (value: boolean) => invoke<void>('set_games_through_vpn', { value }),
  addGame: () => invoke<void>('add_game'),
  removeGame: (path: string) => invoke<void>('remove_game', { path }),
  turnOffLockdown: () => invoke<void>('turn_off_lockdown'),
  setStreamerMode: (enabled: boolean) => invoke<void>('set_streamer_mode', { enabled }),
  setHideFromCapture: (hide: boolean) => invoke<void>('set_hide_from_capture', { hide }),
  dismissMessage: () => invoke<void>('dismiss_message'),
  firstFrame: () => invoke<void>('first_frame'),
};

export function onSnapshot(handler: (snapshot: Snapshot) => void): Promise<UnlistenFn> {
  return listen<Snapshot>('snapshot', (event) => handler(event.payload));
}

/** The window was hidden to the tray (false) or shown again (true). */
export function onWindowVisibility(handler: (visible: boolean) => void): Promise<UnlistenFn> {
  return listen<boolean>('window-visibility', (event) => handler(event.payload));
}

export function onCities(handler: (cities: City[]) => void): Promise<UnlistenFn> {
  return listen<City[]>('cities', (event) => handler(event.payload));
}
