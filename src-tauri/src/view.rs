// SPDX-License-Identifier: GPL-3.0-or-later
//
// What the window is told: plain, serializable views of Mullvad's state. Nothing here is masked;
// the window masks what streamer mode hides, and the tray and notifications use `masked_*`.

use mullvad_types::{
    constraints::Constraint,
    device::DeviceState,
    location::GeoIpLocation,
    relay_constraints::{GeographicLocationConstraint, LocationConstraint, Multihop},
    relay_list::RelayList,
    settings::{DnsState, Settings},
    states::TunnelState,
};
use serde::Serialize;

use crate::modes::{Location, Mode};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CityView {
    pub key: String,
    pub country_code: String,
    pub country_name: String,
    pub city_code: String,
    pub city_name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub total_servers: usize,
    pub active_servers: usize,
    pub daita_servers: usize,
}

pub fn city_key(country: &str, city: &str) -> String {
    format!("{country}/{city}")
}

pub fn cities(relays: &RelayList) -> Vec<CityView> {
    let mut cities = Vec::new();
    for country in &relays.countries {
        for city in &country.cities {
            if city.relays.is_empty() {
                continue;
            }
            let active = city.relays.iter().filter(|relay| relay.inner.active);
            cities.push(CityView {
                key: city_key(&country.code, &city.code),
                country_code: country.code.clone(),
                country_name: country.name.clone(),
                city_code: city.code.clone(),
                city_name: city.name.clone(),
                latitude: city.latitude,
                longitude: city.longitude,
                total_servers: city.relays.len(),
                active_servers: active.clone().count(),
                daita_servers: active.filter(|relay| relay.daita()).count(),
            });
        }
    }
    cities
}

/// The country and city codes of the server with this hostname.
pub fn place_of_hostname<'a>(relays: &'a RelayList, hostname: &str) -> Option<(&'a str, &'a str)> {
    relays.countries.iter().find_map(|country| {
        country.cities.iter().find_map(|city| {
            city.relays
                .iter()
                .any(|relay| relay.inner.hostname == hostname)
                .then(|| (country.code.as_str(), city.code.as_str()))
        })
    })
}

fn country_name<'a>(relays: Option<&'a RelayList>, code: &str) -> Option<&'a str> {
    relays?
        .countries
        .iter()
        .find(|country| country.code == code)
        .map(|country| country.name.as_str())
}

fn city_name<'a>(relays: Option<&'a RelayList>, country: &str, city: &str) -> Option<&'a str> {
    relays?
        .countries
        .iter()
        .find(|c| c.code == country)?
        .cities
        .iter()
        .find(|c| c.code == city)
        .map(|c| c.name.as_str())
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServiceView {
    /// starting, notInstalled, notRunning, untrusted, unreachable, incompatible or ready
    pub kind: &'static str,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlaceView {
    pub country_code: Option<String>,
    pub country_name: Option<String>,
    pub city_name: Option<String>,
    pub hostname: Option<String>,
    pub city_key: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TunnelView {
    /// disconnected, connecting, connected, disconnecting or error
    pub state: &'static str,
    /// Mullvad's firewall is blocking all traffic.
    pub blocking: bool,
    pub error: Option<String>,
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub exit: Option<PlaceView>,
    pub entry: Option<PlaceView>,
}

fn place_from(
    relays: Option<&RelayList>,
    hostname: Option<&str>,
    country: Option<&str>,
    city: Option<&str>,
) -> Option<PlaceView> {
    // The server's own city is the most reliable source.
    if let (Some(hostname), Some(list)) = (hostname, relays)
        && let Some((country_code, city_code)) = place_of_hostname(list, hostname)
    {
        return Some(PlaceView {
            country_code: Some(country_code.to_owned()),
            country_name: country_name(relays, country_code).map(str::to_owned),
            city_name: city_name(relays, country_code, city_code).map(str::to_owned),
            hostname: Some(hostname.to_owned()),
            city_key: Some(city_key(country_code, city_code)),
        });
    }
    if hostname.is_none() && country.is_none() {
        return None;
    }
    // Mullvad gives a country code here for its own servers and a country name otherwise.
    let (country_code, name) = match country {
        Some(code) if code.len() == 2 => (Some(code.to_owned()), country_name(relays, code)),
        Some(name) => (None, Some(name)),
        None => (None, None),
    };
    let city_name = match (&country_code, city) {
        (Some(code), Some(city)) => city_name(relays, code, city).map(str::to_owned),
        _ => city.map(str::to_owned),
    };
    Some(PlaceView {
        country_code,
        country_name: name.map(str::to_owned),
        city_name,
        hostname: hostname.map(str::to_owned),
        city_key: None,
    })
}

fn location_parts(
    location: Option<&GeoIpLocation>,
    relays: Option<&RelayList>,
) -> (Option<PlaceView>, Option<PlaceView>) {
    let Some(location) = location else {
        return (None, None);
    };
    let exit = place_from(
        relays,
        location.hostname.as_deref(),
        Some(location.country.as_str()),
        location.city.as_deref(),
    );
    let entry = place_from(
        relays,
        location.entry_hostname.as_deref(),
        location.entry_country.as_deref(),
        location.entry_city.as_deref(),
    )
    .filter(|_| location.entry_hostname.is_some() || location.entry_country.is_some());
    (exit, entry)
}

pub fn tunnel(state: &TunnelState, relays: Option<&RelayList>) -> TunnelView {
    let location = state.get_location();
    let (exit, entry) = location_parts(location, relays);
    let (name, blocking, error) = match state {
        TunnelState::Disconnected { locked_down, .. } => ("disconnected", *locked_down, None),
        TunnelState::Connecting { .. } => ("connecting", true, None),
        TunnelState::Connected { .. } => ("connected", false, None),
        TunnelState::Disconnecting(_) => ("disconnecting", true, None),
        TunnelState::Error(error) => ("error", error.is_blocking(), Some(error.cause().to_string())),
    };
    TunnelView {
        state: name,
        blocking,
        error,
        ipv4: location.and_then(|l| l.ipv4).map(|ip| ip.to_string()),
        ipv6: location.and_then(|l| l.ipv6).map(|ip| ip.to_string()),
        latitude: location.map(|l| l.latitude),
        longitude: location.map(|l| l.longitude),
        exit,
        entry,
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SelectionView {
    /// any, country, city, hostname or customList
    pub kind: &'static str,
    pub country_code: Option<String>,
    pub city_key: Option<String>,
    pub hostname: Option<String>,
    pub label: String,
}

pub fn selection(location: &Location, relays: Option<&RelayList>) -> SelectionView {
    match location {
        Constraint::Any => SelectionView {
            kind: "any",
            country_code: None,
            city_key: None,
            hostname: None,
            label: "Any server".to_owned(),
        },
        Constraint::Only(LocationConstraint::CustomList { .. }) => SelectionView {
            kind: "customList",
            country_code: None,
            city_key: None,
            hostname: None,
            label: "A custom list".to_owned(),
        },
        Constraint::Only(LocationConstraint::Location(geo)) => {
            let (kind, country, city, hostname) = match geo {
                GeographicLocationConstraint::Country(c) => ("country", c, None, None),
                GeographicLocationConstraint::City(c, city) => ("city", c, Some(city), None),
                GeographicLocationConstraint::Hostname(c, city, host) => {
                    ("hostname", c, Some(city), Some(host))
                }
            };
            let country_label = country_name(relays, country).unwrap_or(country).to_owned();
            let label = match (city, hostname) {
                (_, Some(host)) => host.clone(),
                (Some(city), None) => format!(
                    "{}, {country_label}",
                    city_name(relays, country, city).unwrap_or(city)
                ),
                _ => country_label,
            };
            SelectionView {
                kind,
                country_code: Some(country.clone()),
                city_key: city.map(|city| city_key(country, city)),
                hostname: hostname.cloned(),
                label,
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameView {
    pub path: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub lockdown_mode: bool,
    pub allow_lan: bool,
    /// always, auto or never
    pub multihop: &'static str,
    pub daita: bool,
    pub split_tunneling: bool,
    pub custom_endpoint: bool,
    pub custom_dns: bool,
    pub exit: Option<SelectionView>,
    pub entry: Option<SelectionView>,
    pub games: Vec<GameView>,
}

pub fn settings(settings: &Settings, relays: Option<&RelayList>) -> SettingsView {
    let normal = match &settings.relay_settings {
        mullvad_types::relay_constraints::RelaySettings::Normal(constraints) => Some(constraints),
        _ => None,
    };
    let mut games: Vec<GameView> = settings
        .split_tunnel
        .apps
        .iter()
        .filter_map(|app| app.clone().to_string())
        .map(|path| GameView {
            name: std::path::Path::new(&path)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone()),
            path,
        })
        .collect();
    games.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    SettingsView {
        lockdown_mode: settings.lockdown_mode,
        allow_lan: settings.allow_lan,
        multihop: match normal.map(|c| c.wireguard_constraints.multihop) {
            Some(Multihop::Always) => "always",
            Some(Multihop::Never) => "never",
            _ => "auto",
        },
        daita: settings.tunnel_options.wireguard.daita,
        split_tunneling: settings.split_tunnel.enable_exclusions,
        custom_endpoint: normal.is_none(),
        custom_dns: settings.tunnel_options.dns_options.state == DnsState::Custom,
        exit: normal.map(|c| selection(&c.location, relays)),
        entry: normal.map(|c| selection(&c.wireguard_constraints.entry_location, relays)),
        games,
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub logged_in: bool,
    pub revoked: bool,
    pub device_name: Option<String>,
    pub account_number: Option<String>,
}

pub fn account(device: &DeviceState) -> AccountView {
    match device {
        DeviceState::LoggedIn(account) => AccountView {
            logged_in: true,
            revoked: false,
            device_name: Some(account.device.pretty_name()),
            account_number: Some(account.account_number.clone()),
        },
        DeviceState::LoggedOut => AccountView {
            logged_in: false,
            revoked: false,
            device_name: None,
            account_number: None,
        },
        DeviceState::Revoked => AccountView {
            logged_in: false,
            revoked: true,
            device_name: None,
            account_number: None,
        },
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModesView {
    /// The mode the user chose last, if any.
    pub chosen: Option<Mode>,
    /// none, unavailable, switching, active, waiting or custom
    pub display: &'static str,
    /// The mode `display` is about (for switching, active and waiting).
    pub mode: Option<Mode>,
    pub can_restore: bool,
    /// "Restore my old settings" can't read what was saved (e.g. saved by another Mullvad version).
    pub restore_unreadable: bool,
    pub games_through_vpn: bool,
    pub ghost_explained: bool,
    /// The first time in Gaming, the user is asked to pick a city near them.
    pub needs_gaming_city: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StreamerView {
    pub enabled: bool,
    pub hide_from_capture: bool,
    pub hotkey: &'static str,
    pub hotkey_works: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    /// info or error
    pub tone: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Goes up with every change. Snapshots can arrive out of order; older ones must be ignored.
    pub revision: u64,
    pub service: ServiceView,
    pub version: Option<String>,
    pub version_tested: bool,
    pub tested_versions: Vec<&'static str>,
    pub tunnel: Option<TunnelView>,
    pub settings: Option<SettingsView>,
    pub account: Option<AccountView>,
    pub modes: ModesView,
    pub streamer: StreamerView,
    pub message: Option<MessageView>,
    /// Lockdown mode is on and the internet is blocked because the VPN isn't connected.
    pub lockdown_blocking: bool,
}

/// One line for the tray and notifications, without anything streamer mode hides.
pub fn status_line(tunnel: Option<&TunnelView>, streamer: bool) -> String {
    let Some(tunnel) = tunnel else {
        return "Not connected to the Mullvad service".to_owned();
    };
    let place = tunnel
        .exit
        .as_ref()
        .and_then(|exit| match (&exit.city_name, &exit.country_name) {
            (Some(city), Some(country)) => Some(format!("{city}, {country}")),
            (None, Some(country)) => Some(country.clone()),
            _ => None,
        });
    match (tunnel.state, place) {
        ("connected", Some(place)) if !streamer => format!("Connected to {place}"),
        ("connected", _) => "Connected".to_owned(),
        ("connecting", Some(place)) if !streamer => format!("Connecting to {place}…"),
        ("connecting", _) => "Connecting…".to_owned(),
        ("disconnecting", _) => "Disconnecting…".to_owned(),
        ("error", _) if tunnel.blocking => "Blocked: couldn't connect".to_owned(),
        ("error", _) => "Couldn't connect, not protected".to_owned(),
        (_, _) if tunnel.blocking => "Disconnected, internet blocked (Lockdown mode)".to_owned(),
        _ => "Disconnected, not protected".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tunnel_view(state: &'static str, blocking: bool) -> TunnelView {
        TunnelView {
            state,
            blocking,
            error: None,
            ipv4: Some("203.0.113.7".into()),
            ipv6: None,
            latitude: None,
            longitude: None,
            exit: Some(PlaceView {
                country_code: Some("se".into()),
                country_name: Some("Sweden".into()),
                city_name: Some("Gothenburg".into()),
                hostname: Some("se-got-wg-001".into()),
                city_key: Some("se/got".into()),
            }),
            entry: None,
        }
    }

    #[test]
    fn streamer_mode_hides_the_place_in_the_tray_line() {
        let connected = tunnel_view("connected", false);
        assert_eq!(status_line(Some(&connected), false), "Connected to Gothenburg, Sweden");
        let hidden = status_line(Some(&connected), true);
        assert_eq!(hidden, "Connected");
        assert!(!hidden.contains("Sweden") && !hidden.contains("203.0.113.7"));
    }

    #[test]
    fn lockdown_blocking_is_explained_in_the_tray_line() {
        let disconnected = tunnel_view("disconnected", true);
        assert!(status_line(Some(&disconnected), false).contains("Lockdown mode"));
    }
}
