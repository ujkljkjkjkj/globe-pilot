# Globe Pilot

**Unofficial. Not affiliated with or endorsed by Mullvad VPN AB.**

Pick your Mullvad VPN server on a 3D globe, and switch between Gaming, Browsing and Ghost setups
with one click. For Windows.

> **⚠ Experimental, and fully vibe coded.** Globe Pilot was built entirely by an AI (Claude) from
> plain-language requests. The person who made it described what they wanted and tried it out, but
> didn't write or review the code line by line. It has automated tests and was tried on one PC,
> but expect rough edges. **If your safety depends on your VPN, use the official
> [Mullvad VPN](https://mullvad.net) app instead.**

![Globe Pilot: the globe with Mullvad's server cities, the connection panel and the modes, here with streamer mode on](docs/screenshot.png)

## What it does

[Mullvad VPN](https://mullvad.net) is a VPN service with its own Windows app. **Globe Pilot is an
add-on for that app**: a separate, small window that works like a remote control for the Mullvad
VPN you already have.

- **Mullvad still does the actual VPN work** (encryption, servers, the kill switch). Globe Pilot
  only tells Mullvad what to do. It is not a VPN itself, and you still need a Mullvad account.
- **Pick a server on a 3D globe.** Every dot is a city with Mullvad servers. Click one and press
  **Connect here**. A number on a dot means several cities close together; click it to zoom in.
- **Three ready-made setups ("modes")**, each changing several Mullvad settings at once:
  - **Gaming:** your chosen games skip the VPN for the lowest ping; everything else stays
    protected.
  - **Browsing:** everything goes through the VPN, with ads, trackers and malware blocked.
  - **Ghost:** maximum privacy: two servers in different countries, DAITA, and Lockdown mode.
- **Restore my old settings** puts Mullvad back the way you had it before you first used a mode.
- **Streamer mode** (switch, or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F8</kbd>) hides your IP,
  location, server names, flags, device name and account number, so you can show your screen
  safely. Your IP is hidden even without it; click a hidden value to see it for a few seconds.
- **Tray icon** showing whether you're connected. Closing the window keeps Globe Pilot in the tray
  (near the clock); right-click the icon to quit. Quitting leaves the VPN as it is.

Globe Pilot only changes Mullvad's settings when you click something. The official Mullvad app
keeps working next to it, and both show the same settings. Globe Pilot has no tracking, no
accounts and no ads, and makes no internet connections of its own: it only talks to the Mullvad
app on your PC (and first checks that it's really Mullvad's, owned by Windows' administrators).

## Set it up (about 5 minutes)

**1. Get Mullvad VPN.** Download it from [mullvad.net/download](https://mullvad.net/download),
install it, open it and log in with your Mullvad account number. Press **Connect** once to check it
works. (Already have it? Skip this step.)

**2. Download Globe Pilot.** Open the
[latest release](https://github.com/ujkljkjkjkj/globe-pilot/releases/latest) and click
**`GlobePilot_1.0.0_x64-setup.exe`** under **Assets**.

**3. Install it.** Double-click the downloaded file.
- If Windows says **“Windows protected your PC”**, click **More info**, then **Run anyway**. This
  appears because the installer isn't signed with a paid certificate, not because something was
  found in it.
- Click **Next** and **Install**, then **Finish**. No administrator password needed.

**4. Use it.** Open **Globe Pilot** from the Start menu or the desktop shortcut. Click a city dot
on the globe and press **Connect here**. That's it.

If Globe Pilot says Mullvad isn't installed or its service isn't running, open the Mullvad VPN app
once (or restart your PC); Globe Pilot connects to it by itself.

<details>
<summary>Optional: check the download</summary>

Next to the installer on the release page is a `.sha256` file. In PowerShell, in your Downloads
folder:

```powershell
Get-FileHash .\GlobePilot_1.0.0_x64-setup.exe -Algorithm SHA256
```

The long number it shows should match the one in the `.sha256` file.
</details>

**To remove it:** if you used Ghost, first switch to **Browsing** or press **Restore my old
settings** (see [How to undo Ghost](#how-to-undo-ghost)). Then **Settings → Apps → Installed apps →
Globe Pilot → Uninstall**. Mullvad stays installed and keeps your settings.

## Using it

- **Spin** the globe by dragging, **zoom** with the mouse wheel, or use the arrow keys and
  <kbd>+</kbd> <kbd>-</kbd>.
- **Search** a country or city: press <kbd>/</kbd> or click the search box.
- **Connect / Disconnect** from the panel on the left, or **Connect here** on a city's card.
- **Modes:** click Gaming, Browsing or Ghost to read what it changes, then **Turn on …**.
  - Gaming: add your games' `.exe` files in the Gaming panel. **Those games then use your real IP
    address.**
  - Ghost explains Lockdown mode before turning it on the first time.
- **Streamer mode** is the switch at the bottom left. **Settings** has the option to hide the
  window from screen capture.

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
