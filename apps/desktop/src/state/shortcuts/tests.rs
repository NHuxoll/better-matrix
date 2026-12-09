use rune::KeyBindings;

use super::*;
use crate::demo;

fn chat() -> State {
    let mut s = State::detached();
    demo::seed(&mut s);
    s.select_room(demo::DEMO_THREAD.0);
    s
}

#[test]
fn every_shortcut_should_have_keys_that_parse() {
    for shortcut in Shortcut::ALL {
        assert!(KeyBindings::parse_alternatives(shortcut.keys()).is_ok(), "{shortcut:?}");
    }
}

#[test]
fn every_shortcut_should_have_an_id_and_keys_of_its_own() {
    let keymap = keymap();
    for shortcut in Shortcut::ALL {
        assert_eq!(keymap.bindings_for_action(shortcut.id()).count(), 1, "{shortcut:?}");
    }
    assert!(keymap.detect_conflicts().is_empty(), "{:?}", keymap.detect_conflicts());
}

#[test]
fn a_shortcut_should_be_labelled_with_its_keys() {
    let label = Shortcut::Search.label();
    assert!(label.to_lowercase().ends_with('k'), "{label}");
}

#[test]
fn the_search_shortcut_should_open_the_search() {
    let mut s = chat();
    assert!(s.shortcut(Shortcut::Search));
    assert_eq!(s.popover, Some(super::super::Popover::Search));
}

#[test]
fn the_find_shortcut_should_limit_the_search_to_the_open_chat() {
    let mut s = chat();
    assert!(s.shortcut(Shortcut::FindInChat));
    assert_eq!(s.search.scope().rooms, [demo::DEMO_THREAD.0]);
}

#[test]
fn a_shortcut_should_leave_its_keys_alone_behind_a_dialog() {
    let mut s = chat();
    s.open_settings();
    for shortcut in Shortcut::ALL {
        assert!(!s.shortcut(shortcut), "{shortcut:?}");
    }
    assert_eq!(s.popover, None);
}

#[test]
fn a_shortcut_should_leave_its_keys_alone_before_sign_in() {
    let mut s = State::detached();
    assert!(!s.shortcut(Shortcut::Search));
}
