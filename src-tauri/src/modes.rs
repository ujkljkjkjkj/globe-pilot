// SPDX-License-Identifier: GPL-3.0-or-later
//
// The Gaming / Browsing / Ghost modes as plain functions, so the switching rules can be tested
// without the app or the Mullvad service.
//
// Ported from the Globe Pilot prototype (mode-engine.ts, 2026) to Rust on 2026-12-16 and adapted
// to Mullvad 2026.7 (multihop is now Always / When needed / Never, and DAITA has no "direct only").
// Fixed on 2026-12-16:
// - Ghost: a new exit in the entry's country moves the entry to another country *before* the
//   servers are changed, based on the mode the user chose rather than on whether Ghost is
//   currently shown as active.
// - A failed switch reads the real settings back (and tries once more to put back what is still
//   different) before saying what was restored. DAITA is a single call.

use std::collections::BTreeMap;

use mullvad_types::{
    constraints::Constraint,
    relay_constraints::{
        GeographicLocationConstraint, LocationConstraint, Multihop, ObfuscationSettings,
        RelaySettings, SelectedObfuscation,
    },
    relay_list::RelayList,
    settings::{DnsOptions, DnsState, Settings},
    wireguard::QuantumResistantState,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Gaming,
    Browsing,
    Ghost,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Gaming, Mode::Browsing, Mode::Ghost];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Gaming => "Gaming",
            Mode::Browsing => "Browsing",
            Mode::Ghost => "Ghost",
        }
    }
}

pub type Location = Constraint<LocationConstraint>;

/// The settings the modes change, as they are right now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeSettings {
    pub split_tunneling: bool,
    pub multihop: Multihop,
    pub entry: Location,
    pub exit: Location,
    pub daita: bool,
    pub quantum_resistant: QuantumResistantState,
    pub dns: DnsOptions,
    pub lockdown_mode: bool,
    pub allow_lan: bool,
    pub obfuscation: ObfuscationSettings,
}

impl ModeSettings {
    /// The mode-related part of Mullvad's settings. `None` with a custom server endpoint, where
    /// the modes can't work.
    pub fn from_settings(settings: &Settings) -> Option<Self> {
        let RelaySettings::Normal(constraints) = &settings.relay_settings else {
            return None;
        };
        Some(Self {
            split_tunneling: settings.split_tunnel.enable_exclusions,
            multihop: constraints.wireguard_constraints.multihop,
            entry: constraints.wireguard_constraints.entry_location.clone(),
            exit: constraints.location.clone(),
            daita: settings.tunnel_options.wireguard.daita,
            quantum_resistant: settings.tunnel_options.wireguard.quantum_resistant,
            dns: settings.tunnel_options.dns_options.clone(),
            lockdown_mode: settings.lockdown_mode,
            allow_lan: settings.allow_lan,
            obfuscation: settings.obfuscation_settings.clone(),
        })
    }
}

/// The server each mode uses, picked on the globe.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeServers {
    pub exit: Option<LocationConstraint>,
    pub entry: Option<LocationConstraint>,
}

/// Lockdown mode and local network sharing as they were before entering Ghost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeforeGhost {
    pub lockdown_mode: bool,
    pub allow_lan: bool,
}

/// What the user chose for the modes and what the modes need to remember.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModePrefs {
    /// Gaming: "Send games through the VPN too" turns split tunneling off.
    pub games_through_vpn: bool,
    pub servers: BTreeMap<Mode, ModeServers>,
    pub before_ghost: Option<BeforeGhost>,
}

/// The country of a location, if it is in one known country (not "any" or a custom list).
pub fn country_of(location: &Location) -> Option<&str> {
    match location {
        Constraint::Only(LocationConstraint::Location(geo)) => Some(match geo {
            GeographicLocationConstraint::Country(country)
            | GeographicLocationConstraint::City(country, _)
            | GeographicLocationConstraint::Hostname(country, _, _) => country.as_str(),
        }),
        _ => None,
    }
}

/// Countries with online DAITA servers, as (country code, number of servers).
pub fn daita_countries(relays: &RelayList) -> Vec<(String, usize)> {
    relays
        .countries
        .iter()
        .map(|country| {
            // Only servers Mullvad picks for a whole country (`include_in_country`).
            let count = country
                .cities
                .iter()
                .flat_map(|city| city.relays.iter())
                .filter(|relay| relay.inner.active && relay.daita() && relay.include_in_country)
                .count();
            (country.code.clone(), count)
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// A country for Ghost's entry that isn't the exit's country: the one with the most online DAITA
/// servers, so DAITA can be used.
pub fn pick_ghost_entry(
    candidates: &[(String, usize)],
    exit_country: Option<&str>,
) -> Option<LocationConstraint> {
    candidates
        .iter()
        .filter(|(code, count)| *count > 0 && Some(code.as_str()) != exit_country)
        // Most servers first; on a tie the first country in the list wins.
        .fold(None::<&(String, usize)>, |best, candidate| match best {
            Some(best) if best.1 >= candidate.1 => Some(best),
            _ => Some(candidate),
        })
        .map(|(code, _)| LocationConstraint::Location(GeographicLocationConstraint::country(code)))
}

/// Ghost's entry for a given exit: the remembered one if it's in a different known country than
/// the exit and has DAITA servers, otherwise a fresh pick, otherwise the current entry under the
/// same conditions. `None` when no such entry can be found.
pub fn ghost_entry_for(
    exit: &Location,
    remembered: Option<&LocationConstraint>,
    current: &Location,
    candidates: &[(String, usize)],
) -> Option<Location> {
    let exit_country = country_of(exit);
    // With DAITA and multihop on, Mullvad needs a DAITA server as the entry.
    let has_daita = |country: &str| candidates.iter().any(|(code, count)| code == country && *count > 0);
    let differs = |location: &Location| {
        country_of(location)
            .is_some_and(|country| Some(country) != exit_country && has_daita(country))
    };

    if let Some(remembered) = remembered.map(|entry| Constraint::Only(entry.clone()))
        && differs(&remembered)
    {
        return Some(remembered);
    }
    if let Some(picked) = pick_ghost_entry(candidates, exit_country) {
        return Some(Constraint::Only(picked));
    }
    differs(current).then(|| current.clone())
}

/// What a mode sets, starting from the current settings. Settings a mode doesn't care about are
/// kept as they are.
pub fn target_settings(
    mode: Mode,
    current: &ModeSettings,
    prefs: &ModePrefs,
    candidates: &[(String, usize)],
) -> ModeSettings {
    let block_ads_and_trackers = mode != Mode::Gaming;
    let mut target = current.clone();
    target.quantum_resistant = QuantumResistantState::On;
    target.obfuscation.selected_obfuscation = SelectedObfuscation::Auto;
    target.dns.state = DnsState::Default;
    target.dns.default_options.block_malware = true;
    target.dns.default_options.block_ads = block_ads_and_trackers;
    target.dns.default_options.block_trackers = block_ads_and_trackers;
    let remembered = prefs.servers.get(&mode);
    if let Some(exit) = remembered.and_then(|servers| servers.exit.clone()) {
        target.exit = Constraint::Only(exit);
    }

    if mode == Mode::Ghost {
        target.split_tunneling = false;
        target.multihop = Multihop::Always;
        target.entry = ghost_entry_for(
            &target.exit,
            remembered.and_then(|servers| servers.entry.as_ref()),
            &current.entry,
            candidates,
        )
        .unwrap_or_else(|| current.entry.clone());
        target.daita = true;
        target.lockdown_mode = true;
        target.allow_lan = false;
        return target;
    }

    // Gaming and Browsing leave Lockdown mode and local network sharing as the user had them,
    // which after Ghost means as they were before Ghost.
    target.split_tunneling = mode == Mode::Gaming && !prefs.games_through_vpn;
    target.multihop = Multihop::Never;
    target.daita = false;
    if let Some(before) = prefs.before_ghost {
        target.lockdown_mode = before.lockdown_mode;
        target.allow_lan = before.allow_lan;
    }
    target
}

/// Whether the settings are what a mode sets. When they aren't, the user has changed something
/// by hand and the app shows "Custom".
pub fn settings_match_mode(mode: Mode, settings: &ModeSettings, games_through_vpn: bool) -> bool {
    let dns = &settings.dns;
    let block_ads_and_trackers = mode != Mode::Gaming;
    let common = settings.quantum_resistant == QuantumResistantState::On
        && settings.obfuscation.selected_obfuscation == SelectedObfuscation::Auto
        && dns.state == DnsState::Default
        && dns.default_options.block_malware
        && dns.default_options.block_ads == block_ads_and_trackers
        && dns.default_options.block_trackers == block_ads_and_trackers;
    if !common {
        return false;
    }

    match mode {
        Mode::Gaming => {
            settings.split_tunneling == !games_through_vpn
                && settings.multihop == Multihop::Never
                && !settings.daita
        }
        Mode::Browsing => {
            !settings.split_tunneling && settings.multihop == Multihop::Never && !settings.daita
        }
        Mode::Ghost => {
            let entry_country = country_of(&settings.entry);
            !settings.split_tunneling
                && settings.multihop == Multihop::Always
                && settings.daita
                && settings.lockdown_mode
                && !settings.allow_lan
                && entry_country.is_some()
                && entry_country != country_of(&settings.exit)
        }
    }
}

/// One change to the real settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    LockdownMode(bool),
    AllowLan(bool),
    SplitTunneling(bool),
    /// DAITA on or off, in one call to the service.
    Daita(bool),
    QuantumResistant(QuantumResistantState),
    Dns(DnsOptions),
    Obfuscation(ObfuscationSettings),
    /// Multihop, entry and exit together, in one call to the service.
    Relays {
        multihop: Multihop,
        entry: Location,
        exit: Location,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Plain-words description, shown if this step fails.
    pub label: String,
    pub apply: Change,
    /// Puts back the value from before the switch.
    pub undo: Change,
}

/// The functions that change and read the real settings.
#[allow(async_fn_in_trait)]
pub trait SettingsApi {
    async fn apply(&mut self, change: &Change) -> Result<(), String>;
    async fn read(&mut self) -> Result<ModeSettings, String>;
}

fn step(label: impl Into<String>, apply: Change, undo: Change) -> Step {
    Step {
        label: label.into(),
        apply,
        undo,
    }
}

/// The steps to go from `current` to `target`, in a safe order:
/// - Lockdown mode is turned on first (so nothing leaks while the rest changes) and turned off
///   last (so the internet stays blocked until everything else is back).
/// - With multihop turning on, the servers are set before DAITA; otherwise DAITA goes first.
///
/// Unchanged settings get no step.
pub fn plan_switch(current: &ModeSettings, target: &ModeSettings) -> Vec<Step> {
    let lockdown = (current.lockdown_mode != target.lockdown_mode).then(|| {
        step(
            if target.lockdown_mode {
                "turning on Lockdown mode"
            } else {
                "turning off Lockdown mode"
            },
            Change::LockdownMode(target.lockdown_mode),
            Change::LockdownMode(current.lockdown_mode),
        )
    });

    let multihop_on = target.multihop == Multihop::Always;
    // The entry is part of the settings even with multihop off, so "Restore my old settings"
    // puts it back too.
    let relays_changed = current.multihop != target.multihop
        || current.exit != target.exit
        || current.entry != target.entry;
    let relays = relays_changed.then(|| {
        step(
            if multihop_on {
                "setting up the two servers (multihop)"
            } else {
                "choosing the server"
            },
            Change::Relays {
                multihop: target.multihop,
                entry: target.entry.clone(),
                exit: target.exit.clone(),
            },
            Change::Relays {
                multihop: current.multihop,
                entry: current.entry.clone(),
                exit: current.exit.clone(),
            },
        )
    });

    let daita = (current.daita != target.daita).then(|| {
        step(
            if target.daita {
                "turning on DAITA"
            } else {
                "turning off DAITA"
            },
            Change::Daita(target.daita),
            Change::Daita(current.daita),
        )
    });

    let others = [
        (current.quantum_resistant != target.quantum_resistant).then(|| {
            step(
                "changing quantum resistance",
                Change::QuantumResistant(target.quantum_resistant),
                Change::QuantumResistant(current.quantum_resistant),
            )
        }),
        (current.dns != target.dns).then(|| {
            step(
                "changing DNS blocking",
                Change::Dns(target.dns.clone()),
                Change::Dns(current.dns.clone()),
            )
        }),
        (current.obfuscation != target.obfuscation).then(|| {
            step(
                "setting obfuscation to automatic",
                Change::Obfuscation(target.obfuscation.clone()),
                Change::Obfuscation(current.obfuscation.clone()),
            )
        }),
        (current.split_tunneling != target.split_tunneling).then(|| {
            step(
                if target.split_tunneling {
                    "turning on split tunneling"
                } else {
                    "turning off split tunneling"
                },
                Change::SplitTunneling(target.split_tunneling),
                Change::SplitTunneling(current.split_tunneling),
            )
        }),
        (current.allow_lan != target.allow_lan).then(|| {
            step(
                if target.allow_lan {
                    "turning on local network sharing"
                } else {
                    "turning off local network sharing"
                },
                Change::AllowLan(target.allow_lan),
                Change::AllowLan(current.allow_lan),
            )
        }),
    ];

    let server_and_daita = if multihop_on {
        [relays, daita]
    } else {
        [daita, relays]
    };
    let turning_on = target.lockdown_mode;
    let mut steps = Vec::new();
    if turning_on {
        steps.extend(lockdown.clone());
    }
    steps.extend(server_and_daita.into_iter().flatten());
    steps.extend(others.into_iter().flatten());
    if !turning_on {
        steps.extend(lockdown);
    }
    steps
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepFailure {
    pub failed_step: String,
    pub error: String,
    /// Steps whose undo also failed, or that were left alone to stay safe.
    pub undo_failures: Vec<String>,
}

fn turns_lockdown_off(change: &Change) -> bool {
    matches!(change, Change::LockdownMode(false))
}

/// Runs the steps in order. If one fails, it and the steps already done are undone in reverse
/// order (the failed step may have taken effect halfway). Lockdown mode is never turned off while
/// something else could not be put back, so a failure leaves the internet blocked rather than
/// unprotected.
pub async fn run_steps(steps: &[Step], api: &mut impl SettingsApi) -> Result<(), StepFailure> {
    for (index, current) in steps.iter().enumerate() {
        if let Err(error) = api.apply(&current.apply).await {
            let mut undo_failures = Vec::new();
            for done in steps[..=index].iter().rev() {
                if turns_lockdown_off(&done.undo) && !undo_failures.is_empty() {
                    undo_failures.push(done.label.clone());
                    continue;
                }
                if api.apply(&done.undo).await.is_err() {
                    undo_failures.push(done.label.clone());
                }
            }
            return Err(StepFailure {
                failed_step: current.label.clone(),
                error,
                undo_failures,
            });
        }
    }
    Ok(())
}

/// What the settings really are after a failed switch.
#[derive(Clone, Debug, PartialEq)]
pub enum Restored {
    /// Read back and identical to before.
    All,
    /// Read back; these settings are still different from before.
    Partly(Vec<&'static str>),
    /// The settings couldn't be read back.
    Unknown,
}

/// Names of the settings that differ, in plain words.
pub fn differences(a: &ModeSettings, b: &ModeSettings) -> Vec<&'static str> {
    let mut names = Vec::new();
    if a.lockdown_mode != b.lockdown_mode {
        names.push("Lockdown mode");
    }
    if a.multihop != b.multihop || a.exit != b.exit || a.entry != b.entry {
        names.push("the servers");
    }
    if a.daita != b.daita {
        names.push("DAITA");
    }
    if a.quantum_resistant != b.quantum_resistant {
        names.push("quantum resistance");
    }
    if a.dns != b.dns {
        names.push("DNS blocking");
    }
    if a.obfuscation != b.obfuscation {
        names.push("obfuscation");
    }
    if a.split_tunneling != b.split_tunneling {
        names.push("split tunneling");
    }
    if a.allow_lan != b.allow_lan {
        names.push("local network sharing");
    }
    names
}

/// After a failed switch: reads the real settings back, tries once more to put back whatever is
/// still different (in the same safe order), and reads them again. Only what was read back is
/// reported as restored.
pub async fn check_restored(before: &ModeSettings, api: &mut impl SettingsApi) -> Restored {
    let Ok(actual) = api.read().await else {
        return Restored::Unknown;
    };
    if differences(&actual, before).is_empty() {
        return Restored::All;
    }

    // One more try for each setting that is still different. Lockdown mode is left on if
    // anything else couldn't be put back.
    let mut any_failed = false;
    for repair in plan_switch(&actual, before) {
        if turns_lockdown_off(&repair.apply) && any_failed {
            continue;
        }
        if api.apply(&repair.apply).await.is_err() {
            any_failed = true;
        }
    }

    match api.read().await {
        Ok(again) => {
            let still = differences(&again, before);
            if still.is_empty() {
                Restored::All
            } else {
                Restored::Partly(still)
            }
        }
        Err(_) => Restored::Unknown,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwitchFailure {
    pub step: StepFailure,
    pub restored: Restored,
}

/// Changes the settings from `current` to `target`. On failure, reports what is really back.
pub async fn switch_settings(
    current: &ModeSettings,
    target: &ModeSettings,
    api: &mut impl SettingsApi,
) -> Result<(), SwitchFailure> {
    match run_steps(&plan_switch(current, target), api).await {
        Ok(()) => Ok(()),
        Err(step) => Err(SwitchFailure {
            step,
            restored: check_restored(current, api).await,
        }),
    }
}

/// The message shown after a failed switch.
pub fn failure_message(target: &str, failure: &SwitchFailure) -> String {
    let what = format!(
        "Couldn't switch to {target}: something went wrong while {} ({}).",
        failure.step.failed_step, failure.step.error
    );
    let after = match &failure.restored {
        Restored::All => {
            "Globe Pilot read your settings back: they are as they were before.".to_owned()
        }
        Restored::Partly(names) => format!(
            "Globe Pilot read your settings back, and these are not as they were before: {}. \
             Check them in the Mullvad VPN app.",
            names.join(", ")
        ),
        Restored::Unknown => "Globe Pilot couldn't read your settings back, so it can't tell \
                              what was put back. Check them in the Mullvad VPN app."
            .to_owned(),
    };
    format!("{what} {after}")
}

/// Ghost: the relays to use when the user picks `new_exit`. If the entry is in the same country
/// (or in no known country), a new entry in another country is chosen first, so the two servers
/// are never set to one country, not even for a moment.
pub fn ghost_relays_for_exit(
    new_exit: &Location,
    current_entry: &Location,
    candidates: &[(String, usize)],
) -> Option<(Location, Location)> {
    let exit_country = country_of(new_exit);
    let has_daita = |country: &str| candidates.iter().any(|(code, count)| code == country && *count > 0);
    // Keep the current entry when it is already in another known country with DAITA servers.
    if country_of(current_entry)
        .is_some_and(|country| Some(country) != exit_country && has_daita(country))
    {
        return Some((current_entry.clone(), new_exit.clone()));
    }
    let entry = pick_ghost_entry(candidates, exit_country)?;
    Some((Constraint::Only(entry), new_exit.clone()))
}

#[cfg(test)]
mod tests;
