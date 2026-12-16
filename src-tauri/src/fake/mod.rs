// SPDX-License-Identifier: GPL-3.0-or-later
//
// A fake Mullvad service for tests and for trying the window without touching the real VPN. It
// speaks Mullvad's real protocol (through Mullvad's own crate) over a private named pipe. Only
// compiled into test builds and builds with the `fake-service` feature, never into the installer.

pub mod generated;

use std::{
    collections::HashSet,
    io,
    net::Ipv4Addr,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

use futures::StreamExt;
use mullvad_management_interface::{ManagementServiceServer, types};
use mullvad_types::{
    constraints::Constraint,
    device::{AccountAndDevice, Device, DeviceState},
    location::{GeoIpLocation, Location},
    relay_constraints::{GeographicLocationConstraint, LocationConstraint, Multihop, RelaySettings},
    relay_list::{Relay, RelayList, RelayListCity, RelayListCountry, WireguardRelay, WireguardRelayEndpointData},
    settings::Settings,
    states::TunnelState,
};
use talpid_types::{
    net::{Endpoint, TransportProtocol, TunnelEndpoint, wireguard::PublicKey},
    tunnel::ActionAfterDisconnect,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
    sync::broadcast,
};
use tonic::{Request, Response, Status, transport::server::Connected};

use crate::{hub::ServiceEndpoint, pipe::PipeTrust};
use generated::{Boxed, Handlers, Service};

/// What the fake service knows and what tests can change.
pub struct FakeState {
    pub version: String,
    pub settings: Settings,
    pub tunnel: TunnelState,
    pub relays: RelayList,
    pub device: DeviceState,
    /// Every settings call, in order, e.g. "set_lockdown_mode(true)".
    pub calls: Vec<String>,
    /// Calls that are refused without changing anything.
    pub refuse: HashSet<String>,
    /// Calls that change the setting but still answer with an error ("fail halfway").
    pub half_fail: HashSet<String>,
    /// Every relay setting applied: (multihop, entry country, exit country).
    pub relay_history: Vec<(Multihop, Option<String>, Option<String>)>,
    pub connect_delay: Duration,
    /// Answers settings in a shape Globe Pilot can't read, like a much newer Mullvad might.
    pub unreadable_settings: bool,
    /// Counts connection attempts, so an older attempt can't finish over a newer one.
    attempt: u64,
}

pub struct FakeDaemon {
    state: Mutex<FakeState>,
    events: broadcast::Sender<types::DaemonEvent>,
    /// Itself, for the timer that finishes connecting.
    me: Weak<FakeDaemon>,
}

/// The fake's "home" connection, used while disconnected. Documentation-only addresses.
const HOME_IP: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 23);

fn relay(country: &str, country_name: &str, city: &str, city_name: &str, n: u8, daita: bool, active: bool, lat: f64, lon: f64) -> WireguardRelay {
    let mut endpoint = WireguardRelayEndpointData::new(PublicKey::from([n; 32]));
    endpoint.daita = daita;
    let inner = Relay {
        hostname: format!("{country}-{city}-wg-{n:03}"),
        ipv4_addr_in: Ipv4Addr::new(203, 0, 113, n),
        ipv6_addr_in: None,
        active,
        weight: 100,
        location: Location {
            country: country_name.to_owned(),
            country_code: country.to_owned(),
            city: city_name.to_owned(),
            city_code: city.to_owned(),
            latitude: lat,
            longitude: lon,
        },
    };
    let mut relay = WireguardRelay::new(false, false, true, true, "Fake".to_owned(), endpoint, inner);
    relay.needs_other_entry = false;
    relay
}

/// A small, made-up server list: (country, name, [(city, name, lat, lon, servers, with DAITA)]).
pub fn sample_relays() -> RelayList {
    let data: &[(&str, &str, &[(&str, &str, f64, f64, u8, u8)])] = &[
        ("se", "Sweden", &[("got", "Gothenburg", 57.70887, 11.97456, 3, 2), ("sto", "Stockholm", 59.3289, 18.0649, 4, 4), ("mma", "Malmö", 55.6050, 13.0038, 2, 0)]),
        ("de", "Germany", &[("fra", "Frankfurt", 50.1109, 8.6821, 3, 1), ("ber", "Berlin", 52.5200, 13.4050, 2, 0)]),
        ("us", "USA", &[("nyc", "New York, NY", 40.7128, -74.0060, 5, 3), ("uyk", "Secaucus, NJ", 40.7895, -74.0565, 2, 0), ("lax", "Los Angeles, CA", 34.0522, -118.2437, 3, 1)]),
        ("gb", "UK", &[("lon", "London", 51.5074, -0.1278, 3, 2)]),
        ("ch", "Switzerland", &[("zrh", "Zurich", 47.3769, 8.5417, 2, 2)]),
        ("jp", "Japan", &[("tyo", "Tokyo", 35.6762, 139.6503, 2, 0)]),
        ("br", "Brazil", &[("sao", "São Paulo", -23.5505, -46.6333, 2, 0)]),
        ("au", "Australia", &[("syd", "Sydney", -33.8688, 151.2093, 2, 1)]),
    ];
    let mut n = 0u8;
    let countries = data
        .iter()
        .map(|(code, name, cities)| RelayListCountry {
            name: (*name).to_owned(),
            code: (*code).to_owned(),
            cities: cities
                .iter()
                .map(|(city, city_name, lat, lon, count, with_daita)| RelayListCity {
                    name: (*city_name).to_owned(),
                    code: (*city).to_owned(),
                    latitude: *lat,
                    longitude: *lon,
                    relays: (0..*count)
                        .map(|i| {
                            n += 1;
                            relay(code, name, city, city_name, n, i < *with_daita, true, *lat, *lon)
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    RelayList {
        countries,
        ..Default::default()
    }
}

fn sample_settings() -> Settings {
    let mut settings = Settings::default();
    if let RelaySettings::Normal(constraints) = &mut settings.relay_settings {
        constraints.location = Constraint::Only(LocationConstraint::Location(
            GeographicLocationConstraint::city("se", "got"),
        ));
        constraints.wireguard_constraints.multihop = Multihop::Auto;
    }
    settings.allow_lan = true;
    settings
}

fn home_location() -> GeoIpLocation {
    GeoIpLocation {
        latitude: 59.91,
        longitude: 10.75,
        ipv4: Some(HOME_IP),
        ipv6: None,
        mullvad_exit_ip: false,
        hostname: None,
        city: Some("Oslo".to_owned()),
        country: "Norway".to_owned(),
        entry_hostname: None,
        entry_city: None,
        entry_country: None,
    }
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            version: crate::hub::TESTED_VERSIONS[0].to_owned(),
            settings: sample_settings(),
            tunnel: TunnelState::Disconnected {
                location: Some(home_location()),
                locked_down: false,
            },
            relays: sample_relays(),
            device: DeviceState::LoggedIn(AccountAndDevice {
                account_number: "0000111122223333".to_owned(),
                device: Device {
                    id: "fake-device".to_owned(),
                    name: "quiet otter".to_owned(),
                    pubkey: PublicKey::from([7; 32]),
                    hijack_dns: false,
                    created: chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
                },
            }),
            calls: Vec::new(),
            refuse: HashSet::new(),
            half_fail: HashSet::new(),
            relay_history: Vec::new(),
            connect_delay: Duration::from_millis(200),
            unreadable_settings: false,
            attempt: 0,
        }
    }
}

fn country(location: &Constraint<LocationConstraint>) -> Option<String> {
    crate::modes::country_of(location).map(str::to_owned)
}

fn matches(location: &Constraint<LocationConstraint>, relay: &WireguardRelay) -> bool {
    match location {
        Constraint::Any => true,
        Constraint::Only(LocationConstraint::CustomList { .. }) => false,
        Constraint::Only(LocationConstraint::Location(geo)) => {
            let place = &relay.inner.location;
            match geo {
                GeographicLocationConstraint::Country(c) => place.country_code == *c,
                GeographicLocationConstraint::City(c, city) => {
                    place.country_code == *c && place.city_code == *city
                }
                GeographicLocationConstraint::Hostname(_, _, host) => relay.inner.hostname == *host,
            }
        }
    }
}

impl FakeDaemon {
    pub fn new(state: FakeState) -> Arc<Self> {
        let (events, _) = broadcast::channel(256);
        Arc::new_cyclic(|me| Self {
            state: Mutex::new(state),
            events,
            me: me.clone(),
        })
    }

    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Changes settings behind Globe Pilot's back, like the official app would.
    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.state().settings);
        self.emit_settings();
        self.after_settings_change();
    }

    fn emit(&self, event: types::daemon_event::Event) {
        let _ = self.events.send(types::DaemonEvent { event: Some(event) });
    }

    fn emit_settings(&self) {
        let settings = types::Settings::from(&self.state().settings);
        self.emit(types::daemon_event::Event::Settings(settings));
    }

    fn set_tunnel(&self, tunnel: TunnelState) {
        self.state().tunnel = tunnel.clone();
        self.emit(types::daemon_event::Event::TunnelState(tunnel.into()));
    }

    /// Records a settings call and applies `change` unless the test refuses it.
    fn settings_call(
        &self,
        call: String,
        change: impl FnOnce(&mut FakeState),
    ) -> Result<Response<()>, Status> {
        let name = call.split('(').next().unwrap_or_default().to_owned();
        let (refused, half) = {
            let mut state = self.state();
            state.calls.push(call.clone());
            let refused = state.refuse.contains(&name) || state.refuse.contains(&call);
            let half = state.half_fail.contains(&name) || state.half_fail.contains(&call);
            if !refused {
                change(&mut state);
            }
            (refused, half)
        };
        if refused {
            return Err(Status::internal(format!("{call} was refused by the fake service")));
        }
        self.emit_settings();
        self.after_settings_change();
        if half {
            return Err(Status::internal(format!("{call} failed halfway in the fake service")));
        }
        Ok(Response::new(()))
    }

    /// Like Mullvad: a change while connected makes it reconnect; Lockdown mode applies at once.
    fn after_settings_change(&self) {
        let tunnel = self.state().tunnel.clone();
        match tunnel {
            TunnelState::Disconnected { location, .. } => {
                let locked_down = self.state().settings.lockdown_mode;
                self.set_tunnel(TunnelState::Disconnected { location, locked_down });
            }
            TunnelState::Connected { .. } | TunnelState::Connecting { .. } => self.start_connecting(),
            _ => {}
        }
    }

    fn pick(&self, location: &Constraint<LocationConstraint>, daita: bool) -> Option<WireguardRelay> {
        let state = self.state();
        let relays: Vec<_> = state.relays.relays().filter(|r| r.inner.active && matches(location, r)).cloned().collect();
        relays.iter().find(|r| !daita || r.daita()).or(relays.first()).cloned()
    }

    fn start_connecting(&self) {
        let (exit_location, entry_location, multihop, daita, delay) = {
            let state = self.state();
            let RelaySettings::Normal(c) = &state.settings.relay_settings else { return };
            (
                c.location.clone(),
                c.wireguard_constraints.entry_location.clone(),
                c.wireguard_constraints.multihop,
                state.settings.tunnel_options.wireguard.daita,
                state.connect_delay,
            )
        };
        let Some(exit) = self.pick(&exit_location, false) else {
            self.set_tunnel(TunnelState::Error(talpid_types::tunnel::ErrorState::new(
                talpid_types::tunnel::ErrorStateCause::TunnelParameterError(
                    talpid_types::tunnel::ParameterGenerationError::NoMatchingRelay,
                ),
                None,
            )));
            return;
        };
        let entry = (multihop == Multihop::Always)
            .then(|| self.pick(&entry_location, daita))
            .flatten();
        let endpoint = TunnelEndpoint {
            endpoint: Endpoint::new(Ipv4Addr::new(203, 0, 113, 200), 51820, TransportProtocol::Udp),
            quantum_resistant: true,
            obfuscation: None,
            entry_endpoint: entry.as_ref().map(|_| Endpoint::new(Ipv4Addr::new(203, 0, 113, 201), 51820, TransportProtocol::Udp)),
            tunnel_interface: None,
            daita,
        };
        let location = GeoIpLocation {
            latitude: exit.inner.location.latitude,
            longitude: exit.inner.location.longitude,
            ipv4: None,
            ipv6: None,
            mullvad_exit_ip: true,
            hostname: Some(exit.inner.hostname.clone()),
            city: Some(exit.inner.location.city_code.clone()),
            country: exit.inner.location.country_code.clone(),
            entry_hostname: entry.as_ref().map(|e| e.inner.hostname.clone()),
            entry_city: entry.as_ref().map(|e| e.inner.location.city_code.clone()),
            entry_country: entry.as_ref().map(|e| e.inner.location.country_code.clone()),
        };
        self.set_tunnel(TunnelState::Connecting {
            endpoint: endpoint.clone(),
            location: Some(location.clone()),
            feature_indicators: Default::default(),
        });
        // Like Mullvad, the IP is only known once connected.
        let mut location = location;
        location.ipv4 = Some(Ipv4Addr::new(203, 0, 113, 77));
        let attempt = {
            let mut state = self.state();
            state.attempt += 1;
            state.attempt
        };
        let me = self.me.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(this) = me.upgrade() else { return };
            let still_connecting = {
                let state = this.state();
                state.attempt == attempt && matches!(state.tunnel, TunnelState::Connecting { .. })
            };
            if still_connecting {
                this.set_tunnel(TunnelState::Connected {
                    endpoint,
                    location: Some(location),
                    feature_indicators: Default::default(),
                });
            }
        });
    }
}

#[tonic::async_trait]
impl Handlers for FakeDaemon {
    async fn get_current_version(&self, _: Request<()>) -> Result<Response<String>, Status> {
        Ok(Response::new(self.state().version.clone()))
    }

    async fn get_settings(&self, _: Request<()>) -> Result<Response<types::Settings>, Status> {
        if self.state().unreadable_settings {
            return Ok(Response::new(types::Settings::default()));
        }
        Ok(Response::new(types::Settings::from(&self.state().settings)))
    }

    async fn get_tunnel_state(&self, _: Request<()>) -> Result<Response<types::TunnelState>, Status> {
        Ok(Response::new(self.state().tunnel.clone().into()))
    }

    async fn get_relay_locations(&self, _: Request<()>) -> Result<Response<types::RelayList>, Status> {
        Ok(Response::new(self.state().relays.clone().into()))
    }

    async fn get_device(&self, _: Request<()>) -> Result<Response<types::DeviceState>, Status> {
        Ok(Response::new(self.state().device.clone().into()))
    }

    async fn events_listen(&self, _: Request<()>) -> Result<Response<Boxed<types::DaemonEvent>>, Status> {
        let receiver = self.events.subscribe();
        let stream = tokio_stream_from(receiver);
        Ok(Response::new(Box::pin(stream)))
    }

    async fn connect_tunnel(&self, _: Request<()>) -> Result<Response<bool>, Status> {
        self.state().calls.push("connect_tunnel".to_owned());
        let disconnected = matches!(self.state().tunnel, TunnelState::Disconnected { .. } | TunnelState::Error(_));
        if disconnected {
            self.start_connecting();
        }
        Ok(Response::new(disconnected))
    }

    async fn reconnect_tunnel(&self, _: Request<()>) -> Result<Response<bool>, Status> {
        self.state().calls.push("reconnect_tunnel".to_owned());
        self.start_connecting();
        Ok(Response::new(true))
    }

    async fn disconnect_tunnel(&self, _: Request<String>) -> Result<Response<bool>, Status> {
        self.state().calls.push("disconnect_tunnel".to_owned());
        let was_connected = !matches!(self.state().tunnel, TunnelState::Disconnected { .. });
        self.set_tunnel(TunnelState::Disconnecting(ActionAfterDisconnect::Nothing));
        let locked_down = self.state().settings.lockdown_mode;
        self.set_tunnel(TunnelState::Disconnected {
            location: Some(home_location()),
            locked_down,
        });
        Ok(Response::new(was_connected))
    }

    async fn set_lockdown_mode(&self, request: Request<bool>) -> Result<Response<()>, Status> {
        let value = request.into_inner();
        self.settings_call(format!("set_lockdown_mode({value})"), |s| s.settings.lockdown_mode = value)
    }

    async fn set_allow_lan(&self, request: Request<bool>) -> Result<Response<()>, Status> {
        let value = request.into_inner();
        self.settings_call(format!("set_allow_lan({value})"), |s| s.settings.allow_lan = value)
    }

    async fn set_split_tunnel_state(&self, request: Request<bool>) -> Result<Response<()>, Status> {
        let value = request.into_inner();
        self.settings_call(format!("set_split_tunnel_state({value})"), |s| {
            s.settings.split_tunnel.enable_exclusions = value
        })
    }

    async fn add_split_tunnel_app(&self, request: Request<String>) -> Result<Response<()>, Status> {
        let path = request.into_inner();
        self.settings_call(format!("add_split_tunnel_app({path})"), |s| {
            s.settings.split_tunnel.apps.insert(path.clone().into());
        })
    }

    async fn remove_split_tunnel_app(&self, request: Request<String>) -> Result<Response<()>, Status> {
        let path = request.into_inner();
        self.settings_call(format!("remove_split_tunnel_app({path})"), |s| {
            s.settings.split_tunnel.apps.remove(&path.clone().into());
        })
    }

    async fn set_enable_daita(&self, request: Request<bool>) -> Result<Response<()>, Status> {
        let value = request.into_inner();
        self.settings_call(format!("set_enable_daita({value})"), |s| {
            s.settings.tunnel_options.wireguard.daita = value
        })
    }

    async fn set_daita_settings(&self, request: Request<types::DaitaSettings>) -> Result<Response<()>, Status> {
        let value = request.into_inner().enabled;
        self.settings_call(format!("set_daita_settings({value})"), |s| {
            s.settings.tunnel_options.wireguard.daita = value
        })
    }

    async fn set_quantum_resistant_tunnel(&self, request: Request<types::QuantumResistantState>) -> Result<Response<()>, Status> {
        let value = mullvad_types::wireguard::QuantumResistantState::try_from(request.into_inner())
            .map_err(|_| Status::invalid_argument("bad quantum resistance state"))?;
        self.settings_call(format!("set_quantum_resistant_tunnel({value})"), |s| {
            s.settings.tunnel_options.wireguard.quantum_resistant = value
        })
    }

    async fn set_dns_options(&self, request: Request<types::DnsOptions>) -> Result<Response<()>, Status> {
        let value = mullvad_types::settings::DnsOptions::try_from(request.into_inner())
            .map_err(|_| Status::invalid_argument("bad DNS options"))?;
        self.settings_call("set_dns_options".to_owned(), |s| s.settings.tunnel_options.dns_options = value)
    }

    async fn set_obfuscation_settings(&self, request: Request<types::ObfuscationSettings>) -> Result<Response<()>, Status> {
        let value = mullvad_types::relay_constraints::ObfuscationSettings::try_from(request.into_inner())
            .map_err(|_| Status::invalid_argument("bad obfuscation settings"))?;
        self.settings_call("set_obfuscation_settings".to_owned(), |s| s.settings.obfuscation_settings = value)
    }

    async fn set_relay_settings(&self, request: Request<types::RelaySettings>) -> Result<Response<()>, Status> {
        let value = RelaySettings::try_from(request.into_inner())
            .map_err(|_| Status::invalid_argument("bad relay settings"))?;
        self.settings_call("set_relay_settings".to_owned(), |s| {
            if let RelaySettings::Normal(c) = &value {
                s.relay_history.push((
                    c.wireguard_constraints.multihop,
                    country(&c.wireguard_constraints.entry_location),
                    country(&c.location),
                ));
            }
            s.settings.relay_settings = value;
        })
    }
}

fn tokio_stream_from(
    receiver: broadcast::Receiver<types::DaemonEvent>,
) -> impl futures::Stream<Item = Result<types::DaemonEvent, Status>> + Send + 'static {
    futures::stream::unfold(receiver, |mut receiver| async move {
        loop {
            match receiver.recv().await {
                Ok(event) => return Some((Ok(event), receiver)),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    })
}

/// One accepted pipe connection, as tonic wants it.
struct PipeIo(NamedPipeServer);

impl Connected for PipeIo {
    type ConnectInfo = ();
    fn connect_info(&self) -> Self::ConnectInfo {}
}

impl AsyncRead for PipeIo {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for PipeIo {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// A running fake service. Stops when dropped.
pub struct FakeService {
    pub daemon: Arc<FakeDaemon>,
    pub pipe: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl FakeService {
    /// How Globe Pilot reaches this fake: without the owner check, which a pipe made by a normal
    /// user would fail.
    pub fn endpoint(&self) -> ServiceEndpoint {
        ServiceEndpoint {
            pipe: self.pipe.clone(),
            trust: PipeTrust::TestOnlySkipOwnerCheck,
            windows_service: None,
        }
    }
}

impl Drop for FakeService {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Starts a fake service on a new private pipe.
pub fn serve(state: FakeState) -> io::Result<FakeService> {
    let pipe = format!(
        r"\\.\pipe\globe-pilot-fake-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let daemon = FakeDaemon::new(state);

    let first = ServerOptions::new().first_pipe_instance(true).create(&pipe)?;
    let incoming = futures::stream::unfold((first, pipe.clone()), |(server, path)| async move {
        if let Err(error) = server.connect().await {
            return Some((Err(error), (ServerOptions::new().create(&path).ok()?, path)));
        }
        let next = ServerOptions::new().create(&path).ok()?;
        Some((Ok::<_, io::Error>(PipeIo(server)), (next, path)))
    })
    .boxed();

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let service = ManagementServiceServer::new(Service(Arc::clone(&daemon)));
    tokio::spawn(async move {
        let _ = tonic::transport::Server::builder()
            .add_service(service)
            .serve_with_incoming_shutdown(incoming, async {
                let _ = stopped.await;
            })
            .await;
    });

    Ok(FakeService {
        daemon,
        pipe,
        stop: Some(stop),
    })
}

#[cfg(test)]
mod tests;
