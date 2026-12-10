use matrix_core::{AccountSummary, DetachedCommands, EngineHandle, Event, RequestId, RoomKind, RoomList, RoomSummary};

use super::*;
use crate::platform::Shell;
use crate::state::{Command, Modal, Purpose, Settings};

const ACCOUNT: &str = "@a:example.org";
const WINDOW: &str = "room-window-0";

fn state() -> (State, DetachedCommands) {
    let (engine, commands) = EngineHandle::detached();
    let mut s = State::new(engine, Shell::headless(), Settings::fixed_english());
    let summary = AccountSummary {
        id: AccountId::new(ACCOUNT),
        display_name: ACCOUNT.into(),
        homeserver: "example.org".into(),
        default_notifications: matrix_core::NotificationMode::AllMessages,
        avatar: None,
        sign_in: matrix_core::SignInMethod::Password,
    };
    apply(&mut s, Event::AccountAdded(summary));
    rooms(&mut s, &["!one:x", "!two:x"]);
    (s, commands)
}

fn rooms(s: &mut State, rooms: &[&str]) {
    let list =
        RoomList { rooms: rooms.iter().map(|id| room(id)).collect(), spaces: Vec::new(), invitations: Vec::new() };
    apply(s, Event::RoomsUpdated { account: AccountId::new(ACCOUNT), list });
}

fn room(room_id: &str) -> RoomSummary {
    RoomSummary {
        room_id: room_id.into(),
        name: room_id.into(),
        name_from_member: false,
        topic: None,
        alias: None,
        kind: RoomKind::Group,
        unread: 0,
        mentions: 0,
        dm_users: Vec::new(),
        note_to_self: false,
        avatar: None,
        member_count: 0,
        active_member_count: 0,
        history: matrix_core::HistoryVisibility::Shared,
        notifications: matrix_core::NotificationMode::AllMessages,
        custom_notifications: false,
        call: matrix_core::RoomCall::default(),
        activity_ms: None,
        latest_event_id: None,
        latest_in_thread: false,
        encrypted: false,
        public: false,
        can_rename: true,
        pinned: Vec::new(),
        can_pin: true,
        can_start_meeting: false,
        can_share_live_location: false,
        saved: Vec::new(),
        can_change_settings: true,
        knocks: 0,
        successor: None,
        priority: matrix_core::RoomPriority::Normal,
        marked_unread: false,
    }
}

fn apply(s: &mut State, event: Event) {
    s.apply(event, &mut Tx::default());
}

fn drain(commands: &mut DetachedCommands) -> Vec<Command> {
    std::iter::from_fn(|| commands.try_next()).map(|(_, command)| command).collect()
}

/// The timelines opened (`true`) and closed since the last call, by room.
fn timelines(commands: &mut DetachedCommands) -> Vec<(bool, String)> {
    drain(commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::OpenTimeline { key, .. } => Some((true, key.room_id)),
            Command::CloseTimeline { key, .. } => Some((false, key.room_id)),
            _ => None,
        })
        .collect()
}

/// Runs `f` in the room window's turn.
fn in_window<R>(s: &mut State, f: impl FnOnce(&mut State) -> R) -> R {
    s.enter_window(Some(WINDOW));
    let result = f(s);
    s.leave_window(Some(WINDOW));
    result
}

#[test]
fn opening_the_room_shown_in_a_room_window_should_move_it_there_with_its_draft() {
    let (mut s, _) = state();
    s.select_room("!one:x");
    s.composer.edit.insert("half written");
    s.open_room_window("!one:x");
    assert_eq!((s.active_room_id(), s.composer.edit.text.as_str()), (None, ""));
    assert_eq!(s.take_window_requests(), [WindowRequest::Open { key: WINDOW.into(), title: "!one:x".into() }]);
    let shown = in_window(&mut s, |s| (s.active_room_id().map(str::to_owned), s.composer.edit.text.clone()));
    assert_eq!(shown, (Some("!one:x".into()), "half written".into()));
}

#[test]
fn a_room_window_should_keep_its_timeline_open_while_the_main_window_moves_on() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    s.show_overview();
    assert_eq!(timelines(&mut commands), [(true, "!one:x".into()), (true, "!two:x".into()), (false, "!two:x".into())]);
}

#[test]
fn opening_a_room_a_room_window_shows_should_bring_that_window_forward() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.select_room("!one:x");
    assert_eq!((s.active_room_id(), s.windows.focus.as_deref()), (None, Some(WINDOW)));
}

#[test]
fn opening_a_room_window_twice_should_bring_the_first_forward() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.take_window_requests();
    s.open_room_window("!one:x");
    assert_eq!((s.take_window_requests(), s.windows.focus.as_deref()), (Vec::new(), Some(WINDOW)));
}

#[test]
fn each_window_should_keep_its_own_composer() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    s.composer.edit.insert("in the main window");
    in_window(&mut s, |s| s.composer.edit.insert("in the room window"));
    assert_eq!(s.composer.edit.text, "in the main window");
    assert_eq!(in_window(&mut s, |s| s.composer.edit.text.clone()), "in the room window");
}

#[test]
fn a_draft_read_for_a_room_window_should_come_back_there() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |_| {});
    let asked = drain(&mut commands)
        .into_iter()
        .any(|c| matches!(c, Command::LoadDraft { key, .. } if key.room_id == "!one:x"));
    let draft = Some(matrix_core::Draft { body: "from last time".into(), html: None });
    let (account, key) = (AccountId::new(ACCOUNT), TimelineKey::room("!one:x"));
    apply(&mut s, Event::DraftLoaded { request: RequestId(0), account, key, draft });
    assert_eq!((asked, s.composer.edit.text.as_str()), (true, ""));
    assert_eq!(in_window(&mut s, |s| s.composer.edit.text.clone()), "from last time");
}

#[test]
fn closing_a_room_window_should_close_its_timeline_and_keep_its_draft() {
    let (mut s, mut commands) = state();
    s.select_room("!one:x");
    s.composer.edit.insert("half written");
    s.open_room_window("!one:x");
    timelines(&mut commands);
    in_window(&mut s, State::room_window_closed);
    assert_eq!(timelines(&mut commands), [(false, "!one:x".into())]);
    assert_eq!(s.windows.open.len(), 0);
    s.select_room("!one:x");
    assert_eq!(s.composer.edit.text, "half written");
}

#[test]
fn a_room_window_whose_room_was_left_should_show_none() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    rooms(&mut s, &["!two:x"]);
    timelines(&mut commands);
    assert_eq!(in_window(&mut s, |s| s.active_room_id().map(str::to_owned)), None);
    assert_eq!(timelines(&mut commands), [(false, "!one:x".into())]);
}

#[test]
fn a_dialog_opened_in_a_room_window_should_show_only_there() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.ask_to_leave("!one:x"));
    assert!(s.modal.is_some() && s.modal_here().is_none());
    assert!(in_window(&mut s, |s| matches!(s.modal_here(), Some(Modal::Confirm(_)))));
}

#[test]
fn a_room_window_in_front_should_be_where_the_user_is_looking() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.focus_changed(false);
    assert!(s.looking_at("!one:x") && !s.looking_at("!two:x"));
}

#[test]
fn a_room_windows_title_should_follow_its_rooms_name() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    let list = RoomList {
        rooms: vec![RoomSummary { name: "Renamed".into(), ..room("!one:x") }],
        spaces: Vec::new(),
        invitations: Vec::new(),
    };
    apply(&mut s, Event::RoomsUpdated { account: AccountId::new(ACCOUNT), list });
    in_window(&mut s, |s| s.poll_windows(&mut Tx::default()));
    assert_eq!(s.windows.open.iter().map(|window| window.title.as_str()).collect::<Vec<_>>(), ["Renamed"]);
}

#[test]
fn the_search_shortcuts_should_do_nothing_in_a_room_window() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    let ran = in_window(&mut s, |s| {
        [super::super::shortcuts::Shortcut::Search, super::super::shortcuts::Shortcut::FindInChat]
            .map(|shortcut| s.shortcut(shortcut))
    });
    assert_eq!(ran, [false, false]);
    assert_eq!(s.popover, None);
}

/// Signs in a second account, with a room of its own, and returns it.
fn second_account(s: &mut State) -> AccountId {
    let id = AccountId::new("@b:example.org");
    let summary = AccountSummary {
        id: id.clone(),
        display_name: "b".into(),
        homeserver: "example.org".into(),
        default_notifications: matrix_core::NotificationMode::AllMessages,
        avatar: None,
        sign_in: matrix_core::SignInMethod::Password,
    };
    apply(s, Event::AccountAdded(summary));
    let list = RoomList { rooms: vec![room("!three:x")], spaces: Vec::new(), invitations: Vec::new() };
    apply(s, Event::RoomsUpdated { account: id.clone(), list });
    id
}

/// The people searches sent since the last call, by account.
fn people_searches(commands: &mut DetachedCommands) -> Vec<String> {
    drain(commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::SearchPeople { account, .. } => Some(account.to_string()),
            _ => None,
        })
        .collect()
}

/// Polls the people searches long enough for typed text to rest.
fn search_people(s: &mut State) {
    let now = std::time::Instant::now();
    s.search_people(now);
    s.search_people(now + std::time::Duration::from_secs(5));
}

#[test]
fn the_new_chat_search_should_be_sent_by_the_main_window_only() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    s.open_new_chat();
    s.chat_search.field.insert("ada");
    drain(&mut commands);
    in_window(&mut s, search_people);
    assert_eq!(people_searches(&mut commands), Vec::<String>::new());
    search_people(&mut s);
    assert_eq!(people_searches(&mut commands), [ACCOUNT]);
}

#[test]
fn the_invite_search_should_search_as_the_account_it_invites_into() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, State::open_invite);
    let other = second_account(&mut s);
    s.select_account(&other);
    s.invite_search.field.insert("ada");
    drain(&mut commands);
    search_people(&mut s);
    assert_eq!(people_searches(&mut commands), [ACCOUNT]);
}

#[test]
fn an_account_coming_back_should_leave_its_room_to_the_room_window_showing_it() {
    let (mut s, _) = state();
    s.select_room("!one:x");
    let other = second_account(&mut s);
    s.select_account(&other);
    s.open_room_window("!three:x");
    let mine = AccountId::new(ACCOUNT);
    in_window(&mut s, |s| s.open_room(&mine, "!one:x"));
    s.select_account(&mine);
    assert_eq!(s.active_room_id(), None);
    assert_eq!(in_window(&mut s, |s| s.active_room_id().map(str::to_owned)), Some("!one:x".into()));
}

#[test]
fn closing_a_room_window_should_close_its_dialog() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.ask_to_leave("!one:x"));
    in_window(&mut s, State::room_window_closed);
    assert_eq!(s.modal, None);
}

#[test]
fn a_dialog_opened_over_one_another_window_shows_should_show_where_it_opened() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    in_window(&mut s, |s| s.ask_to_leave("!one:x"));
    s.enter_window(Some(MAIN_WINDOW));
    s.open_invite();
    s.leave_window(Some(MAIN_WINDOW));
    assert!(matches!(s.modal_here(), Some(Modal::Invite { .. })));
    assert!(in_window(&mut s, |s| s.modal_here().is_none()));
}

#[test]
fn a_found_message_in_a_room_a_room_window_shows_should_open_there() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.open_message(&TimelineKey::thread("!one:x", "$root"), "$reply");
    assert_eq!((s.active_room_id(), s.active_thread()), (None, None));
    assert_eq!(s.windows.focus.as_deref(), Some(WINDOW));
    let there = in_window(&mut s, |s| {
        (s.active_thread().map(str::to_owned), s.message_jump.as_ref().map(|jump| jump.event_id.clone()))
    });
    assert_eq!(there, (Some("$root".into()), Some("$reply".into())));
}

#[test]
fn a_room_window_should_take_up_its_draft_even_after_a_turn_ran_in_it_early() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.in_other_windows(|_| {});
    let owner = in_window(&mut s, |s| s.composer.owner.clone());
    assert_eq!(owner, Some((AccountId::new(ACCOUNT), TimelineKey::room("!one:x"))));
}

#[test]
fn the_gif_picker_open_in_a_room_window_should_count_in_the_main_windows_turns() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| {
        s.open_stickers(crate::state::ComposerTarget::Room);
        s.show_picker_tab(crate::state::PickerTab::Gifs);
    });
    assert!(s.picking_gifs());
}

#[test]
fn what_a_room_window_asked_for_should_show_there_or_in_the_main_window_once_it_closed() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    assert!(!s.shows_for(Some(WINDOW)));
    assert!(in_window(&mut s, |s| s.shows_for(Some(WINDOW)) && !s.shows_for(None)));
    in_window(&mut s, State::room_window_closed);
    assert!(s.shows_for(Some(WINDOW)));
}

#[test]
fn calling_someone_whose_chat_a_room_window_shows_should_call_there() {
    let (mut s, mut commands) = state();
    let dm = RoomSummary { kind: RoomKind::Direct, dm_users: vec!["@bob:x".into()], ..room("!dm:x") };
    let list = RoomList { rooms: vec![room("!one:x"), dm], spaces: Vec::new(), invitations: Vec::new() };
    apply(&mut s, Event::RoomsUpdated { account: AccountId::new(ACCOUNT), list });
    s.open_room_window("!dm:x");
    s.select_room("!one:x");
    drain(&mut commands);
    s.call_person("@bob:x", false);
    let called: Vec<String> = drain(&mut commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::StartCall { room_id, .. } => Some(room_id),
            _ => None,
        })
        .collect();
    assert_eq!(called, ["!dm:x"]);
    assert_eq!(s.active_room_id(), Some("!one:x"));
}

#[test]
fn a_direct_chat_asked_for_in_a_room_window_should_open_there() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.call_person("@bob:x", false));
    let request = drain(&mut commands).into_iter().find_map(|command| match command {
        Command::OpenDirectChat { .. } => Some(()),
        _ => None,
    });
    assert!(request.is_some());
    let asked = *s.pending.iter().find(|(_, purpose)| matches!(purpose, Purpose::DirectCall { .. })).expect("asked").0;
    rooms(&mut s, &["!one:x", "!two:x", "!dm:x"]);
    apply(&mut s, Event::DirectChat { request: asked, room_id: "!dm:x".into() });
    assert_eq!(s.active_room_id(), None);
    assert_eq!(in_window(&mut s, |s| s.active_room_id().map(str::to_owned)), Some("!dm:x".into()));
}

#[test]
fn a_dialog_of_the_same_kind_opened_in_another_window_should_show_where_it_opened() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    in_window(&mut s, |s| s.ask_to_leave("!one:x"));
    s.enter_window(Some(MAIN_WINDOW));
    s.ask_to_leave("!two:x");
    s.leave_window(Some(MAIN_WINDOW));
    assert!(s.modal_here().is_some());
    assert!(in_window(&mut s, |s| s.modal_here().is_none()));
}

#[test]
fn a_dialog_the_engine_changes_should_stay_in_its_window() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, State::open_invite);
    s.enter_window(Some(MAIN_WINDOW));
    if let Some(Modal::Invite { invited, .. }) = &mut s.modal {
        invited.push("@changed-by-an-answer:x".into());
    }
    s.modal_seen();
    s.leave_window(Some(MAIN_WINDOW));
    assert!(s.modal_here().is_none());
    assert!(in_window(&mut s, |s| s.modal_here().is_some()));
}

#[test]
fn a_message_located_for_a_room_window_should_open_there() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.jump_to_message(&AccountId::new(ACCOUNT), "!one:x", "$far"));
    let asked = drain(&mut commands).into_iter().any(|command| matches!(command, Command::LocateMessage { .. }));
    let request = in_window(&mut s, |s| s.locating.as_ref().map(|(request, _, _)| *request)).expect("a lookup");
    let key = TimelineKey::thread("!one:x", "$root");
    let account = AccountId::new(ACCOUNT);
    apply(&mut s, Event::MessageLocated { request, account, key, event_id: "$far".into() });
    let there = in_window(&mut s, |s| s.active_thread().map(str::to_owned));
    assert_eq!((asked, there), (true, Some("$root".into())));
}

#[test]
fn a_hashtag_pressed_in_a_room_window_should_search_in_the_main_window() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.search_hashtag("release"));
    assert_eq!(s.popover, Some(crate::state::Popover::Search));
    assert_eq!(s.windows.focus.as_deref(), Some(MAIN_WINDOW));
    assert!(in_window(&mut s, |s| s.popover.is_none()));
}

#[test]
fn an_invite_search_left_by_its_closed_dialog_should_not_keep_waking_the_app() {
    let (mut s, _) = state();
    s.select_room("!one:x");
    s.open_invite();
    s.invite_search.field.insert("ada");
    let now = std::time::Instant::now();
    s.search_people(now);
    s.close_modal();
    let later = now + std::time::Duration::from_secs(5);
    s.search_people(later);
    assert_eq!(s.invite_search.wait(later), None);
}

#[test]
fn a_poll_started_in_another_window_should_show_there_and_go_to_its_room() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    in_window(&mut s, |s| s.open_poll_form(crate::state::ComposerTarget::Room));
    s.enter_window(Some(MAIN_WINDOW));
    s.open_poll_form(crate::state::ComposerTarget::Room);
    s.leave_window(Some(MAIN_WINDOW));
    assert!(s.modal_here().is_some() && in_window(&mut s, |s| s.modal_here().is_none()));
    s.poll_form.question.insert("Lunch?");
    s.poll_form.answers[0].insert("Yes");
    s.poll_form.answers[1].insert("No");
    drain(&mut commands);
    s.send_poll(&mut Tx::default());
    let sent: Vec<String> = drain(&mut commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::Send { key, .. } => Some(key.room_id),
            _ => None,
        })
        .collect();
    assert_eq!(sent, ["!two:x"]);
}

#[test]
fn a_hashtag_pressed_in_a_room_window_should_leave_a_dialog_open_elsewhere_alone() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    s.open_room_window("!one:x");
    s.select_account(&other);
    s.show_settings_section(crate::state::SettingsSection::Profile);
    in_window(&mut s, |s| s.search_hashtag("release"));
    assert_eq!((s.nav.account.as_ref(), s.popover.as_ref()), (Some(&other), None));
    assert_eq!(s.windows.focus.as_deref(), Some(MAIN_WINDOW));
}

#[test]
fn a_chat_with_a_person_chosen_in_another_account_should_open_in_the_room_window_that_asked() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    s.open_room_window("!one:x");
    let purpose = Purpose::DirectChat { account: other.clone(), chosen: true };
    let command = Command::OpenDirectChat { account: other.clone(), user_id: "@c:x".into() };
    let request = in_window(&mut s, |s| s.dispatch(command, purpose));
    apply(&mut s, Event::DirectChat { request, room_id: "!three:x".into() });
    let shown = in_window(&mut s, |s| (s.nav.account.clone(), s.active_room_id().map(str::to_owned)));
    assert_eq!(shown, (Some(other), Some("!three:x".into())));
}

#[test]
fn a_linked_room_answered_later_should_open_in_the_window_that_followed_the_link() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.open_permalink("https://matrix.to/#/#two:x"));
    let request = match &s.modal {
        Some(Modal::Link(dialog)) => match dialog.step {
            crate::state::LinkStep::Previewing(request) => request,
            ref other => panic!("not looking it up: {other:?}"),
        },
        other => panic!("no link dialog: {other:?}"),
    };
    let preview = matrix_core::RoomPreview {
        room_id: "!two:x".into(),
        alias: Some("#two:x".into()),
        name: None,
        topic: None,
        avatar: None,
        member_count: 2,
        join_rule: None,
        space: false,
        joined: true,
        invited: false,
    };
    apply(&mut s, Event::RoomPreview { request, preview: Box::new(preview) });
    assert_eq!(s.active_room_id(), None);
    assert_eq!(in_window(&mut s, |s| s.active_room_id().map(str::to_owned)), Some("!two:x".into()));
}

#[test]
fn each_window_should_keep_its_own_message_lookup() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    let account = AccountId::new(ACCOUNT);
    in_window(&mut s, |s| s.jump_to_message(&account, "!one:x", "$there"));
    s.jump_to_message(&account, "!two:x", "$here");
    drain(&mut commands);
    let request = in_window(&mut s, |s| s.locating.as_ref().map(|(request, _, _)| *request)).expect("a lookup");
    let key = TimelineKey::thread("!one:x", "$root");
    apply(&mut s, Event::MessageLocated { request, account, key, event_id: "$there".into() });
    assert_eq!(in_window(&mut s, |s| s.active_thread().map(str::to_owned)), Some("$root".into()));
    assert!(s.locating.is_some(), "the main window's lookup still waits");
}

#[test]
fn a_late_chat_answer_should_not_take_the_main_window_back_to_its_account() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    let purpose = Purpose::DirectChat { account: AccountId::new(ACCOUNT), chosen: false };
    s.pending.insert(RequestId(99), purpose);
    s.select_account(&other);
    apply(&mut s, Event::DirectChat { request: RequestId(99), room_id: "!one:x".into() });
    assert_eq!((s.nav.account.as_ref(), s.active_room_id()), (Some(&other), None));
}

#[test]
fn a_joined_rooms_link_followed_in_a_room_window_should_leave_the_main_windows_poll() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    s.enter_window(Some(MAIN_WINDOW));
    s.open_poll_form(crate::state::ComposerTarget::Room);
    s.leave_window(Some(MAIN_WINDOW));
    s.poll_form.question.insert("Lunch?");
    in_window(&mut s, |s| s.open_permalink("https://matrix.to/#/!two:x"));
    assert_eq!((s.modal.as_ref(), s.poll_form.question.text.as_str()), (Some(&Modal::Poll), "Lunch?"));
}

#[test]
fn an_older_lookup_should_not_cancel_a_newer_one_after_its_room_moved() {
    let (mut s, mut commands) = state();
    s.select_room("!one:x");
    let account = AccountId::new(ACCOUNT);
    s.jump_to_message(&account, "!one:x", "$older");
    let older = s.locating.as_ref().map(|(request, _, _)| *request).expect("a lookup");
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.jump_to_message(&account, "!one:x", "$newer"));
    drain(&mut commands);
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::MessageLocated { request: older, account, key, event_id: "$older".into() });
    assert!(in_window(&mut s, |s| s.locating.is_some()), "the newer lookup still waits");
}

#[test]
fn a_room_its_list_lacks_yet_should_open_in_the_main_window_not_empty_a_room_window() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    in_window(&mut s, |s| s.open_permalink("https://matrix.to/#/#new:x"));
    let request = match &s.modal {
        Some(Modal::Link(dialog)) => match dialog.step {
            crate::state::LinkStep::Previewing(request) => request,
            ref other => panic!("not looking it up: {other:?}"),
        },
        other => panic!("no link dialog: {other:?}"),
    };
    let preview = matrix_core::RoomPreview {
        room_id: "!new:x".into(),
        alias: Some("#new:x".into()),
        name: None,
        topic: None,
        avatar: None,
        member_count: 2,
        join_rule: None,
        space: false,
        joined: true,
        invited: false,
    };
    apply(&mut s, Event::RoomPreview { request, preview: Box::new(preview) });
    assert_eq!(in_window(&mut s, |s| s.active_room_id().map(str::to_owned)), Some("!one:x".into()));
    assert_eq!(s.windows.focus.as_deref(), Some(MAIN_WINDOW));
}

#[test]
fn a_message_found_for_a_room_window_should_leave_the_top_bars_search_alone() {
    let (mut s, mut commands) = state();
    s.open_room_window("!one:x");
    let account = AccountId::new(ACCOUNT);
    in_window(&mut s, |s| s.jump_to_message(&account, "!one:x", "$far"));
    s.search.field.insert("typed meanwhile");
    drain(&mut commands);
    let request = in_window(&mut s, |s| s.locating.as_ref().map(|(request, _, _)| *request)).expect("a lookup");
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::MessageLocated { request, account, key, event_id: "$far".into() });
    assert_eq!(s.search.field.text, "typed meanwhile");
}

#[test]
fn an_upgraded_room_should_open_in_the_room_window_that_upgraded_it() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.select_room("!two:x");
    let account = AccountId::new(ACCOUNT);
    let command = Command::UpgradeRoom { account: account.clone(), room_id: "!one:x".into(), version: "11".into() };
    let purpose = Purpose::Upgrade { account, from: "!one:x".into() };
    let request = in_window(&mut s, |s| s.dispatch(command, purpose));
    rooms(&mut s, &["!one:x", "!two:x", "!new:x"]);
    apply(&mut s, Event::RoomCreated { request, room_id: "!new:x".into() });
    assert_eq!(s.active_room_id(), Some("!two:x"));
    assert_eq!(in_window(&mut s, |s| s.active_room_id().map(str::to_owned)), Some("!new:x".into()));
}

#[test]
fn a_room_window_moving_to_another_account_should_leave_the_main_windows_sign_in() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    s.open_room_window("!one:x");
    s.enter_window(Some(MAIN_WINDOW));
    s.start_adding_account();
    s.leave_window(Some(MAIN_WINDOW));
    in_window(&mut s, |s| s.select_account(&other));
    assert_eq!(s.modal, Some(Modal::SignIn));
}

#[test]
fn a_room_window_moving_to_another_account_should_leave_the_main_windows_search() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    s.open_room_window("!one:x");
    s.search.field.insert("lunch");
    in_window(&mut s, |s| s.select_account(&other));
    assert_eq!(s.search.field.text, "lunch");
}

#[test]
fn a_chat_answered_after_its_room_window_closed_should_open_in_the_main_window() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    s.open_room_window("!one:x");
    let purpose = Purpose::DirectChat { account: other.clone(), chosen: true };
    let command = Command::OpenDirectChat { account: other.clone(), user_id: "@c:x".into() };
    let request = in_window(&mut s, |s| s.dispatch(command, purpose));
    in_window(&mut s, State::room_window_closed);
    apply(&mut s, Event::DirectChat { request, room_id: "!three:x".into() });
    assert_eq!((s.nav.account.as_ref(), s.active_room_id()), (Some(&other), Some("!three:x")));
}

#[test]
fn a_widget_confirmation_asked_for_in_a_room_window_should_show_there() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    let account = AccountId::new(ACCOUNT);
    let command = Command::ManageWidgetPermissions { account, room_id: "!one:x".into(), widget_id: "w".into() };
    let request = in_window(&mut s, |s| s.dispatch(command, Purpose::WidgetRun { closed: false }));
    let access = matrix_core::WidgetAccess {
        name: "Board".into(),
        origin: "https://board.example".into(),
        user_id: ACCOUNT.into(),
        room: "!one:x".into(),
        kind: matrix_core::WidgetAccessKind::Saved(Vec::new()),
    };
    apply(&mut s, Event::WidgetAccess { request, access });
    assert!(s.modal_here().is_none(), "not over the main window");
    assert!(in_window(&mut s, |s| s.modal_here().is_some()), "over the room window");
}

#[test]
fn an_answer_for_a_room_window_should_leave_the_account_the_app_opens_with() {
    let (mut s, _) = state();
    let other = second_account(&mut s);
    s.open_room_window("!one:x");
    s.select_account(&other);
    let request = in_window(&mut s, |s| s.dispatch(Command::Cancel(RequestId(1)), Purpose::Moderate));
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert_eq!(s.settings.last_account.as_ref(), Some(&other));
}

#[test]
fn a_widget_confirmation_that_waited_should_show_in_the_room_window_that_asked() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    let account = AccountId::new(ACCOUNT);
    let command = Command::ManageWidgetPermissions { account, room_id: "!one:x".into(), widget_id: "w".into() };
    let request = in_window(&mut s, |s| s.dispatch(command, Purpose::WidgetRun { closed: false }));
    s.enter_window(Some(MAIN_WINDOW));
    s.show_settings_section(crate::state::SettingsSection::Profile);
    s.leave_window(Some(MAIN_WINDOW));
    let access = matrix_core::WidgetAccess {
        name: "Board".into(),
        origin: "https://board.example".into(),
        user_id: ACCOUNT.into(),
        room: "!one:x".into(),
        kind: matrix_core::WidgetAccessKind::Saved(Vec::new()),
    };
    apply(&mut s, Event::WidgetAccess { request, access });
    s.enter_window(Some(MAIN_WINDOW));
    s.close_modal();
    s.leave_window(Some(MAIN_WINDOW));
    assert!(matches!(s.modal, Some(Modal::WidgetPrompt(_))), "the prompt came up");
    assert!(in_window(&mut s, |s| s.modal_here().is_some()), "over the room window");
}

#[test]
fn a_widget_confirmation_coming_up_as_another_window_closes_should_show_where_it_was_asked() {
    let (mut s, _) = state();
    s.open_room_window("!one:x");
    s.open_room_window("!two:x");
    const OTHER: &str = "room-window-1";
    let account = AccountId::new(ACCOUNT);
    let command = Command::ManageWidgetPermissions { account, room_id: "!two:x".into(), widget_id: "w".into() };
    s.enter_window(Some(OTHER));
    let request = s.dispatch(command, Purpose::WidgetRun { closed: false });
    s.leave_window(Some(OTHER));
    in_window(&mut s, State::start_adding_account);
    let access = matrix_core::WidgetAccess {
        name: "Board".into(),
        origin: "https://board.example".into(),
        user_id: ACCOUNT.into(),
        room: "!two:x".into(),
        kind: matrix_core::WidgetAccessKind::Saved(Vec::new()),
    };
    apply(&mut s, Event::WidgetAccess { request, access });
    in_window(&mut s, State::room_window_closed);
    assert!(matches!(s.modal, Some(Modal::WidgetPrompt(_))), "the prompt came up");
    s.enter_window(Some(OTHER));
    assert!(s.modal_here().is_some(), "over the window that asked");
    s.leave_window(Some(OTHER));
}
