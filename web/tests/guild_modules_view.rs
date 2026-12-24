//! How a module's card reads its state.

use std::collections::HashMap;

use web::guild::modules::{NoXp, Overlap, RunningBot, overlaps, view, without_xp};
use zayden_app::modules::{self, ModuleStates};

const DERIVED_LOCK: &str = "This module is switched on from its own settings page \u{2014} use Configure below.";

fn flags() -> HashMap<&'static str, bool> {
    HashMap::from([("ai", true), ("patreon", false), ("youtube", true)])
}

#[test]
fn a_command_module_reads_its_stored_state() {
    let music = modules::find("music").unwrap();
    let states = ModuleStates::from([("music".to_owned(), false)]);

    let card = view(music, &states, &flags());

    assert_eq!(card.id, "music");
    assert_eq!(card.label, music.label);
    assert_eq!(card.description, music.description);
    assert_eq!(card.enabled, Some(false));
    assert_eq!(card.locked, None);
}

#[test]
fn a_command_module_without_a_row_is_unknown() {
    let music = modules::find("music").unwrap();

    assert_eq!(view(music, &ModuleStates::new(), &flags()).enabled, None);
}

#[test]
fn a_settings_module_reads_its_settings_flag() {
    let ai = modules::find("ai").unwrap();
    let states = ModuleStates::from([("ai".to_owned(), false)]);

    let card = view(ai, &states, &flags());

    assert_eq!(card.enabled, Some(true));
    assert_eq!(card.locked, None);
}

#[test]
fn a_derived_module_reads_its_flag_and_is_locked() {
    for (id, enabled) in [("patreon", false), ("youtube", true)] {
        let card = view(modules::find(id).unwrap(), &ModuleStates::new(), &flags());

        assert_eq!(card.enabled, Some(enabled), "{id}");
        assert_eq!(card.locked.as_deref(), Some(DERIVED_LOCK), "{id}");
    }
}

fn bot(name: &str, on: &[&str]) -> RunningBot {
    RunningBot {
        name: name.to_owned(),
        on: on.iter().map(|id| (*id).to_owned()).collect(),
    }
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_passive_module_on_two_bots_overlaps() {
    let running = [
        bot("Zayden", &["levels", "honeypot", "music"]),
        bot("Maria", &["levels", "music"]),
    ];

    assert_eq!(overlaps(&running), [Overlap {
        module: "Levels",
        bots: names(&["Zayden", "Maria"])
    }]);
    assert_eq!(overlaps(&running[..1]), []);
    assert_eq!(overlaps(&[]), []);
}

#[test]
fn every_game_on_a_bot_without_levels_earns_no_xp() {
    for game in ["arcade", "counting", "discover", "jellyfin", "party"] {
        let running = [bot("Zayden", &["levels"]), bot("Maria", &[game])];

        assert_eq!(
            without_xp(&running),
            Some(NoXp { games: names(&["Maria"]), levels: names(&["Zayden"]) }),
            "{game}"
        );
    }
}

#[test]
fn nothing_is_said_without_both_a_game_bot_and_another_bot_with_levels() {
    for running in [
        vec![],
        vec![bot("Zayden", &["levels", "arcade"])],
        vec![bot("Maria", &["arcade"])],
        vec![bot("Zayden", &["music"]), bot("Maria", &["party"])],
        vec![bot("Zayden", &["levels"]), bot("Maria", &["music", "gambling"])],
        vec![bot("Zayden", &["levels"]), bot("Maria", &["levels", "party"])],
    ] {
        assert_eq!(without_xp(&running), None, "{running:?}");
    }
}
