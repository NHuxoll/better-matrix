use matrix_core::EngineHandle;
use rune::{LoginItemError, LoginItemStatus};

use super::*;
use crate::platform::Shell;
use crate::state::Settings;

fn state() -> State {
    let (engine, _) = EngineHandle::detached();
    State::new(engine, Shell::headless(), Settings::fixed_english())
}

#[test]
fn opening_settings_should_ask_the_system_whether_the_app_opens_at_login() {
    let mut s = state();
    assert_eq!(s.open_at_login.shown(), None);
    s.open_settings();
    assert_eq!(s.open_at_login.shown(), Some(false));
}

#[test]
fn the_switch_should_have_the_system_open_the_app_at_login() {
    let mut s = state();
    s.open_settings();
    s.toggle_open_at_login();
    assert_eq!(s.open_at_login, OpenAtLogin::Known { on: true, approval: false });
    assert_eq!(s.shell.read_login_item(), Some(LoginItemStatus::Enabled));
}

#[test]
fn a_change_the_system_has_not_answered_should_show_on_the_switch_and_ignore_presses() {
    let mut s = state();
    s.open_at_login = OpenAtLogin::Changing(true);
    s.toggle_open_at_login();
    s.open_at_login_read(LoginItemStatus::Disabled);
    assert_eq!(s.open_at_login.shown(), Some(true));
}

#[test]
fn a_refused_change_should_put_the_switch_back_and_say_why() {
    let mut s = state();
    s.open_at_login = OpenAtLogin::Changing(true);
    s.open_at_login_set(Err(LoginItemError::Denied("policy".into())));
    assert_eq!(s.open_at_login.shown(), Some(false));
    assert!(s.notice.as_deref().is_some_and(|notice| notice.contains("policy")));
}

#[test]
fn a_login_item_awaiting_approval_should_show_on_and_say_so() {
    let mut s = state();
    s.open_at_login_read(LoginItemStatus::RequiresApproval);
    assert_eq!((s.open_at_login.shown(), s.open_at_login.needs_approval()), (Some(true), true));
}

#[test]
fn a_system_that_cannot_open_the_app_at_login_should_offer_no_switch() {
    let mut s = state();
    s.open_at_login_read(LoginItemStatus::NotFound);
    assert_eq!(s.open_at_login.shown(), None);
}
