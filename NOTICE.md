# Notices

Globe Pilot is licensed GPL-3.0-or-later (see `LICENSE`). It contains the following work by
others.

## Mullvad VPN app

Copyright © Mullvad VPN AB, <https://github.com/mullvad/mullvadvpn-app>, GPL-3.0-or-later.
Globe Pilot is not affiliated with or endorsed by Mullvad VPN AB.

| What | Where in Globe Pilot | Changes |
|---|---|---|
| Rust crates `mullvad-management-interface`, `mullvad-types`, `mullvad-paths`, `mullvad-version`, `talpid-error`, `talpid-types` (tag 2026.7-beta1) | `vendor/mullvad/` | Unchanged, except the workspace manifest `vendor/mullvad/Cargo.toml`, whose member list was cut down to these crates (2026-12-16). See `vendor/mullvad/VENDORED.md`. |
| Map shapes (`dist-assets/geo/*.gl`) | `public/geo/` | Unchanged. |
| The 3D map (`desktop/packages/mullvad-vpn/src/renderer/lib/3dmap.ts`) | `src/globe/3dmap.ts` | City dots, dragging, zoom, inertia, screen projection and colour palettes (Globe Pilot prototype, 2026); logging switched to the console (2026-12-16). |
| `is_admin_owned` (`talpid-windows/src/fs.rs`) | `src-tauri/src/pipe.rs` | Takes a raw handle; the result is enforced on the same pipe connection that is then used (2026-12-16). |

The globe view (`src/globe/globe-view.ts`), grouping (`src/globe/cluster.ts`), pointer handling
(`src/globe/pointer-gesture.ts`), mode rules (`src-tauri/src/modes.rs`) and search
(`src/search.ts`) come from the Globe Pilot prototype, an earlier fork of the Mullvad VPN app
(2026, GPL-3.0-or-later). On 2026-12-16 they were moved into this project: the globe view was
rewritten without React and without the idle spin, and the mode rules were ported from TypeScript
to Rust, adapted to Mullvad 2026.7 and fixed (see the comments at the top of each file).

## flag-icons

Country flags in `public/flags/`. Copyright © 2013 Panayiotis Lipiridis, MIT licence
(`public/flags/LICENSE.txt`), <https://github.com/lipis/flag-icons>. Unchanged; only the
two-letter country flags are included.

## gl-matrix

Bundled into the window's JavaScript. Copyright © 2015-2025 Brandon Jones, Colin MacKenzie IV,
MIT licence, <https://github.com/toji/gl-matrix>.

## Other libraries

Tauri, tonic, tokio and the other Rust and npm packages listed in `src-tauri/Cargo.lock` and
`package-lock.json` are used under their own licences (mostly MIT and Apache-2.0).
