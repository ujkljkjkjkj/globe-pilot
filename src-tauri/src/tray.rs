// SPDX-License-Identifier: GPL-3.0-or-later
//
// The tray icon: connection status, Open and Quit. Uses the masked status line, so streamer mode
// hides the location here too.

use std::sync::Mutex;

use tauri::{
    AppHandle, Manager, Runtime,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::view::{self, Snapshot};

const BASE_ICON: &[u8] = include_bytes!("../icons/32x32.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dot {
    Green,
    Amber,
    Red,
    Grey,
}

/// The app icon with a status dot in the lower right corner.
fn icon_with_dot(dot: Dot) -> Image<'static> {
    let base = Image::from_bytes(BASE_ICON).expect("the tray icon is a valid PNG");
    let (width, height) = (base.width(), base.height());
    let mut rgba = base.rgba().to_vec();
    let color: [u8; 3] = match dot {
        Dot::Green => [68, 220, 96],
        Dot::Amber => [255, 196, 64],
        Dot::Red => [235, 72, 64],
        Dot::Grey => [150, 156, 166],
    };
    let radius = width as f32 * 0.24;
    let (cx, cy) = (width as f32 - radius - 0.5, height as f32 - radius - 0.5);
    for y in 0..height {
        for x in 0..width {
            let distance = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let pixel = ((y * width + x) * 4) as usize;
            if distance <= radius - 1.5 {
                rgba[pixel..pixel + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
            } else if distance <= radius {
                rgba[pixel..pixel + 4].copy_from_slice(&[10, 18, 28, 255]);
            }
        }
    }
    Image::new_owned(rgba, width, height)
}

fn dot_for(snapshot: &Snapshot) -> Dot {
    if snapshot.service.kind != "ready" {
        return Dot::Grey;
    }
    match snapshot.tunnel.as_ref().map(|t| t.state) {
        Some("connected") => Dot::Green,
        Some("connecting") | Some("disconnecting") => Dot::Amber,
        _ => Dot::Red,
    }
}

fn status_text(snapshot: &Snapshot) -> String {
    match snapshot.service.kind {
        "ready" => view::status_line(snapshot.tunnel.as_ref(), snapshot.streamer.enabled),
        "notInstalled" => "Mullvad VPN isn't installed".to_owned(),
        "notRunning" => "The Mullvad service isn't running".to_owned(),
        "untrusted" => "The Mullvad service couldn't be verified".to_owned(),
        "incompatible" => "This Mullvad version isn't supported".to_owned(),
        _ => "Not connected to the Mullvad service".to_owned(),
    }
}

pub struct Tray<R: Runtime> {
    icon: TrayIcon<R>,
    status: MenuItem<R>,
    /// Only used on the main thread (see `apply_snapshot` in lib.rs).
    last: Mutex<Option<(Dot, String)>>,
}

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Tray<R>> {
    let status = MenuItem::with_id(app, "status", "Starting…", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Globe Pilot", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Globe Pilot", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&status, &PredefinedMenuItem::separator(app)?, &open, &quit],
    )?;
    let icon = TrayIconBuilder::with_id("globe-pilot")
        .icon(icon_with_dot(Dot::Grey))
        .tooltip("Globe Pilot")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => crate::show_main_window(app),
            "quit" => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(Tray {
        icon,
        status,
        last: Mutex::new(None),
    })
}

impl<R: Runtime> Tray<R> {
    pub fn update(&self, snapshot: &Snapshot) {
        let dot = dot_for(snapshot);
        let text = status_text(snapshot);
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        if last.as_ref() == Some(&(dot, text.clone())) {
            return;
        }
        let _ = self.icon.set_icon(Some(icon_with_dot(dot)));
        let _ = self.icon.set_tooltip(Some(format!("Globe Pilot: {text}")));
        let _ = self.status.set_text(&text);
        *last = Some((dot, text));
    }
}

/// Exits once no settings change is running, so a mode switch is never cut off halfway.
fn exit_when_idle<R: Runtime>(app: &AppHandle<R>) {
    let Some(hub) = app.try_state::<crate::AppState>().map(|state| state.hub.clone()) else {
        app.exit(0);
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        hub.wait_until_idle().await;
        handle.exit(0);
    });
}

/// Quits Globe Pilot. The VPN stays as it is; with Lockdown mode on, the user is told first.
pub fn quit_app<R: Runtime>(app: &AppHandle<R>) {
    let lockdown = app
        .try_state::<crate::AppState>()
        .map(|state| state.hub.snapshot())
        .and_then(|snapshot| snapshot.settings.map(|s| s.lockdown_mode))
        .unwrap_or(false);
    if !lockdown {
        exit_when_idle(app);
        return;
    }
    let handle = app.clone();
    app.dialog()
        .message(
            "Quitting Globe Pilot leaves the VPN as it is.\n\n\
             Lockdown mode is on: whenever the VPN is off, your internet stays blocked, even \
             with Globe Pilot closed and after a restart. You can turn Lockdown mode off in \
             Globe Pilot or in the Mullvad VPN app.",
        )
        .title("Quit Globe Pilot?")
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".to_owned(),
            "Cancel".to_owned(),
        ))
        .show(move |quit| {
            if quit {
                exit_when_idle(&handle);
            }
        });
}
