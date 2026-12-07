use super::*;
use crate::demo;

fn seeded() -> State {
    let mut s = State::detached();
    demo::seed(&mut s);
    s
}

fn shared_in(s: &State, room_id: &str) -> Option<Shared> {
    s.active_account().and_then(|account| account.room(room_id)).and_then(Shared::conversation)
}

#[test]
fn a_direct_chat_with_one_person_should_share_the_person() {
    let s = seeded();
    assert_eq!(shared_in(&s, "!dm-grace:example.org"), Some(Shared::Person(demo::GRACE.into())));
}

#[test]
fn a_group_room_should_share_itself() {
    let s = seeded();
    assert_eq!(shared_in(&s, "!design:example.org"), Some(Shared::Room("!design:example.org".into())));
}

#[test]
fn the_note_to_self_should_share_nothing() {
    let room = RoomSummary { note_to_self: true, ..demo::sample_room("!notes:example.org") };
    assert_eq!(Shared::conversation(&room), None);
}

#[test]
fn a_room_with_a_main_address_should_share_it() {
    let s = seeded();
    let Some(account) = s.active_account() else { panic!("no account") };
    let room = Shared::Room("!design:example.org".into());
    assert_eq!(room.address(account), "#design:example.org");
    assert_eq!(room.link(account), "https://matrix.to/#/#design:example.org");
}

#[test]
fn a_room_without_an_address_should_share_its_id_with_the_accounts_server() {
    let s = seeded();
    let Some(account) = s.active_account() else { panic!("no account") };
    let room = Shared::Room("!releases:example.org".into());
    assert_eq!(room.address(account), "!releases:example.org");
    assert_eq!(room.link(account), "https://matrix.to/#/!releases:example.org?via=example.org");
}

#[test]
fn a_person_should_share_their_matrix_id_and_profile_link() {
    let s = seeded();
    let Some(account) = s.active_account() else { panic!("no account") };
    let person = Shared::Person(demo::GRACE.into());
    assert_eq!(person.address(account), demo::GRACE);
    assert_eq!(person.link(account), "https://matrix.to/#/@grace:example.org");
}

#[test]
fn the_share_menu_should_close_when_toggled_again() {
    let mut s = seeded();
    let grace = Shared::Person(demo::GRACE.into());
    s.toggle_share_menu(grace.clone(), "person-share");
    assert!(matches!(&s.popover, Some(Popover::Share { anchor, .. }) if anchor == "person-share"));
    s.toggle_share_menu(grace, "person-share");
    assert_eq!(s.popover, None);
}

#[test]
fn copying_a_link_should_close_the_share_menu_and_say_so() {
    let mut s = seeded();
    let grace = Shared::Person(demo::GRACE.into());
    s.toggle_share_menu(grace.clone(), "person-share");
    s.copy_shared(&grace, ShareCopy::Link, &mut Tx::default());
    assert_eq!(s.popover, None);
    assert_eq!(s.notice.as_deref(), Some(t!("share.link_copied")));
}

#[test]
fn copying_a_rooms_address_should_say_the_address_was_copied() {
    let mut s = seeded();
    s.copy_shared(&Shared::Room("!design:example.org".into()), ShareCopy::Address, &mut Tx::default());
    assert_eq!(s.notice.as_deref(), Some(t!("share.address_copied")));
}

#[test]
fn showing_the_code_should_open_it_with_the_address() {
    let mut s = seeded();
    s.show_share_code(&Shared::Room("!design:example.org".into()));
    let Some(Modal::ShareCode { address, code, .. }) = &s.modal else { panic!("no code shown") };
    assert_eq!(address, "#design:example.org");
    assert_eq!(code, &QrImage::encode(b"https://matrix.to/#/#design:example.org").expect("encodes"));
}
