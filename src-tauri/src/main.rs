// SPDX-License-Identifier: GPL-3.0-or-later

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    globe_pilot_lib::run();
}
