# Mullvad crates (copied, unchanged)

These folders are copied without changes from the Mullvad VPN app,
https://github.com/mullvad/mullvadvpn-app, tag `2026.7-beta1` (commit `f94a679bab3b36c377eb1cc27ac4fc121917312c`).
Copyright (C) Mullvad VPN AB. Licensed GPL-3.0-or-later, see LICENSE.md in this folder.

Copied crates: mullvad-management-interface, mullvad-types, mullvad-paths, mullvad-version, talpid-error, talpid-types (with mullvad-types/intersection-derive), plus the two
version files in dist-assets that mullvad-version's build script reads.

The only edited file is Cargo.toml (the workspace manifest), whose member list was cut down to the
copied crates.

To update, run `scripts/update-mullvad-crates.ps1 -Tag <new tag>`.
