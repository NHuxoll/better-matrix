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

/// A runtime over `scene`, with an engine whose commands the test reads.
fn sheet_runtime(scene: fn(&mut State)) -> (rune::Runtime<State>, matrix_core::DetachedCommands) {
    let (engine, commands) = matrix_core::EngineHandle::detached();
    let mut s = State::new(engine, crate::platform::Shell::headless(), super::super::Settings::fixed_english());
    scene(&mut s);
    let mut rt = rune::Runtime::new(s, crate::ui::view, (1200.0, 760.0), rune::Env::new(true, 1.0));
    rt.poll = crate::spec().poll;
    rt.frame(0.0);
    (rt, commands)
}

/// The file save the share asked for, past what the scene asked of the engine.
fn saving(commands: &mut matrix_core::DetachedCommands) -> matrix_core::RequestId {
    std::iter::from_fn(|| commands.try_next())
        .find_map(|(request, command)| matches!(command, Command::SaveMedia { .. }).then_some(request))
        .expect("the file saved first")
}

fn share(rt: &mut rune::Runtime<State>, event_id: &'static str) {
    rt.update(move |s, tx| s.share_message(&TimelineKey::room(demo::DEMO_THREAD.0), event_id, tx));
    rt.frame(0.0);
}

#[test]
fn sharing_a_text_message_should_show_the_share_sheet() {
    let (mut rt, _) = sheet_runtime(|s| {
        demo::seed(s);
        s.select_room(demo::DEMO_THREAD.0);
    });
    share(&mut rt, demo::DEMO_THREAD.1);
    assert!(rt.resolve_share(Ok(Some("Mail".into()))).is_ok(), "a sheet was asked for");
    rt.frame(0.0);
    assert!(rt.state.notice.is_none());
}

#[test]
fn sharing_a_file_should_save_it_before_showing_the_share_sheet() {
    let (mut rt, mut commands) = sheet_runtime(demo::attachment_message);
    share(&mut rt, "$attachment");
    assert!(rt.resolve_share(Ok(None)).is_err(), "no sheet before the file is saved");
    let request = saving(&mut commands);
    rt.update(move |s, tx| s.apply(matrix_core::Event::Finished { request, result: Ok(()) }, tx));
    rt.frame(0.0);
    assert!(rt.resolve_share(Ok(None)).is_ok(), "the sheet once saved");
}

#[test]
fn a_share_that_fails_should_say_why() {
    let (mut rt, _) = sheet_runtime(|s| {
        demo::seed(s);
        s.select_room(demo::DEMO_THREAD.0);
    });
    share(&mut rt, demo::DEMO_THREAD.1);
    assert!(rt.resolve_share(Err(rune::ShareError::Failed("no service".into()))).is_ok());
    rt.frame(0.0);
    assert!(rt.state.notice.as_deref().is_some_and(|notice| notice.contains("no service")), "{:?}", rt.state.notice);
}

#[test]
fn a_file_that_failed_to_save_should_say_so_and_share_nothing() {
    let (mut rt, mut commands) = sheet_runtime(demo::attachment_message);
    share(&mut rt, "$attachment");
    let request = saving(&mut commands);
    rt.update(move |s, tx| s.apply(matrix_core::Event::Finished { request, result: Err("offline".into()) }, tx));
    rt.frame(0.0);
    assert!(rt.resolve_share(Ok(None)).is_err());
    assert!(rt.state.notice.as_deref().is_some_and(|notice| notice.contains("offline")));
}

#[test]
fn only_words_and_files_should_be_shareable() {
    assert!(shareable(&MessageContent::Text { body: "hi".into(), html: None }));
    assert!(!shareable(&MessageContent::Text { body: "  ".into(), html: None }));
    assert!(!shareable(&MessageContent::Redacted));
}

#[test]
fn the_message_menu_should_offer_the_share_sheet_only_where_the_system_has_one() {
    let (mut rt, _) = sheet_runtime(|s| {
        demo::seed(s);
        s.select_room(demo::DEMO_THREAD.0);
        s.popover = Some(Popover::MessageMenu {
            key: TimelineKey::room(demo::DEMO_THREAD.0),
            event_id: demo::DEMO_THREAD.1.into(),
            at: Some((600, 300)),
        });
    });
    rt.frame(0.0);
    assert!(rt.find("message-copy-link").is_some(), "the menu is open");
    assert_eq!(rt.find("message-share").is_some(), SHARE_SHEET);
}
