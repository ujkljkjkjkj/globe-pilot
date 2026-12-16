// SPDX-License-Identifier: GPL-3.0-or-later
//
// Globe Pilot: an unofficial globe window for the Mullvad VPN service installed on this PC.

#[cfg(any(test, feature = "fake-service"))]
pub mod fake;
pub mod hub;
pub mod modes;
pub mod pipe;
pub mod prefs;
mod tray;
pub mod view;
pub mod winservice;

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use tauri::{AppHandle, Emitter, Manager, Runtime, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
};
use tauri_plugin_notification::NotificationExt;

use crate::{
    hub::{Hub, HubEvent, Role, ServiceEndpoint, SwitchAnswer},
    modes::Mode,
    view::{CityView, Snapshot},
};

pub struct AppState {
    pub hub: Arc<Hub>,
    started: Instant,
    capture_hidden: Mutex<Option<bool>>,
    /// The newest snapshot applied to the tray and window (snapshots can arrive out of order).
    applied_revision: Mutex<u64>,
    /// Keeps the in-app fake service running (test builds only).
    #[cfg(feature = "fake-service")]
    _fake: Option<fake::FakeService>,
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        // WebView2 doesn't tell the page when its window is hidden or shown, so the app does.
        let _ = window.emit("window-visibility", true);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn main_window_visible<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window("main")
        .map(|window| {
            window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
        })
        .unwrap_or(false)
}

/// What a snapshot changes outside the window's page: the tray and screen-capture protection.
///
/// Tray and window calls wait for the main thread, so they are made *on* the main thread, and
/// this doesn't wait for them: no thread ever holds a lock while waiting for the main thread.
/// Snapshots can be posted out of order; older ones are skipped.
fn apply_snapshot<R: Runtime>(app: &AppHandle<R>, snapshot: Snapshot) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(state) = handle.try_state::<AppState>() else {
            return;
        };
        {
            let mut applied = state.applied_revision.lock().unwrap_or_else(|p| p.into_inner());
            if snapshot.revision < *applied {
                return;
            }
            *applied = snapshot.revision;
        }
        if let Some(tray) = handle.try_state::<tray::Tray<R>>() {
            tray.update(&snapshot);
        }
        let hide = snapshot.streamer.hide_from_capture;
        let mut capture = state.capture_hidden.lock().unwrap_or_else(|p| p.into_inner());
        if *capture != Some(hide) {
            if let Some(window) = handle.get_webview_window("main") {
                let _ = window.set_content_protected(hide);
            }
            *capture = Some(hide);
        }
    });
}

fn on_hub_event<R: Runtime>(app: &AppHandle<R>, event: HubEvent) {
    match event {
        HubEvent::Snapshot(snapshot) => {
            // The page also skips snapshots older than one it already has.
            let _ = app.emit("snapshot", &snapshot);
            apply_snapshot(app, snapshot);
        }
        HubEvent::Cities(cities) => {
            let _ = app.emit("cities", &cities);
        }
        HubEvent::Notify { title, body } => {
            // Only while the window is hidden: otherwise the window already shows it.
            if !main_window_visible(app) {
                let _ = app
                    .notification()
                    .builder()
                    .title(format!("Globe Pilot: {title}"))
                    .body(body)
                    .show();
            }
        }
    }
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> Snapshot {
    state.hub.snapshot()
}

#[tauri::command]
fn get_cities(state: State<'_, AppState>) -> Vec<CityView> {
    state.hub.cities()
}

#[tauri::command]
async fn connect(state: State<'_, AppState>) -> Result<(), String> {
    state.hub.connect_tunnel().await
}

#[tauri::command]
async fn disconnect(state: State<'_, AppState>) -> Result<(), String> {
    state.hub.disconnect_tunnel().await
}

#[tauri::command]
async fn reconnect(state: State<'_, AppState>) -> Result<(), String> {
    state.hub.reconnect().await
}

#[tauri::command]
async fn select_city(
    state: State<'_, AppState>,
    country: String,
    city: String,
    role: Role,
) -> Result<(), String> {
    state.hub.select_city(&country, &city, role).await
}

#[tauri::command]
async fn switch_mode(
    state: State<'_, AppState>,
    mode: Mode,
    confirm_custom_dns: bool,
    confirm_ghost: bool,
) -> Result<SwitchAnswer, String> {
    state
        .hub
        .switch_mode(mode, confirm_custom_dns, confirm_ghost)
        .await
}

#[tauri::command]
async fn restore_settings(state: State<'_, AppState>) -> Result<(), String> {
    state.hub.restore_original().await
}

#[tauri::command]
async fn set_games_through_vpn(state: State<'_, AppState>, value: bool) -> Result<(), String> {
    state.hub.set_games_through_vpn(value).await
}

#[tauri::command]
async fn add_game(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let picked = app
        .dialog()
        .file()
        .set_title("Add a game")
        .add_filter("Games (.exe)", &["exe"])
        .blocking_pick_files();
    let paths: Vec<String> = picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|path| path.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    if paths.is_empty() {
        return Ok(());
    }
    state.hub.add_games(paths).await
}

#[tauri::command]
async fn remove_game(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.hub.remove_game(path).await
}

#[tauri::command]
async fn turn_off_lockdown(state: State<'_, AppState>) -> Result<(), String> {
    state.hub.turn_off_lockdown().await
}

#[tauri::command]
fn set_streamer_mode(state: State<'_, AppState>, enabled: bool) {
    state.hub.set_streamer_mode(enabled);
}

#[tauri::command]
fn set_hide_from_capture(state: State<'_, AppState>, hide: bool) {
    state.hub.set_hide_from_capture(hide);
}

#[tauri::command]
fn dismiss_message(state: State<'_, AppState>) {
    state.hub.dismiss_message();
}

/// Called by the window when the globe is first drawn. With GLOBE_PILOT_STARTUP_LOG set to a file
/// path, the time since launch is added to that file (used to measure startup time).
#[tauri::command]
fn first_frame(state: State<'_, AppState>) {
    if let Some(path) = std::env::var_os("GLOBE_PILOT_STARTUP_LOG") {
        use std::io::Write;
        let elapsed = state.started.elapsed().as_millis();
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{elapsed}");
        }
    }
}

/// The real Mullvad service, or (only in builds with the fake-service feature, when
/// GLOBE_PILOT_FAKE=1) a fake one inside the app.
#[cfg(feature = "fake-service")]
fn endpoint() -> (ServiceEndpoint, Option<fake::FakeService>) {
    if std::env::var("GLOBE_PILOT_FAKE").as_deref() == Ok("1") {
        let fake = tauri::async_runtime::block_on(async { fake::serve(Default::default()) })
            .expect("the fake service starts");
        (fake.endpoint(), Some(fake))
    } else {
        (ServiceEndpoint::mullvad(), None)
    }
}

pub fn run() {
    let started = Instant::now();
    // Ctrl+Shift+F8 (see hub::HOTKEY_LABEL).
    let streamer_shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::F8);

    tauri::Builder::default()
        // A second launch shows the running Globe Pilot instead of starting another one.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main_window(app)
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if *shortcut == streamer_shortcut && event.state() == ShortcutState::Pressed
                        && let Some(state) = app.try_state::<AppState>()
                    {
                        state.hub.toggle_streamer_mode();
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir()?;

            #[cfg(feature = "fake-service")]
            let (endpoint, fake) = endpoint();
            #[cfg(not(feature = "fake-service"))]
            let endpoint = ServiceEndpoint::mullvad();

            // The fake service keeps its own preferences: its saved "old settings" must never be
            // put back on the real Mullvad service.
            #[cfg(feature = "fake-service")]
            let prefs_path = config_dir.join(if fake.is_some() { "prefs-fake.json" } else { "prefs.json" });
            #[cfg(not(feature = "fake-service"))]
            let prefs_path = config_dir.join("prefs.json");

            let events = handle.clone();
            let hub = Hub::new(endpoint, Some(prefs_path), move |event| {
                on_hub_event(&events, event)
            });

            let tray = tray::create(&handle)?;
            app.manage(tray);
            app.manage(AppState {
                hub: Arc::clone(&hub),
                started,
                capture_hidden: Mutex::new(None),
                applied_revision: Mutex::new(0),
                #[cfg(feature = "fake-service")]
                _fake: fake,
            });

            let hotkey_works = app.global_shortcut().register(streamer_shortcut).is_ok();
            hub.set_hotkey_works(hotkey_works);
            // The window starts hidden, so "hide from screen capture" is in place before it is
            // ever shown. On the main thread (here) this runs right away.
            apply_snapshot(&handle, hub.snapshot());
            show_main_window(&handle);

            tauri::async_runtime::spawn(hub.run());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps Globe Pilot in the tray; Quit is in the tray menu.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                // So the page stops drawing and animating while it's in the tray.
                let _ = window.emit("window-visibility", false);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_cities,
            connect,
            disconnect,
            reconnect,
            select_city,
            switch_mode,
            restore_settings,
            set_games_through_vpn,
            add_game,
            remove_game,
            turn_off_lockdown,
            set_streamer_mode,
            set_hide_from_capture,
            dismiss_message,
            first_frame,
        ])
        .run(tauri::generate_context!())
        .expect("Globe Pilot failed to start");
}
