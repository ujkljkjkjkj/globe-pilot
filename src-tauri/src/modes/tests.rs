// SPDX-License-Identifier: GPL-3.0-or-later
//
// Tests for the mode rules. The first groups are ported from the Globe Pilot prototype's
// modes.spec.ts (2026); the "Bug fix" groups are new (2026-12-16).

use std::collections::HashSet;

use super::*;
use mullvad_types::settings::DefaultDnsOptions;

fn city(country: &str, city: &str) -> Location {
    Constraint::Only(LocationConstraint::Location(
        GeographicLocationConstraint::city(country, city),
    ))
}

fn country(code: &str) -> LocationConstraint {
    LocationConstraint::Location(GeographicLocationConstraint::country(code))
}

/// The user's settings before they ever used a mode.
fn original() -> ModeSettings {
    ModeSettings {
        split_tunneling: false,
        multihop: Multihop::Auto,
        entry: Constraint::Any,
        exit: city("us", "nyc"),
        daita: false,
        quantum_resistant: QuantumResistantState::Off,
        dns: DnsOptions {
            state: DnsState::Default,
            default_options: DefaultDnsOptions {
                block_gambling: true,
                ..DefaultDnsOptions::new()
            },
            custom_options: Default::default(),
        },
        lockdown_mode: false,
        allow_lan: true,
        obfuscation: ObfuscationSettings {
            selected_obfuscation: SelectedObfuscation::Udp2Tcp,
            ..Default::default()
        },
    }
}

/// Countries with DAITA servers: the US has the most, Germany has none online.
fn candidates() -> Vec<(String, usize)> {
    vec![("us".into(), 5), ("se".into(), 3), ("de".into(), 0)]
}

/// A pretend settings store that records every change and can be told to fail.
#[derive(Default)]
struct Fake {
    state: Option<ModeSettings>,
    calls: Vec<String>,
    /// Changes that are refused without changing anything.
    refuse: HashSet<String>,
    /// Changes that take effect but still report an error ("fails halfway").
    half_fail: HashSet<String>,
    fail_reads: bool,
}

impl Fake {
    fn new(state: ModeSettings) -> Self {
        Self {
            state: Some(state),
            ..Default::default()
        }
    }

    fn state(&self) -> &ModeSettings {
        self.state.as_ref().unwrap()
    }
}

fn name_of(change: &Change) -> String {
    match change {
        Change::LockdownMode(value) => format!("lockdown:{value}"),
        Change::AllowLan(value) => format!("lan:{value}"),
        Change::SplitTunneling(value) => format!("split:{value}"),
        Change::Daita(value) => format!("daita:{value}"),
        Change::QuantumResistant(value) => format!("quantum:{value}"),
        Change::Dns(_) => "dns".into(),
        Change::Obfuscation(_) => "obfuscation".into(),
        Change::Relays { multihop, .. } => format!("relays:{multihop}"),
    }
}

pub(crate) fn apply_change(state: &mut ModeSettings, change: &Change) {
    match change.clone() {
        Change::LockdownMode(value) => state.lockdown_mode = value,
        Change::AllowLan(value) => state.allow_lan = value,
        Change::SplitTunneling(value) => state.split_tunneling = value,
        Change::Daita(value) => state.daita = value,
        Change::QuantumResistant(value) => state.quantum_resistant = value,
        Change::Dns(value) => state.dns = value,
        Change::Obfuscation(value) => state.obfuscation = value,
        Change::Relays {
            multihop,
            entry,
            exit,
        } => {
            state.multihop = multihop;
            state.entry = entry;
            state.exit = exit;
        }
    }
}

impl SettingsApi for Fake {
    async fn apply(&mut self, change: &Change) -> Result<(), String> {
        let name = name_of(change);
        self.calls.push(name.clone());
        if self.refuse.contains(&name) {
            return Err(format!("{name} was refused"));
        }
        apply_change(self.state.as_mut().unwrap(), change);
        if self.half_fail.contains(&name) {
            return Err(format!("{name} failed halfway"));
        }
        Ok(())
    }

    async fn read(&mut self) -> Result<ModeSettings, String> {
        if self.fail_reads {
            Err("the service didn't answer".into())
        } else {
            Ok(self.state().clone())
        }
    }
}

/// Switches the fake settings to a mode the same way the app does, remembering what Ghost needs.
async fn switch_to(fake: &mut Fake, mode: Mode, prefs: &mut ModePrefs) -> Result<(), SwitchFailure> {
    if mode == Mode::Ghost && prefs.before_ghost.is_none() {
        prefs.before_ghost = Some(BeforeGhost {
            lockdown_mode: fake.state().lockdown_mode,
            allow_lan: fake.state().allow_lan,
        });
    }
    let current = fake.state().clone();
    let target = target_settings(mode, &current, prefs, &candidates());
    let result = switch_settings(&current, &target, fake).await;
    if result.is_ok() && mode != Mode::Ghost {
        prefs.before_ghost = None;
    }
    result
}

mod mode_settings {
    use super::*;

    #[test]
    fn sets_what_each_mode_promises() {
        let current = original();
        let prefs = ModePrefs::default();
        let gaming = target_settings(Mode::Gaming, &current, &prefs, &candidates());
        let browsing = target_settings(Mode::Browsing, &current, &prefs, &candidates());
        let ghost = target_settings(Mode::Ghost, &current, &prefs, &candidates());

        assert!(gaming.split_tunneling);
        assert_eq!(gaming.multihop, Multihop::Never);
        assert!(!gaming.daita);
        assert_eq!(gaming.quantum_resistant, QuantumResistantState::On);
        assert!(!gaming.lockdown_mode);
        assert!(gaming.allow_lan);
        let dns = &gaming.dns.default_options;
        assert!(dns.block_malware && !dns.block_ads && !dns.block_trackers);
        // Categories the modes don't mention are left alone.
        assert!(dns.block_gambling);

        assert!(!browsing.split_tunneling);
        assert_eq!(browsing.multihop, Multihop::Never);
        assert!(!browsing.daita);
        let dns = &browsing.dns.default_options;
        assert!(dns.block_ads && dns.block_trackers && dns.block_malware);

        assert!(!ghost.split_tunneling);
        assert_eq!(ghost.multihop, Multihop::Always);
        assert!(ghost.daita);
        assert!(ghost.lockdown_mode);
        assert!(!ghost.allow_lan);
        // The exit is in the US, so the entry is the other country with the most DAITA servers.
        assert_eq!(ghost.entry, Constraint::Only(country("se")));

        for target in [&gaming, &browsing, &ghost] {
            assert_eq!(
                target.obfuscation.selected_obfuscation,
                SelectedObfuscation::Auto
            );
            assert_eq!(target.dns.state, DnsState::Default);
        }
    }

    #[test]
    fn lets_games_go_through_the_vpn_in_gaming() {
        let prefs = ModePrefs {
            games_through_vpn: true,
            ..Default::default()
        };
        let target = target_settings(Mode::Gaming, &original(), &prefs, &candidates());
        assert!(!target.split_tunneling);
        assert!(settings_match_mode(Mode::Gaming, &target, true));
        assert!(!settings_match_mode(Mode::Gaming, &target, false));
    }

    #[test]
    fn uses_the_server_remembered_for_each_mode() {
        let mut prefs = ModePrefs::default();
        prefs.servers.insert(
            Mode::Gaming,
            ModeServers {
                exit: Some(LocationConstraint::Location(
                    GeographicLocationConstraint::city("de", "fra"),
                )),
                entry: None,
            },
        );
        assert_eq!(
            target_settings(Mode::Gaming, &original(), &prefs, &candidates()).exit,
            city("de", "fra")
        );
        assert_eq!(
            target_settings(Mode::Browsing, &original(), &prefs, &candidates()).exit,
            city("us", "nyc")
        );
    }

    #[test]
    fn shows_custom_when_a_setting_is_changed_by_hand() {
        let browsing = target_settings(
            Mode::Browsing,
            &original(),
            &ModePrefs::default(),
            &candidates(),
        );
        assert!(settings_match_mode(Mode::Browsing, &browsing, false));

        let changed_by_hand = ModeSettings {
            split_tunneling: true,
            ..browsing.clone()
        };
        assert!(!settings_match_mode(Mode::Browsing, &changed_by_hand, false));

        let mut custom_dns = browsing;
        custom_dns.dns.state = DnsState::Custom;
        assert!(!settings_match_mode(Mode::Browsing, &custom_dns, false));
    }

    #[test]
    fn requires_ghost_to_use_two_different_countries() {
        let ghost = target_settings(Mode::Ghost, &original(), &ModePrefs::default(), &candidates());
        assert!(settings_match_mode(Mode::Ghost, &ghost, false));

        let same_country = ModeSettings {
            entry: Constraint::Only(country("us")),
            ..ghost
        };
        assert!(!settings_match_mode(Mode::Ghost, &same_country, false));
    }
}

mod switching_order {
    use super::*;

    #[test]
    fn turns_on_lockdown_mode_first_when_entering_ghost() {
        let current = original();
        let target = target_settings(Mode::Ghost, &current, &ModePrefs::default(), &candidates());
        let steps = plan_switch(&current, &target);
        assert_eq!(steps[0].label, "turning on Lockdown mode");
        let labels: Vec<_> = steps.iter().map(|step| step.label.as_str()).collect();
        let servers = labels
            .iter()
            .position(|label| *label == "setting up the two servers (multihop)")
            .unwrap();
        let daita = labels.iter().position(|label| *label == "turning on DAITA").unwrap();
        assert!(servers < daita, "servers are set up before DAITA: {labels:?}");
    }

    #[tokio::test]
    async fn turns_lockdown_mode_back_off_last_when_leaving_ghost() {
        let mut fake = Fake::new(original());
        let mut prefs = ModePrefs::default();
        switch_to(&mut fake, Mode::Ghost, &mut prefs).await.unwrap();

        fake.calls.clear();
        switch_to(&mut fake, Mode::Browsing, &mut prefs).await.unwrap();
        assert_eq!(fake.calls.last().unwrap(), "lockdown:false");
        let daita = fake.calls.iter().position(|c| c == "daita:false").unwrap();
        let relays = fake.calls.iter().position(|c| c == "relays:Never").unwrap();
        assert!(daita < relays, "DAITA goes off before multihop: {:?}", fake.calls);
        // Lockdown mode and local network sharing are back as the user had them.
        assert!(!fake.state().lockdown_mode);
        assert!(fake.state().allow_lan);
    }

    #[tokio::test]
    async fn keeps_lockdown_mode_on_after_ghost_if_the_user_had_it_on() {
        let mut fake = Fake::new(ModeSettings {
            lockdown_mode: true,
            ..original()
        });
        let mut prefs = ModePrefs::default();
        switch_to(&mut fake, Mode::Ghost, &mut prefs).await.unwrap();
        switch_to(&mut fake, Mode::Gaming, &mut prefs).await.unwrap();
        assert!(fake.state().lockdown_mode);
        assert!(!fake.calls.contains(&"lockdown:false".to_owned()));
    }

    #[tokio::test]
    async fn reaches_the_right_settings_switching_between_all_modes_in_every_order() {
        let mut orders = Vec::new();
        for a in Mode::ALL {
            for b in Mode::ALL {
                for c in Mode::ALL {
                    if a != b && b != c && a != c {
                        orders.push([a, b, c, a]);
                    }
                }
            }
        }
        assert_eq!(orders.len(), 6);

        for order in orders {
            let mut fake = Fake::new(original());
            let mut prefs = ModePrefs::default();
            for mode in order {
                switch_to(&mut fake, mode, &mut prefs).await.unwrap();
                assert!(
                    settings_match_mode(mode, fake.state(), prefs.games_through_vpn),
                    "{order:?} at {mode:?}"
                );
                for other in Mode::ALL.into_iter().filter(|other| *other != mode) {
                    assert!(!settings_match_mode(other, fake.state(), false));
                }
                assert_eq!(fake.state().lockdown_mode, mode == Mode::Ghost);
            }
        }
    }
}

mod switching_failures {
    use super::*;

    #[tokio::test]
    async fn puts_the_previous_settings_back_when_a_step_fails() {
        let before = original();
        let mut fake = Fake::new(before.clone());
        fake.refuse.insert("daita:true".into());

        let failure = switch_to(&mut fake, Mode::Ghost, &mut ModePrefs::default())
            .await
            .unwrap_err();

        assert_eq!(failure.step.failed_step, "turning on DAITA");
        assert!(failure.step.undo_failures.is_empty());
        assert_eq!(failure.restored, Restored::All);
        assert_eq!(fake.state(), &before);
        // Lockdown mode came on first and goes off last when undoing.
        assert_eq!(fake.calls.first().unwrap(), "lockdown:true");
        assert_eq!(fake.calls.last().unwrap(), "lockdown:false");
    }

    #[tokio::test]
    async fn stays_in_ghost_when_leaving_it_fails() {
        let mut fake = Fake::new(original());
        let mut prefs = ModePrefs::default();
        switch_to(&mut fake, Mode::Ghost, &mut prefs).await.unwrap();
        let ghost_state = fake.state().clone();

        fake.refuse.insert("split:true".into());
        let failure = switch_to(&mut fake, Mode::Gaming, &mut prefs)
            .await
            .unwrap_err();

        assert_eq!(failure.restored, Restored::All);
        assert_eq!(fake.state(), &ghost_state);
        assert!(settings_match_mode(Mode::Ghost, fake.state(), false));
        assert!(!fake.calls.contains(&"lockdown:false".to_owned()));
    }

    #[tokio::test]
    async fn reports_steps_that_could_not_be_undone() {
        let mut fake = Fake::new(original());
        let current = fake.state().clone();
        let target = target_settings(Mode::Browsing, &current, &ModePrefs::default(), &candidates());
        let steps = plan_switch(&current, &target);
        // The second step fails, and so does the undo of the first one.
        fake.refuse.insert(name_of(&steps[1].apply));
        fake.refuse.insert(name_of(&steps[0].undo));

        let failure = run_steps(&steps, &mut fake).await.unwrap_err();
        assert!(failure.error.ends_with("was refused"));
        assert_eq!(failure.undo_failures, vec![steps[0].label.clone()]);
    }

    #[tokio::test]
    async fn never_turns_lockdown_mode_off_while_something_else_is_not_back() {
        let before = original();
        let mut fake = Fake::new(before.clone());
        // Entering Ghost: DAITA is refused, and putting the servers back is refused too.
        fake.refuse.insert("daita:true".into());
        fake.refuse.insert("relays:Auto".into());

        let failure = switch_to(&mut fake, Mode::Ghost, &mut ModePrefs::default())
            .await
            .unwrap_err();

        // The internet stays blocked rather than unprotected, and the message says so.
        assert!(fake.state().lockdown_mode);
        assert!(!fake.calls.contains(&"lockdown:false".to_owned()));
        assert_eq!(
            failure.restored,
            Restored::Partly(vec!["Lockdown mode", "the servers"])
        );
        let message = failure_message("Ghost", &failure);
        assert!(message.contains("these are not as they were before: Lockdown mode, the servers"));
    }
}

mod bug_fix_ghost_entry {
    //! Old bug: in Ghost, picking an exit in the entry's country left both servers in one
    //! country, because the repair only ran while Ghost counted as active (and Ghost stops
    //! counting as active exactly when both servers are in one country).
    use super::*;

    #[test]
    fn picking_an_exit_in_the_entrys_country_moves_the_entry_first() {
        let entry = Constraint::Only(country("se"));
        let new_exit = city("se", "got");
        let (entry, exit) = ghost_relays_for_exit(&new_exit, &entry, &candidates()).unwrap();
        assert_eq!(exit, new_exit);
        assert_eq!(country_of(&entry), Some("us"));
    }

    #[test]
    fn picking_an_exit_elsewhere_keeps_the_entry() {
        let entry = Constraint::Only(country("se"));
        let (kept, _) = ghost_relays_for_exit(&city("de", "fra"), &entry, &candidates()).unwrap();
        assert_eq!(kept, entry);
    }

    #[test]
    fn works_even_when_the_settings_do_not_count_as_ghost() {
        // The settings already have both servers in Sweden (so they don't match Ghost). Picking
        // another Swedish exit still gets an entry in another country.
        let mut settings =
            target_settings(Mode::Ghost, &original(), &ModePrefs::default(), &candidates());
        settings.entry = Constraint::Only(country("se"));
        settings.exit = city("se", "sto");
        assert!(!settings_match_mode(Mode::Ghost, &settings, false));

        let (entry, _) =
            ghost_relays_for_exit(&city("se", "mma"), &settings.entry, &candidates()).unwrap();
        assert_ne!(country_of(&entry), Some("se"));
    }

    #[test]
    fn a_remembered_entry_in_the_exits_country_is_not_used() {
        let mut prefs = ModePrefs::default();
        prefs.servers.insert(
            Mode::Ghost,
            ModeServers {
                exit: Some(LocationConstraint::Location(
                    GeographicLocationConstraint::city("se", "got"),
                )),
                entry: Some(country("se")),
            },
        );
        let ghost = target_settings(Mode::Ghost, &original(), &prefs, &candidates());
        assert_eq!(country_of(&ghost.exit), Some("se"));
        assert_eq!(country_of(&ghost.entry), Some("us"));
    }

    #[test]
    fn no_other_country_with_daita_gives_no_relays() {
        let only_sweden = vec![("se".to_owned(), 4)];
        let entry = Constraint::Only(country("se"));
        assert!(ghost_relays_for_exit(&city("se", "got"), &entry, &only_sweden).is_none());
    }

    #[test]
    fn picks_the_country_with_most_daita_servers_other_than_the_exits() {
        assert_eq!(pick_ghost_entry(&candidates(), None), Some(country("us")));
        assert_eq!(pick_ghost_entry(&candidates(), Some("us")), Some(country("se")));
        assert_eq!(pick_ghost_entry(&[("de".to_owned(), 0)], None), None);
    }
}

mod bug_fix_daita_restore {
    //! Old bug: if turning on DAITA failed halfway, DAITA could stay on while the app said the
    //! old settings were put back.
    use super::*;

    #[test]
    fn daita_is_one_change() {
        let current = original();
        let target = target_settings(Mode::Ghost, &current, &ModePrefs::default(), &candidates());
        let daita_steps = plan_switch(&current, &target)
            .into_iter()
            .filter(|step| matches!(step.apply, Change::Daita(_)))
            .count();
        assert_eq!(daita_steps, 1);
    }

    #[tokio::test]
    async fn daita_that_came_on_anyway_is_found_and_turned_back_off() {
        let before = original();
        let mut fake = Fake::new(before.clone());
        // DAITA turns on, but the service still reports an error.
        fake.half_fail.insert("daita:true".into());

        let failure = switch_to(&mut fake, Mode::Ghost, &mut ModePrefs::default())
            .await
            .unwrap_err();

        assert_eq!(failure.restored, Restored::All);
        assert!(!fake.state().daita);
        assert_eq!(fake.state(), &before);
        assert!(fake.calls.contains(&"daita:false".to_owned()));
    }

    #[tokio::test]
    async fn daita_that_stays_on_is_reported_not_hidden() {
        let before = original();
        let mut fake = Fake::new(before.clone());
        fake.half_fail.insert("daita:true".into());
        fake.refuse.insert("daita:false".into());

        let failure = switch_to(&mut fake, Mode::Ghost, &mut ModePrefs::default())
            .await
            .unwrap_err();

        assert!(fake.state().daita);
        // DAITA couldn't be put back, so Lockdown mode stays on too (blocked, not leaking), and
        // the message names both.
        assert!(fake.state().lockdown_mode);
        assert!(!fake.calls.contains(&"lockdown:false".to_owned()));
        assert_eq!(failure.restored, Restored::Partly(vec!["Lockdown mode", "DAITA"]));
        let message = failure_message("Ghost", &failure);
        assert!(message.contains("these are not as they were before: Lockdown mode, DAITA"));
        assert!(!message.contains("as they were before."));
    }

    #[test]
    fn restoring_puts_the_entry_back_even_without_multihop() {
        let original = ModeSettings {
            multihop: Multihop::Never,
            entry: Constraint::Only(country("de")),
            ..original()
        };
        let after_ghost = ModeSettings {
            entry: Constraint::Only(country("se")),
            ..original.clone()
        };
        let steps = plan_switch(&after_ghost, &original);
        assert!(steps.iter().any(|step| matches!(
            &step.apply,
            Change::Relays { entry, .. } if *entry == Constraint::Only(country("de"))
        )));
    }

    #[test]
    fn ghost_never_uses_an_entry_country_without_daita_servers() {
        // Germany has no online DAITA servers in `candidates()`.
        let mut prefs = ModePrefs::default();
        prefs.servers.insert(
            Mode::Ghost,
            ModeServers {
                exit: None,
                entry: Some(country("de")),
            },
        );
        let ghost = target_settings(Mode::Ghost, &original(), &prefs, &candidates());
        assert_ne!(country_of(&ghost.entry), Some("de"));
        let entry = Constraint::Only(country("de"));
        let (moved, _) = ghost_relays_for_exit(&city("us", "nyc"), &entry, &candidates()).unwrap();
        assert_eq!(country_of(&moved), Some("se"));
    }

    #[tokio::test]
    async fn nothing_is_claimed_when_the_settings_cannot_be_read_back() {
        let mut fake = Fake::new(original());
        fake.half_fail.insert("daita:true".into());
        fake.fail_reads = true;

        let failure = switch_to(&mut fake, Mode::Ghost, &mut ModePrefs::default())
            .await
            .unwrap_err();

        assert_eq!(failure.restored, Restored::Unknown);
        assert!(failure_message("Ghost", &failure).contains("can't tell what was put back"));
    }
}
