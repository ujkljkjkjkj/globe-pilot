// SPDX-License-Identifier: GPL-3.0-or-later
//
// The connection to the Mullvad service and everything Globe Pilot knows about it. Free of Tauri,
// so it can be tested against the fake service.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use futures::StreamExt;
use hyper_util::rt::TokioIo;
use mullvad_management_interface::{ManagementServiceClient, MullvadProxyClient, client::DaemonEvent};
use mullvad_types::{
    constraints::Constraint,
    device::DeviceState,
    relay_constraints::{GeographicLocationConstraint, LocationConstraint, Multihop, RelaySettings},
    relay_list::RelayList,
    settings::{DnsState, Settings},
    states::TunnelState,
};
use serde::Serialize;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

use crate::{
    modes::{
        self, BeforeGhost, Change, Mode, ModeSettings, SettingsApi, country_of,
        daita_countries, settings_match_mode, target_settings,
    },
    pipe::{self, PipeError, PipeTrust},
    prefs::Prefs,
    view::{self, MessageView, Snapshot},
    winservice::{self, WinService},
};

/// Mullvad versions Globe Pilot has been tested with. Other versions get a warning.
pub const TESTED_VERSIONS: &[&str] = &["2026.7-beta1"];
/// The streamer mode hotkey, as shown to the user. Not Ctrl+Alt+letter: on many keyboards that is
/// AltGr+letter, which types characters such as "ś".
pub const HOTKEY_LABEL: &str = "Ctrl+Shift+F8";
/// How long a mode switch may take to end up connected.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(30);
const RESTART_GAMES: &str = "Restart any game that was already open, so it uses the new settings.";

#[derive(Clone, Debug)]
pub struct ServiceEndpoint {
    pub pipe: String,
    pub trust: PipeTrust,
    /// The Windows service to ask about first, if any.
    pub windows_service: Option<&'static str>,
}

impl ServiceEndpoint {
    pub fn mullvad() -> Self {
        Self {
            pipe: pipe::MULLVAD_PIPE.to_owned(),
            trust: PipeTrust::RequireAdminOwner,
            windows_service: Some(winservice::MULLVAD_SERVICE),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    Pipe(#[from] PipeError),
    #[error("couldn't set up the connection: {0}")]
    Transport(String),
}

/// Connects to the service. The pipe's owner is checked on every connection the client makes,
/// before anything is sent.
pub async fn connect(endpoint: &ServiceEndpoint) -> Result<MullvadProxyClient, ConnectError> {
    // Checked once up front too, so a missing or untrusted pipe gets a clear message.
    drop(pipe::open_verified(&endpoint.pipe, endpoint.trust).await?);

    let path = endpoint.pipe.clone();
    let trust = endpoint.trust;
    // The URI is required by the gRPC library but not used: the connector below opens the pipe.
    let channel = Endpoint::from_static("lttp://[::]:50051")
        .connect_with_connector(service_fn(move |_: Uri| {
            let path = path.clone();
            async move {
                let pipe = pipe::open_verified(&path, trust)
                    .await
                    .map_err(std::io::Error::from)?;
                Ok::<_, std::io::Error>(TokioIo::new(pipe))
            }
        }))
        .await
        .map_err(|error| ConnectError::Transport(describe(&error)))?;
    Ok(MullvadProxyClient::from_rpc_client(
        ManagementServiceClient::new(channel),
    ))
}

/// An error and its causes, in one line.
pub fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

fn rpc_error(error: mullvad_management_interface::Error) -> String {
    match &error {
        mullvad_management_interface::Error::Rpc(status) if !status.message().is_empty() => {
            status.message().to_owned()
        }
        _ => describe(&error),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Starting,
    NotInstalled,
    NotRunning,
    Untrusted,
    Unreachable(String),
    /// A Mullvad version whose answers this Globe Pilot can't read.
    Incompatible(String),
    Ready,
}

pub enum HubEvent {
    Snapshot(Snapshot),
    Cities(Vec<view::CityView>),
    /// A change worth a notification. Shown only while the window is hidden.
    Notify { title: String, body: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Exit,
    Entry,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SwitchAnswer {
    Done,
    Failed,
    /// The user has their own DNS servers, which the modes replace.
    ConfirmCustomDns { addresses: Vec<String> },
    /// Lockdown mode must be explained before Ghost is turned on the first time.
    ExplainGhost,
}

#[derive(Default)]
struct State {
    status: Status,
    client: Option<MullvadProxyClient>,
    version: Option<String>,
    settings: Option<Settings>,
    tunnel: Option<TunnelState>,
    relays: Option<RelayList>,
    device: Option<DeviceState>,
    prefs: Prefs,
    /// `Some(None)` while restoring the old settings.
    switching: Option<Option<Mode>>,
    confirming: Option<(Mode, Instant)>,
    message: Option<MessageView>,
    hotkey_works: bool,
    last_tunnel_state: Option<&'static str>,
    revision: u64,
}

pub struct Hub {
    endpoint: ServiceEndpoint,
    prefs_path: Option<PathBuf>,
    state: Mutex<State>,
    listener: Box<dyn Fn(HubEvent) + Send + Sync>,
    /// One settings change at a time.
    busy: tokio::sync::Mutex<()>,
}

/// The settings changes, made through the Mullvad service.
struct DaemonApi {
    client: MullvadProxyClient,
}

/// How long one call to the service may take before Globe Pilot gives up on it.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
const TIMED_OUT: &str = "the Mullvad service didn't answer in time";

/// Runs a call to the service with a time limit, so a stuck service can't hold up every later
/// change.
async fn limited<T>(
    call: impl Future<Output = Result<T, mullvad_management_interface::Error>>,
) -> Result<T, String> {
    match tokio::time::timeout(CALL_TIMEOUT, call).await {
        Ok(result) => result.map_err(rpc_error),
        Err(_) => Err(TIMED_OUT.to_owned()),
    }
}

impl SettingsApi for DaemonApi {
    async fn apply(&mut self, change: &Change) -> Result<(), String> {
        let client = &mut self.client;
        limited(async {
        match change.clone() {
            Change::LockdownMode(value) => client.set_lockdown_mode(value).await,
            Change::AllowLan(value) => client.set_allow_lan(value).await,
            Change::SplitTunneling(value) => client.set_split_tunnel_state(value).await,
            Change::Daita(value) => client.set_enable_daita(value).await,
            Change::QuantumResistant(value) => client.set_quantum_resistant_tunnel(value).await,
            Change::Dns(options) => client.set_dns_options(options).await,
            Change::Obfuscation(settings) => client.set_obfuscation_settings(settings).await,
            Change::Relays {
                multihop,
                entry,
                exit,
            } => {
                let settings = client.get_settings().await?;
                let RelaySettings::Normal(mut constraints) = settings.relay_settings else {
                    return Ok(Err(CUSTOM_SERVER.to_owned()));
                };
                constraints.location = exit;
                constraints.wireguard_constraints.multihop = multihop;
                constraints.wireguard_constraints.entry_location = entry;
                client
                    .set_relay_settings(RelaySettings::Normal(constraints))
                    .await
            }
        }
        .map(Ok)
        })
        .await?
    }

    async fn read(&mut self) -> Result<ModeSettings, String> {
        let settings = limited(self.client.get_settings()).await?;
        ModeSettings::from_settings(&settings).ok_or_else(|| CUSTOM_SERVER.to_owned())
    }
}

const CUSTOM_SERVER: &str = "a custom server is set in the Mullvad app";

fn city_location(country: &str, city: &str) -> modes::Location {
    Constraint::Only(LocationConstraint::Location(
        GeographicLocationConstraint::city(country, city),
    ))
}

/// Whether the servers actually in use are in two different countries.
fn ghost_servers_apart(state: &State) -> bool {
    let Some(TunnelState::Connected {
        location: Some(location),
        ..
    }) = &state.tunnel
    else {
        return false;
    };
    let country = |hostname: Option<&String>, fallback: Option<&String>| -> Option<String> {
        hostname
            .zip(state.relays.as_ref())
            .and_then(|(hostname, relays)| view::place_of_hostname(relays, hostname))
            .map(|(country, _)| country.to_owned())
            .or_else(|| fallback.filter(|code| code.len() == 2).cloned())
    };
    let exit = country(location.hostname.as_ref(), Some(&location.country));
    let entry = country(
        location.entry_hostname.as_ref(),
        location.entry_country.as_ref(),
    );
    matches!((exit, entry), (Some(exit), Some(entry)) if exit != entry)
}

fn lockdown_blocking(state: &State) -> bool {
    let lockdown = state.settings.as_ref().is_some_and(|s| s.lockdown_mode);
    lockdown
        && match &state.tunnel {
            Some(TunnelState::Disconnected { locked_down, .. }) => *locked_down,
            Some(TunnelState::Error(error)) => error.is_blocking(),
            _ => false,
        }
}

fn modes_view(state: &State) -> view::ModesView {
    let current = state.settings.as_ref().and_then(ModeSettings::from_settings);
    let games_through_vpn = state.prefs.modes.games_through_vpn;
    let connected = matches!(state.tunnel, Some(TunnelState::Connected { .. }));
    // Without a working connection the cached settings may be out of date: show nothing as on.
    let current = current.filter(|_| state.status == Status::Ready);
    let (display, mode) = match (&current, state.switching, state.confirming) {
        (None, _, _) => ("unavailable", None),
        (Some(_), Some(to), _) => ("switching", to),
        (Some(_), None, Some((to, _))) => ("switching", Some(to)),
        (Some(current), None, None) => match state.prefs.active_mode {
            None => ("none", None),
            Some(mode) if !settings_match_mode(mode, current, games_through_vpn) => {
                ("custom", None)
            }
            Some(Mode::Ghost) if !(connected && ghost_servers_apart(state)) => {
                ("waiting", Some(Mode::Ghost))
            }
            Some(mode) => ("active", Some(mode)),
        },
    };
    let original = state.prefs.original_settings();
    let gaming_city_saved = state
        .prefs
        .modes
        .servers
        .get(&Mode::Gaming)
        .is_some_and(|servers| servers.exit.is_some());
    view::ModesView {
        chosen: state.prefs.active_mode,
        display,
        mode,
        can_restore: matches!(original, Some(Ok(_))),
        restore_unreadable: matches!(original, Some(Err(()))),
        games_through_vpn,
        ghost_explained: state.prefs.ghost_explained,
        needs_gaming_city: display == "active" && mode == Some(Mode::Gaming) && !gaming_city_saved,
    }
}

fn build_snapshot(state: &State) -> Snapshot {
    let relays = state.relays.as_ref();
    let (kind, detail) = match &state.status {
        Status::Starting => ("starting", None),
        Status::NotInstalled => ("notInstalled", None),
        Status::NotRunning => ("notRunning", None),
        Status::Untrusted => ("untrusted", None),
        Status::Unreachable(detail) => ("unreachable", Some(detail.clone())),
        Status::Incompatible(detail) => ("incompatible", Some(detail.clone())),
        Status::Ready => ("ready", None),
    };
    let ready = state.status == Status::Ready;
    Snapshot {
        revision: state.revision,
        service: view::ServiceView { kind, detail },
        version: state.version.clone(),
        version_tested: state
            .version
            .as_deref()
            .is_some_and(|version| TESTED_VERSIONS.contains(&version)),
        tested_versions: TESTED_VERSIONS.to_vec(),
        tunnel: ready
            .then(|| state.tunnel.as_ref().map(|t| view::tunnel(t, relays)))
            .flatten(),
        settings: ready
            .then(|| state.settings.as_ref().map(|s| view::settings(s, relays)))
            .flatten(),
        account: ready
            .then(|| state.device.as_ref().map(view::account))
            .flatten(),
        modes: modes_view(state),
        streamer: view::StreamerView {
            enabled: state.prefs.streamer_mode,
            hide_from_capture: state.prefs.hide_from_capture,
            hotkey: HOTKEY_LABEL,
            hotkey_works: state.hotkey_works,
        },
        message: state.message.clone(),
        lockdown_blocking: ready && lockdown_blocking(state),
    }
}

fn info(text: impl Into<String>) -> Option<MessageView> {
    Some(MessageView {
        tone: "info",
        text: text.into(),
    })
}

fn error(text: impl Into<String>) -> Option<MessageView> {
    Some(MessageView {
        tone: "error",
        text: text.into(),
    })
}

const NOT_CONNECTED: &str = "Globe Pilot isn't connected to the Mullvad service right now.";

impl Hub {
    pub fn new(
        endpoint: ServiceEndpoint,
        prefs_path: Option<PathBuf>,
        listener: impl Fn(HubEvent) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let prefs = prefs_path.as_deref().map(Prefs::load).unwrap_or_default();
        Arc::new(Self {
            endpoint,
            prefs_path,
            state: Mutex::new(State {
                prefs,
                ..Default::default()
            }),
            listener: Box::new(listener),
            busy: tokio::sync::Mutex::new(()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn snapshot(&self) -> Snapshot {
        build_snapshot(&self.lock())
    }

    pub fn cities(&self) -> Vec<view::CityView> {
        self.lock().relays.as_ref().map(view::cities).unwrap_or_default()
    }

    pub fn prefs(&self) -> Prefs {
        self.lock().prefs.clone()
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    fn save_prefs(&self, state: &State) {
        if let Some(path) = &self.prefs_path {
            let _ = state.prefs.save(path);
        }
    }

    fn publish(&self) {
        let (snapshot, notify) = {
            let mut state = self.lock();
            state.revision += 1;
            settle_confirming(&mut state);
            let snapshot = build_snapshot(&state);
            let notify = tunnel_notification(&mut state, &snapshot);
            (snapshot, notify)
        };
        (self.listener)(HubEvent::Snapshot(snapshot));
        if let Some((title, body)) = notify {
            (self.listener)(HubEvent::Notify { title, body });
        }
    }

    fn publish_cities(&self) {
        let cities = self.cities();
        (self.listener)(HubEvent::Cities(cities));
    }

    fn set_status(&self, status: Status) {
        let changed = {
            let mut state = self.lock();
            let changed = state.status != status;
            state.status = status;
            changed
        };
        if changed {
            self.publish();
        }
    }

    pub fn set_hotkey_works(&self, works: bool) {
        self.lock().hotkey_works = works;
        self.publish();
    }

    fn client(&self) -> Result<MullvadProxyClient, String> {
        let state = self.lock();
        match (&state.status, &state.client) {
            (Status::Ready, Some(client)) => Ok(client.clone()),
            _ => Err(NOT_CONNECTED.to_owned()),
        }
    }

    /// Keeps a connection to the service for as long as the app runs.
    pub async fn run(self: Arc<Self>) {
        loop {
            if let Some(name) = self.endpoint.windows_service {
                match winservice::state(name) {
                    WinService::NotInstalled => {
                        self.set_status(Status::NotInstalled);
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        continue;
                    }
                    WinService::Stopped => {
                        self.set_status(Status::NotRunning);
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        continue;
                    }
                    WinService::Starting | WinService::Running | WinService::Unknown => {}
                }
            }

            match connect(&self.endpoint).await {
                Ok(client) => {
                    let ended = self.serve(client).await;
                    let mut state = self.lock();
                    state.client = None;
                    state.status = ended;
                    drop(state);
                    self.publish();
                }
                Err(ConnectError::Pipe(PipeError::NotFound)) => self.set_status(Status::NotRunning),
                Err(ConnectError::Pipe(PipeError::NotAdminOwned)) => {
                    self.set_status(Status::Untrusted)
                }
                Err(other) => self.set_status(Status::Unreachable(other.to_string())),
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    /// Reads everything once, then follows the service's events until the connection ends.
    /// Returns the status to show afterwards, saying why it ended.
    async fn serve(&self, client: MullvadProxyClient) -> Status {
        let unreachable = |error| Status::Unreachable(rpc_error(error));
        let mut events_client = client.clone();
        let mut events = match events_client.events_listen().await {
            Ok(events) => events,
            Err(error) => return unreachable(error),
        };

        let mut reader = client.clone();
        let version = match reader.get_current_version().await {
            Ok(version) => version,
            Err(error) => return unreachable(error),
        };
        let loaded = async {
            Ok::<_, mullvad_management_interface::Error>((
                reader.get_settings().await?,
                reader.get_tunnel_state().await?,
                reader.get_relay_locations().await?,
                reader.get_device().await.ok(),
            ))
        }
        .await;
        let (settings, tunnel, relays, device) = match loaded {
            Ok(loaded) => loaded,
            Err(error) if !TESTED_VERSIONS.contains(&version.as_str()) => {
                return Status::Incompatible(format!(
                    "Mullvad {version} answers in a way this Globe Pilot doesn't understand ({}). \
                     It was tested with Mullvad {}. Use the official Mullvad VPN app, or a Globe \
                     Pilot made for this Mullvad version.",
                    rpc_error(error),
                    TESTED_VERSIONS.join(", ")
                ));
            }
            Err(error) => return unreachable(error),
        };

        {
            let mut state = self.lock();
            state.client = Some(client);
            state.version = Some(version.clone());
            state.settings = Some(settings);
            state.tunnel = Some(tunnel);
            state.relays = Some(relays);
            state.device = device;
            state.status = Status::Ready;
        }
        self.publish_cities();
        self.publish();

        while let Some(event) = events.next().await {
            let mut cities_changed = false;
            let event = match event {
                Ok(event) => event,
                // The connection itself failed.
                Err(error @ mullvad_management_interface::Error::Rpc(_)) => return unreachable(error),
                // One event couldn't be read (e.g. a kind a newer Mullvad added). Read what
                // matters again instead of dropping the connection.
                Err(_) => match self.refresh(&mut reader).await {
                    Ok(()) => {
                        self.publish();
                        continue;
                    }
                    Err(error) => return Status::Incompatible(format!(
                        "Mullvad {version} sent an update this Globe Pilot can't read ({error}). \
                         It was tested with Mullvad {}.",
                        TESTED_VERSIONS.join(", ")
                    )),
                },
            };
            {
                let mut state = self.lock();
                match event {
                    DaemonEvent::TunnelState(tunnel) => state.tunnel = Some(tunnel),
                    DaemonEvent::Settings(settings) => state.settings = Some(settings),
                    DaemonEvent::RelayList(relays) => {
                        state.relays = Some(relays);
                        cities_changed = true;
                    }
                    DaemonEvent::Device(event) => state.device = Some(event.new_state),
                    _ => continue,
                }
            }
            if cities_changed {
                self.publish_cities();
            }
            self.publish();
        }
        Status::Unreachable("The Mullvad service closed the connection.".to_owned())
    }

    /// Reads the settings, the connection and the device again.
    async fn refresh(&self, client: &mut MullvadProxyClient) -> Result<(), String> {
        let settings = limited(client.get_settings()).await?;
        let tunnel = limited(client.get_tunnel_state()).await?;
        let device = limited(client.get_device()).await.ok();
        let mut state = self.lock();
        state.settings = Some(settings);
        state.tunnel = Some(tunnel);
        if device.is_some() {
            state.device = device;
        }
        Ok(())
    }

    /// The settings straight from the service, for planning a change: the copy kept from events
    /// can lag behind a change that was just made. `None` with a custom server.
    async fn fresh_mode_settings(
        &self,
        client: &mut MullvadProxyClient,
    ) -> Result<Option<ModeSettings>, String> {
        let settings = limited(client.get_settings()).await?;
        let current = ModeSettings::from_settings(&settings);
        self.lock().settings = Some(settings);
        Ok(current)
    }

    /// Waits until no settings change is running (e.g. before quitting).
    pub async fn wait_until_idle(&self) {
        drop(self.busy.lock().await);
    }

    pub async fn connect_tunnel(&self) -> Result<(), String> {
        self.client()?
            .connect_tunnel()
            .await
            .map(drop)
            .map_err(rpc_error)
    }

    pub async fn disconnect_tunnel(&self) -> Result<(), String> {
        self.client()?
            .disconnect_tunnel("globe-pilot")
            .await
            .map(drop)
            .map_err(rpc_error)
    }

    /// Connects if disconnected, otherwise reconnects.
    pub async fn reconnect(&self) -> Result<(), String> {
        let disconnected = matches!(
            self.lock().tunnel,
            Some(TunnelState::Disconnected { .. }) | None
        );
        let mut client = self.client()?;
        if disconnected {
            client.connect_tunnel().await.map(drop).map_err(rpc_error)
        } else {
            client.reconnect_tunnel().await.map(drop).map_err(rpc_error)
        }
    }

    pub async fn turn_off_lockdown(&self) -> Result<(), String> {
        let _busy = self.busy.lock().await;
        self.client()?
            .set_lockdown_mode(false)
            .await
            .map_err(rpc_error)
    }

    fn connect_if_disconnected(&self) -> bool {
        matches!(
            self.lock().tunnel,
            Some(TunnelState::Disconnected { .. } | TunnelState::Error(_))
        )
    }

    /// Picks a server city on the globe, as the exit or (with multihop) the entry.
    pub async fn select_city(&self, country: &str, city: &str, role: Role) -> Result<(), String> {
        let _busy = self.busy.try_lock().map_err(|_| BUSY.to_owned())?;
        let mut client = self.client()?;
        let current = self
            .fresh_mode_settings(&mut client)
            .await?
            .ok_or("A custom server is set in the Mullvad app, so servers can't be picked here.")?;
        let (candidates, chosen, city_daita) = {
            let state = self.lock();
            let candidates = state.relays.as_ref().map(daita_countries).unwrap_or_default();
            let city_daita = state.relays.as_ref().map_or(0, |relays| {
                relays
                    .countries
                    .iter()
                    .filter(|c| c.code == country)
                    .flat_map(|c| c.cities.iter().filter(|c| c.code == city))
                    .flat_map(|c| c.relays.iter())
                    .filter(|relay| relay.inner.active && relay.daita())
                    .count()
            });
            (candidates, state.prefs.active_mode, city_daita)
        };
        let picked = city_location(country, city);
        let in_ghost = chosen == Some(Mode::Ghost) && current.multihop == Multihop::Always;

        let (entry, exit) = match role {
            // Fixed: decided by the mode the user chose, not by whether Ghost is currently shown
            // as active, and the entry moves to another country *before* anything is changed.
            Role::Exit if in_ghost => {
                modes::ghost_relays_for_exit(&picked, &current.entry, &candidates).ok_or(
                    "Ghost needs its two servers in different countries, and no other country \
                     with DAITA servers is available right now.",
                )?
            }
            Role::Exit => (current.entry.clone(), picked),
            Role::Entry => {
                if current.multihop != Multihop::Always {
                    return Err("An entry server can only be picked when multihop is set to \
                                “Always”, as in Ghost."
                        .to_owned());
                }
                if in_ghost && country_of(&current.exit) == Some(country) {
                    return Err("In Ghost the entry server must be in another country than the \
                                exit server."
                        .to_owned());
                }
                // With DAITA on, Mullvad can only use a DAITA server as the entry; any other
                // entry wouldn't connect (and Lockdown mode would block the internet).
                if in_ghost && city_daita == 0 {
                    return Err("This city has no DAITA servers online, so Ghost can't use it as \
                                the entry. Pick another city."
                        .to_owned());
                }
                (picked, current.exit.clone())
            }
        };

        let mut api = DaemonApi { client };
        api.apply(&Change::Relays {
            multihop: current.multihop,
            entry: entry.clone(),
            exit: exit.clone(),
        })
        .await?;

        {
            let mut state = self.lock();
            if let Some(mode) = state.prefs.active_mode {
                let servers = state.prefs.modes.servers.entry(mode).or_default();
                servers.exit = exit.option();
                if mode == Mode::Ghost {
                    servers.entry = entry.option();
                }
                self.save_prefs(&state);
            }
        }
        if self.connect_if_disconnected() {
            api.client.connect_tunnel().await.map_err(rpc_error)?;
        }
        self.publish();
        Ok(())
    }

    pub async fn switch_mode(
        self: &Arc<Self>,
        mode: Mode,
        confirm_custom_dns: bool,
        confirm_ghost: bool,
    ) -> Result<SwitchAnswer, String> {
        let _busy = self.busy.try_lock().map_err(|_| BUSY.to_owned())?;
        let mut client = self.client()?;
        let current = self
            .fresh_mode_settings(&mut client)
            .await?
            .ok_or("A custom server is set in the Mullvad app, so the modes can't be used.")?;
        let (candidates, mut mode_prefs, before_ghost) = {
            let state = self.lock();

            if current.dns.state == DnsState::Custom && !confirm_custom_dns {
                return Ok(SwitchAnswer::ConfirmCustomDns {
                    addresses: current
                        .dns
                        .custom_options
                        .addresses
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                });
            }
            if mode == Mode::Ghost && !state.prefs.ghost_explained && !confirm_ghost {
                return Ok(SwitchAnswer::ExplainGhost);
            }

            // Remember Lockdown mode and local network sharing from before Ghost changes them.
            let before_ghost = if mode == Mode::Ghost {
                state.prefs.modes.before_ghost.or(Some(BeforeGhost {
                    lockdown_mode: current.lockdown_mode,
                    allow_lan: current.allow_lan,
                }))
            } else {
                state.prefs.modes.before_ghost
            };
            let candidates = state.relays.as_ref().map(daita_countries).unwrap_or_default();
            (candidates, state.prefs.modes.clone(), before_ghost)
        };

        mode_prefs.before_ghost = before_ghost;
        let target = target_settings(mode, &current, &mode_prefs, &candidates);
        if mode == Mode::Ghost {
            // Two servers in different countries can only be guaranteed with a known exit
            // country (not "any server" or a custom list).
            let problem = if country_of(&target.exit).is_none() {
                Some("Ghost needs an exit server in a known country. Pick a city on the globe \
                      first, then turn on Ghost.")
            } else if country_of(&target.entry).is_none()
                || country_of(&target.entry) == country_of(&target.exit)
            {
                Some("Ghost needs servers in two different countries, but no second country \
                      with DAITA servers was found.")
            } else {
                None
            };
            if let Some(problem) = problem {
                return Err(problem.to_owned());
            }
        }

        // Save the user's own settings before the first switch, and remember Ghost's choices.
        {
            let mut state = self.lock();
            if state.prefs.original.is_none() {
                let version = state.version.clone();
                state.prefs.set_original(&current, version.as_deref());
            }
            if mode == Mode::Ghost {
                state.prefs.ghost_explained = true;
            }
            self.save_prefs(&state);
            state.switching = Some(Some(mode));
            state.message = None;
        }
        self.publish();

        let mut api = DaemonApi { client };
        let result = modes::switch_settings(&current, &target, &mut api).await;
        let started = Instant::now();

        let answer = {
            let mut state = self.lock();
            state.switching = None;
            match result {
                Ok(()) => {
                    state.prefs.active_mode = Some(mode);
                    state.prefs.modes.before_ghost =
                        if mode == Mode::Ghost { before_ghost } else { None };
                    if mode == Mode::Ghost {
                        let servers = state.prefs.modes.servers.entry(Mode::Ghost).or_default();
                        servers.entry = target.entry.clone().option();
                    }
                    self.save_prefs(&state);
                    state.confirming = Some((mode, started));
                    SwitchAnswer::Done
                }
                Err(failure) => {
                    let stayed_in_ghost = state.prefs.active_mode == Some(Mode::Ghost)
                        && mode != Mode::Ghost
                        && failure.restored == modes::Restored::All;
                    let mut text = modes::failure_message(mode.label(), &failure);
                    if stayed_in_ghost {
                        text.push_str(" You are still in Ghost mode.");
                    }
                    state.message = error(text);
                    SwitchAnswer::Failed
                }
            }
        };
        self.publish();

        if answer == SwitchAnswer::Done {
            self.watch_confirmation(mode, started);
            // A mode is meant to protect the connection, so connect if not already.
            if self.connect_if_disconnected() {
                let _ = api.client.connect_tunnel().await;
            }
        }
        Ok(answer)
    }

    /// Gives up waiting for a switched mode to connect after a while, and says so.
    fn watch_confirmation(self: &Arc<Self>, mode: Mode, started: Instant) {
        let hub = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(CONFIRM_TIMEOUT).await;
            let timed_out = {
                let mut state = hub.lock();
                // Only this switch's wait, not a later switch to the same mode.
                let timed_out = state.confirming == Some((mode, started));
                if timed_out {
                    state.confirming = None;
                    if state.message.is_none() {
                        state.message = error(format!(
                            "The {} settings are in place, but the VPN isn't connected the way {} \
                             needs yet. Check the status at the top of the window.",
                            mode.label(),
                            mode.label()
                        ));
                    }
                }
                timed_out
            };
            if timed_out {
                hub.publish();
            }
        });
    }

    /// Puts back the settings from before the first mode switch.
    pub async fn restore_original(&self) -> Result<(), String> {
        let _busy = self.busy.try_lock().map_err(|_| BUSY.to_owned())?;
        let mut client = self.client()?;
        let current = self
            .fresh_mode_settings(&mut client)
            .await?
            .ok_or("A custom server is set in the Mullvad app.")?;
        let original = {
            let mut state = self.lock();
            let original = match state.prefs.original_settings() {
                Some(Ok(original)) => original,
                Some(Err(())) => {
                    return Err("Your old settings were saved by a different Mullvad version and \
                                can't be read. Check your settings in the Mullvad VPN app."
                        .to_owned());
                }
                None => return Err("There are no saved settings to put back.".to_owned()),
            };
            state.switching = Some(None);
            state.message = None;
            original
        };
        self.publish();

        let result = modes::switch_settings(&current, &original, &mut DaemonApi { client }).await;
        {
            let mut state = self.lock();
            state.switching = None;
            state.confirming = None;
            match &result {
                Ok(()) => {
                    state.prefs.active_mode = None;
                    state.prefs.original = None;
                    state.prefs.original_saved_with = None;
                    state.prefs.modes.before_ghost = None;
                    self.save_prefs(&state);
                    state.message = info("Your old settings are back.");
                }
                Err(failure) => {
                    state.message = error(modes::failure_message("your old settings", failure));
                }
            }
        }
        self.publish();
        Ok(())
    }

    pub async fn set_games_through_vpn(&self, value: bool) -> Result<(), String> {
        // Wait for a running switch (it may be switching to Gaming with the old choice).
        let _busy = self.busy.lock().await;
        let gaming = self.lock().prefs.active_mode == Some(Mode::Gaming);
        let result = if gaming {
            match self.client() {
                Ok(mut client) => limited(client.set_split_tunnel_state(!value)).await,
                Err(reason) => Err(reason),
            }
        } else {
            Ok(())
        };
        {
            // The choice is only kept when it could be applied, so the switch shows the truth.
            let mut state = self.lock();
            match &result {
                Ok(()) => {
                    state.prefs.modes.games_through_vpn = value;
                    self.save_prefs(&state);
                    if gaming && has_games(&state) {
                        state.message = info(RESTART_GAMES);
                    }
                }
                Err(reason) => {
                    state.message = error(format!("Couldn't change split tunneling: {reason}"));
                }
            }
        }
        self.publish();
        Ok(())
    }

    pub async fn add_games(&self, paths: Vec<String>) -> Result<(), String> {
        let mut client = self.client()?;
        for path in paths {
            client
                .add_split_tunnel_app(&path)
                .await
                .map_err(|e| format!("Couldn't add the game: {}", rpc_error(e)))?;
        }
        Ok(())
    }

    pub async fn remove_game(&self, path: String) -> Result<(), String> {
        self.client()?
            .remove_split_tunnel_app(&path)
            .await
            .map_err(rpc_error)
    }

    pub fn set_streamer_mode(&self, enabled: bool) {
        {
            let mut state = self.lock();
            state.prefs.streamer_mode = enabled;
            self.save_prefs(&state);
        }
        self.publish();
    }

    pub fn toggle_streamer_mode(&self) -> bool {
        let enabled = !self.lock().prefs.streamer_mode;
        self.set_streamer_mode(enabled);
        enabled
    }

    pub fn set_hide_from_capture(&self, hide: bool) {
        {
            let mut state = self.lock();
            state.prefs.hide_from_capture = hide;
            self.save_prefs(&state);
        }
        self.publish();
    }

    pub fn dismiss_message(&self) {
        self.lock().message = None;
        self.publish();
    }
}

const BUSY: &str = "Globe Pilot is already changing settings. Try again in a moment.";

fn has_games(state: &State) -> bool {
    state
        .settings
        .as_ref()
        .is_some_and(|settings| !settings.split_tunnel.apps.is_empty())
}

/// A switched mode is confirmed once its settings are in place and the VPN is connected.
fn settle_confirming(state: &mut State) {
    let Some((mode, _)) = state.confirming else {
        return;
    };
    let Some(current) = state.settings.as_ref().and_then(ModeSettings::from_settings) else {
        return;
    };
    let connected = matches!(state.tunnel, Some(TunnelState::Connected { .. }));
    if settings_match_mode(mode, &current, state.prefs.modes.games_through_vpn)
        && connected
        && (mode != Mode::Ghost || ghost_servers_apart(state))
    {
        state.confirming = None;
        if mode == Mode::Gaming && !state.prefs.modes.games_through_vpn && has_games(state) {
            state.message = info(RESTART_GAMES);
        }
    }
}

/// A notification when the connection changes. Not for the first state seen.
fn tunnel_notification(state: &mut State, snapshot: &Snapshot) -> Option<(String, String)> {
    let tunnel = snapshot.tunnel.as_ref()?;
    let name = tunnel.state;
    let previous = state.last_tunnel_state.replace(name);
    if previous.is_none() || previous == Some(name) {
        return None;
    }
    let body = view::status_line(Some(tunnel), state.prefs.streamer_mode);
    let title = match name {
        "connected" => "Connected",
        "disconnected" if snapshot.lockdown_blocking => "Your internet is blocked",
        "disconnected" => "Disconnected",
        "error" => "Couldn't connect",
        _ => return None,
    };
    Some((title.to_owned(), body))
}
