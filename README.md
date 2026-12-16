# Globe Pilot

**Unofficial. Not affiliated with or endorsed by Mullvad VPN AB.**

> **Experimental.** Globe Pilot is a hobby project. If your safety depends on your VPN, use the
> official [Mullvad VPN](https://mullvad.net) app instead.

*Screenshot goes here.*
<!-- Placeholder: add a screenshot, e.g. docs/screenshot.png, and show it with
     ![Globe Pilot](docs/screenshot.png) -->


## What it does

Globe Pilot is a small Windows window for the **Mullvad VPN app that is already installed** on your
PC. You pick servers on a 3D globe and switch between three modes that change several Mullvad
settings at once.

It is **not a VPN** and not a copy of Mullvad's app. It only controls the Mullvad service that the
official app installed. The official app keeps working next to it, and both show the same
settings.

- A 3D globe with Mullvad's server cities: drag to spin, scroll to zoom, search, keyboard
  control, city cards, and country flags.
- Connect and disconnect, with the current server, its flag and your IP (hidden until you click).
- Three modes: **Gaming**, **Browsing** and **Ghost**, plus **Restore my old settings**.
- **Streamer mode** (switch or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F8</kbd>) hides your IP,
  location, server names, flags, device name and account number in the window, the tray and
  notifications. Click a hidden value to see it for a few seconds.
- A tray icon showing the connection. Closing the window keeps Globe Pilot in the tray.
- No tracking, no accounts, no ads, and no network requests of its own. It only talks to the
  Mullvad service on this PC, through Mullvad's own named pipe. Before sending anything, it checks
  that the pipe is owned by SYSTEM or the Administrators group.

## Install

1. Install and log in to the official [Mullvad VPN](https://mullvad.net) app first.
2. Download `GlobePilot_1.0.0_x64-setup.exe` from the Releases page. If you want, compare its
   checksum with the `.sha256` file next to it:
   ```powershell
   Get-FileHash .\GlobePilot_1.0.0_x64-setup.exe -Algorithm SHA256
   ```
3. Run it. It installs for your Windows user only and doesn't need administrator rights.
   - **Windows may warn about an unknown publisher** (“Windows protected your PC”), because the
     installer isn't code-signed. Choose **More info → Run anyway** if you trust the download.
4. Open **Globe Pilot** from the Start menu.

To remove it: **Settings → Apps → Installed apps → Globe Pilot → Uninstall**. The uninstaller
removes the app. Your Mullvad settings stay as they are, so undo Ghost first if you used it (see
below).

## What each mode changes

All modes turn on quantum-resistant encryption, set obfuscation to automatic and use Mullvad's
DNS with malware blocking. Other DNS blocking categories (adult content, gambling, social media)
are left as you had them. If you use your own DNS servers, Globe Pilot asks before replacing
them. Each mode remembers the server you pick for it on the globe.

| | Gaming | Browsing | Ghost |
|---|---|---|---|
| Your chosen games | **skip the VPN** (split tunneling) | through the VPN | through the VPN |
| Ads and trackers blocked | no | yes | yes |
| Multihop | never | never | **always**, entry in another country than the exit |
| DAITA | off | off | **on** |
| Lockdown mode | as you had it | as you had it | **on** |
| Local network sharing | as you had it | as you had it | off |

- **Gaming:** add games (their `.exe`) in the Gaming panel. **Those games use your real IP
  address**, so game servers and other players can see it. “Send games through the VPN too”
  keeps the games on the VPN instead.
- **Browsing:** everything goes through the VPN.
- **Ghost:** two servers in different countries, DAITA, and Lockdown mode. Globe Pilot explains
  Lockdown mode before turning it on the first time. It turns Lockdown mode on first when entering
  Ghost, and off last when leaving. Pick an exit city on the globe first; the entry is chosen
  automatically in another country with DAITA servers (you can pick another one on the globe).
- **Restore my old settings** puts back the settings you had before you first used a mode.
- If you change a setting by hand (here or in the official app), the mode shows as **Custom**.

### How to undo Ghost

Ghost turns on **Lockdown mode**: whenever the VPN is off, your internet is blocked, even with
Globe Pilot closed and after a restart. If your internet is off, Globe Pilot shows **Why is my
internet off?** with **Reconnect** and **Turn off Lockdown mode** buttons.

To leave Ghost, use any of these:

- In Globe Pilot: switch to **Gaming** or **Browsing** (Lockdown mode and local network sharing go
  back to how you had them), or press **Restore my old settings**.
- In the official Mullvad VPN app: **Settings → VPN settings → Lockdown mode** off, and turn off
  multihop and DAITA if you don't want them.
- In PowerShell:
  ```powershell
  mullvad lockdown-mode set off
  mullvad tunnel set daita off
  mullvad relay set multihop never
  ```

## Known limits

- Windows 10 and 11 only.
- Tested only with Mullvad **2026.7-beta1**. With other versions it shows a warning; it may still
  work, but a newer Mullvad can change the settings format. The modes can't be used while a custom
  server is set in Mullvad.
- It can't log in, create accounts or change Mullvad's other settings. Use the official app for
  that.
- Streamer mode hides where *you* are connected (and who you are). It doesn't hide the cities you
  look at on the globe, the search box or a city card you opened yourself. Turning it on moves the
  globe away from your city.
- “Hide this window from screen capture” uses Windows' capture protection. It doesn't work with
  every capture tool, and it doesn't hide your IP in other apps or on websites.
- Notifications only appear while the window is hidden.
- Games must be picked as `.exe` files; shortcuts (`.lnk`) aren't supported.
- Not code-signed, so Windows SmartScreen may warn. There are no automatic updates.
- If WebView2 is missing (rare on Windows 10 and 11), the installer downloads it from Microsoft.

## Ideas (not built)

Route line on the globe, leak check, favorites, ping-based server picks, custom modes, Wi-Fi rules,
mini window.

## Building

You need Windows, [Node.js](https://nodejs.org) 22.12 or newer, [Rust](https://rustup.rs) 1.97.1 or
newer, Visual Studio Build Tools with “Desktop development with C++”, and
[protoc](https://github.com/protocolbuffers/protobuf/releases) (set `PROTOC` to its path, or put it
on `PATH`).

```powershell
npm ci
npm test                                   # window tests
cd src-tauri; cargo test; cd ..            # backend tests, against a fake Mullvad service
npx tauri build                            # installer in src-tauri\target\release\bundle\nsis
node scripts\third-party-licenses.mjs      # after changing dependencies: refresh the licence list
```

To try the window without touching your real VPN, run it against the built-in fake service:

```powershell
$env:GLOBE_PILOT_FAKE = '1'; npx tauri dev --features fake-service
```

The fake service only exists in builds with the `fake-service` feature, never in the installer.

### Mullvad's code

Globe Pilot talks to the Mullvad service through Mullvad's own Rust crate,
`mullvad-management-interface`, copied unchanged with the crates it needs into `vendor/mullvad`
from the mullvadvpn-app release tag that matches the tested Mullvad version (see
`vendor/mullvad/VENDORED.md`). A plain git dependency doesn't work on Windows: Cargo checks out the
whole mullvadvpn-app repository, and some of its paths are longer than Windows allows.

For a new Mullvad version:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\update-mullvad-crates.ps1 -Tag <mullvad version>
cd src-tauri; cargo build; cd ..
node scripts\generate-fake-service.mjs     # refresh the fake service's list of calls
# then add the version to TESTED_VERSIONS in src-tauri\src\hub.rs and run all tests
```

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE). Globe Pilot contains code and data from the Mullvad VPN
app (Copyright © Mullvad VPN AB, GPL-3.0-or-later) and country flags from flag-icons (MIT). See
[NOTICE.md](NOTICE.md) for what was reused and what was changed. Mullvad is a trademark of Mullvad
VPN AB; Globe Pilot uses its own name and icon and contains none of Mullvad's programs or signed
files.
