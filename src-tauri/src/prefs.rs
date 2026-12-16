// SPDX-License-Identifier: GPL-3.0-or-later
//
// What Globe Pilot remembers between launches. Stored in its own file; Mullvad's settings are
// never written here.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::modes::{Mode, ModePrefs, ModeSettings};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub modes: ModePrefs,
    /// The mode the user last switched to. Checked against the real settings all the time.
    pub active_mode: Option<Mode>,
    /// The user's settings from before they first switched mode, for "Restore my old settings".
    /// Kept as raw JSON so a format change in a later Mullvad version can't lose the rest.
    pub original: Option<serde_json::Value>,
    /// The Mullvad version `original` was saved with.
    pub original_saved_with: Option<String>,
    /// Lockdown mode has been explained before turning Ghost on for the first time.
    pub ghost_explained: bool,
    pub streamer_mode: bool,
    pub hide_from_capture: bool,
}

impl Prefs {
    /// Loads the saved preferences. A file that can't be read is kept next to it as
    /// `prefs.json.unreadable` (so "Restore my old settings" data isn't silently lost), and
    /// Globe Pilot starts with defaults.
    pub fn load(path: &Path) -> Prefs {
        let Ok(bytes) = std::fs::read(path) else {
            return Prefs::default();
        };
        match serde_json::from_slice(&bytes) {
            Ok(prefs) => prefs,
            Err(_) => {
                let _ = std::fs::rename(path, path.with_extension("json.unreadable"));
                Prefs::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temporary, path)
    }

    pub fn original_settings(&self) -> Option<Result<ModeSettings, ()>> {
        self.original
            .as_ref()
            .map(|value| serde_json::from_value(value.clone()).map_err(|_| ()))
    }

    pub fn set_original(&mut self, settings: &ModeSettings, mullvad_version: Option<&str>) {
        self.original = serde_json::to_value(settings).ok();
        self.original_saved_with = mullvad_version.map(str::to_owned);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_or_missing_file_gives_defaults() {
        let dir = std::env::temp_dir().join(format!("globe-pilot-prefs-{}", std::process::id()));
        let path = dir.join("prefs.json");
        assert_eq!(Prefs::load(&path), Prefs::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(Prefs::load(&path), Prefs::default());
        // The unreadable file is kept, not overwritten later.
        assert_eq!(std::fs::read(path.with_extension("json.unreadable")).unwrap(), b"not json");

        let prefs = Prefs {
            streamer_mode: true,
            active_mode: Some(Mode::Ghost),
            ..Default::default()
        };
        prefs.save(&path).unwrap();
        assert_eq!(Prefs::load(&path), prefs);
        let _ = std::fs::remove_dir_all(dir);
    }
}
