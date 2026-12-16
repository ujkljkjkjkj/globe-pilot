// SPDX-License-Identifier: GPL-3.0-or-later
//
// End-to-end tests: Globe Pilot's backend against the fake Mullvad service, over a named pipe and
// Mullvad's real protocol.

use std::{
    os::windows::io::AsRawHandle,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use tokio::net::windows::named_pipe::ClientOptions;

use super::*;
use crate::{
    hub::{ConnectError, Hub, HubEvent, Role, SwitchAnswer},
    modes::{Mode, ModeSettings},
    pipe::{PipeError, is_admin_owned},
    view::Snapshot,
};

async fn wait_for(hub: &Hub, what: &str, check: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let snapshot = hub.snapshot();
        if check(&snapshot) {
            return snapshot;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}: {snapshot:#?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn start_with(state: FakeState) -> (FakeService, Arc<Hub>, Arc<Mutex<Vec<(String, String)>>>) {
    let fake = serve(state).unwrap();
    let notifications = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notifications);
    let hub = Hub::new(fake.endpoint(), None, move |event| {
        if let HubEvent::Notify { title, body } = event {
            seen.lock().unwrap().push((title, body));
        }
    });
    tokio::spawn(Arc::clone(&hub).run());
    wait_for(&hub, "the service", |s| s.service.kind == "ready").await;
    (fake, hub, notifications)
}

async fn start() -> (FakeService, Arc<Hub>) {
    let (fake, hub, _) = start_with(FakeState::default()).await;
    (fake, hub)
}

fn connected(s: &Snapshot) -> bool {
    s.tunnel.as_ref().is_some_and(|t| t.state == "connected")
}

fn settings_calls(fake: &FakeService) -> Vec<String> {
    fake.daemon
        .state()
        .calls
        .iter()
        .filter(|call| call.starts_with("set_"))
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_status_and_connects_and_disconnects() {
    let (_fake, hub) = start().await;
    let snapshot = hub.snapshot();
    assert_eq!(snapshot.version.as_deref(), Some(crate::hub::TESTED_VERSIONS[0]));
    assert!(snapshot.version_tested);
    assert_eq!(snapshot.tunnel.as_ref().unwrap().state, "disconnected");
    assert_eq!(snapshot.account.as_ref().unwrap().device_name.as_deref(), Some("Quiet Otter"));

    let cities = hub.cities();
    assert!(cities.iter().any(|city| city.key == "se/got" && city.city_name == "Gothenburg"));

    hub.connect_tunnel().await.unwrap();
    let snapshot = wait_for(&hub, "connected", connected).await;
    let tunnel = snapshot.tunnel.unwrap();
    assert_eq!(tunnel.exit.unwrap().city_key.as_deref(), Some("se/got"));
    assert_eq!(tunnel.ipv4.as_deref(), Some("203.0.113.77"));

    hub.disconnect_tunnel().await.unwrap();
    wait_for(&hub, "disconnected", |s| s.tunnel.as_ref().unwrap().state == "disconnected").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn warns_about_mullvad_versions_it_was_not_tested_with() {
    let (_fake, hub, _) = start_with(FakeState {
        version: "2099.1".to_owned(),
        ..Default::default()
    })
    .await;
    let snapshot = hub.snapshot();
    assert_eq!(snapshot.version.as_deref(), Some("2099.1"));
    assert!(!snapshot.version_tested);
}

#[tokio::test(flavor = "multi_thread")]
async fn names_a_newer_mullvad_it_cannot_read() {
    let fake = serve(FakeState {
        version: "2099.1".to_owned(),
        unreadable_settings: true,
        ..Default::default()
    })
    .unwrap();
    let hub = Hub::new(fake.endpoint(), None, |_| {});
    tokio::spawn(Arc::clone(&hub).run());
    let snapshot = wait_for(&hub, "incompatible", |s| s.service.kind == "incompatible").await;
    let detail = snapshot.service.detail.unwrap();
    assert!(detail.contains("Mullvad 2099.1"), "{detail}");
    assert!(detail.contains(crate::hub::TESTED_VERSIONS[0]), "{detail}");
}

#[tokio::test(flavor = "multi_thread")]
async fn says_when_mullvad_is_not_installed() {
    let hub = Hub::new(
        crate::hub::ServiceEndpoint {
            pipe: r"\\.\pipe\globe-pilot-test-not-installed".to_owned(),
            trust: crate::pipe::PipeTrust::RequireAdminOwner,
            windows_service: Some("GlobePilotTestNoSuchService"),
        },
        None,
        |_| {},
    );
    tokio::spawn(Arc::clone(&hub).run());
    wait_for(&hub, "not installed", |s| s.service.kind == "notInstalled").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn says_when_the_service_is_not_running() {
    let hub = Hub::new(
        crate::hub::ServiceEndpoint {
            pipe: r"\\.\pipe\globe-pilot-test-no-service".to_owned(),
            trust: crate::pipe::PipeTrust::RequireAdminOwner,
            windows_service: None,
        },
        None,
        |_| {},
    );
    tokio::spawn(Arc::clone(&hub).run());
    wait_for(&hub, "not running", |s| s.service.kind == "notRunning").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_pipe_that_administrators_do_not_own() {
    // Owned by the user running the tests, even when that user is an administrator.
    let fake = serve(FakeState {
        pipe_owned_by_user: true,
        ..Default::default()
    })
    .unwrap();
    let probe = ClientOptions::new().open(&fake.pipe).unwrap();
    assert!(!is_admin_owned(probe.as_raw_handle()).unwrap());
    drop(probe);

    let strict = crate::hub::ServiceEndpoint {
        trust: crate::pipe::PipeTrust::RequireAdminOwner,
        ..fake.endpoint()
    };
    let result = crate::hub::connect(&strict).await;
    assert!(matches!(result, Err(ConnectError::Pipe(PipeError::NotAdminOwned))));

    let hub = Hub::new(strict, None, |_| {});
    tokio::spawn(Arc::clone(&hub).run());
    wait_for(&hub, "untrusted", |s| s.service.kind == "untrusted").await;
    // Nothing was ever asked of the service.
    assert!(fake.daemon.state().calls.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ghost_turns_lockdown_mode_on_first_and_off_last() {
    let (fake, hub) = start().await;
    assert_eq!(
        hub.switch_mode(Mode::Ghost, false, false).await.unwrap(),
        SwitchAnswer::ExplainGhost,
        "Lockdown mode is explained before Ghost is turned on the first time"
    );
    assert!(settings_calls(&fake).is_empty());

    assert_eq!(hub.switch_mode(Mode::Ghost, false, true).await.unwrap(), SwitchAnswer::Done);
    let calls = settings_calls(&fake);
    assert_eq!(calls.first().unwrap(), "set_lockdown_mode(true)");
    let snapshot = wait_for(&hub, "Ghost active", |s| s.modes.display == "active").await;
    let tunnel = snapshot.tunnel.unwrap();
    assert_ne!(
        tunnel.entry.unwrap().country_code,
        tunnel.exit.unwrap().country_code,
        "two servers in different countries"
    );
    let state = fake.daemon.state();
    assert!(state.settings.lockdown_mode && state.settings.tunnel_options.wireguard.daita);
    drop(state);

    fake.daemon.state().calls.clear();
    assert_eq!(hub.switch_mode(Mode::Browsing, false, false).await.unwrap(), SwitchAnswer::Done);
    assert_eq!(settings_calls(&fake).last().unwrap(), "set_lockdown_mode(false)");
    wait_for(&hub, "Browsing active", |s| {
        s.modes.display == "active" && s.modes.mode == Some(Mode::Browsing)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bug_fix_ghost_exit_in_the_entrys_country_moves_the_entry_first() {
    let (fake, hub) = start().await;
    hub.switch_mode(Mode::Ghost, false, true).await.unwrap();
    let snapshot = wait_for(&hub, "Ghost active", |s| s.modes.display == "active").await;
    let entry_country = snapshot.settings.unwrap().entry.unwrap().country_code.unwrap();

    // Pick an exit in the entry's country: the old app left both servers there.
    let city = hub
        .cities()
        .into_iter()
        .find(|city| city.country_code == entry_country)
        .unwrap();
    hub.select_city(&city.country_code, &city.city_code, Role::Exit)
        .await
        .unwrap();

    // Wait for the new exit itself: "active" was already true before the pick.
    let exit_key = city.key.clone();
    let snapshot = wait_for(&hub, "Ghost active with the new exit", |s| {
        s.modes.display == "active"
            && s.settings.as_ref().and_then(|x| x.exit.as_ref()).and_then(|e| e.city_key.as_deref())
                == Some(exit_key.as_str())
    })
    .await;
    let settings = snapshot.settings.unwrap();
    assert_eq!(settings.exit.unwrap().country_code.as_deref(), Some(entry_country.as_str()));
    assert_ne!(settings.entry.unwrap().country_code.as_deref(), Some(entry_country.as_str()));
    // Never, not even for a moment, were both servers set to one country.
    for (multihop, entry, exit) in &fake.daemon.state().relay_history {
        if *multihop == Multihop::Always {
            assert_ne!(entry, exit, "{:?}", fake.daemon.state().relay_history);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bug_fix_ghost_repair_works_even_when_ghost_does_not_count_as_active() {
    let (fake, hub) = start().await;
    hub.switch_mode(Mode::Ghost, false, true).await.unwrap();
    wait_for(&hub, "Ghost active", |s| s.modes.display == "active").await;

    // Both servers end up in Sweden by hand, so Ghost shows as "custom".
    fake.daemon.change_settings(|settings| {
        if let RelaySettings::Normal(c) = &mut settings.relay_settings {
            c.wireguard_constraints.entry_location = Constraint::Only(LocationConstraint::Location(
                GeographicLocationConstraint::country("se"),
            ));
            c.location = Constraint::Only(LocationConstraint::Location(
                GeographicLocationConstraint::city("se", "sto"),
            ));
        }
    });
    wait_for(&hub, "custom", |s| s.modes.display == "custom").await;

    hub.select_city("se", "got", Role::Exit).await.unwrap();
    let snapshot = wait_for(&hub, "Ghost active with Gothenburg", |s| {
        s.modes.display == "active"
            && s.settings.as_ref().and_then(|x| x.exit.as_ref()).and_then(|e| e.city_key.as_deref())
                == Some("se/got")
    })
    .await;
    let settings = snapshot.settings.unwrap();
    assert_eq!(settings.exit.unwrap().city_key.as_deref(), Some("se/got"));
    assert_ne!(settings.entry.unwrap().country_code.as_deref(), Some("se"));
}

#[tokio::test(flavor = "multi_thread")]
async fn bug_fix_daita_failing_halfway_is_found_and_reported_truthfully() {
    let mut state = FakeState::default();
    state.half_fail.insert("set_enable_daita(true)".to_owned());
    let (fake, hub, _) = start_with(state).await;

    assert_eq!(hub.switch_mode(Mode::Ghost, false, true).await.unwrap(), SwitchAnswer::Failed);
    let message = hub.snapshot().message.unwrap();
    assert_eq!(message.tone, "error");
    assert!(message.text.contains("turning on DAITA"), "{}", message.text);
    assert!(message.text.contains("read your settings back: they are as they were before"));

    let state = fake.daemon.state();
    // What the message says is true: DAITA and Lockdown mode are really off again.
    assert!(!state.settings.tunnel_options.wireguard.daita);
    assert!(!state.settings.lockdown_mode);
    // DAITA is set with one call; the old two-call way is never used.
    assert_eq!(state.calls.iter().filter(|c| *c == "set_enable_daita(true)").count(), 1);
    assert!(!state.calls.iter().any(|c| c.starts_with("set_daita_settings")));
}

#[tokio::test(flavor = "multi_thread")]
async fn bug_fix_daita_left_on_is_reported_not_hidden() {
    let mut state = FakeState::default();
    state.half_fail.insert("set_enable_daita(true)".to_owned());
    state.refuse.insert("set_enable_daita(false)".to_owned());
    let (fake, hub, _) = start_with(state).await;

    assert_eq!(hub.switch_mode(Mode::Ghost, false, true).await.unwrap(), SwitchAnswer::Failed);
    let message = hub.snapshot().message.unwrap();
    assert!(
        message.text.contains("these are not as they were before: Lockdown mode, DAITA"),
        "{}",
        message.text
    );
    let state = fake.daemon.state();
    assert!(state.settings.tunnel_options.wireguard.daita);
    // Something couldn't be put back, so the internet stays blocked rather than unprotected.
    assert!(state.settings.lockdown_mode);
}

#[tokio::test(flavor = "multi_thread")]
async fn ghost_refuses_an_entry_city_without_daita_servers() {
    let (_fake, hub) = start().await;
    hub.switch_mode(Mode::Ghost, false, true).await.unwrap();
    wait_for(&hub, "Ghost active", |s| s.modes.display == "active").await;
    // Tokyo has no DAITA servers in the fake list; Mullvad couldn't connect through it.
    let error = hub.select_city("jp", "tyo", Role::Entry).await.unwrap_err();
    assert!(error.contains("no DAITA servers"), "{error}");
    // Zurich has them.
    hub.select_city("ch", "zrh", Role::Entry).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn ghost_needs_a_known_exit_country() {
    let (fake, hub) = start().await;
    fake.daemon.change_settings(|settings| {
        if let RelaySettings::Normal(c) = &mut settings.relay_settings {
            c.location = Constraint::Any;
        }
    });
    wait_for(&hub, "any exit", |s| {
        s.settings.as_ref().and_then(|x| x.exit.as_ref()).is_some_and(|e| e.kind == "any")
    })
    .await;
    let error = hub.switch_mode(Mode::Ghost, false, true).await.unwrap_err();
    assert!(error.contains("known country"), "{error}");
    assert!(settings_calls(&fake).is_empty(), "nothing was changed");
}

#[tokio::test(flavor = "multi_thread")]
async fn modes_are_unavailable_while_the_service_is_gone() {
    let (fake, hub) = start().await;
    hub.switch_mode(Mode::Browsing, false, false).await.unwrap();
    wait_for(&hub, "Browsing active", |s| s.modes.display == "active").await;
    drop(fake);
    wait_for(&hub, "unavailable", |s| {
        s.service.kind != "ready" && s.modes.display == "unavailable"
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_unreadable_event_does_not_drop_the_connection() {
    let (fake, hub) = start().await;
    let before = hub.snapshot().revision;
    fake.daemon.emit_unreadable_event();
    // The settings are read again instead, which publishes a newer snapshot.
    wait_for(&hub, "a refresh", |s| s.revision > before).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(hub.snapshot().service.kind, "ready");
    hub.connect_tunnel().await.unwrap();
    wait_for(&hub, "connected", connected).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn explains_and_lifts_lockdown_mode_blocking_the_internet() {
    let (fake, hub) = start().await;
    fake.daemon.change_settings(|settings| settings.lockdown_mode = true);
    wait_for(&hub, "blocking", |s| s.lockdown_blocking).await;

    hub.turn_off_lockdown().await.unwrap();
    wait_for(&hub, "not blocking", |s| !s.lockdown_blocking).await;
    assert!(!fake.daemon.state().settings.lockdown_mode);
}

#[tokio::test(flavor = "multi_thread")]
async fn restores_the_old_settings() {
    let (fake, hub) = start().await;
    let before = ModeSettings::from_settings(&fake.daemon.state().settings).unwrap();

    hub.switch_mode(Mode::Gaming, false, false).await.unwrap();
    hub.switch_mode(Mode::Ghost, false, true).await.unwrap();
    assert!(hub.snapshot().modes.can_restore);

    hub.restore_original().await.unwrap();
    let after = ModeSettings::from_settings(&fake.daemon.state().settings).unwrap();
    assert_eq!(after, before);
    let snapshot = hub.snapshot();
    assert_eq!(snapshot.message.unwrap().text, "Your old settings are back.");
    assert_eq!(snapshot.modes.chosen, None);
    assert!(!snapshot.modes.can_restore);
}

#[tokio::test(flavor = "multi_thread")]
async fn gaming_lets_chosen_games_skip_the_vpn() {
    let (fake, hub) = start().await;
    let game = r"C:\Games\Example\example.exe".to_owned();
    hub.add_games(vec![game.clone()]).await.unwrap();
    hub.switch_mode(Mode::Gaming, false, false).await.unwrap();
    let snapshot = wait_for(&hub, "Gaming with the game", |s| {
        s.settings.as_ref().is_some_and(|settings| settings.games.len() == 1)
            && s.modes.display == "active"
    })
    .await;
    assert_eq!(snapshot.settings.unwrap().games[0].name, "example");
    assert!(fake.daemon.state().settings.split_tunnel.enable_exclusions);

    // "Send games through the VPN too" turns split tunneling off but stays in Gaming.
    hub.set_games_through_vpn(true).await.unwrap();
    wait_for(&hub, "still Gaming", |s| {
        s.modes.display == "active" && s.modes.games_through_vpn
    })
    .await;
    assert!(!fake.daemon.state().settings.split_tunnel.enable_exclusions);

    hub.remove_game(game).await.unwrap();
    wait_for(&hub, "no games", |s| s.settings.as_ref().unwrap().games.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn notifications_hide_the_place_in_streamer_mode() {
    let (_fake, hub, notifications) = start_with(FakeState::default()).await;
    hub.connect_tunnel().await.unwrap();
    wait_for(&hub, "connected", connected).await;
    hub.disconnect_tunnel().await.unwrap();
    wait_for(&hub, "disconnected", |s| s.tunnel.as_ref().unwrap().state == "disconnected").await;

    hub.set_streamer_mode(true);
    hub.connect_tunnel().await.unwrap();
    wait_for(&hub, "connected", connected).await;

    let seen = notifications.lock().unwrap().clone();
    assert!(seen.contains(&("Connected".to_owned(), "Connected to Gothenburg, Sweden".to_owned())));
    assert_eq!(seen.last().unwrap(), &("Connected".to_owned(), "Connected".to_owned()));
}
