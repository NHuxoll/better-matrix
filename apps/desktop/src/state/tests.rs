use std::sync::{Arc, Mutex};

use matrix_core::{
    AccountSummary, DetachedCommands, EntryKind, Homeserver, LoginMethods, Message, Notification, Outgoing, RoomKind,
    RoomList, RoomSummary, SpaceSummary, TimelineDiff, TimelineEntry, TimelineKey,
};
use rune::TextEdit;

use super::*;
use crate::platform::{ToastAction, ToastKind, ToastTarget};

fn state() -> (State, DetachedCommands) {
    let (engine, commands) = EngineHandle::detached();
    (State::new(engine, Shell::headless(), Settings::fixed_english()), commands)
}

fn apply(s: &mut State, event: Event) {
    s.apply(event, &mut Tx::default());
}

fn account(user_id: &str) -> AccountSummary {
    AccountSummary {
        id: AccountId::new(user_id),
        display_name: user_id.into(),
        homeserver: "example.org".into(),
        default_notifications: NotificationMode::AllMessages,
        avatar: None,
        sign_in: matrix_core::SignInMethod::Password,
    }
}

fn room(room_id: &str) -> RoomSummary {
    RoomSummary {
        room_id: room_id.into(),
        name: room_id.into(),
        name_from_member: false,
        topic: None,
        alias: None,
        kind: RoomKind::Group,
        unread: 2,
        mentions: 0,
        dm_users: Vec::new(),
        note_to_self: false,
        avatar: None,
        member_count: 0,
        active_member_count: 0,
        history: matrix_core::HistoryVisibility::Shared,
        notifications: NotificationMode::AllMessages,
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

fn with_rooms(s: &mut State, id: &AccountId, rooms: &[&str], spaces: Vec<SpaceSummary>) {
    apply(s, Event::AccountAdded(account(id.as_str())));
    let list = RoomList { rooms: rooms.iter().map(|r| room(r)).collect(), spaces, invitations: Vec::new() };
    apply(s, Event::RoomsUpdated { account: id.clone(), list });
}

fn drain(commands: &mut DetachedCommands) -> Vec<(RequestId, Command)> {
    std::iter::from_fn(|| commands.try_next()).collect()
}

/// Runs step 1 against a server offering `methods`, returning the commands sent after discovery.
fn discover(s: &mut State, commands: &mut DetachedCommands, oauth: bool, password: bool) -> Vec<Command> {
    s.submit_server();
    let (request, _) = commands.try_next().unwrap();
    let homeserver = Homeserver {
        server_name: Some("example.org".into()),
        url: "https://matrix.example.org/".into(),
        methods: LoginMethods { oauth, password, create_account: false, qr: false },
    };
    apply(s, Event::HomeserverDiscovered { request, homeserver });
    drain(commands).into_iter().map(|(_, c)| c).collect()
}

fn fill_password(s: &mut State) {
    s.sign_in.username = TextEdit::new("alice");
    s.sign_in.password = TextEdit::new("secret").secure();
}

fn notification(room_id: &str) -> Notification {
    Notification {
        account: AccountId::new("@a:example.org"),
        room_id: room_id.into(),
        room_name: "general".into(),
        one_to_one: false,
        event_id: "$1".into(),
        sender_name: "Grace".into(),
        sender_id: "@grace:example.org".into(),
        sender_avatar: None,
        kind: matrix_core::NotificationKind::Text,
        body: "hi".into(),
        thread_root: None,
        sent_ms: 0,
    }
}

fn recording_state() -> (State, Arc<Mutex<crate::platform::Recorded>>) {
    let (s, posted, _) = recording_with_commands();
    (s, posted)
}

/// A state whose notifications are kept, signed in with rooms `!one:x` (open) and `!two:x`,
/// and the commands it sends from here on.
fn recording_with_commands() -> (State, Arc<Mutex<crate::platform::Recorded>>, DetachedCommands) {
    let (shell, posted) = Shell::recording();
    let (engine, mut commands) = EngineHandle::detached();
    let mut s = State::new(engine, shell, Settings::fixed_english());
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    // Opening the room takes back any notification left for it from before: not under test.
    posted.lock().unwrap().withdrawn.clear();
    (s, posted, commands)
}

#[test]
fn a_new_state_should_ask_to_sign_in() {
    let (s, _) = state();
    assert_eq!(s.screen(), Screen::SignIn);
}

#[test]
fn the_first_account_should_become_active() {
    let (mut s, _) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    assert_eq!(s.nav.account, Some(AccountId::new("@a:example.org")));
}

#[test]
fn a_restored_account_should_not_steal_focus_from_the_active_one() {
    let (mut s, _) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));
    assert_eq!(s.nav.account, Some(AccountId::new("@a:example.org")));
}

#[test]
fn restarting_should_open_the_last_used_account_even_when_it_restores_last() {
    let (mut s, _) = state();
    let first = AccountId::new("@a:example.org");
    let last = AccountId::new("@b:example.org");
    apply(&mut s, Event::AccountAdded(account(first.as_str())));
    apply(&mut s, Event::AccountAdded(account(last.as_str())));
    s.select_account(&last);

    let mut restarted = State::new(EngineHandle::detached().0, Shell::headless(), s.settings.clone());
    apply(&mut restarted, Event::Restoring(vec![first.clone(), last.clone()]));
    apply(&mut restarted, Event::AccountAdded(account(first.as_str())));
    apply(&mut restarted, Event::AccountAdded(account(last.as_str())));

    assert_eq!(restarted.nav.account, Some(last));
}

#[test]
fn other_accounts_restoring_first_should_wait_for_the_last_used_account() {
    let first = AccountId::new("@a:example.org");
    let last = AccountId::new("@b:example.org");
    let settings = Settings { last_account: Some(last.clone()), ..Settings::fixed_english() };
    let mut s = State::new(EngineHandle::detached().0, Shell::headless(), settings);
    apply(&mut s, Event::Restoring(vec![first.clone(), last.clone()]));
    apply(&mut s, Event::AccountAdded(account(first.as_str())));

    assert_eq!((s.screen(), s.settings.last_account), (Screen::Restoring, Some(last)));
}

#[test]
fn the_last_used_account_restoring_first_should_keep_focus() {
    let first = AccountId::new("@a:example.org");
    let last = AccountId::new("@b:example.org");
    let settings = Settings { last_account: Some(last.clone()), ..Settings::fixed_english() };
    let mut s = State::new(EngineHandle::detached().0, Shell::headless(), settings);
    apply(&mut s, Event::Restoring(vec![first.clone(), last.clone()]));
    apply(&mut s, Event::AccountAdded(account(last.as_str())));
    apply(&mut s, Event::AccountAdded(account(first.as_str())));

    assert_eq!(s.nav.account, Some(last));
}

#[test]
fn a_missing_last_used_account_should_fall_back_to_another() {
    let settings = Settings { last_account: Some(AccountId::new("@gone:example.org")), ..Settings::fixed_english() };
    let mut s = State::new(EngineHandle::detached().0, Shell::headless(), settings);
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::Restoring(vec![id.clone()]));
    apply(&mut s, Event::AccountAdded(account(id.as_str())));

    assert_eq!((s.screen(), s.settings.last_account), (Screen::Chat, Some(id)));
}

#[test]
fn a_last_used_account_that_fails_to_restore_should_fall_back_to_another() {
    let last = AccountId::new("@b:example.org");
    let settings = Settings { last_account: Some(last.clone()), ..Settings::fixed_english() };
    let mut s = State::new(EngineHandle::detached().0, Shell::headless(), settings);
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::Restoring(vec![id.clone(), last.clone()]));
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    apply(&mut s, Event::AccountError { account: last, error: "unavailable".into() });

    assert_eq!((s.screen(), s.settings.last_account), (Screen::Chat, Some(id)));
}

#[test]
fn selecting_an_account_during_restore_should_override_the_saved_choice() {
    let last = AccountId::new("@b:example.org");
    let settings = Settings { last_account: Some(last.clone()), ..Settings::fixed_english() };
    let mut s = State::new(EngineHandle::detached().0, Shell::headless(), settings);
    let selected = AccountId::new("@a:example.org");
    apply(&mut s, Event::Restoring(vec![selected.clone(), last.clone()]));
    apply(&mut s, Event::AccountAdded(account(selected.as_str())));
    s.select_account(&selected);
    apply(&mut s, Event::AccountAdded(account(last.as_str())));

    assert_eq!(s.nav.account, Some(selected));
}

#[test]
fn removing_the_active_account_should_remember_its_replacement() {
    let (mut s, _) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));
    apply(&mut s, Event::AccountRemoved(AccountId::new("@a:example.org")));

    assert_eq!(s.settings.last_account, Some(AccountId::new("@b:example.org")));
}

#[test]
fn closing_the_sign_in_modal_should_cancel_its_pending_request() {
    let (mut s, mut commands) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    s.start_adding_account();
    s.submit_server();
    let (request, _) = commands.try_next().unwrap();
    s.close_modal();

    assert!(matches!(commands.try_next(), Some((_, Command::Cancel(cancelled))) if cancelled == request));
}

#[test]
fn an_incoming_dialog_during_sign_in_should_still_select_the_added_account() {
    let (mut s, mut commands) = state();
    let current = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(current.as_str())));
    s.start_adding_account();
    discover(&mut s, &mut commands, true, false);
    apply(&mut s, Event::SessionEnded { account: current, kept: true });
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));

    assert_eq!(s.nav.account, Some(AccountId::new("@b:example.org")));
}

#[test]
fn signing_in_from_the_modal_should_close_it_and_remember_the_new_account() {
    let (mut s, mut commands) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    s.start_adding_account();
    discover(&mut s, &mut commands, false, true);
    fill_password(&mut s);
    s.submit_password();
    let (request, _) = commands.try_next().unwrap();
    let added = AccountId::new("@b:example.org");
    apply(&mut s, Event::AccountAdded(account(added.as_str())));
    apply(&mut s, Event::Finished { request, result: Ok(()) });

    assert!(s.modal.is_none() && s.settings.last_account == Some(added));
}

#[test]
fn a_sign_in_finishing_after_cancel_should_not_change_the_account_on_screen() {
    let (mut s, mut commands) = state();
    let current = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(current.as_str())));
    s.start_adding_account();
    discover(&mut s, &mut commands, true, false);
    s.close_modal();
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));

    assert_eq!(s.nav.account, Some(current));
}

#[test]
fn the_last_account_leaving_should_continue_sign_in_full_screen() {
    let (mut s, _) = state();
    let current = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(current.as_str())));
    apply(&mut s, Event::SessionEnded { account: current.clone(), kept: false });
    s.sign_in_again();
    let request = s.sign_in.pending().expect("discovery under way");
    apply(&mut s, Event::AccountRemoved(current));

    assert!(s.modal.is_none() && s.screen() == Screen::SignIn && s.sign_in.pending() == Some(request));
}

#[test]
fn a_restoring_account_should_not_replace_the_account_behind_sign_in() {
    let current = AccountId::new("@a:example.org");
    let other = AccountId::new("@b:example.org");
    let settings = Settings { last_account: Some(current.clone()), ..Settings::fixed_english() };
    let mut s = State::new(EngineHandle::detached().0, Shell::headless(), settings);
    apply(&mut s, Event::Restoring(vec![current.clone(), other.clone()]));
    apply(&mut s, Event::AccountAdded(account(current.as_str())));
    s.start_adding_account();
    apply(&mut s, Event::AccountAdded(account(other.as_str())));

    assert_eq!((s.nav.account, s.settings.last_account), (Some(current.clone()), Some(current)));
}

#[test]
fn no_room_should_open_by_itself() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    assert_eq!(s.active_room_id(), None);
}

#[test]
fn selecting_a_space_should_show_its_overview() {
    let (mut s, _) = state();
    let space = SpaceSummary {
        room_id: "!space:x".into(),
        name: "Space".into(),
        avatar: None,
        can_add_rooms: true,
        can_rename: true,
        can_change_settings: true,
        children: vec!["!two:x".into()],
        members: Vec::new(),
    };
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], vec![space]);
    s.select_room("!one:x");
    s.select_scope(Scope::Space("!space:x".into()));
    assert_eq!(s.active_room_id(), None);
}

#[test]
fn submitting_a_server_should_discover_it() {
    let (mut s, mut commands) = state();
    s.submit_server();
    assert!(matches!(commands.try_next(), Some((_, Command::Discover { server })) if server == "matrix.org"));
}

#[test]
fn a_matrix_id_should_discover_its_server_and_fill_in_the_username() {
    let (mut s, mut commands) = state();
    s.sign_in.homeserver = TextEdit::new("@alice:example.org");
    s.submit_server();
    let discovered = matches!(commands.try_next(), Some((_, Command::Discover { server })) if server == "example.org");
    assert!(discovered && s.sign_in.username.text == "alice");
}

#[test]
fn an_oauth_server_should_go_straight_to_the_browser() {
    let (mut s, mut commands) = state();
    let sent = discover(&mut s, &mut commands, true, true);
    assert!(
        matches!(&sent[..], [Command::LoginOAuth { homeserver, resume: None, create: false }] if homeserver == "https://matrix.example.org/")
    );
}

#[test]
fn a_password_server_should_ask_for_username_and_password() {
    let (mut s, mut commands) = state();
    discover(&mut s, &mut commands, false, true);
    assert!(matches!(s.sign_in.step, SignInStep::Password { submitting: None, .. }));
}

#[test]
fn a_server_without_known_methods_should_stay_on_step_one_with_an_error() {
    let (mut s, mut commands) = state();
    discover(&mut s, &mut commands, false, false);
    assert!(matches!(s.sign_in.step, SignInStep::Server { error: Some(_) }));
}

#[test]
fn a_password_sign_in_should_log_in_at_the_discovered_url() {
    let (mut s, mut commands) = state();
    discover(&mut s, &mut commands, false, true);
    fill_password(&mut s);
    s.submit_password();
    assert!(matches!(
        commands.try_next(),
        Some((_, Command::Login(login))) if login.username == "alice" && login.homeserver == "https://matrix.example.org/"
    ));
}

#[test]
fn a_failed_password_sign_in_should_show_its_error_on_step_two() {
    let (mut s, mut commands) = state();
    discover(&mut s, &mut commands, false, true);
    fill_password(&mut s);
    s.submit_password();
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("wrong password".into()) });
    assert!(matches!(s.sign_in.step, SignInStep::Password { .. }) && s.sign_in.error() == Some("wrong password"));
}

#[test]
fn a_browser_sign_in_should_remember_the_url_to_reopen() {
    let (mut s, mut commands) = state();
    s.submit_server();
    let (discovery, _) = commands.try_next().unwrap();
    let homeserver = Homeserver {
        server_name: None,
        url: "https://hs/".into(),
        methods: LoginMethods { oauth: true, password: false, create_account: false, qr: false },
    };
    apply(&mut s, Event::HomeserverDiscovered { request: discovery, homeserver });
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::OpenUrl { request, url: "https://auth.example.org/authorize".into() });
    assert!(matches!(&s.sign_in.step, SignInStep::Browser { url: Some(url), .. } if url.contains("authorize")));
}

#[test]
fn switching_to_the_password_should_cancel_the_browser_sign_in() {
    let (mut s, mut commands) = state();
    discover(&mut s, &mut commands, true, true);
    s.use_password();
    let cancelled = drain(&mut commands).into_iter().any(|(_, c)| matches!(c, Command::Cancel(_)));
    assert!(cancelled && matches!(s.sign_in.step, SignInStep::Password { .. }));
}

#[test]
fn changing_the_server_should_return_to_step_one() {
    let (mut s, mut commands) = state();
    discover(&mut s, &mut commands, true, false);
    s.change_server();
    assert!(matches!(s.sign_in.step, SignInStep::Server { .. }));
}

#[test]
fn removing_the_active_account_should_switch_to_another() {
    let (mut s, _) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));
    apply(&mut s, Event::AccountRemoved(AccountId::new("@a:example.org")));
    assert_eq!(s.nav.account, Some(AccountId::new("@b:example.org")));
}

#[test]
fn signing_out_should_send_a_logout_for_that_account() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    s.sign_out(&id);
    assert!(matches!(commands.try_next(), Some((_, Command::Logout(sent))) if sent == id));
}

#[test]
fn opening_a_room_should_clear_its_unread_count() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!two:x");
    assert_eq!(s.accounts.get(&id).unwrap().room("!two:x").unwrap().unread, 0);
}

#[test]
fn a_direct_message_should_not_restore_another_rooms_old_unread_count() {
    let (mut s, _) = state();
    let account = AccountId::new("@a:example.org");
    let sender = "@mario:example.org";
    let group = RoomSummary { activity_ms: Some(10), latest_event_id: Some("$old".into()), ..room("!group:x") };
    let chat = RoomSummary { kind: RoomKind::Direct, unread: 0, dm_users: vec![sender.into()], ..room("!direct:x") };
    with_summaries(&mut s, &account, vec![group.clone(), chat.clone()]);
    apply(
        &mut s,
        Event::LatestMessage {
            account: account.clone(),
            room_id: group.room_id.clone(),
            message: Box::new(Message { event_id: "$old".into(), sender_id: sender.into(), ..Message::default() }),
        },
    );
    s.select_room("!group:x");
    s.show_overview();

    apply(
        &mut s,
        Event::LatestMessage {
            account: account.clone(),
            room_id: chat.room_id.clone(),
            message: Box::new(Message { event_id: "$dm".into(), sender_id: sender.into(), ..Message::default() }),
        },
    );
    let incoming = RoomSummary { unread: 1, activity_ms: Some(20), latest_event_id: Some("$dm".into()), ..chat };
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: account.clone(),
            list: RoomList { rooms: vec![group, incoming], ..Default::default() },
        },
    );

    let data = s.accounts.get(&account).unwrap();
    assert!(wants_attention(data.room("!direct:x").unwrap()));
    assert!(!wants_attention(data.room("!group:x").unwrap()));
}

#[test]
fn a_new_message_at_the_same_time_should_bring_back_the_rooms_unread_count() {
    let (mut s, _) = state();
    let account = AccountId::new("@a:example.org");
    let group = RoomSummary { activity_ms: Some(10), latest_event_id: Some("$old".into()), ..room("!group:x") };
    with_summaries(&mut s, &account, vec![group.clone()]);
    s.select_room("!group:x");
    s.show_overview();

    let next = RoomSummary { latest_event_id: Some("$new".into()), ..group };
    apply(
        &mut s,
        Event::RoomsUpdated { account: account.clone(), list: RoomList { rooms: vec![next], ..Default::default() } },
    );
    assert!(wants_attention(s.accounts.get(&account).unwrap().room("!group:x").unwrap()));
}

#[test]
fn a_confirmed_read_should_let_a_later_unread_count_through() {
    let (mut s, _) = state();
    let account = AccountId::new("@a:example.org");
    let group = room("!group:x");
    with_summaries(&mut s, &account, vec![group.clone()]);
    s.select_room("!group:x");
    s.show_overview();

    for summary in [RoomSummary { unread: 0, ..group.clone() }, group] {
        apply(
            &mut s,
            Event::RoomsUpdated {
                account: account.clone(),
                list: RoomList { rooms: vec![summary], ..Default::default() },
            },
        );
    }
    assert!(wants_attention(s.accounts.get(&account).unwrap().room("!group:x").unwrap()));
}

#[test]
fn sending_should_send_text_and_each_attachment_to_the_open_room() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.composer.edit.insert("hi");
    s.files_picked(
        PickFor::Attachments {
            target: ComposerTarget::Room,
            account: AccountId::new("@a:example.org"),
            key: TimelineKey::room("!one:x"),
        },
        &[PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.png")],
    );
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let sent: Vec<_> = drain(&mut commands).into_iter().map(|(_, c)| c).collect();
    assert!(matches!(
        &sent[..],
        [
            Command::Send { message: Outgoing::Text { .. }, .. },
            Command::Send { message: Outgoing::File(_), .. },
            Command::Send { message: Outgoing::File(_), .. },
        ]
    ));
}

#[test]
fn muting_a_room_should_update_it_at_once_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.set_notification_mode("!one:x", Some(NotificationMode::Mute));
    let told = drain(&mut commands)
        .into_iter()
        .any(|(_, c)| matches!(c, Command::SetNotificationMode { mode: Some(NotificationMode::Mute), .. }));
    assert!(told && s.accounts.get(&id).unwrap().room("!one:x").unwrap().notifications == NotificationMode::Mute);
}

#[test]
fn a_notification_for_another_room_should_be_shown() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(notification("!two:x")));
    burst_over(&mut s);
    assert_eq!(posted.lock().unwrap().posted[0].title, "Grace in general");
}

#[test]
fn a_one_to_one_notification_should_use_the_senders_name() {
    let (mut s, posted) = recording_state();
    let notification = Notification { one_to_one: true, room_name: "Grace, Ada".into(), ..notification("!two:x") };
    apply(&mut s, Event::Notification(notification));
    burst_over(&mut s);
    assert_eq!(posted.lock().unwrap().posted[0].title, "Grace");
}

#[test]
fn a_notification_for_the_room_being_read_should_be_skipped() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(notification("!one:x")));
    assert!(posted.lock().unwrap().posted.is_empty());
}

#[test]
fn a_notification_for_the_room_being_read_should_be_skipped_for_another_account_in_it() {
    let (mut s, posted) = recording_state();
    let other = AccountId::new("@b:example.org");
    with_rooms(&mut s, &other, &["!one:x"], Vec::new());
    apply(&mut s, Event::Notification(Notification { account: other, ..notification("!one:x") }));
    burst_over(&mut s);
    assert!(posted.lock().unwrap().posted.is_empty());
}

#[test]
fn a_notification_for_the_open_room_should_be_shown_when_the_window_is_in_the_background() {
    let (mut s, posted) = recording_state();
    s.window_focused = false;
    apply(&mut s, Event::Notification(notification("!one:x")));
    burst_over(&mut s);
    assert_eq!(posted.lock().unwrap().posted.len(), 1);
}

// ----- system notifications: one per conversation ---------------------------------------------

/// Posts the notifications whose burst is over, as the next frame after it would.
fn burst_over(s: &mut State) {
    s.post_overdue_toasts(std::time::Instant::now() + notifications::HeldToasts::BURST, &mut Tx::default());
}

/// A message `body` in `room_id`, the event `event_id`.
fn message_in(room_id: &str, event_id: &str, body: &str) -> Notification {
    Notification { event_id: event_id.into(), body: body.into(), ..notification(room_id) }
}

/// The rooms `!one:x` and `!two:x` again, `!two:x` with `unread` messages.
fn two_unread(s: &mut State, unread: u64) {
    let rooms = vec![room("!one:x"), RoomSummary { unread, ..room("!two:x") }];
    let list = RoomList { rooms, spaces: Vec::new(), invitations: Vec::new() };
    apply(s, Event::RoomsUpdated { account: AccountId::new("@a:example.org"), list });
}

#[test]
fn messages_that_come_together_should_post_one_notification() {
    let (mut s, posted) = recording_state();
    for (event, body) in [("$1", "lunch?"), ("$2", "at noon"), ("$3", "the usual place")] {
        apply(&mut s, Event::Notification(message_in("!two:x", event, body)));
    }
    let early = posted.lock().unwrap().posted.len();
    burst_over(&mut s);
    let recorded = posted.lock().unwrap();
    let toast = &recorded.posted[0];
    assert_eq!(
        (early, recorded.posted.len(), toast.title.as_str(), toast.body.as_str()),
        (0, 1, "general", "Grace: lunch?\nGrace: at noon\nGrace: the usual place")
    );
}

#[test]
fn messages_in_a_one_to_one_chat_should_list_under_the_senders_name() {
    let (mut s, posted) = recording_state();
    for (event, body) in [("$1", "lunch?"), ("$2", "at noon")] {
        let message = Notification { one_to_one: true, ..message_in("!two:x", event, body) };
        apply(&mut s, Event::Notification(message));
    }
    burst_over(&mut s);
    let last = posted.lock().unwrap().posted.last().cloned().unwrap();
    assert_eq!((last.title.as_str(), last.body.as_str()), ("Grace", "lunch?\nat noon"));
}

#[test]
fn media_in_a_conversations_notification_should_name_its_sender_once() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "look")));
    let image = Notification { kind: matrix_core::NotificationKind::Image, ..message_in("!two:x", "$2", "") };
    apply(&mut s, Event::Notification(image));
    let captioned =
        Notification { kind: matrix_core::NotificationKind::Image, ..message_in("!two:x", "$3", "the view") };
    apply(&mut s, Event::Notification(captioned));
    burst_over(&mut s);
    let last = posted.lock().unwrap().posted.last().cloned().unwrap();
    assert_eq!(last.body, "Grace: look\nGrace sent an image\nGrace: the view");
}

#[test]
fn a_conversations_notification_should_show_only_its_newest_messages() {
    let (mut s, posted) = recording_state();
    for n in 1..=7 {
        apply(&mut s, Event::Notification(message_in("!two:x", &format!("${n}"), &n.to_string())));
    }
    burst_over(&mut s);
    let last = posted.lock().unwrap().posted.last().cloned().unwrap();
    assert_eq!(last.body, "Grace: 3\nGrace: 4\nGrace: 5\nGrace: 6\nGrace: 7");
}

#[test]
fn a_late_message_older_than_all_shown_should_not_post_the_same_notification_again() {
    let (mut s, posted) = recording_state();
    for n in 2..=6 {
        let message = Notification { sent_ms: n * 10, ..message_in("!two:x", &format!("${n}"), &n.to_string()) };
        apply(&mut s, Event::Notification(message));
    }
    burst_over(&mut s);
    let late = Notification { sent_ms: 10, ..message_in("!two:x", "$1", "1") };
    apply(&mut s, Event::Notification(late));
    burst_over(&mut s);
    assert_eq!(posted.lock().unwrap().posted.len(), 1);
}

#[test]
fn messages_in_two_conversations_should_each_have_their_own_notification() {
    let (mut s, posted) = recording_state();
    s.window_focused = false;
    apply(&mut s, Event::Notification(message_in("!one:x", "$1", "a")));
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "b")));
    burst_over(&mut s);
    let recorded = posted.lock().unwrap();
    assert_ne!(recorded.posted[0].id, recorded.posted[1].id);
    assert_eq!(recorded.posted[1].body, "b");
}

#[test]
fn a_conversation_read_elsewhere_should_take_its_notification_back() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    two_unread(&mut s, 0);
    let recorded = posted.lock().unwrap();
    assert_eq!(recorded.withdrawn, [recorded.posted[0].id.clone()]);
}

#[test]
fn a_read_conversations_next_notification_should_start_afresh() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    two_unread(&mut s, 0);
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "at noon")));
    burst_over(&mut s);
    let last = posted.lock().unwrap().posted.last().cloned().unwrap();
    assert_eq!((last.title.as_str(), last.body.as_str()), ("Grace in general", "at noon"));
}

#[test]
fn a_count_behind_its_message_should_leave_the_notification_up() {
    let (mut s, posted) = recording_state();
    two_unread(&mut s, 0);
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    two_unread(&mut s, 0);
    assert!(posted.lock().unwrap().withdrawn.is_empty());
}

#[test]
fn a_message_waiting_for_its_picture_should_not_take_the_place_of_a_newer_one() {
    let (mut s, posted, mut commands) = recording_with_commands();
    let threaded = Notification { thread_root: Some("$root".into()), ..with_picture("!two:x") };
    apply(&mut s, Event::Notification(threaded));
    let request = picture_fetch(&mut commands).unwrap();
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "at noon")));
    s.toast_picture_loaded(request, Arc::from(&b"png"[..]));
    burst_over(&mut s);
    let recorded = posted.lock().unwrap();
    let kind = ToastKind::Message { event_id: "$2".into(), thread_root: None };
    assert_eq!((recorded.posted.len(), &recorded.posted[0].target.kind), (1, &kind));
}

#[test]
fn the_next_burst_should_take_the_earlier_notification_away_and_post_anew() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "at noon")));
    burst_over(&mut s);
    let recorded = posted.lock().unwrap();
    assert_eq!((recorded.posted.len(), recorded.withdrawn.clone()), (2, vec![recorded.posted[0].id.clone()]));
}

#[test]
fn a_message_that_waited_for_its_key_should_take_its_place_but_not_the_actions() {
    let (mut s, posted) = recording_state();
    let newer = Notification { sent_ms: 20, thread_root: Some("$b".into()), ..message_in("!two:x", "$2", "second") };
    let older = Notification { sent_ms: 10, thread_root: Some("$a".into()), ..message_in("!two:x", "$1", "first") };
    apply(&mut s, Event::Notification(newer));
    apply(&mut s, Event::Notification(older));
    burst_over(&mut s);
    let toast = posted.lock().unwrap().posted[0].clone();
    let kind = ToastKind::Message { event_id: "$2".into(), thread_root: Some("$b".into()) };
    assert_eq!((toast.body.as_str(), toast.target.kind), ("Grace: first\nGrace: second", kind));
}

#[test]
fn replying_to_a_notification_should_leave_a_newer_one_for_reading_to_take_back() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "at noon")));
    let target = posted.lock().unwrap().posted[0].target.clone();
    s.toast_action(target, ToastAction::Reply { text: "sure".into() });
    burst_over(&mut s);
    two_unread(&mut s, 5);
    two_unread(&mut s, 0);
    let recorded = posted.lock().unwrap();
    let bodies: Vec<_> = recorded.posted.iter().map(|toast| toast.body.as_str()).collect();
    assert_eq!((bodies, recorded.withdrawn.len()), (vec!["lunch?", "at noon"], 2));
}

#[test]
fn an_older_message_after_a_reply_should_be_what_the_next_notification_answers() {
    let (mut s, posted) = recording_state();
    let newer = Notification { sent_ms: 20, ..message_in("!two:x", "$2", "second") };
    apply(&mut s, Event::Notification(newer));
    burst_over(&mut s);
    let target = posted.lock().unwrap().posted[0].target.clone();
    s.toast_action(target, ToastAction::Reply { text: "ok".into() });
    let older = Notification { sent_ms: 10, thread_root: Some("$a".into()), ..message_in("!two:x", "$1", "first") };
    apply(&mut s, Event::Notification(older));
    burst_over(&mut s);
    let toast = posted.lock().unwrap().posted.last().cloned().unwrap();
    let kind = ToastKind::Message { event_id: "$1".into(), thread_root: Some("$a".into()) };
    assert_eq!((toast.body.as_str(), toast.target.kind), ("first", kind));
}

#[test]
fn opening_a_conversation_should_take_its_notification_back_at_once() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    s.select_room("!two:x");
    let recorded = posted.lock().unwrap();
    assert_eq!(recorded.withdrawn, [recorded.posted[0].id.clone()]);
}

#[test]
fn replying_to_a_notification_should_leave_a_message_it_didnt_show_to_post() {
    let (mut s, posted) = recording_state();
    let shown = Notification { sent_ms: 20, ..message_in("!two:x", "$2", "second") };
    apply(&mut s, Event::Notification(shown));
    burst_over(&mut s);
    let late = Notification { sent_ms: 10, thread_root: Some("$a".into()), ..message_in("!two:x", "$1", "first") };
    apply(&mut s, Event::Notification(late));
    let target = posted.lock().unwrap().posted[0].target.clone();
    s.toast_action(target, ToastAction::Reply { text: "ok".into() });
    burst_over(&mut s);
    let toast = posted.lock().unwrap().posted.last().cloned().unwrap();
    let kind = ToastKind::Message { event_id: "$1".into(), thread_root: Some("$a".into()) };
    assert_eq!((toast.body.as_str(), toast.target.kind), ("first", kind));
}

#[test]
fn a_waiting_notification_left_with_another_sender_should_not_show_the_first_ones_picture() {
    let (mut s, posted, mut commands) = recording_with_commands();
    let bob = MediaRef::opaque("bob.png");
    let fetched = |commands: &mut DetachedCommands| {
        drain(commands).into_iter().find_map(|(request, command)| match command {
            Command::FetchMedia { media, .. } if media == MediaRef::opaque("bob.png") => Some(request),
            _ => None,
        })
    };
    let shown = Notification { sent_ms: 20, sender_avatar: Some(bob), ..message_in("!two:x", "$2", "second") };
    apply(&mut s, Event::Notification(shown));
    s.toast_picture_loaded(fetched(&mut commands).unwrap(), Arc::from(&b"bob"[..]));
    burst_over(&mut s);
    let late = Notification { sent_ms: 10, ..with_picture("!two:x") };
    apply(&mut s, Event::Notification(late));
    s.toast_picture_loaded(fetched(&mut commands).unwrap(), Arc::from(&b"bob"[..]));
    let target = posted.lock().unwrap().posted[0].target.clone();
    s.toast_action(target, ToastAction::Reply { text: "ok".into() });
    burst_over(&mut s);
    let recorded = posted.lock().unwrap();
    assert_eq!((recorded.posted.len(), recorded.posted[1].picture.clone()), (2, None));
}

#[test]
fn opening_a_conversation_should_take_back_a_notification_left_from_before() {
    let (mut s, posted) = recording_state();
    s.select_room("!two:x");
    s.select_room("!one:x");
    s.select_room("!two:x");
    let id = notifications::message_toast_id(&AccountId::new("@a:example.org"), "!two:x");
    assert_eq!(posted.lock().unwrap().withdrawn, [id]);
}

#[test]
fn marking_a_conversation_read_should_drop_its_waiting_notification() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    s.set_unread("!two:x", false);
    burst_over(&mut s);
    assert!(posted.lock().unwrap().posted.is_empty());
}

#[test]
fn a_conversations_notification_should_picture_its_newest_messages_sender() {
    let (mut s, _, mut commands) = recording_with_commands();
    let bob = Some(MediaRef::opaque("bob.png"));
    let newer = Notification { sent_ms: 20, sender_avatar: bob.clone(), ..message_in("!two:x", "$2", "second") };
    let older = Notification { sent_ms: 10, ..with_picture("!two:x") };
    apply(&mut s, Event::Notification(newer));
    apply(&mut s, Event::Notification(older));
    let fetched: Vec<_> = drain(&mut commands)
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::FetchMedia { media, .. } => Some(media),
            _ => None,
        })
        .collect();
    assert_eq!(fetched.last().cloned(), bob);
}

#[test]
fn a_message_after_its_room_was_read_should_post_before_its_count_catches_up() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    s.accounts.mark_read(&AccountId::new("@a:example.org"), "!two:x");
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "at noon")));
    burst_over(&mut s);
    assert!(posted.lock().unwrap().posted.last().unwrap().body.ends_with("at noon"));
}

#[test]
fn acting_on_a_notification_should_start_its_conversation_afresh() {
    let (mut s, posted) = recording_state();
    s.window_focused = false;
    apply(&mut s, Event::Notification(message_in("!two:x", "$1", "lunch?")));
    burst_over(&mut s);
    let target = posted.lock().unwrap().posted[0].target.clone();
    s.toast_action(target, ToastAction::ComposeReply);
    s.select_room("!one:x");
    apply(&mut s, Event::Notification(message_in("!two:x", "$2", "at noon")));
    burst_over(&mut s);
    assert_eq!(posted.lock().unwrap().posted.last().unwrap().body, "at noon");
}

// ----- system notifications: wording, pictures, actions ---------------------------------------

fn worded(kind: matrix_core::NotificationKind, one_to_one: bool, body: &str) -> String {
    notifications::message_text(kind, one_to_one, "Grace", body)
}

#[test]
fn an_image_in_a_one_to_one_chat_should_say_it_was_sent() {
    assert_eq!(worded(matrix_core::NotificationKind::Image, true, ""), "Sent an image");
}

#[test]
fn an_image_in_a_group_should_name_who_sent_it() {
    assert_eq!(worded(matrix_core::NotificationKind::Image, false, ""), "Grace sent an image");
}

#[test]
fn a_captioned_image_should_show_its_caption() {
    assert_eq!(worded(matrix_core::NotificationKind::Image, false, "the view"), "the view");
}

#[test]
fn an_emote_should_follow_its_senders_name() {
    assert_eq!(worded(matrix_core::NotificationKind::Emote, true, "waves"), "Grace waves");
}

#[test]
fn a_poll_in_a_group_should_name_who_asks_and_what() {
    assert_eq!(worded(matrix_core::NotificationKind::Poll, false, "Lunch?"), "Grace started a poll: Lunch?");
}

#[test]
fn a_text_message_should_show_as_written() {
    assert_eq!(worded(matrix_core::NotificationKind::Text, false, "hi <3"), "hi <3");
}

#[test]
fn a_notification_should_carry_its_message_and_thread() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(Notification { thread_root: Some("$root".into()), ..notification("!two:x") }));
    burst_over(&mut s);
    let kind = ToastKind::Message { event_id: "$1".into(), thread_root: Some("$root".into()) };
    assert_eq!(posted.lock().unwrap().posted[0].target.kind, kind);
}

fn with_picture(room_id: &str) -> Notification {
    Notification { sender_avatar: Some(MediaRef::opaque("grace.png")), ..notification(room_id) }
}

/// The picture fetch a notification asked for.
fn picture_fetch(commands: &mut DetachedCommands) -> Option<RequestId> {
    drain(commands).into_iter().find_map(|(request, command)| match command {
        Command::FetchMedia { media, .. } if media == MediaRef::opaque("grace.png") => Some(request),
        _ => None,
    })
}

#[test]
fn a_notification_should_wait_for_its_senders_picture() {
    let (mut s, posted, mut commands) = recording_with_commands();
    apply(&mut s, Event::Notification(with_picture("!two:x")));
    let waited = posted.lock().unwrap().posted.is_empty();
    let request = picture_fetch(&mut commands).unwrap();
    let bytes: Arc<[u8]> = Arc::from(&b"png"[..]);
    let media = MediaRef::opaque("grace.png");
    apply(&mut s, Event::MediaLoaded { request, media, size: AVATAR_SIZE, bytes: bytes.clone() });
    burst_over(&mut s);
    assert!(waited && posted.lock().unwrap().posted[0].picture == Some(bytes));
}

#[test]
fn a_notification_whose_room_was_opened_while_its_picture_came_should_not_show() {
    let (mut s, posted, mut commands) = recording_with_commands();
    apply(&mut s, Event::Notification(with_picture("!two:x")));
    let request = picture_fetch(&mut commands).unwrap();
    s.select_room("!two:x");
    let (media, bytes) = (MediaRef::opaque("grace.png"), Arc::from(&b"png"[..]));
    apply(&mut s, Event::MediaLoaded { request, media, size: AVATAR_SIZE, bytes });
    burst_over(&mut s);
    assert!(posted.lock().unwrap().posted.is_empty());
}

#[test]
fn a_notification_whose_picture_fails_should_show_without_it() {
    let (mut s, posted, mut commands) = recording_with_commands();
    apply(&mut s, Event::Notification(with_picture("!two:x")));
    let request = picture_fetch(&mut commands).unwrap();
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    burst_over(&mut s);
    assert_eq!(posted.lock().unwrap().posted.iter().map(|toast| toast.picture.is_none()).collect::<Vec<_>>(), [true]);
}

#[test]
fn a_notification_whose_picture_is_slow_should_show_without_it() {
    let (mut s, posted) = recording_state();
    apply(&mut s, Event::Notification(with_picture("!two:x")));
    s.post_overdue_toasts(std::time::Instant::now() + notifications::HeldToasts::WAIT, &mut Tx::default());
    assert_eq!(posted.lock().unwrap().posted.len(), 1);
}

#[test]
fn a_picture_that_comes_after_its_notification_went_should_not_post_it_again() {
    let (mut s, posted, mut commands) = recording_with_commands();
    apply(&mut s, Event::Notification(with_picture("!two:x")));
    let request = picture_fetch(&mut commands).unwrap();
    s.post_overdue_toasts(std::time::Instant::now() + notifications::HeldToasts::WAIT, &mut Tx::default());
    let bytes: Arc<[u8]> = Arc::from(&b"png"[..]);
    apply(&mut s, Event::MediaLoaded { request, media: MediaRef::opaque("grace.png"), size: AVATAR_SIZE, bytes });
    assert_eq!(posted.lock().unwrap().posted.len(), 1);
}

#[test]
fn the_same_message_heard_by_two_accounts_should_notify_for_each() {
    let (mut s, posted) = recording_state();
    let other = AccountId::new("@b:example.org");
    with_rooms(&mut s, &other, &["!two:x"], Vec::new());
    apply(&mut s, Event::Notification(with_picture("!two:x")));
    apply(&mut s, Event::Notification(Notification { account: other, ..with_picture("!two:x") }));
    s.post_overdue_toasts(std::time::Instant::now() + notifications::HeldToasts::WAIT, &mut Tx::default());
    assert_eq!(posted.lock().unwrap().posted.len(), 2);
}

fn message_target(thread_root: Option<&str>) -> ToastTarget {
    ToastTarget {
        account: "@a:example.org".into(),
        room_id: "!two:x".into(),
        kind: ToastKind::Message { event_id: "$1".into(), thread_root: thread_root.map(str::to_owned) },
    }
}

/// Where each message sent went, and its words.
fn sent_texts(commands: &mut DetachedCommands) -> Vec<(TimelineKey, String)> {
    all_commands(commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::Send { key, reply_to: None, message: Outgoing::Text { body, .. }, .. } => Some((key, body)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_reply_from_a_notification_should_go_to_its_room() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    assert_eq!(sent_texts(&mut commands), [(TimelineKey::room("!two:x"), "on my way".into())]);
}

#[test]
fn a_reply_to_a_message_in_a_thread_should_join_the_thread() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(message_target(Some("$root")), ToastAction::Reply { text: "same".into() });
    assert_eq!(sent_texts(&mut commands), [(TimelineKey::thread("!two:x", "$root"), "same".into())]);
}

#[test]
fn replying_in_a_thread_from_a_notification_should_start_one_on_the_message() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(message_target(None), ToastAction::ReplyInThread { text: "about this".into() });
    assert_eq!(sent_texts(&mut commands), [(TimelineKey::thread("!two:x", "$1"), "about this".into())]);
}

/// A state with no account signed in yet, `@a:example.org` restoring: a reply launched the app.
fn launched_by_a_reply() -> (State, DetachedCommands, Arc<Mutex<crate::platform::Recorded>>) {
    let (shell, posted) = Shell::recording();
    let (engine, mut commands) = EngineHandle::detached();
    let mut s = State::new(engine, shell, Settings::fixed_english());
    apply(&mut s, Event::Restoring(vec![AccountId::new("@a:example.org")]));
    drain(&mut commands);
    (s, commands, posted)
}

#[test]
fn a_reply_that_launched_the_app_should_wait_for_its_account() {
    let (mut s, mut commands, _) = launched_by_a_reply();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    assert!(sent_texts(&mut commands).is_empty());
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    assert_eq!(sent_texts(&mut commands), [(TimelineKey::room("!two:x"), "on my way".into())]);
}

#[test]
fn a_reply_whose_account_could_not_be_signed_back_in_should_say_so_with_its_words() {
    let (mut s, mut commands, _) = launched_by_a_reply();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    apply(&mut s, Event::SessionEnded { account: AccountId::new("@a:example.org"), kept: true });
    assert!(sent_texts(&mut commands).is_empty());
    assert_eq!(s.notice.as_ref().map(|notice| notice.message.as_str()), Some("Not sent: on my way"));
}

#[test]
fn a_reply_whose_account_failed_to_sign_back_in_should_never_go_later() {
    let (mut s, mut commands, _) = launched_by_a_reply();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountError { account: id, error: "offline".into() });
    assert_eq!(s.notice.as_ref().map(|notice| notice.message.as_str()), Some("Not sent: on my way"));
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    assert!(sent_texts(&mut commands).is_empty());
}

#[test]
fn a_reply_for_an_account_signed_out_should_not_wait_for_a_later_sign_in() {
    let (mut s, mut commands, _) = launched_by_a_reply();
    apply(&mut s, Event::Restoring(Vec::new()));
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    assert_eq!(s.notice.as_ref().map(|notice| notice.message.as_str()), Some("Not sent: on my way"));
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    assert!(sent_texts(&mut commands).is_empty());
}

#[test]
fn a_reply_the_server_refused_should_say_so_with_its_words() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    let (request, _) = drain(&mut commands).pop().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("you left this room".into()) });
    assert_eq!(s.notice.as_ref().map(|notice| notice.message.as_str()), Some("Not sent: on my way"));
}

#[test]
fn a_reply_the_server_refused_should_say_so_in_a_notification_that_outlasts_the_notice() {
    let (mut s, posted, mut commands) = recording_with_commands();
    s.window_focused = false;
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    let (request, _) = drain(&mut commands).pop().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("you left this room".into()) });
    let posted = posted.lock().unwrap();
    let toast = posted.posted.last().unwrap();
    // On the message it answered: its Reply box offers to try again.
    assert_eq!((toast.body.as_str(), &toast.target), ("Not sent: on my way", &message_target(None)));
}

#[test]
fn a_failed_reply_should_say_so_in_a_notification_even_with_its_room_open() {
    let (mut s, posted, mut commands) = recording_with_commands();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    s.select_room("!two:x");
    let (request, _) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::Send { .. })).unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    let posted = posted.lock().unwrap();
    assert_eq!(posted.posted.last().map(|toast| toast.body.as_str()), Some("Not sent: on my way"));
}

#[test]
fn trying_a_failed_thread_reply_again_should_send_it_into_the_thread() {
    let (mut s, posted, mut commands) = recording_with_commands();
    s.window_focused = false;
    s.toast_action(message_target(None), ToastAction::ReplyInThread { text: "about this".into() });
    let (request, _) = drain(&mut commands).pop().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    let failed = posted.lock().unwrap().posted.last().unwrap().target.clone();
    s.toast_action(failed, ToastAction::Reply { text: "about this".into() });
    assert_eq!(sent_texts(&mut commands), [(TimelineKey::thread("!two:x", "$1"), "about this".into())]);
}

#[test]
fn the_same_words_failing_twice_should_each_keep_a_notification() {
    let (mut s, posted, mut commands) = recording_with_commands();
    s.window_focused = false;
    s.toast_action(message_target(None), ToastAction::Reply { text: "thanks".into() });
    s.toast_action(message_target(None), ToastAction::ReplyInThread { text: "thanks".into() });
    for (request, _) in drain(&mut commands) {
        apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    }
    let posted = posted.lock().unwrap();
    let ids: std::collections::HashSet<_> = posted.posted.iter().map(|toast| toast.id.as_str()).collect();
    assert_eq!(ids.len(), 2);
}

#[test]
fn each_reply_waiting_for_an_account_that_failed_should_say_so() {
    let (mut s, _, posted) = launched_by_a_reply();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    s.toast_action(message_target(None), ToastAction::Reply { text: "ten minutes".into() });
    apply(&mut s, Event::AccountError { account: AccountId::new("@a:example.org"), error: "offline".into() });
    let posted = posted.lock().unwrap();
    let bodies: Vec<_> = posted.posted.iter().map(|toast| toast.body.as_str()).collect();
    assert_eq!(bodies, ["Not sent: on my way", "Not sent: ten minutes"]);
}

#[test]
fn a_blank_reply_from_a_notification_should_send_nothing() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(message_target(None), ToastAction::Reply { text: "  ".into() });
    assert!(sent_texts(&mut commands).is_empty());
}

#[test]
fn a_reply_from_a_notification_should_leave_the_room_shown_alone() {
    let (mut s, _) = recording_state();
    s.toast_action(message_target(None), ToastAction::Reply { text: "on my way".into() });
    assert_eq!(s.active_room_id(), Some("!one:x"));
}

#[test]
fn the_reply_button_should_write_a_new_message_rather_than_finish_an_edit() {
    let (mut s, _) = state();
    with_own_message(&mut s);
    let mine = Message { event_id: "$mine".into(), ..own_message("helo") };
    s.composer.edit.focused = false;
    s.start_edit(ComposerTarget::Room, &mine, &mut Tx::default());
    s.composer.edit.insert("!");
    let target = ToastTarget { room_id: "!one:x".into(), ..message_target(None) };
    s.toast_action(target, ToastAction::ComposeReply);
    assert!(s.composer.editing.is_none() && s.composer.edit.focused);
    // Set aside, to come back as edits do.
    assert_eq!(s.set_aside.len(), 1);
}

#[test]
fn a_notification_should_leave_settings_and_the_account_under_them_alone() {
    let (mut s, _) = recording_state();
    s.open_settings();
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    // Settings may hold a step under way for the account they were opened over (a phone code).
    assert!(matches!(s.modal, Some(Modal::Settings(_))) && s.active_room_id() == Some("!one:x"));
}

#[test]
fn answering_from_a_notification_under_a_form_should_join_without_taking_the_user_elsewhere() {
    let (mut s, _, mut commands) = recording_with_commands();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!two:x"))));
    s.open_room_form(RoomForm::NewRoom { space: None });
    drain(&mut commands);
    s.toast_action(ring_target("!two:x"), ToastAction::Answer { video: false });
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::AnswerCall { room_id, .. } if room_id == "!two:x"))
    );
    assert!(matches!(s.modal, Some(Modal::RoomForm { .. })) && s.active_room_id() == Some("!one:x"));
}

#[test]
fn the_reply_button_should_close_saved_messages_over_the_room() {
    let (mut s, _) = recording_state();
    s.open_saved();
    assert!(s.modal.is_some());
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    assert!(s.modal.is_none() && s.composer.edit.focused);
}

#[test]
fn a_notification_should_not_take_the_user_elsewhere_under_a_form() {
    let (mut s, _) = recording_state();
    s.open_room_form(RoomForm::NewRoom { space: None });
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    s.toast_action(message_target(None), ToastAction::Open);
    // The form stays on what it was opened for: the room (and account) under it unchanged.
    assert!(matches!(s.modal, Some(Modal::RoomForm { .. })) && s.active_room_id() == Some("!one:x"));
}

#[test]
fn a_notification_should_leave_a_sign_in_under_way_alone() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.modal = Some(Modal::SignIn);
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    assert!(matches!(s.modal, Some(Modal::SignIn)) && s.active_room_id() == Some("!one:x"));
    assert!(all_commands(&mut commands).iter().all(|c| !matches!(c, Command::Cancel(_))));
}

#[test]
fn the_reply_button_should_close_a_preview_over_the_room() {
    let (mut s, _) = recording_state();
    let file = attachment("cat.png", matrix_core::AttachmentKind::Image);
    s.open_attachment(&TimelineKey::room("!one:x"), "$file", &file, &mut rune::Tx::default());
    assert!(s.preview.is_some());
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    assert!(s.preview.is_none() && s.active_room_id() == Some("!two:x"));
}

#[test]
fn the_reply_button_in_a_call_should_show_the_calls_chat() {
    let (mut s, _) = recording_state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!two:x", None))));
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    assert!(s.call.as_ref().is_some_and(|call| call.chat) && s.composer.edit.focused);
}

#[test]
fn a_notification_should_leave_a_voice_memo_being_recorded_alone() {
    let (mut s, _) = recording_state();
    let id = AccountId::new("@a:example.org");
    let recorder = crate::platform::sound::Recorder::Native(crate::platform::sound::NativeRecorder::failing("idle"));
    s.composer.voice = Some(VoiceMemo { recorder, timeline: (id, TimelineKey::room("!one:x")) });
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    assert!(s.composer.voice.is_some() && s.active_room_id() == Some("!one:x"));
}

#[test]
fn the_reply_button_should_open_the_room_ready_to_type() {
    let (mut s, _) = recording_state();
    s.toast_action(message_target(None), ToastAction::ComposeReply);
    assert!(s.active_room_id() == Some("!two:x") && s.composer.edit.focused && !s.thread_composer.edit.focused);
}

#[test]
fn the_reply_button_on_a_message_in_a_thread_should_open_the_thread() {
    let (mut s, _) = recording_state();
    s.toast_action(message_target(Some("$root")), ToastAction::ComposeReply);
    let thread = s.nav.threads.get(&AccountId::new("@a:example.org")).map(String::as_str);
    assert!(thread == Some("$root") && s.thread_composer.edit.focused);
}

#[test]
fn the_reply_in_thread_button_should_open_a_thread_on_the_message() {
    let (mut s, _) = recording_state();
    s.toast_action(message_target(None), ToastAction::ComposeInThread);
    let thread = s.nav.threads.get(&AccountId::new("@a:example.org")).map(String::as_str);
    assert!(s.active_room_id() == Some("!two:x") && thread == Some("$1") && s.thread_composer.edit.focused);
}

#[test]
fn clicking_a_notification_should_open_its_room() {
    let (mut s, _) = recording_state();
    s.toast_action(message_target(None), ToastAction::Open);
    assert_eq!(s.active_room_id(), Some("!two:x"));
}

fn ring_target(room_id: &str) -> ToastTarget {
    ToastTarget { account: "@a:example.org".into(), room_id: room_id.into(), kind: ToastKind::Call { video: true } }
}

#[test]
fn a_ring_in_the_background_should_notify_with_the_call() {
    let (mut s, posted) = recording_state();
    s.window_focused = false;
    apply(&mut s, Event::IncomingCall(Box::new(ring(&AccountId::new("@a:example.org"), "!two:x"))));
    assert_eq!(posted.lock().unwrap().posted[0].target.kind, ToastKind::Call { video: false });
}

#[test]
fn answering_from_a_notification_should_answer_the_call() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(ring_target("!two:x"), ToastAction::Answer { video: true });
    let answered = all_commands(&mut commands)
        .into_iter()
        .any(|c| matches!(c, Command::AnswerCall { room_id, video: true, .. } if room_id == "!two:x"));
    assert!(answered);
}

#[test]
fn declining_from_a_notification_should_decline_the_call() {
    let (mut s, _, mut commands) = recording_with_commands();
    s.toast_action(ring_target("!two:x"), ToastAction::Decline);
    let declined = all_commands(&mut commands)
        .into_iter()
        .any(|c| matches!(c, Command::DeclineCall { room_id, .. } if room_id == "!two:x"));
    assert!(declined && s.active_room_id() == Some("!one:x"));
}

#[test]
fn a_ring_that_ends_should_withdraw_its_notification() {
    let (mut s, posted) = recording_state();
    let id = AccountId::new("@a:example.org");
    s.window_focused = false;
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!two:x"))));
    apply(&mut s, Event::RingEnded { account: id, room_id: "!two:x".into() });
    let recorded = posted.lock().unwrap();
    assert_eq!(recorded.withdrawn, [recorded.posted[0].id.clone()]);
}

#[test]
fn answering_in_the_app_should_withdraw_the_rings_notification() {
    let (mut s, posted) = recording_state();
    let id = AccountId::new("@a:example.org");
    s.window_focused = false;
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!two:x"))));
    s.answer_call(&id, "!two:x", false);
    let recorded = posted.lock().unwrap();
    assert!(recorded.withdrawn.contains(&recorded.posted[0].id));
}

#[test]
fn a_ring_that_ends_while_its_picture_loads_should_never_notify() {
    let (mut s, posted) = recording_state();
    let id = AccountId::new("@a:example.org");
    s.window_focused = false;
    let mut ringing = ring(&id, "!two:x");
    ringing.caller.avatar = Some(MediaRef::opaque("b.png"));
    apply(&mut s, Event::IncomingCall(Box::new(ringing)));
    apply(&mut s, Event::RingEnded { account: id, room_id: "!two:x".into() });
    s.post_overdue_toasts(std::time::Instant::now() + notifications::HeldToasts::WAIT, &mut Tx::default());
    assert!(posted.lock().unwrap().posted.is_empty());
}

#[test]
fn the_taskbar_badge_should_count_unread_messages_in_every_account() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    with_rooms(&mut s, &AccountId::new("@b:example.org"), &["!three:x"], Vec::new());
    assert_eq!(s.shell.badge(), 6);
}

#[test]
fn opening_a_room_should_take_its_messages_off_the_taskbar_badge() {
    let (s, _) = recording_state();
    assert_eq!(s.shell.badge(), 2);
}

#[test]
fn a_muted_room_should_leave_the_taskbar_badge_alone() {
    let (mut s, _) = recording_state();
    s.set_notification_mode("!two:x", Some(NotificationMode::Mute));
    assert_eq!(s.shell.badge(), 0);
}

#[test]
fn the_jump_list_should_offer_the_rooms_opened_most() {
    let (mut s, _) = recording_state();
    s.select_room("!two:x");
    s.select_room("!two:x");
    let item = |room: &str| rune::JumpItem::new(room, matrix_core::permalinks::room_link(room, "@a:example.org"));
    let expected = rune::JumpList::new().category("Rooms", vec![item("!two:x"), item("!one:x")]);
    assert_eq!(s.shell.jump_list(), expected);
}

#[test]
fn a_room_two_accounts_share_should_show_once_in_the_jump_list_naming_neither() {
    let (mut s, _) = recording_state();
    let other = AccountId::new("@b:example.org");
    with_rooms(&mut s, &other, &["!one:x"], Vec::new());
    s.switch_account(&other);
    s.select_room("!one:x");
    // Named for neither account: the link opens whichever has the room open first.
    let item = rune::JumpItem::new("!one:x", matrix_core::permalinks::room_link("!one:x", "@b:example.org"));
    assert_eq!(s.shell.jump_list(), rune::JumpList::new().category("Rooms", vec![item]));
}

#[test]
fn signing_out_should_forget_the_rooms_opened_in_the_account() {
    let (mut s, _) = recording_state();
    apply(&mut s, Event::AccountRemoved(AccountId::new("@a:example.org")));
    assert_eq!(s.visits, Visits::default());
}

#[test]
fn the_jump_list_should_leave_out_rooms_no_longer_joined() {
    let (mut s, _) = recording_state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!two:x"], Vec::new());
    assert_eq!(s.shell.jump_list(), rune::JumpList::new());
}

#[test]
fn resetting_a_room_should_make_it_follow_the_account_default() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.set_notification_mode("!one:x", Some(NotificationMode::Mute));
    s.set_notification_mode("!one:x", None);
    let room = s.accounts.get(&id).unwrap().room("!one:x").unwrap();
    assert!(!room.custom_notifications && room.notifications == NotificationMode::AllMessages);
}

#[test]
fn changing_the_default_should_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.set_default_notifications(&id, NotificationMode::MentionsOnly);
    assert!(
        drain(&mut commands).into_iter().any(|(_, c)| matches!(
            c,
            Command::SetDefaultNotificationMode { mode: NotificationMode::MentionsOnly, .. }
        ))
    );
}

#[test]
fn choosing_a_status_should_show_it_at_once_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.toggle_popover(Popover::AccountSwitcher);
    s.set_status(&id, matrix_core::Status::Hidden);
    assert_eq!(s.accounts.get(&id).map(|a| a.status), Some(matrix_core::Status::Hidden));
    assert!(s.popover.is_none());
    assert!(matches!(&drain(&mut commands)[..], [(_, Command::SetStatus { status: matrix_core::Status::Hidden, .. })]));
}

#[test]
fn choosing_the_current_status_should_send_nothing() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status(&id, matrix_core::Status::Online);
    assert!(drain(&mut commands).is_empty());
}

#[test]
fn a_status_the_server_refused_should_show_the_previous_one_and_why() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status(&id, matrix_core::Status::Away);
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert_eq!(s.accounts.get(&id).map(|a| a.status), Some(matrix_core::Status::Online));
    assert!(s.notice.as_deref().is_some_and(|notice| notice.contains("offline")));
}

#[test]
fn a_late_failure_should_not_undo_a_status_chosen_since() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status(&id, matrix_core::Status::Away);
    let (away, _) = commands.try_next().unwrap();
    s.set_status(&id, matrix_core::Status::Hidden);
    apply(&mut s, Event::Finished { request: away, result: Err("offline".into()) });
    assert_eq!(s.accounts.get(&id).map(|a| a.status), Some(matrix_core::Status::Hidden));
}

#[test]
fn choices_that_all_fail_should_fall_back_to_the_saved_status() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status(&id, matrix_core::Status::Away);
    s.set_status(&id, matrix_core::Status::Hidden);
    for (request, _) in drain(&mut commands) {
        apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    }
    assert_eq!(s.accounts.get(&id).map(|a| a.status), Some(matrix_core::Status::Online));
}

#[test]
fn a_status_set_on_another_session_should_show_here() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    apply(&mut s, Event::Status { account: id.clone(), status: matrix_core::Status::Away });
    assert_eq!(s.accounts.get(&id).map(|a| a.status), Some(matrix_core::Status::Away));
}

/// What `user_id` shows on account `id`, as the state holds it.
fn shown(s: &State, id: &AccountId, user_id: &str) -> Option<matrix_core::PersonPresence> {
    s.accounts.get(id).and_then(|account| account.presence.get(user_id)).cloned()
}

fn person_presence(
    user_id: &str,
    presence: matrix_core::Presence,
    message: Option<&str>,
) -> matrix_core::PersonPresence {
    matrix_core::PersonPresence { user_id: user_id.into(), presence, status_message: message.map(Into::into) }
}

#[test]
fn writing_a_status_message_should_start_from_the_one_set() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("🌴 Away"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![me] });
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    assert_eq!((s.status_draft.as_ref(), s.status_edit.text.as_str()), (Some(&id), "Away"));
    assert_eq!(s.status_emoji.as_deref(), Some("🌴"), "the emoji is the field's button");
}

#[test]
fn saving_a_status_message_should_show_it_at_once_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    s.status_edit = rune::TextEdit::new("  🌴 On vacation ");
    s.save_status_message();
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), Some("🌴 On vacation"));
    assert!(s.popover.is_none() && s.status_draft.is_none());
    let sent = drain(&mut commands);
    assert!(matches!(&sent[..], [(_, Command::SetStatusMessage { message: Some(m), .. })] if m == "🌴 On vacation"));
}

#[test]
fn clearing_the_status_message_should_send_none() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("Out"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![me] });
    s.set_status_message(&id, "");
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), None);
    assert!(matches!(&drain(&mut commands)[..], [(_, Command::SetStatusMessage { message: None, .. })]));
}

#[test]
fn adding_a_deadline_should_send_an_unchanged_status_message() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("Out"));
    apply(&mut s, Event::Presence { account: id, people: vec![me] });
    s.edit_status_message();
    s.choose_status_expiry(StatusExpiry::Hour);
    let before = now_ms();
    s.save_status_message();
    let sent = drain(&mut commands);
    assert!(matches!(
        &sent[..],
        [(_, Command::SetStatusMessage { message: Some(message), clear_at_ms: Some(at), .. })]
            if message == "Out" && (before + 3_600_000..=now_ms() + 3_600_000).contains(at)
    ));
}

#[test]
fn a_deadline_that_passed_during_an_edit_should_not_clear_the_new_status_message() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.edit_status_message();
    s.status_edit.text = "In a meeting".into();
    s.status_expiry.choice = StatusExpiry::At(1);
    s.save_status_message();
    assert!(matches!(
        &drain(&mut commands)[..],
        [(_, Command::SetStatusMessage { message: Some(message), clear_at_ms: None, .. })] if message == "In a meeting"
    ));
}

#[test]
fn a_long_status_message_should_be_cut_at_the_longest_length() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status_message(&id, &"a".repeat(150));
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()).map(|m| m.chars().count()), Some(100));
}

#[test]
fn saving_the_status_message_already_set_should_send_nothing() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status_message(&id, "   ");
    assert!(drain(&mut commands).is_empty());
}

#[test]
fn a_status_message_the_server_refused_should_show_the_previous_one_and_why() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("Before"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![me] });
    s.set_status_message(&id, "After");
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), Some("Before"));
    assert!(s.notice.as_deref().is_some_and(|notice| notice.contains("offline")));
}

#[test]
fn status_messages_that_all_fail_should_fall_back_to_the_saved_one() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("Saved"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![me] });
    s.set_status_message(&id, "First");
    s.set_status_message(&id, "Second");
    for (request, _) in drain(&mut commands) {
        apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    }
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), Some("Saved"));
}

#[test]
fn an_earlier_save_reported_while_a_later_one_saves_should_not_replace_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status_message(&id, "A");
    s.set_status_message(&id, "B");
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("A"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![me] });
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), Some("B"));
    s.set_status_message(&id, "A");
    assert_eq!(drain(&mut commands).len(), 3, "choosing A again is saved again");
}

#[test]
fn an_earlier_save_failing_should_not_undo_a_later_choice() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status_message(&id, "A");
    s.set_status_message(&id, "B");
    s.set_status_message(&id, "A");
    let (first, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request: first, result: Err("offline".into()) });
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), Some("A"));
    assert_eq!(s.accounts.get(&id).and_then(|a| a.saving_status_message), drain(&mut commands).last().map(|(r, _)| *r));
}

#[test]
fn the_latest_save_finishing_should_show_the_message_as_reported() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status_message(&id, "Out");
    let (request, _) = commands.try_next().unwrap();
    let me = person_presence(id.as_str(), matrix_core::Presence::Online, Some("Out"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![me] });
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    let data = s.accounts.get(&id);
    assert_eq!(data.and_then(|a| a.status_message()), Some("Out"));
    assert!(data.is_some_and(|a| a.saving_status_message.is_none()));
}

#[test]
fn a_superseded_save_failing_should_show_no_notice() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.set_status_message(&id, "A");
    s.set_status_message(&id, "B");
    let (first, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request: first, result: Err("offline".into()) });
    assert!(s.notice.is_none());
}

#[test]
fn a_member_list_should_not_supply_the_users_own_status_message() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let mut me = read_member(id.as_str(), "A");
    me.presence = matrix_core::Presence::Online;
    me.status_message = Some("Stale".into());
    let members = matrix_core::Members { people: vec![me], complete: true, ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!r:x".into(), members });
    assert_eq!(s.accounts.get(&id).and_then(|a| a.status_message()), None);
}

#[test]
fn escape_while_writing_a_status_message_should_keep_the_account_menu_open() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    s.cancel_status_message();
    assert!(s.status_draft.is_none() && s.popover == Some(Popover::AccountSwitcher));
}

#[test]
fn reopening_the_account_menu_should_drop_a_half_written_status_message() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    s.toggle_popover(Popover::AccountSwitcher);
    s.toggle_popover(Popover::AccountSwitcher);
    assert!(s.status_draft.is_none());
}

#[test]
fn an_emoji_picked_for_the_status_message_should_start_it_and_return_to_writing() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    s.status_edit = rune::TextEdit::new("Back at 3");
    s.toggle_popover(Popover::Emoji(EmojiFor::StatusMessage));
    s.choose_emoji(EmojiFor::StatusMessage, "🕒");
    assert_eq!(s.popover, Some(Popover::AccountSwitcher));
    assert_eq!((s.status_draft.as_ref(), s.status_edit.text.as_str()), (Some(&id), "Back at 3"));
    assert_eq!(s.status_draft_message(), "🕒 Back at 3");
}

#[test]
fn reported_presence_should_replace_what_was_known() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let away = person_presence("@kai:x", matrix_core::Presence::Away, Some("🌴 Away"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![away] });
    let back = person_presence("@kai:x", matrix_core::Presence::Online, None);
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![back.clone()] });
    assert_eq!(shown(&s, &id, "@kai:x"), Some(back));
}

#[test]
fn a_member_list_should_not_overwrite_presence_the_engine_reported() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let reported = person_presence("@kai:x", matrix_core::Presence::Away, Some("🌴 Away"));
    apply(&mut s, Event::Presence { account: id.clone(), people: vec![reported.clone()] });
    let mut kai = read_member("@kai:x", "Kai");
    kai.presence = matrix_core::Presence::Online;
    let mut ana = read_member("@ana:x", "Ana");
    ana.presence = matrix_core::Presence::Offline;
    let members = matrix_core::Members { people: vec![kai, ana], complete: true, ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!r:x".into(), members });
    assert_eq!(shown(&s, &id, "@kai:x"), Some(reported));
    assert_eq!(shown(&s, &id, "@ana:x").map(|p| p.presence), Some(matrix_core::Presence::Offline));
}

#[test]
fn opening_settings_should_show_the_general_section_and_close_popovers() {
    let (mut s, _) = state();
    s.toggle_popover(Popover::AccountSwitcher);
    s.open_settings();
    assert!(s.popover.is_none() && s.modal == Some(Modal::Settings(SettingsSection::General)));
}

#[test]
fn leaving_a_room_should_wait_for_confirmation() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.ask_to_leave("!one:x");
    let asked = matches!(&s.modal, Some(Modal::Confirm(Confirm::LeaveRoom { room_id, .. })) if room_id == "!one:x");
    assert!(asked && drain(&mut commands).is_empty());
}

#[test]
fn confirming_should_leave_the_room_without_forgetting_it() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.ask_to_leave("!one:x");
    s.confirm();
    assert!(matches!(commands.try_next(), Some((_, Command::LeaveRoom { forget: false, .. }))));
}

#[test]
fn deleting_a_chat_should_leave_and_forget_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let chat = RoomSummary { kind: RoomKind::Direct, ..room("!dm:x") };
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id,
            list: RoomList { rooms: vec![chat], spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    drain(&mut commands);
    s.ask_to_leave("!dm:x");
    s.confirm();
    assert!(matches!(commands.try_next(), Some((_, Command::LeaveRoom { forget: true, .. }))));
}

#[test]
fn closing_the_confirmation_should_send_nothing() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.ask_to_leave("!one:x");
    s.close_modal();
    s.confirm();
    assert!(drain(&mut commands).is_empty());
}

#[test]
fn a_left_open_room_should_give_way_to_the_overview() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id,
            list: RoomList { rooms: vec![room("!two:x")], spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    assert_eq!(s.active_room_id(), None);
}

fn open_commands(commands: &mut DetachedCommands) -> Vec<Command> {
    drain(commands)
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| {
            matches!(c, Command::OpenTimeline { .. } | Command::CloseTimeline { .. } | Command::LoadOlder { .. })
        })
        .collect()
}

#[test]
fn opening_a_room_should_follow_its_timeline() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    assert!(
        matches!(&open_commands(&mut commands)[..], [Command::OpenTimeline { key, .. }] if *key == TimelineKey::room("!one:x"))
    );
}

#[test]
fn switching_rooms_should_close_the_previous_timeline() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.select_room("!two:x");
    assert!(matches!(
        &open_commands(&mut commands)[..],
        [Command::CloseTimeline { key: closed, .. }, Command::OpenTimeline { key: opened, .. }]
            if closed.room_id == "!one:x" && opened.room_id == "!two:x"
    ));
}

#[test]
fn the_overview_should_close_the_timeline() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.show_overview();
    assert!(matches!(&open_commands(&mut commands)[..], [Command::CloseTimeline { .. }]));
}

/// A state with `!one:x` open and its first page loaded.
fn scrolled_room() -> (State, DetachedCommands) {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    apply(&mut s, Event::HistoryLoaded { account: id, key: TimelineKey::room("!one:x"), reached_start: false });
    drain(&mut commands);
    (s, commands)
}

#[test]
fn scrolling_near_the_top_should_load_older_messages() {
    let (mut s, mut commands) = scrolled_room();
    s.near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    assert!(matches!(&open_commands(&mut commands)[..], [Command::LoadOlder { .. }]));
}

#[test]
fn the_room_logs_load_earlier_should_load_older_messages() {
    let (mut s, mut commands) = scrolled_room();
    s.load_earlier_log();
    assert!(matches!(&open_commands(&mut commands)[..], [Command::LoadOlder { key, .. }] if key.thread.is_none()));
}

#[test]
fn trying_a_timeline_that_failed_to_open_again_should_keep_the_room_log_open() {
    let (mut s, mut commands) = scrolled_room();
    s.show_side(SidePanel::Log);
    // A timeline that failed to open is no longer followed.
    s.open_timelines.clear();
    s.retry_history(&TimelineKey::room("!one:x"));
    assert_eq!(s.side, Some(SidePanel::Log));
    assert!(matches!(&open_commands(&mut commands)[..], [Command::OpenTimeline { .. }]));
}

#[test]
fn another_room_should_close_the_room_log() {
    let (mut s, _commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.show_side(SidePanel::Log);
    s.select_room("!two:x");
    assert_eq!(s.side, None);
}

#[test]
fn the_room_logs_load_earlier_should_not_ask_twice_while_a_page_is_on_its_way() {
    let (mut s, mut commands) = scrolled_room();
    s.load_earlier_log();
    s.load_earlier_log();
    assert_eq!(open_commands(&mut commands).len(), 1);
}

#[test]
fn a_page_in_flight_should_not_be_requested_twice() {
    let (mut s, mut commands) = scrolled_room();
    s.near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    s.near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    assert_eq!(open_commands(&mut commands).len(), 1);
}

#[test]
fn nothing_more_should_load_once_the_start_is_reached() {
    let (mut s, mut commands) = scrolled_room();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::HistoryLoaded { account: id, key: TimelineKey::room("!one:x"), reached_start: true });
    s.near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    assert!(open_commands(&mut commands).is_empty());
}

#[test]
fn a_failed_page_should_not_load_again_until_retried() {
    let (mut s, mut commands) = scrolled_room();
    s.near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::LoadOlder { .. }))
        .expect("a page asked for");
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    s.near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    assert!(open_commands(&mut commands).is_empty());
    s.retry_history(&TimelineKey::room("!one:x"));
    assert!(matches!(&open_commands(&mut commands)[..], [Command::LoadOlder { .. }]));
}

#[test]
fn a_failed_first_page_should_show_its_error() {
    let (mut s, _) = scrolled_room();
    let (id, key) = (AccountId::new("@a:example.org"), TimelineKey::room("!one:x"));
    apply(&mut s, Event::HistoryFailed { account: id.clone(), key: key.clone(), error: "offline".into() });
    let timeline = s.accounts.timeline_mut(&id, &key).unwrap();
    assert_eq!(timeline.history_error.as_deref(), Some("offline"));
    assert!(!timeline.loading);
}

#[test]
fn a_timeline_that_failed_to_open_should_open_again_on_retry() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!one:x");
    let request = drain(&mut commands)
        .into_iter()
        .find_map(|(request, command)| matches!(command, Command::OpenTimeline { .. }).then_some(request))
        .unwrap();
    apply(&mut s, Event::Finished { request, result: Err("timeline closed".into()) });
    s.retry_history(&TimelineKey::room("!one:x"));
    assert!(matches!(&open_commands(&mut commands)[..], [Command::OpenTimeline { .. }]));
}

#[test]
fn an_opened_timeline_should_keep_loading_until_its_first_page_arrives() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs: Vec::new() });
    drain(&mut commands);
    s.show_overview();
    s.select_room("!one:x");
    let request = drain(&mut commands)
        .into_iter()
        .find_map(|(request, command)| matches!(command, Command::OpenTimeline { .. }).then_some(request))
        .unwrap();
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(s.accounts.timeline_mut(&id, &key).unwrap().loading);
    apply(&mut s, Event::HistoryLoaded { account: id.clone(), key: key.clone(), reached_start: false });
    assert!(!s.accounts.timeline_mut(&id, &key).unwrap().loading);
}

#[test]
fn opening_a_thread_should_show_its_root_at_once() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let root = matrix_core::TimelineEntry {
        id: "root".into(),
        kind: matrix_core::EntryKind::Message(Box::new(Message { event_id: "$root".into(), ..Message::default() })),
    };
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![root])];
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs });
    s.open_thread("$root");
    let thread = s.accounts.timeline_mut(&id, &TimelineKey::thread("!one:x", "$root")).unwrap();
    assert_eq!(thread.messages().next().map(|m| m.event_id.as_str()), Some("$root"));
}

fn message_from(event_id: &str, sender: &str, name: &str, avatar: Option<&str>) -> matrix_core::TimelineEntry {
    let message = Message {
        event_id: event_id.into(),
        sender_id: sender.into(),
        sender_name: name.into(),
        sender_avatar: avatar.map(MediaRef::opaque),
        ..Message::default()
    };
    matrix_core::TimelineEntry { id: event_id.into(), kind: matrix_core::EntryKind::Message(Box::new(message)) }
}

/// A room whose timeline holds Grace's root, named and pictured, with its thread open.
fn thread_beside_room(s: &mut State) -> (AccountId, TimelineKey) {
    let id = AccountId::new("@a:example.org");
    with_rooms(s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let root = message_from("$root", "@grace:x", "Grace", Some("mxc://x/grace"));
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![root])];
    apply(s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs });
    s.open_thread("$root");
    (id, TimelineKey::thread("!one:x", "$root"))
}

/// Opens the thread of `$root` (one unread reply) in a focused window, whose reply `$r1` then
/// arrives and is shown once the opening read is through: the request reading `$r1`.
fn read_thread(s: &mut State, commands: &mut DetachedCommands, id: &AccountId) -> RequestId {
    with_rooms(s, id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let mut root = message_from("$root", "@grace:x", "Grace", None);
    if let matrix_core::EntryKind::Message(message) = &mut root.kind {
        message.thread =
            Some(matrix_core::ThreadSummary { replies: 1, latest: None, latest_at: Some(2), unread: true });
    }
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![root])];
    apply(s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs });
    s.open_thread("$root");
    let key = TimelineKey::thread("!one:x", "$root");
    let mut reply = message_from("$r1", "@grace:x", "Grace", None);
    if let matrix_core::EntryKind::Message(message) = &mut reply.kind {
        message.timestamp_ms = 2;
    }
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![reply])];
    apply(s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs });
    let opening = drain(commands)
        .into_iter()
        .find_map(|(request, command)| {
            matches!(command, Command::MarkRead { key: read, .. } if read == key).then_some(request)
        })
        .expect("opening read");
    apply(s, Event::Finished { request: opening, result: Ok(()) });
    s.read_position_shown(id, &key, "$r1".into());
    let held = s.receipts.due(std::time::Instant::now() + std::time::Duration::from_secs(1));
    drain(commands)
        .into_iter()
        .chain(held.into_iter().map(|read| (s.dispatch(read.clone(), Purpose::Read), read)))
        .find_map(|(request, command)| {
            matches!(command, Command::MarkRead { event_id: Some(read), .. } if read == "$r1").then_some(request)
        })
        .expect("read of $r1")
}

fn roots_unread(s: &mut State, id: &AccountId) -> Option<bool> {
    let room = s.accounts.timeline_mut(id, &TimelineKey::room("!one:x")).unwrap();
    room.messages().next().and_then(|m| m.thread.as_ref()).map(|t| t.unread)
}

#[test]
fn reading_a_thread_should_clear_its_roots_unread_reply_once_read() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    let request = read_thread(&mut s, &mut commands, &id);
    assert_eq!(roots_unread(&mut s, &id), Some(true), "not before the read is through");
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert_eq!(roots_unread(&mut s, &id), Some(false));
}

#[test]
fn a_thread_read_that_failed_should_keep_its_roots_unread_reply() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    let request = read_thread(&mut s, &mut commands, &id);
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert_eq!(roots_unread(&mut s, &id), Some(true));
}

#[test]
fn opening_a_room_should_keep_its_counts_while_its_latest_message_is_a_thread_reply() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let rooms = vec![RoomSummary { latest_in_thread: true, ..room("!one:x") }, room("!two:x")];
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id.clone(),
            list: RoomList { rooms, spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    s.select_room("!one:x");
    assert_eq!(s.accounts.get(&id).and_then(|data| data.room("!one:x")).map(|room| room.unread), Some(2));
}

#[test]
fn reading_a_thread_part_way_should_keep_its_roots_unread_reply() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let mut root = message_from("$root", "@grace:x", "Grace", None);
    if let matrix_core::EntryKind::Message(message) = &mut root.kind {
        message.thread =
            Some(matrix_core::ThreadSummary { replies: 2, latest: None, latest_at: Some(3), unread: true });
    }
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![root])];
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs });
    s.open_thread("$root");
    // Away from the window, so nothing reads the thread but the read below.
    s.window_focused = false;
    let key = TimelineKey::thread("!one:x", "$root");
    let replies = vec![message_from("$r1", "@grace:x", "Grace", None), message_from("$r2", "@grace:x", "Grace", None)];
    let diffs = vec![matrix_core::TimelineDiff::Reset(replies)];
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs });
    let read = Command::MarkRead { account: id.clone(), key, event_id: Some("$r1".into()), fully_read: false };
    let request = s.dispatch(read, Purpose::Read);
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert_eq!(roots_unread(&mut s, &id), Some(true));
}

#[test]
fn a_thread_arriving_before_its_senders_are_looked_up_should_keep_what_the_room_knows_of_them() {
    let (mut s, _) = state();
    let (id, key) = thread_beside_room(&mut s);
    let unresolved =
        vec![message_from("$root", "@grace:x", "@grace:x", None), message_from("$r1", "@grace:x", "@grace:x", None)];
    let diffs = vec![matrix_core::TimelineDiff::Reset(unresolved)];
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs });
    let thread = s.accounts.timeline_mut(&id, &key).unwrap();
    let senders: Vec<(&str, Option<&MediaRef>)> =
        thread.messages().map(|m| (m.sender_name.as_str(), m.sender_avatar.as_ref())).collect();
    let grace = MediaRef::opaque("mxc://x/grace");
    assert_eq!(senders, [("Grace", Some(&grace)), ("Grace", Some(&grace))]);
}

#[test]
fn a_thread_sender_the_member_list_names_later_should_get_their_name_then() {
    let (mut s, _) = state();
    let (id, key) = thread_beside_room(&mut s);
    let unresolved = vec![message_from("$r1", "@ada:x", "@ada:x", None)];
    apply(
        &mut s,
        Event::TimelineChanged {
            account: id.clone(),
            key: key.clone(),
            diffs: vec![matrix_core::TimelineDiff::Reset(unresolved)],
        },
    );
    let mut ada = read_member("@ada:x", "Ada");
    ada.person.avatar = Some(MediaRef::opaque("mxc://x/ada"));
    let members = matrix_core::Members { people: vec![ada], complete: true, ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!one:x".into(), members });
    let thread = s.accounts.timeline_mut(&id, &key).unwrap();
    let reply = thread.messages().next().unwrap();
    assert_eq!((reply.sender_name.as_str(), reply.sender_avatar.is_some()), ("Ada", true));
}

#[test]
fn a_thread_opened_again_should_name_the_senders_the_room_learned_meanwhile() {
    let (mut s, _) = state();
    let (id, key) = thread_beside_room(&mut s);
    let unresolved = vec![message_from("$r1", "@ada:x", "@ada:x", None)];
    apply(
        &mut s,
        Event::TimelineChanged {
            account: id.clone(),
            key: key.clone(),
            diffs: vec![matrix_core::TimelineDiff::Reset(unresolved)],
        },
    );
    s.close_thread();
    let members =
        matrix_core::Members { people: vec![read_member("@ada:x", "Ada")], complete: true, ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!one:x".into(), members });
    s.open_thread("$root");
    let thread = s.accounts.timeline_mut(&id, &key).unwrap();
    assert_eq!(thread.messages().next().map(|m| m.sender_name.as_str()), Some("Ada"));
}

#[test]
fn a_thread_sender_already_looked_up_should_keep_their_own_profile() {
    let (mut s, _) = state();
    let (id, key) = thread_beside_room(&mut s);
    let resolved = vec![message_from("$root", "@grace:x", "Grace H.", None)];
    let diffs = vec![matrix_core::TimelineDiff::Reset(resolved)];
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs });
    let thread = s.accounts.timeline_mut(&id, &key).unwrap();
    let root = thread.messages().next().unwrap();
    assert_eq!((root.sender_name.as_str(), root.sender_avatar.as_ref()), ("Grace H.", None));
}

#[test]
fn a_thread_should_stop_loading_once_its_root_is_in() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_thread("$root");
    let key = TimelineKey::thread("!one:x", "$root");
    let root = matrix_core::TimelineEntry {
        id: "root".into(),
        kind: matrix_core::EntryKind::Message(Box::new(Message { event_id: "$root".into(), ..Message::default() })),
    };
    apply(
        &mut s,
        Event::TimelineChanged { account: id, key, diffs: vec![matrix_core::TimelineDiff::Reset(vec![root])] },
    );
    drain(&mut commands);
    s.thread_near_top.store(true, Ordering::Relaxed);
    s.poll(&mut Tx::default());
    assert!(open_commands(&mut commands).is_empty());
}

#[test]
fn verifying_the_session_should_fetch_the_keys_of_open_rooms() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let unverified = matrix_core::Security {
        session_verified: false,
        recovery: matrix_core::RecoveryStatus::Enabled,
        offline_device: matrix_core::OfflineDevice::Unsupported,
    };
    apply(&mut s, Event::SecurityChanged { account: id.clone(), security: unverified });
    drain(&mut commands);
    let verified = matrix_core::Security { session_verified: true, ..unverified };
    apply(&mut s, Event::SecurityChanged { account: id, security: verified });
    assert!(matches!(commands.try_next(), Some((_, Command::FetchRoomKeys(_)))));
}

#[test]
fn an_unverified_session_should_not_fetch_room_keys() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    drain(&mut commands);
    let unverified = matrix_core::Security {
        session_verified: false,
        recovery: matrix_core::RecoveryStatus::Enabled,
        offline_device: matrix_core::OfflineDevice::Unsupported,
    };
    apply(&mut s, Event::SecurityChanged { account: id, security: unverified });
    assert!(commands.try_next().is_none());
}

#[test]
fn opening_a_thread_should_follow_it_beside_the_room() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.open_thread("$root");
    assert!(
        matches!(&open_commands(&mut commands)[..], [Command::OpenTimeline { key, .. }] if *key == TimelineKey::thread("!one:x", "$root"))
    );
}

#[test]
fn switching_rooms_should_close_the_open_thread() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.open_thread("$root");
    s.select_room("!two:x");
    assert_eq!(s.active_thread(), None);
}

#[test]
fn showing_someones_profile_should_take_the_open_threads_place() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_thread("$root");
    let person = matrix_core::Person { id: "@b:x".into(), name: "B".into(), avatar: None };
    s.show_side(SidePanel::Person(person.clone()));
    assert_eq!(s.active_thread(), None);
    assert_eq!(s.side, Some(SidePanel::Person(person)));
}

#[test]
fn a_reply_should_be_sent_with_the_message_it_answers() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    let answered = Message { event_id: "$q".into(), sender_name: "Grace".into(), ..Message::default() };
    s.start_reply(ComposerTarget::Room, &answered, &mut Tx::default());
    s.composer.edit.insert("sure");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(matches!(commands.try_next(), Some((_, Command::Send { reply_to: Some(id), .. })) if id == "$q"));
}

#[test]
fn a_thread_reply_should_go_into_the_thread() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_thread("$root");
    drain(&mut commands);
    s.thread_composer.edit.insert("in thread");
    s.send_message(ComposerTarget::Thread, &mut Tx::default());
    assert!(
        matches!(commands.try_next(), Some((_, Command::Send { key, .. })) if key.thread.as_deref() == Some("$root"))
    );
}

#[test]
fn reacting_should_close_the_picker_and_toggle_the_reaction() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    let key = TimelineKey::room("!one:x");
    s.toggle_popover(Popover::Emoji(EmojiFor::Reaction { key: key.clone(), event_id: "$m".into() }));
    s.react(key, "$m", "👍");
    let sent = matches!(commands.try_next(), Some((_, Command::React { emoji, .. })) if emoji == "👍");
    assert!(sent && s.popover.is_none());
}

#[test]
fn a_verification_request_from_another_session_should_open_a_dialog() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let step = VerificationStep::Incoming { other_device: "Phone".into(), user: None };
    apply(&mut s, Event::Verification { account: id, flow_id: "f".into(), step });
    assert!(matches!(&s.modal, Some(Modal::Verification { flow: VerificationFlow::Following(f), .. }) if f == "f"));
}

#[test]
fn verifying_this_session_should_follow_the_flow_its_request_names() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    drain(&mut commands);
    s.verify_with_other_device();
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::VerificationRequested { request, account: id.clone(), flow_id: "mine".into() });
    let step = VerificationStep::Ready { qr: None, scan: true };
    apply(&mut s, Event::Verification { account: id.clone(), flow_id: "other".into(), step });
    apply(&mut s, Event::Verification { account: id, flow_id: "mine".into(), step: VerificationStep::Scanned });
    assert!(matches!(
        &s.modal,
        Some(Modal::Verification { flow: VerificationFlow::Following(f), step: VerificationStep::Scanned, .. }) if f == "mine"
    ));
}

#[test]
fn accepting_and_confirming_should_answer_the_open_verification() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let step = VerificationStep::Incoming { other_device: "Phone".into(), user: None };
    apply(&mut s, Event::Verification { account: id.clone(), flow_id: "f".into(), step });
    drain(&mut commands);
    s.accept_verification();
    apply(
        &mut s,
        Event::Verification { account: id, flow_id: "f".into(), step: VerificationStep::Compare(Vec::new()) },
    );
    s.confirm_verification(true);
    let sent: Vec<_> = drain(&mut commands).into_iter().map(|(_, c)| c).collect();
    assert!(matches!(
        &sent[..],
        [Command::AcceptVerification { .. }, Command::ConfirmVerification { matches: true, .. }]
    ));
}

#[test]
fn a_wrong_recovery_key_should_show_its_error_in_the_dialog() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.open_recovery_key_entry();
    *s.modal_field() = TextEdit::new("wrong").secure();
    drain(&mut commands);
    s.submit_recovery_key();
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("bad key".into()) });
    assert!(
        matches!(&s.modal, Some(Modal::RecoveryKeyEntry { error: Some(e), submitting: false, .. }) if e == "bad key")
    );
}

#[test]
fn ending_a_session_should_ask_for_the_password_when_the_server_does() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.end_session("OLD");
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::PasswordNeeded { request });
    apply(&mut s, Event::Finished { request, result: Err("password required".into()) });
    *s.modal_field() = TextEdit::new("secret").secure();
    s.confirm_with_password();
    assert!(matches!(
        commands.try_next(),
        Some((_, Command::EndSession { password: Some(Password(p)), .. })) if p == "secret"
    ));
}

#[test]
fn asking_for_the_password_should_not_show_an_error_yet() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.end_session("OLD");
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::PasswordNeeded { request });
    apply(&mut s, Event::Finished { request, result: Err("password required".into()) });
    assert!(matches!(&s.modal, Some(Modal::Password { error: None, .. })));
}

/// Opens the identity reset and confirms its warning; returns the reset's request.
fn reset_identity(s: &mut State, commands: &mut DetachedCommands) -> RequestId {
    with_rooms(s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(commands);
    s.start_identity_reset();
    s.confirm_identity_reset();
    let (request, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::ResetIdentity { password: None, .. }));
    request
}

#[test]
fn an_identity_reset_should_warn_before_it_starts() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.start_identity_reset();
    assert!(matches!(&s.modal, Some(Modal::ResetIdentity { step: ResetStep::Warning { error: None }, .. })));
    assert!(commands.try_next().is_none());
}

#[test]
fn an_oauth_identity_reset_should_wait_for_approval_at_the_opened_page() {
    let (mut s, mut commands) = state();
    let request = reset_identity(&mut s, &mut commands);
    apply(&mut s, Event::OpenUrl { request, url: "https://account.example.org/reset".into() });
    assert!(matches!(
        &s.modal,
        Some(Modal::ResetIdentity { step: ResetStep::Resetting { url: Some(u), .. }, .. })
            if u == "https://account.example.org/reset"
    ));
}

#[test]
fn a_password_identity_reset_should_retry_with_the_password() {
    let (mut s, mut commands) = state();
    let request = reset_identity(&mut s, &mut commands);
    apply(&mut s, Event::PasswordNeeded { request });
    assert!(matches!(&s.modal, Some(Modal::Password { action: Guarded::ResetIdentity, .. })));
    *s.modal_field() = TextEdit::new("secret").secure();
    s.confirm_with_password();
    assert!(matches!(
        commands.try_next(),
        Some((_, Command::ResetIdentity { password: Some(Password(p)), .. })) if p == "secret"
    ));
}

#[test]
fn a_finished_identity_reset_should_offer_recovery() {
    let (mut s, mut commands) = state();
    let request = reset_identity(&mut s, &mut commands);
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(matches!(&s.modal, Some(Modal::ResetIdentity { step: ResetStep::Done, .. })));
    s.set_up_recovery_after_reset();
    assert!(matches!(commands.try_next(), Some((_, Command::SetUpRecovery(_)))));
}

#[test]
fn a_failed_identity_reset_should_return_to_the_warning_with_its_error() {
    let (mut s, mut commands) = state();
    let request = reset_identity(&mut s, &mut commands);
    apply(&mut s, Event::Finished { request, result: Err("timed out".into()) });
    assert!(matches!(
        &s.modal,
        Some(Modal::ResetIdentity { step: ResetStep::Warning { error: Some(e) }, .. }) if e == "timed out"
    ));
}

#[test]
fn closing_a_waiting_identity_reset_should_cancel_it() {
    let (mut s, mut commands) = state();
    let request = reset_identity(&mut s, &mut commands);
    s.close_modal();
    assert!(matches!(commands.try_next(), Some((_, Command::Cancel(r))) if r == request));
    assert!(s.modal.is_none());
}

#[test]
fn a_new_recovery_key_should_be_shown_once() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::RecoveryKey { account: id, key: Password("KEY".into()) });
    assert!(matches!(&s.modal, Some(Modal::NewRecoveryKey { key }) if key == "KEY"));
}

// ----- profile ------------------------------------------------------------------------------

fn signed_in_with(s: &mut State, sign_in: matrix_core::SignInMethod) -> AccountId {
    let id = AccountId::new("@a:example.org");
    with_rooms(s, &id, &["!one:x"], Vec::new());
    apply(s, Event::AccountChanged(AccountSummary { sign_in, ..account("@a:example.org") }));
    id
}

#[test]
fn the_profile_entry_should_open_the_profile_page_for_a_password_account() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.open_profile();
    assert_eq!(s.modal, Some(Modal::Settings(SettingsSection::Profile)));
    assert!(matches!(commands.try_next(), Some((_, Command::ListContactDetails(_)))));
}

#[test]
fn the_profile_entry_should_open_the_profile_page_for_an_oauth_account_too() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::OAuth);
    drain(&mut commands);
    s.open_profile();
    assert_eq!(s.modal, Some(Modal::Settings(SettingsSection::Profile)));
    assert!(matches!(commands.try_next(), Some((_, Command::ListContactDetails(_)))));
}

#[test]
fn saving_the_display_name_should_send_it_trimmed() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.show_settings_section(SettingsSection::Profile);
    drain(&mut commands);
    s.profile.name = TextEdit::new("  Ada  ");
    s.save_display_name();
    assert!(matches!(commands.try_next(), Some((_, Command::SetDisplayName { name, .. })) if name == "Ada"));
    assert!(s.profile.saving_name);
}

#[test]
fn an_unchanged_display_name_should_not_be_saved() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::AccountChanged(AccountSummary { display_name: "Ada".into(), ..account("@a:example.org") }));
    s.show_settings_section(SettingsSection::Profile);
    drain(&mut commands);
    s.save_display_name();
    assert!(commands.try_next().is_none());
}

#[test]
fn a_picked_picture_should_become_the_profile_picture() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.files_picked(PickFor::Avatar(AccountId::new("@a:example.org")), &[PathBuf::from("/tmp/me.png")]);
    assert!(matches!(
        commands.try_next(),
        Some((_, Command::SetAvatar { file: Some(f), .. })) if f.as_path() == std::path::Path::new("/tmp/me.png")
    ));
}

/// Types `address` into the `kind` form and asks for its link or code; returns the request.
fn request_code(s: &mut State, commands: &mut DetachedCommands, kind: ContactKind, address: &str) -> RequestId {
    s.profile.contact_mut(kind).address = TextEdit::new(address);
    drain(commands);
    s.request_contact_code(kind);
    let (request, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::RequestContactCode { kind: k, .. } if k == kind));
    request
}

#[test]
fn adding_an_email_should_wait_for_its_link_then_add_it_with_the_password() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let request = request_code(&mut s, &mut commands, ContactKind::Email, "ada@example.org");
    let pending = PendingContact::offline(ContactKind::Email, "ada@example.org");
    apply(&mut s, Event::ContactCodeSent { request, pending });
    s.confirm_contact(ContactKind::Email);
    let (request, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::AddContact { password: None, .. }));
    apply(&mut s, Event::PasswordNeeded { request });
    *s.modal_field() = TextEdit::new("secret").secure();
    s.confirm_with_password();
    let (request, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::AddContact { password: Some(Password(p)), .. } if p == "secret"));
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(s.modal.is_none());
    assert_eq!(s.profile.email.step, ContactStep::Entering);
}

#[test]
fn a_phone_code_should_be_sent_before_the_number_is_added() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let request = request_code(&mut s, &mut commands, ContactKind::Phone, "+49 170 1234567");
    let pending = PendingContact::offline(ContactKind::Phone, "+49 170 1234567");
    apply(&mut s, Event::ContactCodeSent { request, pending });
    s.profile.phone.code = TextEdit::new("123456");
    s.confirm_contact(ContactKind::Phone);
    let (request, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::ConfirmContactCode { code, .. } if code == "123456"));
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(matches!(commands.try_next(), Some((_, Command::AddContact { .. }))));
}

#[test]
fn a_wrong_code_should_show_its_error_and_keep_the_number_waiting() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let request = request_code(&mut s, &mut commands, ContactKind::Phone, "+49 170 1234567");
    apply(&mut s, Event::ContactCodeSent { request, pending: PendingContact::offline(ContactKind::Phone, "x") });
    s.profile.phone.code = TextEdit::new("000000");
    s.confirm_contact(ContactKind::Phone);
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("wrong code".into()) });
    assert!(matches!(s.profile.phone.step, ContactStep::Sent { busy: false, .. }));
    assert_eq!(s.profile.phone.error.as_deref(), Some("wrong code"));
}

#[test]
fn a_refused_address_should_show_its_error_on_the_form() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let request = request_code(&mut s, &mut commands, ContactKind::Email, "taken@example.org");
    apply(&mut s, Event::Finished { request, result: Err("already in use".into()) });
    assert_eq!(s.profile.email.step, ContactStep::Entering);
    assert_eq!(s.profile.email.error.as_deref(), Some("already in use"));
}

#[test]
fn cancelling_the_password_should_leave_the_detail_waiting() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let request = request_code(&mut s, &mut commands, ContactKind::Email, "ada@example.org");
    apply(&mut s, Event::ContactCodeSent { request, pending: PendingContact::offline(ContactKind::Email, "a") });
    s.confirm_contact(ContactKind::Email);
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::PasswordNeeded { request });
    s.close_modal();
    assert!(matches!(s.profile.email.step, ContactStep::Sent { busy: false, .. }));
}

// ----- launch ---------------------------------------------------------------------------------

#[test]
fn saved_accounts_should_show_the_restoring_screen_instead_of_sign_in() {
    let (mut s, _) = state();
    apply(&mut s, Event::Restoring(vec![AccountId::new("@a:example.org")]));
    assert_eq!(s.screen(), Screen::Restoring);
}

#[test]
fn a_restored_account_should_open_the_chat() {
    let (mut s, _) = state();
    apply(&mut s, Event::Restoring(vec![AccountId::new("@a:example.org")]));
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    assert_eq!(s.screen(), Screen::Chat);
}

#[test]
fn an_account_that_could_not_be_restored_should_fall_back_to_sign_in() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::Restoring(vec![id.clone()]));
    apply(&mut s, Event::AccountError { account: id, error: "the server ended this session".into() });
    assert_eq!(s.screen(), Screen::SignIn);
}

#[test]
fn an_ended_session_should_sign_the_account_out_and_offer_to_sign_in_again() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    drain(&mut commands);
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: false });
    assert!(matches!(commands.try_next(), Some((_, Command::Logout(gone))) if gone == id));
    assert!(matches!(&s.modal, Some(Modal::SessionEnded { account, .. }) if *account == id));
}

#[test]
fn signing_in_again_should_look_up_the_server_of_the_account() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SessionEnded { account: id, kept: false });
    drain(&mut commands);
    s.sign_in_again();
    assert!(matches!(s.modal, Some(Modal::SignIn)));
    assert!(matches!(commands.try_next(), Some((_, Command::Discover { server })) if server == "example.org"));
}

/// Answers the discovery just sent with an OAuth server, returning the commands after it.
fn discovered(s: &mut State, commands: &mut DetachedCommands) -> Vec<Command> {
    let (request, _) = commands.try_next().unwrap();
    let methods = LoginMethods { oauth: true, password: false, create_account: false, qr: false };
    let homeserver = Homeserver { server_name: None, url: "https://matrix.example.org/".into(), methods };
    apply(s, Event::HomeserverDiscovered { request, homeserver });
    drain(commands).into_iter().map(|(_, c)| c).collect()
}

#[test]
fn a_soft_sign_out_should_keep_the_accounts_data() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    drain(&mut commands);
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    let sent = all_commands(&mut commands);
    assert!(sent.iter().any(|c| matches!(c, Command::Suspend(kept) if *kept == id)));
    assert!(!sent.iter().any(|c| matches!(c, Command::Logout(_))));
}

#[test]
fn signing_in_again_after_a_soft_sign_out_should_take_the_data_back() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    drain(&mut commands);
    s.sign_in_again();
    let sent = discovered(&mut s, &mut commands);
    assert!(matches!(&sent[..], [Command::LoginOAuth { resume: Some(resumed), .. }] if *resumed == id));
}

#[test]
fn removing_an_account_signed_out_softly_should_forget_it_here() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    s.remove_signed_out();
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::Logout(gone) if *gone == id)));
}

#[test]
fn adding_another_account_should_not_take_back_a_signed_out_ones_data() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SessionEnded { account: id, kept: true });
    s.close_modal();
    s.start_adding_account();
    drain(&mut commands);
    s.submit_server();
    let sent = discovered(&mut s, &mut commands);
    assert!(matches!(&sent[..], [Command::LoginOAuth { resume: None, .. }]));
}

// ----- attachments ------------------------------------------------------------------------------

fn attachment(name: &str, kind: matrix_core::AttachmentKind) -> matrix_core::Attachment {
    matrix_core::Attachment {
        kind,
        name: name.into(),
        size: None,
        media: Some(matrix_core::MediaRef::opaque(name)),
        thumbnail: None,
        dimensions: None,
        audio: None,
        sticker: false,
    }
}

#[test]
fn clicking_an_image_should_preview_it_full_size() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_attachment(
        &TimelineKey::room("!one:x"),
        "$file",
        &attachment("cat.png", matrix_core::AttachmentKind::Image),
        &mut rune::Tx::default(),
    );
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Image { status: ImageStatus::Downloading, .. }, .. })
    ));
    assert!(matches!(
        commands.try_next(),
        Some((_, Command::FetchMedia { size: matrix_core::MediaSize::Original, .. }))
    ));
}

#[test]
fn a_decoded_attachment_preview_should_refresh_without_another_user_action() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.media.attach(Arc::new(|| {}));
    s.poll(&mut Tx::default());
    drain(&mut commands);
    s.open_attachment(
        &TimelineKey::room("!one:x"),
        "$file",
        &attachment("cat.png", matrix_core::AttachmentKind::Image),
        &mut rune::Tx::default(),
    );
    let (request, _) = commands.try_next().unwrap();
    let bytes: Arc<[u8]> = include_bytes!("../../../../packaging/icons/better-matrix-256.png").as_slice().into();
    apply(
        &mut s,
        Event::MediaLoaded {
            request,
            media: MediaRef::opaque("cat.png"),
            size: MediaSize::Original,
            bytes: bytes.clone(),
        },
    );
    s.media.decode(bytes).unwrap().wait().unwrap();
    assert!(s.poll(&mut Tx::default()), "finishing the original decode must rebuild the viewer");
    assert!(!s.poll(&mut Tx::default()), "a ready preview should stop rebuilding");
}

#[test]
fn opening_an_attachment_should_show_its_cached_thumbnail_while_the_original_loads() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.media.attach(Arc::new(|| {}));
    let file = attachment("cat.png", matrix_core::AttachmentKind::Image);
    let bytes: Arc<[u8]> = include_bytes!("../../../../packaging/icons/better-matrix-256.png").as_slice().into();
    let media = file.media.clone().unwrap();
    s.media.loaded(media.clone(), bytes, Some((256, 256)));
    s.media.wait_decoded(&media);
    s.media.measure();
    s.open_attachment(&TimelineKey::room("!one:x"), "$file", &file, &mut rune::Tx::default());
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Image { thumbnail: Some(_), status: ImageStatus::Downloading }, .. })
    ));
}

#[test]
fn clicking_a_pdf_should_preview_its_pages() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.open_attachment(
        &TimelineKey::room("!one:x"),
        "$file",
        &attachment("Report.PDF", matrix_core::AttachmentKind::File),
        &mut rune::Tx::default(),
    );
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Document { status: DocumentStatus::Downloading, .. }, .. })
    ));
}

#[test]
fn clicking_another_file_should_not_preview_it() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_attachment(
        &TimelineKey::room("!one:x"),
        "$file",
        &attachment("notes.zip", matrix_core::AttachmentKind::File),
        &mut rune::Tx::default(),
    );
    assert!(s.preview.is_none());
    assert!(commands.try_next().is_none());
}

#[test]
fn a_preview_that_failed_to_download_should_say_so() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_attachment(
        &TimelineKey::room("!one:x"),
        "$file",
        &attachment("Report.pdf", matrix_core::AttachmentKind::File),
        &mut rune::Tx::default(),
    );
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Document { status: DocumentStatus::Failed(e), .. }, .. }) if e == "gone"
    ));
}

/// Grace's batch in #general (a picture, a video, a recording, a PDF), its `index`th open in the
/// preview; the commands sent before are drained.
fn batch_preview(index: usize) -> (State, DetachedCommands) {
    let (mut s, mut commands) = state();
    crate::demo::batch_messages(&mut s);
    drain(&mut commands);
    let file = crate::demo::batch_attachments().swap_remove(index);
    s.open_attachment(
        &TimelineKey::room(crate::demo::DEMO_THREAD.0),
        &format!("$batch-{index}"),
        &file,
        &mut rune::Tx::default(),
    );
    (s, commands)
}

fn previewed(s: &State) -> (usize, usize) {
    s.preview.as_ref().map(|preview| (preview.index, preview.batch.len())).unwrap()
}

#[test]
fn opening_an_attachment_of_a_batch_should_offer_the_whole_batch() {
    let (s, _) = batch_preview(1);
    assert_eq!(previewed(&s), (1, 4));
}

#[test]
fn stepping_past_either_end_of_a_batch_should_go_round_to_the_other() {
    let (mut s, _) = batch_preview(3);
    s.step_preview(1);
    assert!(matches!(&s.preview, Some(Preview { index: 0, content: PreviewContent::Image { .. }, .. })));
    s.step_preview(-1);
    assert!(matches!(&s.preview, Some(Preview { index: 3, content: PreviewContent::Document { .. }, .. })));
}

#[test]
fn opening_a_video_should_save_its_file_and_then_play_it() {
    let (mut s, mut commands) = batch_preview(1);
    let sent = drain(&mut commands);
    let [(request, Command::SaveMedia { .. })] = &sent[..] else { panic!("expected the video to be saved: {sent:?}") };
    apply(&mut s, Event::Finished { request: *request, result: Ok(()) });
    let Some(Preview { content: PreviewContent::Video { status: VideoStatus::Open(player), .. }, .. }) = &s.preview
    else {
        panic!("the saved video should play")
    };
    assert!(player.is_playing());
}

#[test]
fn a_video_saved_once_should_play_again_without_downloading_it_again() {
    let (mut s, mut commands) = batch_preview(1);
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    s.step_preview(1);
    s.step_preview(-1);
    drain(&mut commands).iter().for_each(|(_, command)| assert!(!matches!(command, Command::SaveMedia { .. })));
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Video { status: VideoStatus::Open(_), .. }, .. })
    ));
}

#[test]
fn a_video_that_failed_to_download_should_say_so() {
    let (mut s, mut commands) = batch_preview(1);
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Video { status: VideoStatus::Failed(e), .. }, .. }) if e == "gone"
    ));
}

#[test]
fn pages_of_an_earlier_render_should_not_join_a_pdf_shown_again() {
    let (mut s, mut commands) = batch_preview(3);
    let (request, _) = commands.try_next().unwrap();
    let media = MediaRef::opaque("Release notes.pdf");
    let bytes: Arc<[u8]> = Arc::from(&b"%PDF"[..]);
    apply(&mut s, Event::MediaLoaded { request, media, size: MediaSize::Original, bytes });
    let Some(Preview { content: PreviewContent::Document { status: DocumentStatus::Rendering(earlier), .. }, .. }) =
        s.preview
    else {
        panic!("the PDF should render")
    };
    s.step_preview(1);
    s.step_preview(-1);
    s.document_page(earlier, rune::Pixels::new(), (10, 10));
    s.document_rendered(earlier, Ok(()));
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Document { pages, status: DocumentStatus::Downloading }, .. })
            if pages.is_empty()
    ));
}

#[test]
fn opening_a_batch_should_fetch_the_previews_its_strip_shows() {
    let (mut s, mut commands) = state();
    crate::demo::batch_messages(&mut s);
    // As if the batch's poster had gone from the cache with its row off screen.
    s.media.forget(&MediaRef::opaque("launch-poster"));
    drain(&mut commands);
    let file = crate::demo::batch_attachments().swap_remove(0);
    s.open_attachment(&TimelineKey::room(crate::demo::DEMO_THREAD.0), "$batch-0", &file, &mut rune::Tx::default());
    let poster = MediaRef::opaque("launch-poster");
    assert!(
        drain(&mut commands).iter().any(|(_, c)| matches!(c, Command::FetchMedia { media, .. } if *media == poster))
    );
}

#[test]
fn a_failed_fetch_from_an_earlier_showing_should_not_fail_the_item_shown_again() {
    let (mut s, mut commands) = batch_preview(0);
    let original = |sent: Vec<(RequestId, Command)>| {
        sent.into_iter()
            .find(|(_, c)| matches!(c, Command::FetchMedia { size: MediaSize::Original, .. }))
            .map(|(request, _)| request)
            .unwrap()
    };
    let earlier = original(drain(&mut commands));
    s.step_preview(1);
    s.step_preview(-1);
    let latest = original(drain(&mut commands));
    apply(&mut s, Event::Finished { request: earlier, result: Err("gone".into()) });
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Image { status: ImageStatus::Downloading, .. }, .. })
    ));
    let bytes: Arc<[u8]> = include_bytes!("../../../../packaging/icons/better-matrix-256.png").as_slice().into();
    let media = MediaRef::opaque("better-matrix.png");
    apply(&mut s, Event::MediaLoaded { request: latest, media, size: MediaSize::Original, bytes });
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Image { status: ImageStatus::Decoding(_), .. }, .. })
    ));
}

#[test]
fn a_video_starting_should_pause_the_clip_playing() {
    let (mut s, mut commands) = state();
    crate::demo::batch_messages(&mut s);
    s.toggle_audio(&crate::demo::batch_attachments().swap_remove(2));
    drain(&mut commands);
    let video = crate::demo::batch_attachments().swap_remove(1);
    s.open_attachment(&TimelineKey::room(crate::demo::DEMO_THREAD.0), "$batch-1", &video, &mut rune::Tx::default());
    assert!(s.audio.as_ref().is_some_and(|clip| clip.play), "the clip plays on while the video downloads");
    let saved = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::SaveMedia { .. }));
    apply(&mut s, Event::Finished { request: saved.unwrap().0, result: Ok(()) });
    assert!(s.audio.as_ref().is_some_and(|clip| !clip.play));
}

#[test]
fn a_video_sharing_an_upload_with_a_clip_saving_it_should_play_once_it_is_saved() {
    let (mut s, mut commands) = state();
    let file = |kind, name: &str| matrix_core::Attachment {
        media: Some(MediaRef::opaque("shared")),
        ..attachment(name, kind)
    };
    let (clip, video) =
        (file(matrix_core::AttachmentKind::Audio, "a.mp4"), file(matrix_core::AttachmentKind::Video, "v.mp4"));
    crate::demo::post_batch(&mut s, vec![clip.clone(), video.clone()]);
    drain(&mut commands);
    s.toggle_audio(&clip);
    let (saving, _) = commands.try_next().unwrap();
    s.open_attachment(&TimelineKey::room(crate::demo::DEMO_THREAD.0), "$batch-1", &video, &mut rune::Tx::default());
    assert!(drain(&mut commands).iter().all(|(_, c)| !matches!(c, Command::SaveMedia { .. })), "one download");
    apply(&mut s, Event::Finished { request: saving, result: Ok(()) });
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Video { status: VideoStatus::Open(_), .. }, .. })
    ));
}

#[test]
fn a_video_player_opened_for_an_earlier_showing_should_be_dropped() {
    use crate::platform::video;
    let (mut s, _) = batch_preview(1);
    let opening = |s: &mut State| {
        let preview = s.preview.as_mut().unwrap();
        preview.content = PreviewContent::Video { thumbnail: None, status: VideoStatus::Opening };
        preview.visit
    };
    let earlier = opening(&mut s);
    s.step_preview(1);
    s.step_preview(-1);
    let latest = opening(&mut s);
    s.video_opened(earlier, video::Player::Detached(video::Detached::default()));
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Video { status: VideoStatus::Opening, .. }, .. })
    ));
    s.video_opened(latest, video::Player::Detached(video::Detached::default()));
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Video { status: VideoStatus::Open(_), .. }, .. })
    ));
}

#[test]
fn moving_on_from_a_clip_playing_in_the_preview_should_pause_it() {
    let (mut s, _) = batch_preview(2);
    s.toggle_preview_playback();
    assert!(s.audio.as_ref().is_some_and(|clip| clip.play));
    s.step_preview(1);
    assert!(s.audio.as_ref().is_some_and(|clip| !clip.play));
}

#[test]
fn closing_the_preview_should_pause_its_clip() {
    let (mut s, _) = batch_preview(2);
    s.toggle_preview_playback();
    s.close_preview();
    assert!(s.audio.as_ref().is_some_and(|clip| !clip.play));
}

#[test]
fn pasting_an_image_should_attach_it_to_the_draft() {
    let (mut s, _) = state();
    // The smallest PNG header Rune accepts: signature, IHDR, 1 × 1 pixels.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1]);
    let image = rune::clipboard::ClipboardImage::from_png(png).unwrap();
    let content = rune::clipboard::ClipboardContent::new("").with_image(image);
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.attachments.first().map(matrix_core::Upload::name).as_deref(), Some("image.png"));
}

#[test]
fn pasting_a_spoiler_into_a_code_block_should_do_nothing() {
    let (mut s, _) = state();
    s.composer.edit.insert("let x");
    s.composer.format(Format::CodeBlock);
    let content =
        rune::clipboard::ClipboardContent::new("secret").with_html("<span data-pill=\"spoiler\">secret</span>");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.text, "let x");
    assert!(s.notice.is_some());
}

#[test]
fn pasting_a_spoiler_holding_only_an_address_should_be_left_to_the_editor() {
    let (mut s, _) = state();
    let content = rune::clipboard::ClipboardContent::new("https://secret.example")
        .with_html("<span data-pill=\"spoiler\">https://secret.example</span>");
    assert!(!s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.text, "");
}

#[test]
fn pasting_a_spoiler_outside_code_should_be_left_to_the_editor() {
    let (mut s, _) = state();
    let content =
        rune::clipboard::ClipboardContent::new("secret").with_html("<span data-pill=\"spoiler\">secret</span>");
    assert!(!s.paste_into_composer(ComposerTarget::Room, &content));
}

#[test]
fn pasting_text_should_be_left_to_the_editor() {
    let (mut s, _) = state();
    let content = rune::clipboard::ClipboardContent::new("hello");
    assert!(!s.paste_into_composer(ComposerTarget::Room, &content));
    assert!(s.composer.attachments.is_empty());
}

#[test]
fn pasting_a_web_address_should_make_it_a_link() {
    let (mut s, _) = state();
    let content = rune::clipboard::ClipboardContent::new("https://github.com/m43i/better-matrix\n");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert!(s.composer.edit.to_html().contains("<a href=\"https://github.com/m43i/better-matrix\">"));
}

// ----- composer, people and audio ---------------------------------------------------------------

#[test]
fn an_emoji_picked_for_a_draft_should_land_in_it() {
    let (mut s, _) = state();
    s.toggle_popover(Popover::Emoji(EmojiFor::Composer(ComposerTarget::Room)));
    s.choose_emoji(EmojiFor::Composer(ComposerTarget::Room), "🎉");
    assert_eq!(s.composer.edit.text, "🎉");
    assert!(s.popover.is_none());
}

#[test]
fn opening_a_room_should_list_its_members() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!one:x");
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ListMembers { room_id, .. } if room_id == "!one:x"))
    );
}

/// Lets what was typed in the searches rest long enough to be searched.
fn rest_search(s: &mut State) {
    s.open_search();
    let now = std::time::Instant::now();
    s.search_people(now);
    s.search_people(now + search::SEARCH_PAUSE);
}

#[test]
fn typing_a_search_should_look_up_people_and_show_results() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.search.field.insert("ada");
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands).iter().any(|c| matches!(c, Command::SearchPeople { term, .. } if term == "ada"))
    );
    assert_eq!(s.popover, Some(Popover::Search));
}

#[test]
fn clearing_the_search_should_keep_its_filters_available() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.search.field.insert("ada");
    rest_search(&mut s);
    s.search.field = TextEdit::new("");
    s.poll(&mut Tx::default());
    assert_eq!(s.popover, Some(Popover::Search));
}

#[test]
fn inviting_someone_twice_should_send_one_invite() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_invite();
    drain(&mut commands);
    s.invite("@b:example.org");
    s.invite("@b:example.org");
    let invites = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::Invite { .. })).count();
    assert_eq!(invites, 1);
}

#[test]
fn opening_a_direct_chat_should_show_it_once_ready() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!dm:x"], Vec::new());
    drain(&mut commands);
    s.open_direct_chat("@b:example.org");
    let (request, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::OpenDirectChat { user_id, .. } if user_id == "@b:example.org"));
    apply(&mut s, Event::DirectChat { request, room_id: "!dm:x".into() });
    assert_eq!(s.active_room_id(), Some("!dm:x"));
}

#[test]
fn opening_the_note_to_self_should_name_a_new_one_in_the_users_language() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_note_to_self();
    let (_, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::OpenNoteToSelf { name, .. } if name == "Note to self"));
}

#[test]
fn the_note_to_self_should_show_once_ready() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!notes:x"], Vec::new());
    drain(&mut commands);
    s.open_note_to_self();
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::DirectChat { request, room_id: "!notes:x".into() });
    assert_eq!(s.active_room_id(), Some("!notes:x"));
}

#[test]
fn a_direct_chat_with_oneself_should_not_make_a_note_to_self() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_direct_chat("@a:example.org");
    let (_, command) = commands.try_next().unwrap();
    assert!(matches!(command, Command::OpenDirectChat { .. }));
}

#[test]
fn playing_audio_should_download_it_once_to_play() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.toggle_audio(&memo);
    s.toggle_audio(&memo);
    let saves = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::SaveMedia { .. })).count();
    assert_eq!(saves, 1);
}

#[test]
fn scrubbing_a_clip_before_it_plays_should_start_it_there() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.seek_audio(&memo, 0.4);
    s.seek_audio(&memo, 0.6);
    let saves = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::SaveMedia { .. })).count();
    assert_eq!((saves, s.audio.as_ref().and_then(|clip| clip.start_at)), (1, Some(0.6)));
}

/// A second of silence playing, decoded, on no speaker, as the current clip.
fn playing_clip(s: &mut State) -> matrix_core::Attachment {
    use crate::platform::sound::{NativePlayer, Pcm, Player};
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    let player = Player::Native(NativePlayer::decoded(Pcm { rate: 24_000, channels: 1, samples: vec![0.0; 24_000] }));
    player.play();
    let media = memo.media.clone().unwrap_or_else(|| panic!("an attachment with media"));
    s.audio = Some(AudioClip {
        id: 0,
        media,
        player: Some(player),
        start_at: None,
        play: true,
        held: false,
        scrub_from: None,
        sender: None,
    });
    memo
}

fn clip_playing(s: &State) -> bool {
    s.audio.as_ref().and_then(|clip| clip.player.as_ref()).is_some_and(crate::platform::sound::Player::is_playing)
}

#[test]
fn dragging_along_a_playing_clip_should_pause_it_until_let_go() {
    let (mut s, _commands) = state();
    let memo = playing_clip(&mut s);
    s.scrub_audio(&memo, 0.3, Scrub::Press);
    let held = clip_playing(&s);
    s.scrub_audio(&memo, 0.6, Scrub::Release);
    assert_eq!((held, clip_playing(&s)), (false, true));
}

#[test]
fn letting_go_of_a_clip_at_its_end_should_leave_it_paused_there() {
    let (mut s, _commands) = state();
    let memo = playing_clip(&mut s);
    s.scrub_audio(&memo, 0.8, Scrub::Press);
    s.scrub_audio(&memo, 1.0, Scrub::Release);
    let progress = s.audio.as_ref().map_or(0.0, AudioClip::progress);
    assert_eq!((clip_playing(&s), progress), (false, 1.0));
}

#[test]
fn a_clip_that_comes_while_its_waveform_is_held_should_wait_to_be_let_go() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.scrub_audio(&memo, 0.5, Scrub::Press);
    let held = s.audio.as_ref().is_some_and(|clip| clip.held && clip.play && clip.player.is_none());
    s.scrub_audio(&memo, 0.6, Scrub::Release);
    let waiting = s.audio.as_ref().is_some_and(|clip| !clip.held && clip.start_at == Some(0.6));
    assert!(held && waiting, "held {held}, then waiting to play from 0.6: {waiting}");
}

#[test]
fn play_on_a_downloading_clip_moved_to_its_end_should_start_it_over() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.seek_audio(&memo, 1.0);
    s.toggle_audio(&memo);
    assert_eq!(s.audio.as_ref().map(|clip| clip.start_at), Some(None));
}

#[test]
fn a_played_clip_should_keep_its_waveform_once_another_plays() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let first = playing_clip(&mut s);
    s.toggle_audio(&attachment("second.ogg", matrix_core::AttachmentKind::Audio));
    let kept = s.decoded_audio.iter().find(|decoded| first.media.as_ref() == Some(&decoded.media));
    assert_eq!(kept.map(|decoded| (decoded.waveform.len(), decoded.duration)), Some((100, Some(1.0))));
}

#[test]
fn an_earlier_download_of_a_clip_with_its_player_should_not_start_it_over() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = playing_clip(&mut s);
    s.seek_audio(&memo, 0.5);
    // The download started before it was last played arrives now.
    let media = memo.media.clone().unwrap_or_else(|| panic!("an attachment with media"));
    let save = Command::SaveMedia { account: AccountId::new("@a:example.org"), media: media.clone(), path: "a".into() };
    let request = s.dispatch(save, Purpose::Audio { media, path: "a".into() });
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    let progress = s.audio.as_ref().map_or(0.0, AudioClip::progress);
    assert_eq!(progress, 0.5);
}

#[test]
fn a_clip_played_again_while_its_file_downloads_should_download_it_once() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let audio = |name| attachment(name, matrix_core::AttachmentKind::Audio);
    let (first, second) = (audio("a.ogg"), audio("b.ogg"));
    s.toggle_audio(&first);
    s.toggle_audio(&second);
    s.toggle_audio(&first);
    // Only the second clip's download follows the first's.
    let saves = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::SaveMedia { .. })).count();
    assert_eq!(saves, 2);
}

#[test]
fn a_saved_clip_played_again_should_play_its_file_without_downloading_it_again() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let audio = |name| attachment(name, matrix_core::AttachmentKind::Audio);
    let (first, second) = (audio("a.ogg"), audio("b.ogg"));
    s.toggle_audio(&first);
    let (request, _) = commands.try_next().unwrap_or_else(|| panic!("a download"));
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    s.toggle_audio(&second);
    s.toggle_audio(&first);
    // Only the second clip's download follows the first's.
    let saves = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::SaveMedia { .. })).count();
    let playing = s.audio.as_ref().is_some_and(|clip| {
        clip.media == first.media.clone().unwrap_or_else(|| panic!("media")) && clip.player.is_some()
    });
    assert_eq!((saves, playing), (1, true));
}

#[test]
fn a_failure_from_a_clip_picked_before_should_not_stop_it_now() {
    let (mut s, _commands) = state();
    let memo = playing_clip(&mut s);
    if let Some(clip) = s.audio.as_mut() {
        clip.id = 2;
    }
    let media = memo.media.unwrap_or_else(|| panic!("media"));
    s.audio_failed(&media, Some(1), "gone".into());
    assert!(s.audio.is_some() && s.notice.is_none());
}

#[test]
fn holding_a_saved_clip_s_waveform_should_wait_for_the_release_to_play() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let audio = |name| attachment(name, matrix_core::AttachmentKind::Audio);
    let (first, second) = (audio("a.ogg"), audio("b.ogg"));
    s.toggle_audio(&first);
    let (request, _) = commands.try_next().unwrap_or_else(|| panic!("a download"));
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    s.toggle_audio(&second);
    s.scrub_audio(&first, 0.3, Scrub::Press);
    let waiting = s
        .audio
        .as_ref()
        .is_some_and(|clip| clip.held && clip.play && clip.player.as_ref().is_some_and(|player| !player.is_playing()));
    assert!(waiting, "the saved file is open, paused, waiting to be let go");
}

#[test]
fn a_cancelled_press_on_a_clip_should_unpick_it() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.scrub_audio(&memo, 0.4, Scrub::Press);
    s.scrub_audio(&memo, 0.7, Scrub::Cancel);
    assert!(s.audio.is_none());
}

#[test]
fn a_cancelled_drag_should_put_a_playing_clip_back_where_it_was_playing() {
    let (mut s, _commands) = state();
    let memo = playing_clip(&mut s);
    s.seek_audio(&memo, 0.25);
    s.scrub_audio(&memo, 0.3, Scrub::Press);
    s.scrub_audio(&memo, 0.9, Scrub::Drag);
    s.scrub_audio(&memo, 0.9, Scrub::Cancel);
    let progress = s.audio.as_ref().map_or(0.0, AudioClip::progress);
    assert_eq!((clip_playing(&s), progress), (true, 0.25));
}

#[test]
fn a_release_after_the_clip_failed_should_not_pick_it_again() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.scrub_audio(&memo, 0.4, Scrub::Press);
    let (request, _) = commands.try_next().unwrap_or_else(|| panic!("a download"));
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    s.scrub_audio(&memo, 0.6, Scrub::Release);
    let saves = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::SaveMedia { .. })).count();
    assert_eq!((s.audio.is_none(), saves), (true, 0));
}

#[test]
fn cancelling_a_scrub_of_a_downloading_clip_left_at_its_end_should_not_play_it() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.seek_audio(&memo, 1.0);
    s.scrub_audio(&memo, 0.5, Scrub::Press);
    assert!(s.audio.as_ref().is_some_and(|clip| clip.held && !clip.play));
}

#[test]
fn scrubbing_back_a_downloading_clip_left_at_its_end_should_keep_it_paused() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.seek_audio(&memo, 1.0);
    s.scrub_audio(&memo, 0.5, Scrub::Press);
    s.scrub_audio(&memo, 0.5, Scrub::Release);
    let clip = s.audio.as_ref().map(|clip| (clip.play, clip.start_at));
    assert_eq!(clip, Some((false, Some(0.5))));
}

#[test]
fn dragging_a_playing_clip_to_its_end_and_back_should_play_on_when_let_go() {
    let (mut s, _commands) = state();
    let memo = playing_clip(&mut s);
    s.scrub_audio(&memo, 0.5, Scrub::Press);
    s.scrub_audio(&memo, 1.0, Scrub::Drag);
    s.scrub_audio(&memo, 0.9, Scrub::Release);
    assert!(clip_playing(&s));
}

#[test]
fn a_press_past_the_start_of_a_clip_s_waveform_should_start_it_at_the_start() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.scrub_audio(&memo, -0.02, Scrub::Press);
    assert_eq!(s.audio.as_ref().and_then(|clip| clip.start_at), Some(0.0));
}

#[test]
fn a_drag_from_the_end_of_a_new_clip_should_play_it_from_where_it_is_let_go() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.scrub_audio(&memo, 1.0, Scrub::Press);
    s.scrub_audio(&memo, 0.4, Scrub::Release);
    assert_eq!(s.audio.as_ref().map(|clip| (clip.play, clip.start_at)), Some((true, Some(0.4))));
}

#[test]
fn a_second_press_on_a_downloading_clip_should_take_back_playing_it() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.toggle_audio(&memo);
    s.toggle_audio(&memo);
    let paused = s.audio.as_ref().is_some_and(|clip| !clip.play);
    s.toggle_audio(&memo);
    assert_eq!((paused, s.audio.as_ref().map(|clip| clip.play)), (true, Some(true)));
}

#[test]
fn going_to_the_end_of_a_playing_clip_should_leave_it_paused_there() {
    let (mut s, _commands) = state();
    let memo = playing_clip(&mut s);
    s.seek_audio(&memo, 1.0);
    let progress = s.audio.as_ref().map_or(0.0, AudioClip::progress);
    assert_eq!((clip_playing(&s), progress), (false, 1.0));
}

#[test]
fn an_arrow_key_on_a_clip_should_move_it_a_step_along() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    let memo = attachment("memo.ogg", matrix_core::AttachmentKind::Audio);
    s.seek_audio(&memo, 0.5);
    s.step_audio(&memo, -2);
    let start = s.audio.as_ref().and_then(|clip| clip.start_at).unwrap_or_default();
    assert!((start - 0.4).abs() < 1e-9, "at {start}");
}

#[test]
fn the_speed_button_should_step_through_the_speeds_and_back() {
    let (mut s, _commands) = state();
    let speeds: Vec<f64> = (0..3)
        .map(|_| {
            s.cycle_playback_speed();
            s.settings.playback_speed.rate()
        })
        .collect();
    assert_eq!(speeds, vec![1.5, 2.0, 1.0]);
}

#[test]
fn a_saved_playback_speed_should_read_back() {
    let speed = crate::state::PlaybackSpeed::Fastest;
    assert_eq!(crate::state::PlaybackSpeed::from_percent(speed.percent()), speed);
}

#[test]
fn a_recorded_voice_memo_should_be_sent_as_one() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.start_voice_memo(ComposerTarget::Room);
    assert!(s.composer.voice.is_some());
    s.send_voice_memo(ComposerTarget::Room, &mut Tx::default());
    let sent = all_commands(&mut commands)
        .into_iter()
        .any(|c| matches!(c, Command::Send { message: matrix_core::Outgoing::Voice { .. }, .. }));
    assert!(sent || s.notice.is_some(), "a memo is sent, or the recorder says why not");
    assert!(s.composer.voice.is_none());
}

#[test]
fn a_recorded_voice_memo_should_carry_its_waveform() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    let memo_for = crate::state::MemoFor {
        target: ComposerTarget::Room,
        account: AccountId::new("@a:example.org"),
        key: TimelineKey::room("!one:x"),
        reply_to: None,
    };
    let recording =
        crate::platform::sound::Recording { path: "memo.wav".into(), duration: 2.0, waveform: vec![10, 900] };
    s.voice_memo_recorded(memo_for, Ok(recording), &mut Tx::default());
    let waveform = all_commands(&mut commands).into_iter().find_map(|c| match c {
        Command::Send { message: matrix_core::Outgoing::Voice { waveform, .. }, .. } => Some(waveform),
        _ => None,
    });
    assert_eq!(waveform, Some(vec![10, 900]));
}

/// Every command sent, in order.
fn all_commands(commands: &mut DetachedCommands) -> Vec<Command> {
    drain(commands).into_iter().map(|(_, c)| c).collect()
}

#[test]
fn a_direct_chat_ready_after_switching_accounts_should_not_open() {
    let (mut s, mut commands) = state();
    let (a, b) = (AccountId::new("@a:example.org"), AccountId::new("@b:example.org"));
    with_rooms(&mut s, &a, &["!dm:x"], Vec::new());
    with_rooms(&mut s, &b, &["!other:x"], Vec::new());
    drain(&mut commands);
    s.open_direct_chat("@c:example.org");
    let (request, _) = commands.try_next().unwrap();
    s.select_account(&b);
    apply(&mut s, Event::DirectChat { request, room_id: "!dm:x".into() });
    assert_eq!(s.active_room_id(), None);
}

#[test]
fn new_messages_in_the_open_room_should_be_marked_read() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: Vec::new() });
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::MarkRead { .. })));
}

#[test]
fn new_messages_should_stay_unread_while_the_window_is_in_the_background() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.focus_changed(false);
    drain(&mut commands);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: Vec::new() });
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::MarkRead { .. })));
}

#[test]
fn coming_back_to_the_window_should_mark_the_open_room_read() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.focus_changed(false);
    apply(
        &mut s,
        Event::TimelineChanged {
            account: AccountId::new("@a:example.org"),
            key: TimelineKey::room("!one:x"),
            diffs: Vec::new(),
        },
    );
    drain(&mut commands);
    s.focus_changed(true);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::MarkRead { .. })));
}

/// The window closed to the tray, as `State::close_window` leaves it.
fn closed_to_tray(s: &mut State) {
    s.focus_changed(false);
    s.closed_window = true;
}

#[test]
fn a_window_reopened_from_the_tray_should_count_as_focused() {
    let (mut s, _commands) = state();
    closed_to_tray(&mut s);
    s.visibility_changed(true);
    assert!(s.window_focused);
}

#[test]
fn a_window_uncovered_without_closing_should_wait_for_focus() {
    let (mut s, _commands) = state();
    s.focus_changed(false);
    s.visibility_changed(true);
    assert!(!s.window_focused);
}

#[test]
fn a_window_reopened_from_the_tray_should_mark_the_open_room_read() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    closed_to_tray(&mut s);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: Vec::new() });
    drain(&mut commands);
    s.visibility_changed(true);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::MarkRead { .. })));
}

#[test]
fn coming_back_to_the_window_should_take_the_open_rooms_unread_mark_away() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.set_unread("!one:x", true);
    s.focus_changed(false);
    drain(&mut commands);
    s.focus_changed(true);
    let unmark = Command::SetUnread { account: id, room_id: "!one:x".into(), unread: false };
    assert!(all_commands(&mut commands).contains(&unmark));
}

#[test]
fn switching_back_to_an_account_should_take_its_open_rooms_unread_mark_away() {
    let (mut s, mut commands) = state();
    let (a, b) = (AccountId::new("@a:example.org"), AccountId::new("@b:example.org"));
    with_rooms(&mut s, &a, &["!one:x"], Vec::new());
    s.select_account(&a);
    s.select_room("!one:x");
    with_rooms(&mut s, &b, &["!two:x"], Vec::new());
    s.select_account(&b);
    s.accounts.set_marked(&a, "!one:x", true);
    drain(&mut commands);
    s.switch_account(&a);
    assert!(!s.accounts.get(&a).unwrap().room("!one:x").unwrap().marked_unread);
    let unmark = Command::SetUnread { account: a, room_id: "!one:x".into(), unread: false };
    assert!(all_commands(&mut commands).contains(&unmark));
}

#[test]
fn opening_another_rooms_notification_should_leave_the_remembered_rooms_mark() {
    let (mut s, mut commands) = state();
    let (a, b) = (AccountId::new("@a:example.org"), AccountId::new("@b:example.org"));
    with_rooms(&mut s, &a, &["!one:x", "!two:x"], Vec::new());
    s.select_account(&a);
    s.select_room("!one:x");
    with_rooms(&mut s, &b, &["!three:x"], Vec::new());
    s.select_account(&b);
    s.accounts.set_marked(&a, "!one:x", true);
    drain(&mut commands);
    s.open_room(&a, "!two:x");
    assert!(
        !all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SetUnread { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn a_layout_change_that_changes_nothing_should_save_nothing() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SidebarLayout { account: id, layout: matrix_core::SidebarLayout::default() });
    drain(&mut commands);
    s.change_layout(|_, _| {});
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::SetSidebarLayout { .. })));
}

#[test]
fn a_layout_change_during_a_save_should_be_saved_after_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SidebarLayout { account: id, layout: matrix_core::SidebarLayout::default() });
    drain(&mut commands);
    s.toggle_section("rooms");
    s.toggle_section("direct");
    let saves: Vec<_> =
        drain(&mut commands).into_iter().filter(|(_, c)| matches!(c, Command::SetSidebarLayout { .. })).collect();
    assert_eq!(saves.len(), 1, "one save at a time");
    apply(&mut s, Event::Finished { request: saves[0].0, result: Ok(()) });
    let Some(Command::SetSidebarLayout { layout, .. }) =
        all_commands(&mut commands).into_iter().find(|c| matches!(c, Command::SetSidebarLayout { .. }))
    else {
        panic!("the later change should be saved");
    };
    assert_eq!(layout.scopes["home"].collapsed.len(), 2);
}

#[test]
fn a_layout_from_sync_should_not_replace_one_being_saved() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SidebarLayout { account: id.clone(), layout: matrix_core::SidebarLayout::default() });
    s.toggle_section("rooms");
    drain(&mut commands);
    apply(&mut s, Event::SidebarLayout { account: id.clone(), layout: matrix_core::SidebarLayout::default() });
    assert!(!s.accounts.get(&id).unwrap().sidebar.scopes.is_empty());
}

#[test]
fn a_thumbnail_of_the_previewed_file_should_not_replace_its_preview() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_attachment(
        &TimelineKey::room("!one:x"),
        "$file",
        &attachment("Report.pdf", matrix_core::AttachmentKind::File),
        &mut rune::Tx::default(),
    );
    let media = s.preview.as_ref().map(|preview| preview.media.clone()).unwrap();
    // Another fetch of the same file: a thumbnail for the timeline.
    apply(
        &mut s,
        Event::MediaLoaded {
            request: RequestId(u64::MAX),
            media,
            size: matrix_core::MediaSize::Thumbnail { width: 64, height: 64 },
            bytes: Arc::from(&b"not a pdf"[..]),
        },
    );
    assert!(matches!(
        &s.preview,
        Some(Preview { content: PreviewContent::Document { status: DocumentStatus::Downloading, .. }, .. })
    ));
}

#[test]
fn timelines_long_closed_should_let_go_of_their_messages() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    let rooms: Vec<String> = (0..10).map(|i| format!("!{i}:x")).collect();
    with_rooms(&mut s, &id, &rooms.iter().map(String::as_str).collect::<Vec<_>>(), Vec::new());
    for room in &rooms {
        s.select_room(room);
        let entry =
            matrix_core::TimelineEntry { id: "m".into(), kind: matrix_core::EntryKind::Message(Box::default()) };
        let diffs = vec![matrix_core::TimelineDiff::Reset(vec![entry])];
        apply(&mut s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room(room), diffs });
    }
    let kept = |s: &mut State, room: &str| {
        s.accounts.timeline_mut(&id, &TimelineKey::room(room)).is_some_and(|t| !t.entries.is_empty())
    };
    assert!(!kept(&mut s, "!0:x"));
    assert!(kept(&mut s, "!1:x"));
}

fn member(id: &str) -> matrix_core::RoomMember {
    matrix_core::RoomMember {
        person: matrix_core::Person { id: id.into(), name: id.into(), avatar: None },
        role: matrix_core::MemberRole::Member,
        presence: matrix_core::Presence::Unknown,
        status_message: None,
        verified: false,
        level: 0,
    }
}

#[test]
fn rooms_long_closed_should_let_go_of_their_members() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    let rooms: Vec<String> = (0..10).map(|i| format!("!{i}:x")).collect();
    with_rooms(&mut s, &id, &rooms.iter().map(String::as_str).collect::<Vec<_>>(), Vec::new());
    for room in &rooms {
        s.select_room(room);
        let members = matrix_core::Members { people: vec![member("@b:x")], complete: true, ..Default::default() };
        apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: room.clone(), members });
    }
    let data = s.accounts.get(&id).unwrap();
    assert_eq!((data.members.contains_key("!0:x"), data.members.contains_key("!1:x")), (false, true));
}

#[test]
fn a_late_history_answer_should_not_bring_back_a_timeline_let_go_of() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::HistoryLoaded { account: id.clone(), key: key.clone(), reached_start: true });
    apply(&mut s, Event::HistoryFailed { account: id.clone(), key: key.clone(), error: "gone".into() });
    apply(&mut s, Event::ReadBoundary { account: id.clone(), room_id: "!one:x".into(), event_id: None, loaded: true });
    assert!(s.accounts.get(&id).unwrap().timeline(&key).is_none());
}

#[test]
fn retrying_history_of_a_timeline_not_kept_should_not_make_one() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let key = TimelineKey::room("!one:x");
    s.retry_history(&key);
    assert!(s.accounts.get(&id).unwrap().timeline(&key).is_none());
}

#[test]
fn the_sidebar_should_not_be_saved_before_the_saved_layout_is_read() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.toggle_section("rooms");
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::SetSidebarLayout { .. })));
}

#[test]
fn opening_a_room_should_list_only_the_members_already_known() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!one:x");
    assert_eq!(
        all_commands(&mut commands).iter().filter(|c| matches!(c, Command::ListMembers { all: false, .. })).count(),
        1
    );
}

#[test]
fn opening_the_member_list_should_fetch_everyone() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.toggle_members();
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::ListMembers { all: true, .. })));
}

#[test]
fn a_partial_member_list_should_not_replace_a_complete_one() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let person = |id: &str| matrix_core::RoomMember {
        person: matrix_core::Person { id: id.into(), name: id.into(), avatar: None },
        role: matrix_core::MemberRole::Member,
        presence: matrix_core::Presence::Unknown,
        status_message: None,
        verified: false,
        level: 0,
    };
    let all =
        matrix_core::Members { people: vec![person("@a:x"), person("@b:x")], complete: true, ..Default::default() };
    let known = matrix_core::Members { people: vec![person("@a:x")], complete: false, ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!one:x".into(), members: all });
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!one:x".into(), members: known });
    assert_eq!(s.accounts.get(&id).unwrap().members["!one:x"].people.len(), 2);
}

#[test]
fn switching_rooms_should_close_the_previous_side_panel() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.show_side(SidePanel::Info);
    s.select_room("!two:x");
    assert_eq!(s.side, None);
}

#[test]
fn an_invitation_should_remain_available_after_closing_its_preview() {
    let (mut s, _) = state();
    crate::demo::invitation(&mut s);
    s.close_modal();
    assert_eq!(s.active_account().unwrap().invitations.len(), 1);
}

#[test]
fn accepting_an_invitation_should_join_with_its_receiving_account() {
    let (mut s, mut commands) = state();
    crate::demo::invitation(&mut s);
    drain(&mut commands);
    let id = AccountId::new(crate::demo::ADA);
    s.respond_to_invitation(&id, "!design:example.org", true);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command,
        Command::JoinRoom { account, room_id, .. } if account == &id && room_id == "!design:example.org")));
}

#[test]
fn declining_an_invitation_should_leave_without_forgetting_the_room() {
    let (mut s, mut commands) = state();
    crate::demo::invitation(&mut s);
    drain(&mut commands);
    let id = AccountId::new(crate::demo::ADA);
    s.respond_to_invitation(&id, "!design:example.org", false);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command,
        Command::LeaveRoom { account, room_id, forget: false } if account == &id && room_id == "!design:example.org")));
}

#[test]
fn a_failed_invitation_response_should_leave_the_invitation_available_to_retry() {
    let (mut s, mut commands) = state();
    crate::demo::invitation(&mut s);
    drain(&mut commands);
    let id = AccountId::new(crate::demo::ADA);
    s.respond_to_invitation(&id, "!design:example.org", true);
    let (request, _) = commands.try_next().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert!(!s.membership_pending(&id, "!design:example.org") && s.active_account().unwrap().invitations.len() == 1);
}

#[test]
fn opening_a_space_should_request_its_public_rooms_once() {
    let (mut s, mut commands) = state();
    crate::demo::seed(&mut s);
    drain(&mut commands);
    s.select_scope(Scope::Space(crate::demo::WORK_SPACE.into()));
    s.show_overview();
    assert_eq!(
        all_commands(&mut commands).iter().filter(|command| matches!(command, Command::ListPublicRooms { .. })).count(),
        1
    );
}

#[test]
fn leaving_the_selected_space_should_return_to_the_home_overview() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    let id = AccountId::new(crate::demo::ADA);
    s.select_scope(Scope::Space(crate::demo::WORK_SPACE.into()));
    s.select_room(crate::demo::DEMO_THREAD.0);
    let rooms = s.accounts.get(&id).unwrap().rooms.clone();
    apply(&mut s, Event::RoomsUpdated { account: id, list: RoomList { rooms, ..Default::default() } });
    assert_eq!((s.active_scope(), s.active_room_id()), (Scope::Home, None));
}

#[test]
fn reaching_the_new_marker_should_advance_the_cross_device_read_marker() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let key = TimelineKey::room("!one:x");
    let entries = vec![
        matrix_core::TimelineEntry { id: "new".into(), kind: matrix_core::EntryKind::ReadMarker },
        matrix_core::TimelineEntry {
            id: "message".into(),
            kind: matrix_core::EntryKind::Message(Box::new(Message {
                event_id: "$message".into(),
                ..Default::default()
            })),
        },
    ];
    apply(
        &mut s,
        Event::TimelineChanged {
            account: id.clone(),
            key: key.clone(),
            diffs: vec![matrix_core::TimelineDiff::Reset(entries)],
        },
    );
    let before = drain(&mut commands);
    assert!(before.iter().any(|(_, command)| matches!(command, Command::MarkRead { fully_read: false, .. })));
    for (request, command) in before {
        if matches!(command, Command::MarkRead { .. }) {
            apply(&mut s, Event::Finished { request, result: Ok(()) });
        }
    }
    s.read_marker_reached(&id, &key, "new");
    assert!(
        all_commands(&mut commands).iter().any(|command| matches!(command, Command::MarkRead { fully_read: true, .. }))
    );
}

#[test]
fn an_unloaded_read_boundary_should_not_be_treated_as_a_read_room() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    apply(
        &mut s,
        Event::ReadBoundary {
            account: id.clone(),
            room_id: "!one:x".into(),
            event_id: Some("$old".into()),
            loaded: false,
        },
    );
    apply(
        &mut s,
        Event::TimelineChanged {
            account: id,
            key: TimelineKey::room("!one:x"),
            diffs: vec![matrix_core::TimelineDiff::Reset(vec![matrix_core::TimelineEntry {
                id: "latest".into(),
                kind: matrix_core::EntryKind::Message(Box::new(Message {
                    event_id: "$latest".into(),
                    ..Default::default()
                })),
            }])],
        },
    );
    let reads = all_commands(&mut commands);
    assert!(reads.iter().any(|command| matches!(command, Command::MarkRead { fully_read: false, .. })));
    assert!(!reads.iter().any(|command| matches!(command, Command::MarkRead { fully_read: true, .. })));
}

#[test]
fn a_loaded_boundary_without_unread_messages_should_allow_cross_device_reads() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    apply(
        &mut s,
        Event::ReadBoundary {
            account: id.clone(),
            room_id: "!one:x".into(),
            event_id: Some("$latest".into()),
            loaded: true,
        },
    );
    apply(
        &mut s,
        Event::TimelineChanged {
            account: id,
            key: TimelineKey::room("!one:x"),
            diffs: vec![matrix_core::TimelineDiff::Reset(vec![matrix_core::TimelineEntry {
                id: "latest".into(),
                kind: matrix_core::EntryKind::Message(Box::new(Message {
                    event_id: "$latest".into(),
                    ..Default::default()
                })),
            }])],
        },
    );
    assert!(
        all_commands(&mut commands).iter().any(|command| matches!(command, Command::MarkRead { fully_read: true, .. }))
    );
}

#[test]
fn reading_older_history_should_target_the_last_viewport_message_instead_of_new_arrivals() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs: Vec::new() });
    for (request, command) in drain(&mut commands) {
        if matches!(command, Command::MarkRead { .. }) {
            apply(&mut s, Event::Finished { request, result: Ok(()) });
        }
    }
    s.read_position_shown(&id, &TimelineKey::room("!one:x"), "$visible".into());
    let mut reads = all_commands(&mut commands);
    reads.extend(s.receipts.due(std::time::Instant::now() + std::time::Duration::from_secs(1)));
    assert!(reads.iter().any(
        |command| matches!(command, Command::MarkRead { event_id: Some(event_id), .. } if event_id == "$visible")
    ));
}

#[test]
fn membership_changes_should_refresh_complete_lists_and_ignore_older_requests() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let old_request =
        drain(&mut commands).into_iter().find(|(_, command)| matches!(command, Command::ListMembers { .. })).unwrap().0;
    apply(
        &mut s,
        Event::Members {
            request: None,
            account: id.clone(),
            room_id: "!one:x".into(),
            members: matrix_core::Members { complete: true, ..Default::default() },
        },
    );
    apply(&mut s, Event::MembersInvalidated { account: id.clone(), room_id: "!one:x".into() });
    assert!(s.accounts.get(&id).unwrap().members.contains_key("!one:x"));
    assert!(!s.accounts.members_fresh(&id, "!one:x"));
    let refresh = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::ListMembers { all: true, .. }))
        .unwrap()
        .0;
    apply(
        &mut s,
        Event::Members {
            request: Some(old_request),
            account: id.clone(),
            room_id: "!one:x".into(),
            members: matrix_core::Members { complete: true, ..Default::default() },
        },
    );
    assert!(!s.accounts.members_fresh(&id, "!one:x"), "the older snapshot must stay invalid");
    apply(
        &mut s,
        Event::Members {
            request: Some(refresh),
            account: id.clone(),
            room_id: "!one:x".into(),
            members: matrix_core::Members { complete: true, ..Default::default() },
        },
    );
    assert!(s.accounts.get(&id).unwrap().members["!one:x"].complete);
    assert!(s.accounts.members_fresh(&id, "!one:x"));
}

#[test]
fn viewport_progress_should_not_invalidate_the_timeline_row_plan() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let key = TimelineKey::room("!one:x");
    let before = s.accounts.get(&id).unwrap().timeline(&key).unwrap().revision;
    s.read_position_shown(&id, &key, "$visible".into());
    assert_eq!(before, s.accounts.get(&id).unwrap().timeline(&key).unwrap().revision);
}

#[test]
fn clearing_viewport_marker_metadata_should_keep_the_current_row_plan_valid() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let key = TimelineKey::room("!one:x");
    s.focus_changed(false);
    s.read_marker_visible(&id, &key, Some("marker".into()));
    let revision = s.accounts.get(&id).unwrap().timeline(&key).unwrap().revision;
    assert!(!s.read_marker_visible(&id, &key, None));
    assert_eq!(revision, s.accounts.get(&id).unwrap().timeline(&key).unwrap().revision);
}

#[test]
fn membership_changes_in_a_cached_background_room_should_wait_until_it_is_opened() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    apply(
        &mut s,
        Event::Members {
            request: None,
            account: id.clone(),
            room_id: "!one:x".into(),
            members: matrix_core::Members { complete: true, ..Default::default() },
        },
    );
    s.select_room("!two:x");
    drain(&mut commands);
    apply(&mut s, Event::MembersInvalidated { account: id.clone(), room_id: "!one:x".into() });
    assert!(!s.accounts.members_fresh(&id, "!one:x"));
    assert!(all_commands(&mut commands).iter().all(|command| !matches!(command, Command::ListMembers { .. })));
    s.select_room("!one:x");
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::ListMembers { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn returning_to_an_account_should_refresh_its_restored_rooms_stale_members() {
    let (mut s, mut commands) = state();
    let a = AccountId::new("@a:example.org");
    let b = AccountId::new("@b:example.org");
    with_rooms(&mut s, &a, &["!one:x"], Vec::new());
    with_rooms(&mut s, &b, &["!two:x"], Vec::new());
    s.select_account(&a);
    s.select_room("!one:x");
    apply(
        &mut s,
        Event::Members {
            request: None,
            account: a.clone(),
            room_id: "!one:x".into(),
            members: matrix_core::Members { complete: true, ..Default::default() },
        },
    );
    s.select_account(&b);
    s.select_room("!two:x");
    apply(&mut s, Event::MembersInvalidated { account: a.clone(), room_id: "!one:x".into() });
    drain(&mut commands);
    s.select_account(&a);
    assert_eq!(s.active_room_id(), Some("!one:x"));
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListMembers { account, room_id, all: true } if account == &a && room_id == "!one:x")));
}

#[test]
fn returning_to_an_account_should_retry_a_cancelled_initial_member_request() {
    let (mut s, mut commands) = state();
    let a = AccountId::new("@a:example.org");
    let b = AccountId::new("@b:example.org");
    with_rooms(&mut s, &a, &["!one:x"], Vec::new());
    with_rooms(&mut s, &b, &["!two:x"], Vec::new());
    s.select_account(&a);
    s.select_room("!one:x");
    s.select_account(&b);
    s.select_room("!two:x");
    apply(&mut s, Event::MembersInvalidated { account: a.clone(), room_id: "!one:x".into() });
    drain(&mut commands);
    s.select_account(&a);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListMembers { account, room_id, all: false } if account == &a && room_id == "!one:x")));
}

#[test]
fn accepting_an_invitation_outside_the_current_space_should_open_it_from_home() {
    let (mut s, _) = state();
    crate::demo::invitation(&mut s);
    let id = AccountId::new(crate::demo::ADA);
    let scope = Scope::Space(crate::demo::WORK_SPACE.into());
    s.select_scope(scope.clone());
    let data = s.accounts.get(&id).unwrap();
    let (mut rooms, mut spaces, invitations) = (data.rooms.clone(), data.spaces.clone(), data.invitations.clone());
    for space in &mut spaces {
        space.children.retain(|child| child != "!design:example.org");
    }
    rooms.push(room("!design:example.org"));
    s.accounts.set_room_list(&id, RoomList { rooms, spaces, invitations });
    s.show_invitation("!design:example.org");
    s.membership_finished(&id, "!design:example.org", room_discovery::MembershipAction::JoinRoom, &scope);
    assert_eq!((s.active_scope(), s.active_room_id()), (Scope::Home, Some("!design:example.org")));
}

#[test]
fn opening_a_room_in_another_joined_space_should_select_a_sidebar_that_lists_it() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    let space = SpaceSummary {
        room_id: "!space:x".into(),
        name: "Space".into(),
        avatar: None,
        can_add_rooms: false,
        can_rename: false,
        can_change_settings: false,
        children: vec!["!one:x".into()],
        members: Vec::new(),
    };
    with_rooms(&mut s, &id, &["!one:x"], vec![space]);
    s.open_room(&id, "!one:x");
    assert_eq!(s.active_scope(), Scope::Space("!space:x".into()));
    assert!(
        s.active_account().unwrap().rooms_in(&s.active_scope(), RoomKind::Group).any(|room| room.room_id == "!one:x")
    );
}

#[test]
fn warm_viewport_rows_should_wait_for_the_sdk_subscription_before_sending_receipts() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    let key = TimelineKey::room("!one:x");
    s.read_position_shown(&id, &key, "$visible".into());
    assert!(all_commands(&mut commands).is_empty());
    apply(&mut s, Event::TimelineChanged { account: id, key, diffs: Vec::new() });
    assert!(all_commands(&mut commands).iter().any(
        |command| matches!(command, Command::MarkRead { event_id: Some(event_id), .. } if event_id == "$visible")
    ));
}

#[test]
fn a_changed_sync_member_count_should_invalidate_a_complete_snapshot() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    apply(
        &mut s,
        Event::Members {
            request: None,
            account: id.clone(),
            room_id: "!one:x".into(),
            members: matrix_core::Members { complete: true, ..Default::default() },
        },
    );
    let mut joined = room("!one:x");
    joined.member_count = 3;
    apply(
        &mut s,
        Event::RoomsUpdated { account: id.clone(), list: RoomList { rooms: vec![joined], ..Default::default() } },
    );
    let data = s.accounts.get(&id).unwrap();
    assert_eq!(data.member_count(&data.rooms[0]), 3);
    assert!(
        all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListMembers { all: true, .. }))
    );
}

#[test]
fn removing_the_open_room_should_close_its_thread_and_show_the_overview() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_thread("$root");
    apply(&mut s, Event::RoomsUpdated { account: id, list: RoomList::default() });
    assert!(s.active_room_id().is_none() && s.active_thread().is_none());
}

#[test]
fn public_rooms_should_be_ranked_by_member_count() {
    let (mut s, mut commands) = state();
    crate::demo::seed(&mut s);
    drain(&mut commands);
    let id = AccountId::new(crate::demo::ADA);
    s.select_scope(Scope::Space(crate::demo::WORK_SPACE.into()));
    let request = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::ListPublicRooms { .. }))
        .unwrap()
        .0;
    let rooms = [("!small:x", 3), ("!large:x", 80)]
        .into_iter()
        .map(|(id, count)| matrix_core::PublicRoom {
            room_id: id.into(),
            name: id.into(),
            topic: None,
            avatar: None,
            member_count: count,
            via: Vec::new(),
        })
        .collect();
    apply(&mut s, Event::PublicRooms { request, rooms });
    let Directory::Ready(rooms) = &s.directories[&(id, crate::demo::WORK_SPACE.into())] else { panic!("rooms ready") };
    assert_eq!(rooms.iter().map(|room| room.room_id.as_str()).collect::<Vec<_>>(), ["!large:x", "!small:x"]);
}

#[test]
fn an_ended_session_reported_twice_should_sign_out_once() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    drain(&mut commands);
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: false });
    apply(&mut s, Event::SessionEnded { account: id, kept: false });
    let logouts = all_commands(&mut commands).into_iter().filter(|c| matches!(c, Command::Logout(_))).count();
    assert_eq!(logouts, 1);
}

#[test]
fn an_account_added_while_adding_one_should_become_active() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.start_adding_account();
    discover(&mut s, &mut commands, true, false);
    // The engine reports the account before answering the sign-in.
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));
    assert_eq!(s.nav.account, Some(AccountId::new("@b:example.org")));
}

#[test]
fn an_older_layout_arriving_after_a_save_should_not_undo_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SidebarLayout { account: id.clone(), layout: matrix_core::SidebarLayout::default() });
    s.toggle_section("rooms");
    let older = s.accounts.get(&id).unwrap().sidebar.clone();
    let (request, _) =
        drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::SetSidebarLayout { .. })).unwrap();
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    s.toggle_section("direct");
    let (request, _) =
        drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::SetSidebarLayout { .. })).unwrap();
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    // Sync delivers the first save late.
    apply(&mut s, Event::SidebarLayout { account: id.clone(), layout: older });
    assert_eq!(s.accounts.get(&id).unwrap().sidebar.scopes["home"].collapsed.len(), 2);
}

#[test]
fn turning_linked_gifs_off_should_stop_the_ones_downloading() {
    let (mut s, _) = state();
    s.gifs.loading("https://x/a.gif");
    s.set_show_link_gifs(false);
    apply(&mut s, Event::GifLoaded { url: "https://x/a.gif".into(), bytes: Arc::from(&b"GIF89a"[..]) });
    assert!(s.gifs.player("https://x/a.gif").is_none());
}

fn typist(name: &str) -> matrix_core::Person {
    matrix_core::Person { id: format!("@{name}:x"), name: name.into(), avatar: None }
}

#[test]
fn people_typing_in_the_open_room_should_show() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    apply(&mut s, Event::Typing { account: id.clone(), room_id: "!one:x".into(), people: vec![typist("grace")] });
    assert_eq!(s.accounts.get(&id).unwrap().typing["!one:x"].len(), 1);
}

#[test]
fn typing_in_a_room_left_should_be_forgotten() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    apply(&mut s, Event::Typing { account: id.clone(), room_id: "!one:x".into(), people: vec![typist("grace")] });
    s.select_room("!two:x");
    assert!(s.accounts.get(&id).unwrap().typing.is_empty());
}

#[test]
fn typing_reported_for_a_closed_room_should_be_dropped() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    apply(&mut s, Event::Typing { account: id.clone(), room_id: "!two:x".into(), people: vec![typist("grace")] });
    assert!(s.accounts.get(&id).unwrap().typing.is_empty());
}

#[test]
fn writing_in_the_composer_should_tell_the_room() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.poll(&mut Tx::default());
    drain(&mut commands);
    s.composer.edit.insert("hello");
    s.poll(&mut Tx::default());
    let sent = all_commands(&mut commands);
    assert!(sent.iter().any(|c| matches!(c, Command::Typing { typing: true, room_id, .. } if room_id == "!one:x")));
}

fn gif_entry(id: &str) -> matrix_core::TimelineEntry {
    let message = Message {
        event_id: format!("${id}"),
        content: matrix_core::MessageContent::Text { body: format!("https://x.org/{id}.gif"), html: None },
        ..Message::default()
    };
    matrix_core::TimelineEntry { id: id.into(), kind: matrix_core::EntryKind::Message(Box::new(message)) }
}

fn gifs_fetched(commands: &mut DetachedCommands) -> usize {
    all_commands(commands).iter().filter(|c| matches!(c, Command::FetchGif { .. })).count()
}

#[test]
fn history_loaded_above_the_rows_on_screen_should_not_fetch_its_media() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    let key = TimelineKey::room("!one:x");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("new")]);
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs: vec![reset] });
    s.rows_shown(&id, &key, 0..1);
    drain(&mut commands);
    let older = matrix_core::TimelineDiff::PushFront(gif_entry("old"));
    apply(&mut s, Event::TimelineChanged { account: id, key, diffs: vec![older] });
    assert_eq!(gifs_fetched(&mut commands), 0);
}

#[test]
fn scrolling_to_a_row_should_fetch_its_media() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    let key = TimelineKey::room("!one:x");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("new")]);
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs: vec![reset] });
    s.rows_shown(&id, &key, 0..1);
    let older = matrix_core::TimelineDiff::PushFront(gif_entry("old"));
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: key.clone(), diffs: vec![older] });
    drain(&mut commands);
    s.rows_shown(&id, &key, 0..1);
    assert_eq!(gifs_fetched(&mut commands), 1);
}

#[test]
fn a_failed_gif_on_screen_should_be_fetched_again_after_a_wait() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("a")]);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: vec![reset] });
    let (request, _) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::FetchGif { .. })).unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    let later = std::time::Instant::now() + std::time::Duration::from_secs(6);
    s.retry_due(later, &mut Tx::default());
    assert_eq!(gifs_fetched(&mut commands), 1);
}

#[test]
fn an_earlier_fetch_failing_after_a_room_was_opened_again_should_not_undo_the_newer_one() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    let reset = || matrix_core::TimelineDiff::Reset(vec![gif_entry("a")]);
    apply(
        &mut s,
        Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs: vec![reset()] },
    );
    let fetch = |commands: &mut DetachedCommands| {
        drain(commands).into_iter().find(|(_, c)| matches!(c, Command::FetchGif { .. })).map(|(request, _)| request)
    };
    let first = fetch(&mut commands).unwrap();
    s.select_room("!two:x");
    s.select_room("!one:x");
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: vec![reset()] });
    assert!(fetch(&mut commands).is_some(), "opening the room again fetches the GIF anew");
    apply(&mut s, Event::Finished { request: first, result: Err("timed out".into()) });
    apply(&mut s, Event::GifLoaded { url: "https://x.org/a.gif".into(), bytes: Arc::from(&b"GIF89a"[..]) });
    assert!(s.gifs.player("https://x.org/a.gif").is_some());
}

#[test]
fn coming_back_to_the_window_should_fetch_a_failed_gif_on_screen_at_once() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("a")]);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: vec![reset] });
    let (request, _) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::FetchGif { .. })).unwrap();
    s.focus_changed(false);
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    s.focus_changed(true);
    assert_eq!(gifs_fetched(&mut commands), 1);
}

#[test]
fn a_gif_in_a_room_opened_again_should_play_without_downloading_again() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("a")]);
    apply(&mut s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs: vec![reset] });
    apply(&mut s, Event::GifLoaded { url: "https://x.org/a.gif".into(), bytes: Arc::from(&b"GIF89a"[..]) });
    drain(&mut commands);
    s.select_room("!two:x");
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("a")]);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: vec![reset] });
    assert_eq!(gifs_fetched(&mut commands), 0);
    assert!(s.gifs.player("https://x.org/a.gif").is_some());
}

fn link_entry(id: &str) -> matrix_core::TimelineEntry {
    let message = Message {
        event_id: format!("${id}"),
        content: matrix_core::MessageContent::Text { body: format!("read https://x.org/{id}"), html: None },
        ..Message::default()
    };
    matrix_core::TimelineEntry { id: id.into(), kind: matrix_core::EntryKind::Message(Box::new(message)) }
}

fn previews_asked(commands: &mut DetachedCommands) -> usize {
    all_commands(commands).iter().filter(|c| matches!(c, Command::PreviewLink { .. })).count()
}

fn room_with_link(s: &mut State) -> AccountId {
    let id = AccountId::new("@a:example.org");
    with_rooms(s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![link_entry("a")]);
    apply(s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs: vec![reset] });
    id
}

#[test]
fn a_link_on_screen_should_ask_the_homeserver_for_its_card() {
    let (mut s, mut commands) = state();
    room_with_link(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::PreviewLink { url, .. } if url == "https://x.org/a"))
    );
}

#[test]
fn with_link_previews_off_no_card_should_be_asked_for() {
    let (mut s, mut commands) = state();
    s.set_show_link_previews(false);
    room_with_link(&mut s);
    assert_eq!(previews_asked(&mut commands), 0);
}

#[test]
fn a_gif_link_should_get_a_card_while_linked_gifs_are_off() {
    let (mut s, mut commands) = state();
    s.set_show_link_gifs(false);
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let reset = matrix_core::TimelineDiff::Reset(vec![gif_entry("g")]);
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs: vec![reset] });
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::PreviewLink { url, .. } if url == "https://x.org/g.gif"))
    );
}

#[test]
fn a_link_card_should_be_asked_for_once() {
    let (mut s, mut commands) = state();
    let id = room_with_link(&mut s);
    drain(&mut commands);
    apply(&mut s, Event::LinkPreview { account: id.clone(), url: "https://x.org/a".into(), preview: None });
    s.rows_shown(&id, &TimelineKey::room("!one:x"), 0..1);
    assert_eq!(previews_asked(&mut commands), 0);
}

#[test]
fn a_link_card_that_failed_should_be_asked_for_again_after_a_wait() {
    let (mut s, mut commands) = state();
    room_with_link(&mut s);
    let (request, _) =
        drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::PreviewLink { .. })).unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    let later = std::time::Instant::now() + std::time::Duration::from_secs(6);
    s.retry_due(later, &mut Tx::default());
    assert_eq!(previews_asked(&mut commands), 1);
}

#[test]
fn a_quiet_chat_should_keep_its_place_from_the_stored_activity_after_a_restart() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    let old = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(1_000), ..room("!old:x") };
    let recent = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(9_000), ..room("!recent:x") };
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let list = RoomList { rooms: vec![old, recent], spaces: Vec::new(), invitations: Vec::new() };
    apply(&mut s, Event::RoomsUpdated { account: id.clone(), list });
    let data = s.accounts.get(&id).unwrap();
    let sections = super::sections(data, &matrix_core::SidebarLayout::default(), &Scope::Home);
    let direct = sections.iter().find(|section| section.id == DIRECT).unwrap();
    assert_eq!(direct.rooms.iter().map(|room| room.room_id.as_str()).collect::<Vec<_>>(), ["!recent:x", "!old:x"]);
}

#[test]
fn a_memo_whose_microphone_failed_should_end_at_once_and_say_so() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    let recorder = crate::platform::sound::Recorder::Native(crate::platform::sound::NativeRecorder::failing("gone"));
    s.composer.voice = Some(VoiceMemo { recorder, timeline: (id, TimelineKey::room("!one:x")) });
    assert!(s.animate(0.0, &mut Tx::default()));
    assert!(s.composer.voice.is_none() && s.notice.is_some());
}

#[test]
fn a_room_with_a_misdated_message_should_not_stay_at_the_top() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let future = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(now + 365 * 86_400_000), ..room("!future:x") };
    let recent = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(now - 60_000), ..room("!recent:x") };
    let list = RoomList { rooms: vec![future, recent], spaces: Vec::new(), invitations: Vec::new() };
    apply(&mut s, Event::RoomsUpdated { account: id.clone(), list });
    let data = s.accounts.get(&id).unwrap();
    let sections = super::sections(data, &matrix_core::SidebarLayout::default(), &Scope::Home);
    let direct = sections.iter().find(|section| section.id == DIRECT).unwrap();
    assert_eq!(direct.rooms[0].room_id, "!recent:x");
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn direct_order(s: &State, id: &AccountId) -> Vec<String> {
    let data = s.accounts.get(id).unwrap();
    let sections = super::sections(data, &matrix_core::SidebarLayout::default(), &Scope::Home);
    let direct = sections.iter().find(|section| section.id == DIRECT).unwrap();
    direct.rooms.iter().map(|room| room.room_id.clone()).collect()
}

fn latest_at(s: &mut State, id: &AccountId, room_id: &str, timestamp_ms: u64) {
    let message = Message { timestamp_ms, ..Message::default() };
    apply(s, Event::LatestMessage { account: id.clone(), room_id: room_id.into(), message: Box::new(message) });
}

#[test]
fn a_misdated_message_this_session_should_count_from_when_it_came() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let chats = ["!fast:x", "!older:x"].map(|r| RoomSummary { kind: RoomKind::Direct, ..room(r) });
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id.clone(),
            list: RoomList { rooms: chats.to_vec(), spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    latest_at(&mut s, &id, "!older:x", now_ms() - 60_000);
    // A server whose clock runs an hour fast: its message came just now, so it's first, but
    // only by when it came.
    latest_at(&mut s, &id, "!fast:x", now_ms() + 3_600_000);
    assert_eq!(direct_order(&s, &id), ["!fast:x", "!older:x"]);
    latest_at(&mut s, &id, "!older:x", now_ms() + 1_000);
    assert_eq!(direct_order(&s, &id), ["!older:x", "!fast:x"]);
}

#[test]
fn a_stored_time_ahead_of_the_clock_should_count_once_it_has_passed() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let later = now_ms() + 3_600_000;
    let chat = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(later), ..room("!later:x") };
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id.clone(),
            list: RoomList { rooms: vec![chat.clone()], spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    let data = s.accounts.get(&id).unwrap();
    assert_eq!(data.activity(&chat, now_ms()), 0);
    assert_eq!(data.activity(&chat, later + 1), later);
}

#[test]
fn a_time_within_clock_drift_should_count_as_it_is() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let ahead = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(now_ms() + 60_000), ..room("!ahead:x") };
    let now = RoomSummary { kind: RoomKind::Direct, activity_ms: Some(now_ms()), ..room("!now:x") };
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id.clone(),
            list: RoomList { rooms: vec![now, ahead], spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    assert_eq!(direct_order(&s, &id), ["!ahead:x", "!now:x"]);
}

#[test]
fn the_sign_in_backdrop_should_move_while_it_shows() {
    let (mut s, _) = state();
    s.backdrop.resized([800.0, 600.0]);
    s.backdrop.measured(8.0);
    s.animate(0.0, &mut Tx::default());
    assert!(s.animate(1.0, &mut Tx::default()));
}

#[test]
fn the_backdrop_should_rest_once_the_chat_shows() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    assert!(!s.animate(1.0, &mut Tx::default()));
}

#[test]
fn the_sign_in_modal_should_animate_its_backdrop_over_chat() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.start_adding_account();
    s.backdrop.resized([1080.0, 684.0]);
    s.backdrop.measured(8.0);
    s.animate(0.0, &mut Tx::default());

    assert!(s.animate(1.0, &mut Tx::default()));
}

#[test]
fn closing_the_sign_in_modal_should_stop_its_backdrop() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.start_adding_account();
    s.backdrop.resized([1080.0, 684.0]);
    s.backdrop.measured(8.0);
    s.animate(0.0, &mut Tx::default());
    s.animate(1.0, &mut Tx::default());
    s.close_modal();

    assert!(!s.animate(2.0, &mut Tx::default()));
}

#[test]
fn the_backdrop_should_rest_while_the_window_is_in_the_background() {
    let (mut s, _) = state();
    s.backdrop.resized([800.0, 600.0]);
    s.backdrop.measured(8.0);
    s.animate(0.0, &mut Tx::default());
    s.focus_changed(false);
    assert!(!s.animate(1.0, &mut Tx::default()));
}

#[test]
fn the_selected_tile_should_stop_breathing_in_an_idle_window() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.animate(0.0, &mut Tx::default());
    assert!(s.animate(60.0, &mut Tx::default()), "coming to rest changes the view");
    assert!(!s.breath.breathing());
}

#[test]
fn choosing_a_scope_should_make_the_selected_tile_breathe_again() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.animate(0.0, &mut Tx::default());
    s.animate(60.0, &mut Tx::default());
    s.select_scope(Scope::Home);
    s.animate(61.0, &mut Tx::default());
    assert!(s.breath.breathing());
}

#[test]
fn an_account_suspended_and_put_off_should_stay_listed() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    s.close_modal();
    apply(&mut s, Event::AccountRemoved(id.clone()));
    assert_eq!(s.suspended, [id]);
}

#[test]
fn signing_in_as_a_listed_suspended_account_should_take_its_data_back() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    s.close_modal();
    drain(&mut commands);
    s.sign_in_as(&id);
    let sent = discovered(&mut s, &mut commands);
    assert!(matches!(&sent[..], [Command::LoginOAuth { resume: Some(resumed), .. }] if *resumed == id));
}

#[test]
fn typing_the_user_id_of_a_suspended_account_should_take_its_data_back() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    s.close_modal();
    drain(&mut commands);
    s.sign_in.homeserver = TextEdit::new("@a:example.org");
    s.submit_server();
    let sent = discovered(&mut s, &mut commands);
    assert!(matches!(&sent[..], [Command::LoginOAuth { resume: Some(resumed), .. }] if *resumed == id));
}

#[test]
fn every_account_suspended_at_launch_should_be_listed() {
    let (mut s, _) = state();
    apply(&mut s, Event::SessionEnded { account: AccountId::new("@a:x"), kept: true });
    apply(&mut s, Event::SessionEnded { account: AccountId::new("@b:x"), kept: true });
    assert_eq!(s.suspended.len(), 2);
}

#[test]
fn signing_back_in_should_take_an_account_off_the_suspended_list() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    assert!(s.suspended.is_empty());
}

#[test]
fn changing_the_server_should_not_carry_a_suspended_account_over() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::SessionEnded { account: id.clone(), kept: true });
    s.sign_in_as(&id);
    s.change_server();
    assert_eq!(s.sign_in.resume, None);
}

#[test]
fn an_account_suspended_in_an_earlier_run_should_be_listed_without_a_dialog() {
    let (mut s, _) = state();
    apply(&mut s, Event::SessionEnded { account: AccountId::new("@a:x"), kept: true });
    assert!(s.modal.is_none() && s.suspended.len() == 1);
}

// ----- calls ---------------------------------------------------------------------------------

fn call_info(account: &AccountId, room_id: &str, camera: Option<u64>) -> matrix_core::CallInfo {
    matrix_core::CallInfo {
        call: 1,
        account: account.clone(),
        room_id: room_id.into(),
        via: matrix_core::CallVia::Rtc,
        phase: matrix_core::CallPhase::Connected,
        video: camera.is_some(),
        microphone: true,
        camera: camera.map(matrix_core::VideoId),
        screen: None,
        participants: Vec::new(),
    }
}

fn ring(account: &AccountId, room_id: &str) -> matrix_core::IncomingCall {
    matrix_core::IncomingCall {
        account: account.clone(),
        room_id: room_id.into(),
        caller: matrix_core::Person { id: "@b:example.org".into(), name: "B".into(), avatar: None },
        video: false,
        via: matrix_core::CallVia::Rtc,
    }
}

#[test]
fn quitting_during_a_call_should_ask_first() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    s.quit(&mut rune::Tx::default());
    assert_eq!(s.quit_requested(), rune::QuitResponse::Defer);
    assert_eq!(s.shell.quit_asked(), 2);
}

#[test]
fn quitting_without_a_call_should_not_ask() {
    let (mut s, _commands) = state();
    s.quit(&mut rune::Tx::default());
    assert_eq!((s.quit_requested(), s.shell.quit_asked()), (rune::QuitResponse::Quit, 0));
}

#[test]
fn closing_the_window_during_a_call_should_ask_when_closing_quits() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    s.settings.close_to_tray = false;
    assert_eq!((s.close_requested(), s.shell.quit_asked()), (rune::CloseResponse::Defer, 1));
}

#[test]
fn closing_the_window_to_the_tray_during_a_call_should_not_ask() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    s.shell.stub_tray();
    assert_eq!((s.close_requested(), s.shell.quit_asked()), (rune::CloseResponse::Close, 0));
}

#[test]
fn closing_the_window_during_a_call_should_ask_when_no_tray_shows_to_close_to() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    assert_eq!((s.close_requested(), s.shell.quit_asked()), (rune::CloseResponse::Defer, 1));
}

#[test]
fn waking_from_sleep_should_have_the_engine_sync_again_at_once() {
    let (mut s, mut commands) = state();
    s.power_changed(rune::PowerEvent::DidWake { user: true });
    assert!(all_commands(&mut commands).contains(&Command::Resync));
}

#[test]
fn locking_the_screen_should_ask_nothing_of_the_engine() {
    let (mut s, mut commands) = state();
    s.power_changed(rune::PowerEvent::ScreenLocked);
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn a_voice_call_should_keep_the_system_awake_while_the_display_may_sleep() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    assert_eq!(s.shell.kept_awake(), Some(rune::KeepAwakeScope::System));
}

#[test]
fn a_call_with_video_should_keep_the_display_awake() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(1)))));
    assert_eq!(s.shell.kept_awake(), Some(rune::KeepAwakeScope::Display));
}

#[test]
fn someone_elses_camera_should_keep_the_display_awake_in_a_voice_call() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let mut info = call_info(&id, "!one:x", None);
    info.participants.push(matrix_core::CallParticipant {
        key: "b".into(),
        person: matrix_core::Person { id: "@b:example.org".into(), name: "B".into(), avatar: None },
        muted: false,
        camera: Some(matrix_core::VideoId(7)),
        screen: None,
    });
    apply(&mut s, Event::CallUpdated(Box::new(info)));
    assert_eq!(s.shell.kept_awake(), Some(rune::KeepAwakeScope::Display));
}

#[test]
fn a_call_that_ended_should_let_the_computer_sleep() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(1)))));
    apply(
        &mut s,
        Event::CallEnded { account: id, room_id: "!one:x".into(), call: 1, reason: matrix_core::CallEnd::HungUp },
    );
    assert_eq!(s.shell.kept_awake(), None);
}

#[test]
fn starting_a_call_should_ask_for_one_in_the_room_shown() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    s.start_call(true);
    assert!(
        matches!(commands.try_next(), Some((_, Command::StartCall { room_id, video: true, .. })) if room_id == "!one:x")
    );
}

#[test]
fn a_call_with_a_new_video_should_watch_it() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    let watched = all_commands(&mut commands)
        .into_iter()
        .any(|c| matches!(c, Command::WatchVideo { video, .. } if video == matrix_core::VideoId(7)));
    assert!(watched);
}

#[test]
fn a_video_that_leaves_the_call_should_be_unwatched() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    drain(&mut commands);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    assert!(all_commands(&mut commands).contains(&Command::UnwatchVideo(matrix_core::VideoId(7))));
}

#[test]
fn a_call_in_another_room_should_not_stream_its_video() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    drain(&mut commands);
    s.select_room("!two:x");
    s.sync_watching();
    assert!(all_commands(&mut commands).contains(&Command::UnwatchVideo(matrix_core::VideoId(7))));
}

#[test]
fn paging_a_call_should_stop_hidden_videos_and_start_visible_ones() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    let mut info = call_info(&id, "!one:x", None);
    info.participants = (1..=10)
        .map(|n| matrix_core::CallParticipant {
            key: n.to_string(),
            person: matrix_core::Person { id: n.to_string(), name: n.to_string(), avatar: None },
            muted: false,
            camera: Some(matrix_core::VideoId(n)),
            screen: None,
        })
        .collect();
    apply(&mut s, Event::CallUpdated(Box::new(info)));
    s.set_call_layout(CallLayout::Grid);
    s.resize_call([300.0, 180.0]);
    let old = s.call.as_ref().unwrap().watched.clone();
    drain(&mut commands);
    s.page_call(true);
    let new = &s.call.as_ref().unwrap().watched;
    let dispatched = all_commands(&mut commands);
    assert!(
        !old.is_empty()
            && old.is_disjoint(new)
            && old.iter().all(|id| dispatched.contains(&Command::UnwatchVideo(*id)))
            && new
                .iter()
                .all(|id| dispatched.iter().any(|c| matches!(c, Command::WatchVideo { video, .. } if video == id)))
    );
}

#[test]
fn quitting_should_send_the_read_position_held_back() {
    let (mut s, mut commands) = state();
    let (account, key) = (AccountId::new("@a:example.org"), TimelineKey::room("!room:example.org"));
    let now = std::time::Instant::now();
    s.receipts.update(account.clone(), key.clone(), Some("$1".into()), true, now);
    s.receipts.update(account, key, Some("$2".into()), true, now);
    s.quitting();
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::MarkRead { event_id: Some(id), .. } if id == "$2"))
    );
}

#[test]
fn a_call_in_a_window_off_screen_should_not_stream_its_video() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    drain(&mut commands);
    s.window_visible = false;
    s.sync_watching();
    assert!(all_commands(&mut commands).contains(&Command::UnwatchVideo(matrix_core::VideoId(7))));
    s.window_visible = true;
    s.sync_watching();
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::WatchVideo { video: matrix_core::VideoId(7), .. }))
    );
}

#[test]
fn showing_chat_should_keep_visible_call_videos_watched() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    drain(&mut commands);
    s.toggle_call_chat();
    s.sync_watching();
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::UnwatchVideo(_))));
}

#[test]
fn compact_chat_should_close_the_call_layout_menu() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    s.call.as_mut().unwrap().room_size = [400.0, 600.0];
    s.open_call_layout();
    s.toggle_call_chat();
    assert!(s.popover.is_none());
}

#[test]
fn the_end_of_a_call_should_close_its_layout_menu() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", Some(7)))));
    s.open_call_layout();
    apply(
        &mut s,
        Event::CallEnded { account: id, room_id: "!one:x".into(), call: 1, reason: matrix_core::CallEnd::HungUp },
    );
    assert!(s.popover.is_none());
}

#[test]
fn compact_chat_paging_should_watch_only_the_selected_video() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    let mut info = call_info(&id, "!one:x", None);
    info.participants = (1..=2)
        .map(|n| matrix_core::CallParticipant {
            key: n.to_string(),
            person: matrix_core::Person { id: n.to_string(), name: n.to_string(), avatar: None },
            muted: false,
            camera: Some(matrix_core::VideoId(n)),
            screen: None,
        })
        .collect();
    apply(&mut s, Event::CallUpdated(Box::new(info)));
    let call = s.call.as_mut().unwrap();
    call.chat = true;
    call.room_size = [400.0, 600.0];
    s.set_call_layout(CallLayout::Grid);
    drain(&mut commands);
    s.page_call(true);
    let dispatched = all_commands(&mut commands);
    assert!(
        dispatched.contains(&Command::UnwatchVideo(matrix_core::VideoId(1)))
            && dispatched
                .iter()
                .any(|c| matches!(c, Command::WatchVideo { video, .. } if *video == matrix_core::VideoId(2)))
            && s.call.as_ref().unwrap().watched == [matrix_core::VideoId(2)].into_iter().collect()
    );
}

#[test]
fn the_end_of_a_replaced_call_should_leave_the_new_one() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(matrix_core::CallInfo { call: 2, ..call_info(&id, "!one:x", None) })));
    apply(
        &mut s,
        Event::CallEnded { account: id, room_id: "!one:x".into(), call: 1, reason: matrix_core::CallEnd::HungUp },
    );
    assert!(s.call.is_some());
}

#[test]
fn a_call_ending_should_close_the_stage() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    apply(
        &mut s,
        Event::CallEnded { account: id, room_id: "!one:x".into(), call: 1, reason: matrix_core::CallEnd::Left },
    );
    assert!(s.call.is_none() && s.notice.is_none());
}

#[test]
fn a_declined_call_should_say_so() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(
        &mut s,
        Event::CallEnded { account: id, room_id: "!one:x".into(), call: 1, reason: matrix_core::CallEnd::Declined },
    );
    assert!(s.notice.is_some());
}

#[test]
fn answering_a_ring_should_open_its_room_and_answer() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    drain(&mut commands);
    s.answer_call(&id, "!one:x", false);
    assert!(s.rings.is_empty() && s.active_room_id() == Some("!one:x"));
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::AnswerCall { video: false, .. })));
}

#[test]
fn a_ringing_call_should_count_on_the_taskbar_badge_until_declined() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let before = s.shell.badge();
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    let ringing = s.shell.badge();
    s.decline_call(&id, "!one:x");
    assert_eq!((ringing, s.shell.badge()), (before + 1, before));
}

#[test]
fn a_ringing_call_should_flash_the_taskbar_until_answered() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    let ringing = s.shell.ringing();
    s.answer_call(&id, "!one:x", false);
    assert_eq!((ringing, s.shell.ringing()), (true, false));
}

#[test]
fn a_ringing_call_should_stop_flashing_the_taskbar_once_declined() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    s.decline_call(&id, "!one:x");
    assert!(!s.shell.ringing());
}

#[test]
fn a_ring_that_ended_elsewhere_should_stop_flashing_the_taskbar() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    apply(&mut s, Event::RingEnded { account: id, room_id: "!one:x".into() });
    assert!(!s.shell.ringing());
}

#[test]
fn a_ring_that_ended_should_leave_the_corner() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    apply(&mut s, Event::RingEnded { account: id, room_id: "!one:x".into() });
    assert!(s.rings.is_empty());
}

#[test]
fn muting_should_turn_the_microphone_off() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    apply(&mut s, Event::CallUpdated(Box::new(call_info(&id, "!one:x", None))));
    drain(&mut commands);
    s.toggle_microphone();
    assert!(all_commands(&mut commands).contains(&Command::SetCallMedia(matrix_core::MediaToggle::Microphone(false))));
}

#[test]
fn picking_a_device_should_remember_it_and_tell_calls() {
    let (mut s, mut commands) = state();
    drain(&mut commands);
    s.choose_device(matrix_core::DeviceKind::Speaker, Some("USB Headset".into()));
    assert_eq!(s.settings.devices.speaker.as_deref(), Some("USB Headset"));
    let told = all_commands(&mut commands).into_iter().any(|c| {
        matches!(c, Command::ChooseCallDevice { kind: matrix_core::DeviceKind::Speaker, id: Some(name) } if name == "USB Headset")
    });
    assert!(told);
}

#[test]
fn devices_picked_on_an_earlier_run_should_reach_calls_at_launch() {
    let (engine, mut commands) = EngineHandle::detached();
    let mut settings = Settings::fixed_english();
    settings.devices.camera = Some("Integrated Camera".into());
    let _s = State::new(engine, Shell::headless(), settings);
    assert!(matches!(
        commands.try_next(),
        Some((_, Command::ChooseCallDevice { kind: matrix_core::DeviceKind::Camera, .. }))
    ));
}

#[test]
fn a_silenced_ring_should_still_show_the_ringing_call() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.set_ring_sound(false);
    apply(&mut s, Event::IncomingCall(Box::new(ring(&id, "!one:x"))));
    assert!(!s.settings.ring_sound && s.rings.len() == 1);
}

// ----- side panels, members, polls ----------------------------------------------------------

#[test]
fn opening_the_threads_panel_should_list_the_rooms_threads() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    s.show_side(SidePanel::Threads);
    assert_eq!(s.side, Some(SidePanel::Threads));
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ListThreads { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn switching_rooms_should_close_the_files_panel() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.show_side(SidePanel::Files);
    drain(&mut commands);
    s.select_room("!two:x");
    assert_eq!(s.side, None);
    assert!(
        !all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ListFiles { room_id, .. } if room_id == "!two:x"))
    );
}

#[test]
fn a_list_that_failed_to_load_should_stop_loading_and_say_so() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    s.show_side(SidePanel::Threads);
    let request = drain(&mut commands)
        .into_iter()
        .find_map(|(request, c)| matches!(c, Command::ListThreads { .. }).then_some(request))
        .unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    let threads = s.accounts.get(&id).and_then(|account| account.threads.get("!one:x"));
    assert!(threads.is_some_and(Vec::is_empty) && s.notice.is_some());
}

#[test]
fn opening_a_listed_thread_should_close_the_side_panel() {
    let (mut s, _commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    s.show_side(SidePanel::Threads);
    s.open_listed_thread("$root");
    assert!(s.side.is_none() && s.active_thread() == Some("$root"));
}

#[test]
fn ending_a_poll_should_ask_first() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    s.end_poll(TimelineKey::room("!one:x"), "$poll", "Lunch?");
    assert!(matches!(s.modal, Some(Modal::Confirm(Confirm::EndPoll { .. }))));
    assert!(all_commands(&mut commands).is_empty());
    s.confirm();
    assert!(
        all_commands(&mut commands).iter().any(|c| matches!(c, Command::EndPoll { poll_id, .. } if poll_id == "$poll"))
    );
}

#[test]
fn a_camera_that_stopped_on_its_own_should_say_so() {
    let (mut s, _commands) = state();
    apply(&mut s, Event::CallMediaStopped(matrix_core::MediaToggle::Camera(false)));
    assert!(s.notice.is_some());
}

#[test]
fn raising_someone_to_ones_own_level_should_ask_first() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    let members = matrix_core::Members { own_level: 50, can_set_roles: true, ..matrix_core::Members::default() };
    apply(&mut s, Event::Members { request: None, account: id, room_id: "!one:x".into(), members });
    drain(&mut commands);
    s.moderate("@b:x", matrix_core::Moderation::Role(matrix_core::MemberRole::Moderator));
    assert!(matches!(s.modal, Some(Modal::Confirm(Confirm::Moderate { .. }))));
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn calling_someone_should_use_the_chat_with_them_alone_not_a_group_chat() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let group =
        RoomSummary { kind: RoomKind::Direct, dm_users: vec!["@b:x".into(), "@c:x".into()], ..room("!group:x") };
    let alone = RoomSummary { kind: RoomKind::Direct, dm_users: vec!["@b:x".into()], ..room("!bob:x") };
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id,
            list: RoomList { rooms: vec![group, alone], spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    drain(&mut commands);
    s.call_person("@b:x", false);
    assert_eq!(s.active_room_id(), Some("!bob:x"));
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::StartCall { room_id, .. } if room_id == "!bob:x"))
    );
}

#[test]
fn calling_someone_should_skip_a_chat_a_third_person_joined() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let crowded = RoomSummary {
        kind: RoomKind::Direct,
        dm_users: vec!["@b:x".into()],
        active_member_count: 3,
        ..room("!bob-and-bot:x")
    };
    apply(
        &mut s,
        Event::RoomsUpdated {
            account: id,
            list: RoomList { rooms: vec![crowded], spaces: Vec::new(), invitations: Vec::new() },
        },
    );
    drain(&mut commands);
    s.call_person("@b:x", false);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::OpenDirectChat { user_id, .. } if user_id == "@b:x"))
    );
}

#[test]
fn kicking_a_member_should_ask_first() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    s.moderate("@b:x", matrix_core::Moderation::Kick);
    assert!(matches!(s.modal, Some(Modal::Confirm(Confirm::Moderate { action: matrix_core::Moderation::Kick, .. }))));
    s.confirm();
    let kicked = all_commands(&mut commands)
        .into_iter()
        .any(|c| matches!(c, Command::ModerateMember { action: matrix_core::Moderation::Kick, .. }));
    assert!(kicked);
}

#[test]
fn calling_someone_without_a_direct_chat_should_start_one_first() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.call_person("@b:x", true);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::OpenDirectChat { user_id, .. } if user_id == "@b:x"))
    );
}

#[test]
fn a_written_poll_should_be_sent_to_its_composers_room() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    s.open_poll_form(ComposerTarget::Room);
    s.poll_form.question.insert("Lunch?");
    s.poll_form.answers[0].insert("Pizza");
    s.poll_form.answers[1].insert("Sushi");
    drain(&mut commands);
    s.send_poll(&mut Tx::default());
    assert!(s.modal.is_none());
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::Send { message: matrix_core::Outgoing::Poll { .. }, .. }))
    );
}

#[test]
fn a_poll_should_go_to_the_room_it_was_written_for_after_switching_rooms() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.open_poll_form(ComposerTarget::Room);
    s.poll_form.question.insert("Lunch?");
    s.poll_form.answers[0].insert("Pizza");
    s.poll_form.answers[1].insert("Sushi");
    s.select_room("!two:x");
    drain(&mut commands);
    s.send_poll(&mut Tx::default());
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::Send { key, message: matrix_core::Outgoing::Poll { .. }, .. } if key.room_id == "!one:x"))
    );
}

#[test]
fn a_typst_preview_should_send_its_image_and_source_as_a_thread_reply() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_thread("$root");
    let answered = Message { event_id: "$q".into(), sender_name: "Grace".into(), ..Message::default() };
    s.start_reply(ComposerTarget::Thread, &answered, &mut Tx::default());
    s.thread_composer.edit.insert("Keep this draft");
    s.open_typst(ComposerTarget::Thread);
    let original = "= Rechnung\n\n$ x^2 $\n";
    s.typst_form.source.insert(original);
    s.preview_typst();
    drain(&mut commands);

    s.send_typst(&mut Tx::default());

    assert!(matches!(
        commands.try_next(),
        Some((_, Command::Send { key, reply_to: Some(reply), message: Outgoing::Typst {
            upload: matrix_core::Upload::Bytes { name, bytes }, source
        }, .. })) if key.thread.as_deref() == Some("$root") && reply == "$q" && name == "typst.png"
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && source == original
    ));
    assert_eq!(s.thread_composer.edit.text, "Keep this draft");
}

#[test]
fn an_interrupted_typst_upload_should_keep_its_source_and_reply_on_failure() {
    for verification in [false, true] {
        let (mut s, mut commands) = state();
        let account = AccountId::new("@a:example.org");
        with_rooms(&mut s, &account, &["!one:x", "!two:x"], Vec::new());
        s.select_room("!one:x");
        let replied_to = Message { event_id: "$reply".into(), sender_name: "Grace".into(), ..Message::default() };
        s.start_reply(ComposerTarget::Room, &replied_to, &mut Tx::default());
        s.open_typst(ComposerTarget::Room);
        let original = "= Rechnung\n\n$ x^2 $\n";
        s.typst_form.source.insert(original);
        s.preview_typst();
        drain(&mut commands);

        s.send_typst(&mut Tx::default());
        let (request, _) = commands.try_next().expect("first upload");
        assert!(!s.can_send_typst());
        if verification {
            let step = VerificationStep::Incoming { other_device: "Phone".into(), user: None };
            apply(&mut s, Event::Verification { account, flow_id: "verify".into(), step });
            assert!(matches!(s.modal, Some(Modal::Verification { .. })));
            apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
            s.cancel_verification();
        } else {
            s.close_modal();
            assert!(s.modal.is_none());
        }
        s.select_room("!two:x");
        s.open_typst(ComposerTarget::Room);
        assert!(s.typst_form.source.text.is_empty());
        s.typst_form.source.insert("$ y $");
        if !verification {
            apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
        }
        assert!(matches!(s.modal, Some(Modal::Typst)) && s.typst_form.source.text == "$ y $");
        s.close_modal();
        s.select_room("!one:x");
        drain(&mut commands);
        s.open_typst(ComposerTarget::Room);
        s.send_typst(&mut Tx::default());

        let (request, retried) = commands.try_next().expect("retried upload");
        assert!(matches!(
            retried,
            Command::Send { key, reply_to: Some(reply), message: Outgoing::Typst { source, .. }, .. }
                if key == TimelineKey::room("!one:x") && reply == "$reply" && source == original
        ));
        apply(&mut s, Event::Finished { request, result: Ok(()) });
        assert!(s.modal.is_none() && s.composer.reply_to.is_none());
    }
}

#[test]
fn closing_a_failed_typst_editor_should_keep_the_source_for_retry() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ x $");
    s.preview_typst();
    drain(&mut commands);
    s.send_typst(&mut Tx::default());
    let (request, _) = commands.try_next().expect("upload");
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });

    s.close_modal();
    s.open_typst(ComposerTarget::Room);

    assert!(s.can_send_typst() && s.typst_form.source.text == "$ x $");
}

#[test]
fn closing_a_failed_typst_editor_should_cancel_its_new_preview() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ x $");
    s.preview_typst();
    drain(&mut commands);
    s.send_typst(&mut Tx::default());
    let (request, _) = commands.try_next().expect("upload");
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    s.typst_rendering = true;
    s.typst_form.source.insert(" changed");
    s.typst_source_changed();
    s.preview_typst();
    let Some(TypstPreview::Rendering(queued)) = s.typst_form.preview() else { panic!("queued render") };
    let queued = Arc::downgrade(queued);

    s.close_modal();
    s.open_typst(ComposerTarget::Room);

    assert_eq!(queued.strong_count(), 0);
    assert!(s.typst_form.can_render());
}

#[test]
fn signing_out_should_drop_typst_drafts_even_when_a_send_fails_late() {
    for parked in [false, true] {
        let (mut s, mut commands) = state();
        let account = AccountId::new("@a:example.org");
        with_rooms(&mut s, &account, &["!one:x"], Vec::new());
        s.select_room("!one:x");
        s.open_typst(ComposerTarget::Room);
        s.typst_form.source.insert("$ x $");
        s.preview_typst();
        drain(&mut commands);
        s.send_typst(&mut Tx::default());
        let (request, _) = commands.try_next().expect("upload");
        if parked {
            s.close_modal();
        }

        apply(&mut s, Event::AccountRemoved(account.clone()));
        apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
        with_rooms(&mut s, &account, &["!one:x"], Vec::new());
        s.select_room("!one:x");
        s.open_typst(ComposerTarget::Room);

        assert!(s.typst_form.source.text.is_empty());
    }
}

#[test]
fn a_sent_typst_draft_should_leave_another_composer_editor_open() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ x $");
    s.preview_typst();
    drain(&mut commands);
    s.send_typst(&mut Tx::default());
    let (request, _) = commands.try_next().expect("upload");

    s.close_modal();
    s.select_room("!two:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ y $");
    apply(&mut s, Event::Finished { request, result: Ok(()) });

    assert!(matches!(s.modal, Some(Modal::Typst)) && s.typst_form.source.text == "$ y $");
}

#[test]
fn a_closed_typst_preview_should_make_way_for_the_latest_editor() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_rendering = true;
    s.typst_form.source.insert("$ x $");
    s.preview_typst();
    let Some(TypstPreview::Rendering(old)) = s.typst_form.preview() else { panic!("old render") };
    let old = Arc::downgrade(old);

    s.close_modal();
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ y $");
    s.preview_typst();
    assert_eq!(old.strong_count(), 0);
    assert!(!s.can_send_typst());
    s.typst_rendered(&old, Err(crate::platform::typst::RenderError::Cancelled));

    assert!(s.can_send_typst());
}

#[test]
fn editing_typst_source_should_cancel_its_queued_preview() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_rendering = true;
    s.typst_form.source.insert("$ x $");
    s.preview_typst();
    let Some(TypstPreview::Rendering(old)) = s.typst_form.preview() else { panic!("queued render") };
    let old = Arc::downgrade(old);

    s.typst_form.source.insert(" changed");
    s.typst_source_changed();

    assert_eq!(old.strong_count(), 0);
    assert!(s.typst_form.can_render());
}

#[test]
fn previewing_unchanged_typst_source_should_keep_the_same_rendering() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ x^2 $");
    s.preview_typst();
    let Some(TypstPreview::Ready(rendering)) = s.typst_form.preview() else { panic!("ready preview") };
    let png = rendering.png.clone();

    s.preview_typst();

    let Some(TypstPreview::Ready(rendering)) = s.typst_form.preview() else { panic!("ready preview") };
    assert!(Arc::ptr_eq(&rendering.png, &png));
}

#[test]
fn changing_typst_source_should_prevent_sending_an_old_preview() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.open_typst(ComposerTarget::Room);
    s.typst_form.source.insert("$ x^2 $");
    s.preview_typst();
    s.typst_form.source.insert(" changed");
    drain(&mut commands);

    s.send_typst(&mut Tx::default());

    assert!(!all_commands(&mut commands).iter().any(|command| matches!(command, Command::Send { .. })));
}

#[test]
fn opening_the_emoji_picker_should_clear_its_search() {
    let (mut s, _commands) = state();
    s.emoji_search.insert("old");
    s.toggle_popover(Popover::Emoji(EmojiFor::Composer(ComposerTarget::Room)));
    assert!(s.emoji_search.text.is_empty() && s.emoji_search.focused);
}

// ----- editing and deleting ---------------------------------------------------------------------

/// A room with the user's message `$mine` ("helo") and someone else's after it.
fn with_own_message(s: &mut State) -> AccountId {
    let id = AccountId::new("@a:example.org");
    with_rooms(s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let message = |event_id: &str, sender_id: &str, body: &str| matrix_core::TimelineEntry {
        id: event_id.into(),
        kind: matrix_core::EntryKind::Message(Box::new(Message {
            event_id: event_id.into(),
            sender_id: sender_id.into(),
            content: MessageContent::Text { body: body.into(), html: None },
            editable: sender_id == "@a:example.org",
            ..Message::default()
        })),
    };
    let entries = vec![message("$mine", "@a:example.org", "helo"), message("$theirs", "@b:example.org", "hi")];
    let diffs = vec![matrix_core::TimelineDiff::Reset(entries)];
    apply(s, Event::TimelineChanged { account: id.clone(), key: TimelineKey::room("!one:x"), diffs });
    id
}

#[test]
fn up_in_an_empty_composer_should_edit_the_users_last_message() {
    let (mut s, _) = state();
    with_own_message(&mut s);
    assert!(s.edit_last(ComposerTarget::Room, &mut Tx::default()));
    let editing = s.composer.editing.as_ref().map(|editing| editing.target.event_id.as_str());
    assert_eq!((editing, s.composer.edit.text.as_str()), (Some("$mine"), "helo"));
}

#[test]
fn sending_an_edit_should_change_the_message_instead_of_sending_a_new_one() {
    let (mut s, mut commands) = state();
    with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let sent = all_commands(&mut commands);
    assert!(
        sent.iter()
            .any(|c| matches!(c, Command::Edit { event_id, body, .. } if event_id == "$mine" && body == "helo!"))
    );
    assert!(!sent.iter().any(|c| matches!(c, Command::Send { .. })));
}

#[test]
fn an_edit_should_take_back_a_spoiler_stripped_into_code_before_it_goes() {
    let (mut s, mut commands) = state();
    with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.format(crate::state::Format::CodeBlock);
    s.composer.edit.set_selection(4, 4);
    s.composer.edit.insert("\n");
    s.composer.edit.toggle_block(rune::Block::Code);
    s.composer.edit.insert_pill("spoiler", "secret");
    s.composer.keep_pills();
    s.composer.edit.set_selection(4, 5);
    s.composer.edit.insert("");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let sent = all_commands(&mut commands);
    let html = sent.iter().find_map(|c| match c {
        Command::Edit { html, .. } => Some(html.clone().unwrap_or_default()),
        _ => None,
    });
    assert!(html.as_deref().is_some_and(|html| html.contains("data-mx-spoiler")), "{html:?}");
}

#[test]
fn deleting_a_message_should_ask_first_then_delete_it() {
    let (mut s, mut commands) = state();
    with_own_message(&mut s);
    drain(&mut commands);
    s.delete_message(TimelineKey::room("!one:x"), "$mine");
    assert!(all_commands(&mut commands).is_empty());
    s.confirm();
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::Redact { event_id, .. } if event_id == "$mine"))
    );
}

#[test]
fn an_edit_left_by_navigating_should_come_back_with_its_room() {
    let (mut s, _) = state();
    let id = with_own_message(&mut s);
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.composer.edit.insert("draft");
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    s.select_room("!two:x");
    assert!(s.composer.editing.is_none());
    // The room's draft stays with the room.
    assert_eq!(s.composer.edit.text, "");
    s.select_room("!one:x");
    assert_eq!((s.composer.editing.is_some(), s.composer.edit.text.as_str()), (true, "helo!"));
    s.cancel_edit(ComposerTarget::Room);
    assert_eq!(s.composer.edit.text, "draft");
}

#[test]
fn replying_should_end_an_edit() {
    let (mut s, _) = state();
    with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    let theirs = Message { event_id: "$theirs".into(), sender_name: "b".into(), ..Message::default() };
    s.start_reply(ComposerTarget::Room, &theirs, &mut Tx::default());
    assert!(s.composer.editing.is_none());
    assert_eq!(s.composer.reply_to.as_ref().map(|reply| reply.event_id.as_str()), Some("$theirs"));
}

#[test]
fn a_failed_edit_should_come_back_into_the_composer() {
    let (mut s, mut commands) = state();
    with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let Some((request, _)) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::Edit { .. })) else {
        panic!("expected an edit");
    };
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    assert_eq!((s.composer.editing.is_some(), s.composer.edit.text.as_str()), (true, "helo!"));
    assert!(s.notice.is_some());
}

#[test]
fn an_edit_should_take_no_attachments() {
    let (mut s, _) = state();
    with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.attach_files_to(ComposerTarget::Room, &[PathBuf::from("/a.png")]);
    assert!(s.composer.attachments.is_empty());
}

#[test]
fn pasted_markdown_should_go_in_as_written() {
    let (mut s, _) = state();
    let table = "| Name | Score |\n|---|---|\n| Ada | 9 |";
    let content = rune::clipboard::ClipboardContent::new(table)
        .with_html("<table><tr><td>Name</td><td>Score</td></tr><tr><td>Ada</td><td>9</td></tr></table>");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.text, table);
}

#[test]
fn copied_inline_code_should_paste_as_code() {
    let (mut s, _) = state();
    let html = "<code>__init__</code>";
    let content = rune::clipboard::ClipboardContent::new("__init__").with_html(html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(html, "__init__");
    }
    let (_, sent) = s.composer.take_outgoing(crate::state::Emoticons::AsEmoji);
    let html = match sent.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    assert_eq!(html, "<p><code>__init__</code></p>");
}

#[test]
fn a_copied_link_named_like_markdown_should_paste_as_a_link() {
    let (mut s, _) = state();
    let content = rune::clipboard::ClipboardContent::new("__init__.py")
        .with_html("<a href=\"https://x.org/init\">__init__.py</a>");
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html("<a href=\"https://x.org/init\">__init__.py</a>", "__init__.py");
    }
    let (_, sent) = s.composer.take_outgoing(crate::state::Emoticons::AsEmoji);
    let html = match sent.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    assert_eq!(html, "<p><a href=\"https://x.org/init\">__init__.py</a></p>");
}

#[test]
fn a_copied_address_in_code_should_paste_as_code() {
    let (mut s, _) = state();
    s.composer.edit.insert("see this");
    s.composer.edit.set_selection(4, 8);
    let content =
        rune::clipboard::ClipboardContent::new("https://x.org/api").with_html("<code>https://x.org/api</code>");
    assert!(!s.paste_into_composer(ComposerTarget::Room, &content), "the editor pastes the code");
    assert!(s.composer.link.is_none() && s.composer.edit.text == "see this");
}

#[test]
fn an_address_pasted_in_a_code_block_should_paste_as_text() {
    let (mut s, _) = state();
    s.composer.format(crate::state::Format::CodeBlock);
    let content = rune::clipboard::ClipboardContent::new("https://matrix.org");
    assert!(!s.paste_into_composer(ComposerTarget::Room, &content));
}

#[test]
fn a_failed_edit_should_come_back_when_its_room_shows_again() {
    let (mut s, mut commands) = state();
    let id = with_own_message(&mut s);
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let Some((request, _)) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::Edit { .. })) else {
        panic!("expected an edit");
    };
    s.select_room("!two:x");
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert!(s.composer.editing.is_none());
    s.select_room("!one:x");
    assert_eq!((s.composer.editing.is_some(), s.composer.edit.text.as_str()), (true, "helo!"));
}

#[test]
fn editing_should_wait_for_a_voice_memo_being_recorded() {
    let (mut s, _) = state();
    with_own_message(&mut s);
    s.start_voice_memo(ComposerTarget::Room);
    assert!(s.composer.voice.is_some());
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    assert!(s.composer.editing.is_none());
}

#[test]
fn a_failed_edit_should_come_back_once_the_composer_is_free() {
    let (mut s, mut commands) = state();
    with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let Some((request, _)) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::Edit { .. })) else {
        panic!("expected an edit");
    };
    s.start_voice_memo(ComposerTarget::Room);
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert!(s.composer.editing.is_none());
    s.cancel_voice_memo(ComposerTarget::Room);
    assert_eq!((s.composer.editing.is_some(), s.composer.edit.text.as_str()), (true, "helo!"));
}

#[test]
fn removing_an_account_should_drop_its_kept_edits() {
    let (mut s, _) = state();
    let id = with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    apply(&mut s, Event::AccountRemoved(id));
    with_own_message(&mut s);
    assert!(s.composer.editing.is_none());
}

#[test]
fn switching_threads_should_keep_the_threads_edit() {
    let (mut s, _) = state();
    let id = with_own_message(&mut s);
    s.open_thread("$mine");
    let reply = matrix_core::TimelineEntry {
        id: "$reply".into(),
        kind: matrix_core::EntryKind::Message(Box::new(Message {
            event_id: "$reply".into(),
            sender_id: "@a:example.org".into(),
            content: MessageContent::Text { body: "in thread".into(), html: None },
            editable: true,
            ..Message::default()
        })),
    };
    let key = TimelineKey::thread("!one:x", "$mine");
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![reply])];
    apply(&mut s, Event::TimelineChanged { account: id, key, diffs });
    assert!(s.edit_last(ComposerTarget::Thread, &mut Tx::default()));
    s.thread_composer.edit.insert("!");
    s.open_thread("$theirs");
    assert!(s.thread_composer.editing.is_none());
    s.open_thread("$mine");
    assert_eq!((s.thread_composer.editing.is_some(), s.thread_composer.edit.text.as_str()), (true, "in thread!"));
}

/// The user's own text message `event_id`, as the timeline holds it.
fn own_entry(event_id: &str, body: &str) -> matrix_core::TimelineEntry {
    let message = Message { event_id: event_id.into(), ..own_message(body) };
    matrix_core::TimelineEntry { id: event_id.into(), kind: matrix_core::EntryKind::Message(Box::new(message)) }
}

/// Sends an edit of the user's last message, `!` added, and gives its request.
fn send_edit(s: &mut State, commands: &mut DetachedCommands) -> RequestId {
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    s.composer.edit.insert("!");
    drain(commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    drain(commands).into_iter().find(|(_, c)| matches!(c, Command::Edit { .. })).map(|(request, _)| request).unwrap()
}

#[test]
fn a_refused_edit_of_a_removed_account_should_not_come_back() {
    let (mut s, mut commands) = state();
    let id = with_own_message(&mut s);
    let request = send_edit(&mut s, &mut commands);
    apply(&mut s, Event::AccountRemoved(id));
    with_own_message(&mut s);
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    assert!(s.composer.editing.is_none());
}

#[test]
fn editing_a_message_with_a_kept_edit_should_bring_it_back() {
    let (mut s, mut commands) = state();
    let id = with_own_message(&mut s);
    let diffs = vec![matrix_core::TimelineDiff::PushBack(own_entry("$later", "later"))];
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::room("!one:x"), diffs });
    let mine = Message { event_id: "$mine".into(), ..own_message("helo") };
    let later = Message { event_id: "$later".into(), ..own_message("later") };
    s.start_edit(ComposerTarget::Room, &mine, &mut Tx::default());
    s.composer.edit.insert("!");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let request =
        drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::Edit { .. })).map(|(r, _)| r).unwrap();
    s.start_edit(ComposerTarget::Room, &later, &mut Tx::default());
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    s.start_edit(ComposerTarget::Room, &mine, &mut Tx::default());
    assert_eq!(s.composer.edit.text, "helo!");
    // The edit of the later message changed nothing, so it isn't kept.
    assert!(s.set_aside.is_empty());
}

#[test]
fn editing_a_message_from_another_timeline_should_drop_its_kept_edit() {
    let (mut s, _) = state();
    let id = with_own_message(&mut s);
    s.open_thread("$mine");
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![own_entry("$mine", "helo")])];
    apply(&mut s, Event::TimelineChanged { account: id, key: TimelineKey::thread("!one:x", "$mine"), diffs });
    s.edit_last(ComposerTarget::Thread, &mut Tx::default());
    s.thread_composer.edit.insert("!");
    s.open_thread("$theirs");
    s.start_edit(ComposerTarget::Room, &own_message("helo"), &mut Tx::default());
    assert_eq!(s.composer.edit.text, "helo");
    assert!(s.set_aside.is_empty());
}

fn own_message(body: &str) -> Message {
    Message {
        event_id: "$mine".into(),
        sender_id: "@a:example.org".into(),
        content: MessageContent::Text { body: body.into(), html: None },
        editable: true,
        ..Message::default()
    }
}

/// The room composer editing `$mine` ("helo?"), and the thread of `$mine` editing it too
/// ("helo!") until the user switches to another thread, which keeps that edit.
fn edits_in_room_and_thread(s: &mut State) {
    let id = with_own_message(s);
    with_rooms(s, &id, &["!one:x", "!two:x"], Vec::new());
    s.start_edit(ComposerTarget::Room, &own_message("helo"), &mut Tx::default());
    s.composer.edit.insert("?");
    s.open_thread("$mine");
    let diffs = vec![matrix_core::TimelineDiff::Reset(vec![own_entry("$mine", "helo")])];
    apply(s, Event::TimelineChanged { account: id, key: TimelineKey::thread("!one:x", "$mine"), diffs });
    s.edit_last(ComposerTarget::Thread, &mut Tx::default());
    s.thread_composer.edit.insert("!");
    s.open_thread("$theirs");
}

#[test]
fn sending_an_edit_should_drop_an_edit_of_the_message_kept_from_its_thread() {
    let (mut s, _) = state();
    edits_in_room_and_thread(&mut s);
    assert_eq!(s.set_aside.len(), 1);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(s.set_aside.is_empty());
}

#[test]
fn keeping_an_edit_should_replace_one_of_the_message_kept_from_its_thread() {
    let (mut s, _) = state();
    edits_in_room_and_thread(&mut s);
    s.select_room("!two:x");
    let kept: Vec<&str> = s.set_aside.iter().map(|edit| edit.body.as_str()).collect();
    assert_eq!(kept, ["helo?"]);
}

#[test]
fn typing_a_search_should_also_search_only_the_active_accounts_messages() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    drain(&mut commands);
    s.search.field.insert("device");
    rest_search(&mut s);
    assert!(all_commands(&mut commands).iter().any(
        |c| matches!(c, Command::SearchMessages { account: owner, term, .. } if owner == &account && term == "device")
    ));
}

#[test]
fn an_obsolete_message_search_should_not_fill_a_new_query() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.search.field.insert("device");
    rest_search(&mut s);
    let request = s.search.message_request().unwrap();
    s.search.field = TextEdit::new("other");
    s.search.messages_found(request, vec![message_hit()]);
    assert!(s.search.messages.is_empty());
}

#[test]
fn a_failed_message_search_should_finish_its_loading_state() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.search.field.insert("device");
    rest_search(&mut s);
    let request = s.search.message_request().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("store unavailable".into()) });
    assert!(s.search.message_status == SearchStatus::Failed);
}

fn message_hit() -> matrix_core::MessageHit {
    matrix_core::MessageHit {
        room_id: "!one:x".into(),
        event_id: "$hit".into(),
        thread: None,
        sender: "@a:example.org".into(),
        timestamp_ms: 10,
        body: "hello device".into(),
        highlights: vec![6, 7, 8, 9, 10, 11],
    }
}

#[test]
fn picking_a_thread_message_should_open_its_thread() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    let hit = matrix_core::MessageHit { thread: Some("$root".into()), ..message_hit() };
    s.open_found_message(&hit);
    assert_eq!(s.message_jump.as_ref().map(|jump| &jump.key), Some(&TimelineKey::thread("!one:x", "$root")));
}

#[test]
fn search_usage_should_stay_with_its_own_account() {
    let (mut s, _) = state();
    let a = AccountId::new("@a:example.org");
    let b = AccountId::new("@b:example.org");
    with_rooms(&mut s, &a, &["!one:x"], Vec::new());
    with_rooms(&mut s, &b, &["!one:x"], Vec::new());
    let usage = matrix_core::SearchUsage {
        rooms: std::collections::BTreeMap::from([("!one:x".into(), 8)]),
        ..matrix_core::SearchUsage::default()
    };
    apply(&mut s, Event::SearchUsage { account: a.clone(), usage });
    assert_eq!(
        (
            s.accounts.get(&a).unwrap().search_usage.room("!one:x"),
            s.accounts.get(&b).unwrap().search_usage.room("!one:x")
        ),
        (8, 0)
    );
}

#[test]
fn leaving_a_search_should_cancel_its_message_request() {
    let leave: &[fn(&mut State)] = &[
        |s| s.open_found_room("!one:x"),
        |s| s.open_found_space("!space:x"),
        |s| s.open_direct_chat("@grace:example.org"),
        |s| s.open_typed_link("#rust:matrix.org"),
        |s| s.select_account(&AccountId::new("@b:example.org")),
        |s| apply(s, Event::AccountRemoved(AccountId::new("@a:example.org"))),
    ];
    for leave in leave {
        let (mut s, mut commands) = state();
        with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
        with_rooms(&mut s, &AccountId::new("@b:example.org"), &[], Vec::new());
        s.search.field.insert("device");
        rest_search(&mut s);
        let request = s.search.message_request().unwrap();
        drain(&mut commands);
        leave(&mut s);
        assert!(
            all_commands(&mut commands)
                .iter()
                .any(|c| matches!(c, Command::Cancel(cancelled) if *cancelled == request))
        );
    }
}

#[test]
fn a_room_being_shown_should_record_one_visit_before_its_timeline_opens() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!one:x");
    s.select_room("!one:x");
    assert_eq!(all_commands(&mut commands).iter().filter(|c| matches!(c, Command::VisitRoom { .. })).count(), 1);
}

fn looking_for_message() -> (State, DetachedCommands) {
    let (mut s, mut commands) = scrolled_room();
    let account = AccountId::new("@a:example.org");
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::TimelineChanged { account, key, diffs: vec![matrix_core::TimelineDiff::Reset(Vec::new())] });
    s.open_found_message(&message_hit());
    drain(&mut commands);
    (s, commands)
}

#[test]
fn finding_an_older_message_should_wait_for_each_history_page() {
    let (mut s, mut commands) = looking_for_message();
    s.position_message(&mut Tx::default());
    s.position_message(&mut Tx::default());
    assert_eq!(all_commands(&mut commands).iter().filter(|c| matches!(c, Command::LoadOlder { .. })).count(), 1);
}

#[test]
fn finding_an_older_message_should_pause_after_a_history_error() {
    let (mut s, mut commands) = looking_for_message();
    apply(
        &mut s,
        Event::HistoryFailed {
            account: AccountId::new("@a:example.org"),
            key: TimelineKey::room("!one:x"),
            error: "offline".into(),
        },
    );
    s.position_message(&mut Tx::default());
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::LoadOlder { .. })));
}

#[test]
fn exhausting_history_should_report_that_the_message_is_unavailable() {
    let (mut s, _) = looking_for_message();
    apply(
        &mut s,
        Event::HistoryLoaded {
            account: AccountId::new("@a:example.org"),
            key: TimelineKey::room("!one:x"),
            reached_start: true,
        },
    );
    s.position_message(&mut Tx::default());
    assert!(s.message_jump.is_none() && s.notice.as_deref() == Some(t!("search.message_unavailable")));
}

#[test]
fn navigating_away_should_stop_looking_for_the_message() {
    let (mut s, mut commands) = looking_for_message();
    s.show_overview();
    s.position_message(&mut Tx::default());
    assert!(s.message_jump.is_none());
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::LoadOlder { .. })));
}

#[test]
fn looking_for_a_message_should_not_mark_the_newest_message_read() {
    let (mut s, mut commands) = looking_for_message();
    let account = AccountId::new("@a:example.org");
    let key = TimelineKey::room("!one:x");
    s.accounts.timeline_mut(&account, &key).unwrap().read_up_to = Some("$newest".into());
    s.mark_timeline_read(account, key);
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::MarkRead { .. })));
}

#[test]
fn loading_the_matching_message_should_finish_the_jump() {
    let (mut s, _) = looking_for_message();
    let entry = matrix_core::TimelineEntry {
        id: "stable-row-id".into(),
        kind: matrix_core::EntryKind::Message(Box::new(Message { event_id: "$hit".into(), ..Message::default() })),
    };
    apply(
        &mut s,
        Event::TimelineChanged {
            account: AccountId::new("@a:example.org"),
            key: TimelineKey::room("!one:x"),
            diffs: vec![matrix_core::TimelineDiff::PushFront(entry)],
        },
    );
    s.position_message(&mut Tx::default());
    assert!(s.message_jump.is_none());
}

#[test]
fn retrying_a_timeline_subscription_should_not_record_another_room_visit() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!one:x");
    let request = drain(&mut commands)
        .into_iter()
        .find_map(|(request, command)| matches!(command, Command::OpenTimeline { .. }).then_some(request))
        .unwrap();
    apply(&mut s, Event::Finished { request, result: Err("timeline closed".into()) });
    s.retry_history(&TimelineKey::room("!one:x"));
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::VisitRoom { .. })));
}

#[test]
fn a_failed_forward_should_keep_the_destination_picker_available() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.start_forward(TimelineKey::thread("!one:x", "$root"), "$reply".into());
    s.forward_to("!other:x".into());
    let (request, command) = commands.try_next().expect("forward command");
    assert!(
        matches!(command, Command::Forward { key, event_id, room_id, .. } if key.thread.as_deref() == Some("$root") && event_id == "$reply" && room_id == "!other:x")
    );
    apply(&mut s, Event::Finished { request, result: Err("forbidden".into()) });
    assert!(matches!(s.modal, Some(Modal::Forward { sending: None, .. })));
}

#[test]
fn an_earlier_forward_should_not_close_a_later_destination_picker() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.start_forward(TimelineKey::room("!one:x"), "$old".into());
    s.forward_to("!other:x".into());
    let (request, _) = commands.try_next().expect("forward command");
    s.start_forward(TimelineKey::room("!one:x"), "$new".into());
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(matches!(s.modal, Some(Modal::Forward { event_id, .. }) if event_id == "$new"));
}

#[test]
fn changing_pins_should_refresh_the_open_pinned_list() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.show_side(SidePanel::Pins);
    drain(&mut commands);
    let data = s.accounts.get(&id).expect("account");
    let (mut rooms, spaces) = (data.rooms.clone(), data.spaces.clone());
    rooms.iter_mut().find(|r| r.room_id == "!one:x").expect("room").pinned.push("$new".into());
    apply(&mut s, Event::RoomsUpdated { account: id, list: RoomList { rooms, spaces, invitations: Vec::new() } });
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ListPinnedMessages { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn opening_a_read_indicator_should_request_the_complete_member_list() {
    let (mut s, mut commands) = state();
    crate::demo::read_receipts(&mut s);
    drain(&mut commands);
    s.toggle_message_people(&TimelineKey::room(crate::demo::DEMO_THREAD.0), "$read-demo", MessagePeople::Readers);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListMembers { room_id, all: true, .. } if room_id == crate::demo::DEMO_THREAD.0)));
}

#[test]
fn thread_read_indicators_should_stay_hidden_until_the_sdk_distinguishes_threads() {
    let (mut s, _) = state();
    crate::demo::read_receipts(&mut s);
    s.open_thread("$read-demo");
    assert!(
        !s.active_account().unwrap().readers(&TimelineKey::room(crate::demo::DEMO_THREAD.0), "$read-demo").is_empty()
    );
    s.toggle_message_people(
        &TimelineKey::thread(crate::demo::DEMO_THREAD.0, "$read-demo"),
        "$read-demo",
        MessagePeople::Readers,
    );
    assert!(s.popover.is_none());
}

#[test]
fn read_indicator_profiles_should_fall_back_to_the_user_id() {
    let (mut s, _) = state();
    crate::demo::read_receipts(&mut s);
    assert_eq!(
        s.active_account().unwrap().reader(crate::demo::DEMO_THREAD.0, "@unknown:example.org"),
        matrix_core::Person { id: "@unknown:example.org".into(), name: "@unknown:example.org".into(), avatar: None }
    );
}
#[test]
fn an_unfiltered_search_should_request_each_source_for_the_active_account() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &[], Vec::new());
    drain(&mut commands);
    s.search.field.insert("rust");
    rest_search(&mut s);
    let searches: Vec<_> = all_commands(&mut commands)
        .into_iter()
        .filter(|c| {
            matches!(c, Command::SearchPeople { .. } | Command::SearchMessages { .. } | Command::SearchDirectory { .. })
        })
        .collect();
    assert_eq!(
        searches,
        vec![
            Command::SearchMessages { account: account.clone(), term: "rust".into(), scope: Default::default() },
            Command::SearchPeople { account: account.clone(), term: "rust".into() },
            Command::SearchDirectory {
                account: account.clone(),
                term: "rust".into(),
                kind: matrix_core::DirectoryKind::Rooms
            },
            Command::SearchDirectory { account, term: "rust".into(), kind: matrix_core::DirectoryKind::Spaces },
        ]
    );
}

#[test]
fn a_filter_should_only_search_its_selected_source() {
    for (filter, command) in [
        (
            SearchFilter::Spaces,
            Command::SearchDirectory {
                account: AccountId::new("@a:example.org"),
                term: "rust".into(),
                kind: matrix_core::DirectoryKind::Spaces,
            },
        ),
        (
            SearchFilter::Rooms,
            Command::SearchDirectory {
                account: AccountId::new("@a:example.org"),
                term: "rust".into(),
                kind: matrix_core::DirectoryKind::Rooms,
            },
        ),
        (
            SearchFilter::People,
            Command::SearchPeople { account: AccountId::new("@a:example.org"), term: "rust".into() },
        ),
        (
            SearchFilter::Messages,
            Command::SearchMessages {
                account: AccountId::new("@a:example.org"),
                term: "rust".into(),
                scope: Default::default(),
            },
        ),
    ] {
        let (mut s, mut commands) = state();
        with_rooms(&mut s, &AccountId::new("@a:example.org"), &[], Vec::new());
        s.search.field.insert("rust");
        s.select_search_filter(filter);
        drain(&mut commands);
        rest_search(&mut s);
        assert_eq!(all_commands(&mut commands), [command]);
    }
}

#[test]
fn changing_filters_should_cancel_requests_and_ignore_their_answers() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &[], Vec::new());
    s.search.field.insert("rust");
    rest_search(&mut s);
    let old = s.search.requests();
    let directory = s.search.public_spaces.status.request().unwrap();
    drain(&mut commands);
    s.select_search_filter(SearchFilter::People);
    apply(&mut s, Event::DirectoryFound { request: directory, rooms: vec![directory_room(true)] });
    assert!(s.search.public_spaces.rooms.is_empty());
    assert_eq!(all_commands(&mut commands), old.into_iter().map(Command::Cancel).collect::<Vec<_>>());
}

#[test]
fn a_directory_response_for_changed_text_should_be_ignored_before_the_next_poll() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &[], Vec::new());
    s.search.field.insert("rust");
    rest_search(&mut s);
    let request = s.search.public_rooms.status.request().unwrap();
    s.search.field = TextEdit::new("other");
    apply(&mut s, Event::DirectoryFound { request, rooms: vec![directory_room(false)] });
    assert!(s.search.public_rooms.rooms.is_empty());
}

#[test]
fn a_directory_failure_should_finish_only_its_own_source() {
    let (mut s, _) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &[], Vec::new());
    s.search.field.insert("rust");
    rest_search(&mut s);
    let request = s.search.public_rooms.status.request().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("unavailable".into()) });
    assert_eq!(s.search.public_rooms.status, SearchStatus::Failed);
    assert!(s.search.public_spaces.status.request().is_some());
    assert!(s.search.message_request().is_some());
}

fn directory_room(space: bool) -> matrix_core::RoomPreview {
    matrix_core::RoomPreview {
        room_id: "!public:example.org".into(),
        alias: Some("#public:example.org".into()),
        name: Some("Public".into()),
        topic: None,
        avatar: None,
        member_count: 80,
        join_rule: Some(matrix_core::JoinRule::Public),
        space,
        joined: false,
        invited: false,
    }
}

#[test]
fn picking_a_directory_result_should_preview_it_for_the_search_account_without_joining() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &[], Vec::new());
    drain(&mut commands);
    s.open_directory_result(&directory_room(true));
    assert!(all_commands(&mut commands).is_empty());
    let Some(Modal::Link(dialog)) = s.modal else { panic!("expected room preview") };
    assert_eq!(dialog.account, account);
    assert_eq!(dialog.link.via, ["example.org"]);
    assert!(matches!(dialog.step, LinkStep::Preview(room) if room.space));
}

#[test]
fn directory_results_should_request_their_avatar_as_soon_as_they_arrive() {
    let (mut s, mut commands) = state();
    s.media.attach(Arc::new(|| {}));
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &[], Vec::new());
    s.search.field.insert("public");
    rest_search(&mut s);
    let request = s.search.public_rooms.status.request().unwrap();
    drain(&mut commands);
    let avatar = matrix_core::MediaRef::opaque("public-avatar");
    let room = matrix_core::RoomPreview { avatar: Some(avatar.clone()), ..directory_room(false) };
    apply(&mut s, Event::DirectoryFound { request, rooms: vec![room] });
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command,
        Command::FetchMedia { account: owner, media, size } if owner == &account && media == &avatar && size == &AVATAR_SIZE
    )));
}

/// An account whose one room shows a picture, fetched and loaded; returns that picture.
fn listed_picture(s: &mut State, commands: &mut DetachedCommands, id: &AccountId) -> MediaRef {
    s.media.attach(Arc::new(|| {}));
    let avatar = MediaRef::opaque("room-avatar");
    apply(s, Event::AccountAdded(account(id.as_str())));
    let list = |unread| RoomList {
        rooms: vec![RoomSummary { avatar: Some(avatar.clone()), unread, ..room("!one:x") }],
        spaces: Vec::new(),
        invitations: Vec::new(),
    };
    apply(s, Event::RoomsUpdated { account: id.clone(), list: list(1) });
    let (request, _) = drain(commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::FetchMedia { media, .. } if media == &avatar))
        .expect("the listed picture to be fetched");
    let bytes: Arc<[u8]> = Arc::from(&b"an avatar"[..]);
    apply(s, Event::MediaLoaded { request, media: avatar.clone(), size: AVATAR_SIZE, bytes });
    avatar
}

fn change_the_room_list(s: &mut State, account: &AccountId, avatar: &MediaRef) {
    let room = RoomSummary { avatar: Some(avatar.clone()), unread: 5, ..room("!one:x") };
    let list = RoomList { rooms: vec![room], spaces: Vec::new(), invitations: Vec::new() };
    apply(s, Event::RoomsUpdated { account: account.clone(), list });
}

fn fetches(commands: &mut DetachedCommands, avatar: &MediaRef) -> bool {
    all_commands(commands).iter().any(|command| matches!(command, Command::FetchMedia { media, .. } if media == avatar))
}

#[test]
fn a_list_change_showing_the_same_pictures_should_not_fetch_them_again() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    let avatar = listed_picture(&mut s, &mut commands, &account);
    change_the_room_list(&mut s, &account, &avatar);
    assert!(!fetches(&mut commands, &avatar));
}

#[test]
fn a_listed_picture_let_go_of_should_be_fetched_again_when_the_lists_change() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    let avatar = listed_picture(&mut s, &mut commands, &account);
    s.media.forget(&avatar);
    change_the_room_list(&mut s, &account, &avatar);
    assert!(fetches(&mut commands, &avatar));
}

fn read_member(id: &str, name: &str) -> matrix_core::RoomMember {
    matrix_core::RoomMember {
        person: matrix_core::Person { id: id.into(), name: name.into(), avatar: None },
        role: matrix_core::MemberRole::Member,
        presence: matrix_core::Presence::Unknown,
        status_message: None,
        verified: false,
        level: 0,
    }
}

fn post(s: &mut State, account: &AccountId, event_id: &str, sender: &str, name: &str) {
    let message = matrix_core::Message {
        event_id: event_id.into(),
        sender_id: sender.into(),
        sender_name: name.into(),
        ..matrix_core::Message::default()
    };
    apply(
        s,
        Event::TimelineChanged {
            account: account.clone(),
            key: TimelineKey::room("!one:x"),
            diffs: vec![matrix_core::TimelineDiff::PushBack(matrix_core::TimelineEntry {
                id: event_id.into(),
                kind: matrix_core::EntryKind::Message(Box::new(message)),
            })],
        },
    );
}

#[test]
fn a_reader_should_take_the_name_the_room_members_give_them() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    post(&mut s, &id, "$1", "@b:x", "Bea from a message");
    let members =
        matrix_core::Members { people: vec![read_member("@b:x", "Bea")], complete: true, ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!one:x".into(), members });
    assert_eq!(s.accounts.get(&id).unwrap().reader("!one:x", "@b:x").name, "Bea");
}

#[test]
fn a_newer_member_list_should_rename_its_readers() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    for name in ["Bea", "Beatrice"] {
        let members = matrix_core::Members {
            people: vec![read_member("@c:x", "Cy"), read_member("@b:x", name)],
            complete: true,
            ..Default::default()
        };
        apply(&mut s, Event::Members { request: None, account: id.clone(), room_id: "!one:x".into(), members });
    }
    assert_eq!(s.accounts.get(&id).unwrap().reader("!one:x", "@b:x").name, "Beatrice");
}

#[test]
fn a_reader_outside_the_members_should_take_their_newest_message_name() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    post(&mut s, &id, "$1", "@b:x", "Bea");
    assert_eq!(s.accounts.get(&id).unwrap().reader("!one:x", "@b:x").name, "Bea");
    post(&mut s, &id, "$2", "@b:x", "Beatrice");
    assert_eq!(s.accounts.get(&id).unwrap().reader("!one:x", "@b:x").name, "Beatrice");
}

#[test]
fn a_reader_the_room_knows_nothing_about_should_go_by_their_user_id() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    post(&mut s, &id, "$1", "@b:x", "Bea");
    assert_eq!(s.accounts.get(&id).unwrap().reader("!one:x", "@z:x").name, "@z:x");
}

/// A signed-in account with two rooms, the first open, and the commands sent so far drained.
fn two_rooms() -> (State, DetachedCommands, AccountId) {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    (s, commands, id)
}

fn type_into(s: &mut State, target: ComposerTarget, text: &str) {
    s.composer_mut(target).edit = TextEdit::new(text);
}

#[test]
fn a_draft_left_in_a_room_should_be_there_on_coming_back() {
    let (mut s, _, _) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "half a thought");
    s.select_room("!two:x");
    assert_eq!(s.composer.edit.text, "");
    s.select_room("!one:x");
    assert_eq!(s.composer.edit.text, "half a thought");
}

#[test]
fn a_draft_should_keep_its_reply_while_another_room_shows() {
    let (mut s, _, _) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "yes");
    s.composer.reply_to =
        Some(ReplyTarget { event_id: "$q".into(), sender_name: "Grace".into(), excerpt: "Lunch?".into() });
    s.select_room("!two:x");
    assert_eq!(s.composer.reply_to, None);
    s.select_room("!one:x");
    assert_eq!(s.composer.reply_to.as_ref().map(|reply| reply.event_id.as_str()), Some("$q"));
}

#[test]
fn a_threads_draft_should_come_back_with_its_thread() {
    let (mut s, _, _) = two_rooms();
    s.open_thread("$root");
    type_into(&mut s, ComposerTarget::Thread, "in the thread");
    s.open_thread("$other");
    assert_eq!(s.thread_composer.edit.text, "");
    s.open_thread("$root");
    assert_eq!(s.thread_composer.edit.text, "in the thread");
}

#[test]
fn leaving_a_room_should_keep_its_draft_in_the_store() {
    let (mut s, mut commands, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "for later");
    s.select_room("!two:x");
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { account, key, draft: Some(draft) }
        if *account == id && *key == TimelineKey::room("!one:x") && draft.body == "for later")));
}

#[test]
fn sending_should_forget_the_kept_draft_at_once() {
    let (mut s, mut commands, _) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "for later");
    s.select_room("!two:x");
    s.select_room("!one:x");
    drain(&mut commands);
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    s.poll(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { key, draft: None, .. } if *key == TimelineKey::room("!one:x"))));
}

/// The account's drafts as the Drafts page lists them: where, and what they say.
fn drafts_of(s: &State, id: &AccountId) -> Vec<(TimelineKey, String)> {
    s.accounts.get(id).unwrap().drafts.all().iter().map(|kept| (kept.key.clone(), kept.draft.body.clone())).collect()
}

fn kept_draft(key: TimelineKey, body: &str, updated_ms: u64) -> matrix_core::KeptDraft {
    matrix_core::KeptDraft { key, draft: matrix_core::Draft { body: body.into(), html: None }, updated_ms }
}

#[test]
fn an_accounts_drafts_should_be_asked_for_once_its_rooms_are_known() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    let asked = all_commands(&mut commands).iter().filter(|c| matches!(c, Command::ListDrafts { .. })).count();
    assert_eq!(asked, 1);
}

#[test]
fn drafts_that_failed_to_list_should_be_asked_for_again() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    let (request, _) = drain(&mut commands).into_iter().find(|(_, c)| matches!(c, Command::ListDrafts { .. })).unwrap();
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::ListDrafts { .. })));
}

#[test]
fn a_draft_left_in_a_room_should_be_listed_on_the_drafts_page() {
    let (mut s, _, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "for later");
    s.select_room("!two:x");
    assert_eq!(drafts_of(&s, &id), [(TimelineKey::room("!one:x"), "for later".into())]);
}

#[test]
fn a_sent_draft_should_leave_the_drafts_page() {
    let (mut s, _, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "for later");
    s.select_room("!two:x");
    s.select_room("!one:x");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    s.poll(&mut Tx::default());
    assert_eq!(drafts_of(&s, &id), []);
}

#[test]
fn the_drafts_the_store_lists_should_show_the_one_written_last_first() {
    let (mut s, _, id) = two_rooms();
    let drafts =
        vec![kept_draft(TimelineKey::room("!two:x"), "older", 1), kept_draft(TimelineKey::room("!one:x"), "newer", 2)];
    apply(&mut s, Event::Drafts { account: id.clone(), drafts });
    let bodies: Vec<String> = drafts_of(&s, &id).into_iter().map(|(_, body)| body).collect();
    assert_eq!(bodies, ["newer", "older"]);
}

#[test]
fn a_draft_written_before_the_list_arrives_should_win_over_the_listed_one() {
    let (mut s, _, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "typed now");
    s.select_room("!two:x");
    apply(
        &mut s,
        Event::Drafts { account: id.clone(), drafts: vec![kept_draft(TimelineKey::room("!one:x"), "stale", 1)] },
    );
    assert_eq!(drafts_of(&s, &id), [(TimelineKey::room("!one:x"), "typed now".into())]);
}

#[test]
fn a_draft_read_in_its_room_should_join_the_drafts_page() {
    let (mut s, mut commands, id) = two_rooms();
    s.select_room("!two:x");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, c)| matches!(c, Command::LoadDraft { key, .. } if *key == TimelineKey::room("!two:x")))
        .unwrap();
    let draft = Some(matrix_core::Draft { body: "from before".into(), html: None });
    apply(&mut s, Event::DraftLoaded { request, account: id.clone(), key: TimelineKey::room("!two:x"), draft });
    assert_eq!(drafts_of(&s, &id), [(TimelineKey::room("!two:x"), "from before".into())]);
}

#[test]
fn a_listed_draft_should_be_back_in_its_composer_without_waiting_for_the_store() {
    let (mut s, mut commands, id) = two_rooms();
    apply(&mut s, Event::Drafts { account: id, drafts: vec![kept_draft(TimelineKey::room("!two:x"), "half done", 1)] });
    s.open_drafts();
    drain(&mut commands);
    s.open_draft(&TimelineKey::room("!two:x"));
    assert_eq!(s.composer.edit.text, "half done");
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::LoadDraft { .. })));
}

#[test]
fn a_listed_draft_should_join_a_reply_set_aside_before_its_read_answered() {
    let (mut s, mut commands, id) = two_rooms();
    s.select_room("!two:x");
    s.composer.reply_to = Some(ReplyTarget { event_id: "$q".into(), sender_name: "Ann".into(), excerpt: "q".into() });
    s.select_room("!one:x");
    apply(&mut s, Event::Drafts { account: id, drafts: vec![kept_draft(TimelineKey::room("!two:x"), "listed", 1)] });
    s.open_drafts();
    drain(&mut commands);
    s.open_draft(&TimelineKey::room("!two:x"));
    assert_eq!(s.composer.edit.text, "listed");
    assert_eq!(s.composer.reply_to.as_ref().map(|reply| reply.event_id.as_str()), Some("$q"));
}

#[test]
fn a_draft_written_while_typing_pauses_should_redraw_the_drafts_row() {
    let (mut s, _, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "half");
    let now = std::time::Instant::now();
    assert!(!s.keep_drafts(now, &mut Tx::default()), "a draft just typed waits");
    assert!(s.keep_drafts(now + super::drafts::EVERY, &mut Tx::default()));
    assert_eq!(drafts_of(&s, &id), [(TimelineKey::room("!one:x"), "half".into())]);
}

#[test]
fn opening_the_drafts_page_should_close_the_room() {
    let (mut s, _, _) = two_rooms();
    s.open_drafts();
    assert!(s.drafts_open() && s.active_room_id().is_none());
}

#[test]
fn opening_a_room_should_leave_the_drafts_page() {
    let (mut s, _, _) = two_rooms();
    s.open_drafts();
    s.select_room("!two:x");
    assert!(!s.drafts_open());
    s.show_overview();
    assert!(!s.drafts_open());
}

#[test]
fn opening_a_threads_draft_should_open_its_room_and_thread() {
    let (mut s, _, _) = two_rooms();
    s.open_drafts();
    s.open_draft(&TimelineKey::thread("!two:x", "$root"));
    assert_eq!((s.active_room_id(), s.active_thread()), (Some("!two:x"), Some("$root")));
}

#[test]
fn discarding_a_draft_should_forget_it_in_the_store_and_on_the_page() {
    let (mut s, mut commands, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "never mind");
    s.open_drafts();
    drain(&mut commands);
    s.ask_to_discard_draft(&TimelineKey::room("!one:x"));
    s.confirm();
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { key, draft: None, .. } if *key == TimelineKey::room("!one:x"))));
    assert_eq!(drafts_of(&s, &id), []);
}

#[test]
fn closing_the_discard_confirmation_should_keep_the_draft() {
    let (mut s, mut commands, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "keep me");
    s.open_drafts();
    drain(&mut commands);
    s.ask_to_discard_draft(&TimelineKey::room("!one:x"));
    s.close_modal();
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::SaveDraft { .. })));
    assert_eq!(drafts_of(&s, &id), [(TimelineKey::room("!one:x"), "keep me".into())]);
}

#[test]
fn a_draft_read_meanwhile_should_take_its_time_from_the_store_list() {
    let (mut s, mut commands, id) = two_rooms();
    s.select_room("!two:x");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, c)| matches!(c, Command::LoadDraft { key, .. } if *key == TimelineKey::room("!two:x")))
        .unwrap();
    let draft = Some(matrix_core::Draft { body: "old".into(), html: None });
    apply(&mut s, Event::DraftLoaded { request, account: id.clone(), key: TimelineKey::room("!two:x"), draft });
    let listed =
        vec![kept_draft(TimelineKey::room("!one:x"), "newer", 2), kept_draft(TimelineKey::room("!two:x"), "old", 1)];
    apply(&mut s, Event::Drafts { account: id.clone(), drafts: listed });
    let bodies: Vec<String> = drafts_of(&s, &id).into_iter().map(|(_, body)| body).collect();
    assert_eq!(bodies, ["newer", "old"]);
}

#[test]
fn a_discarded_draft_should_not_come_back_in_its_room() {
    let (mut s, _, _) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "never mind");
    s.open_drafts();
    s.ask_to_discard_draft(&TimelineKey::room("!one:x"));
    s.confirm();
    s.select_room("!one:x");
    assert_eq!(s.composer.edit.text, "");
}

#[test]
fn a_listed_draft_never_opened_this_run_should_still_be_discarded_in_the_store() {
    let (mut s, mut commands, id) = two_rooms();
    apply(&mut s, Event::Drafts { account: id, drafts: vec![kept_draft(TimelineKey::room("!two:x"), "old", 1)] });
    s.open_drafts();
    drain(&mut commands);
    s.ask_to_discard_draft(&TimelineKey::room("!two:x"));
    s.confirm();
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { key, draft: None, .. } if *key == TimelineKey::room("!two:x"))));
}

#[test]
fn a_room_should_ask_the_store_for_its_draft_once() {
    let (mut s, mut commands, _) = two_rooms();
    s.select_room("!two:x");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, c)| matches!(c, Command::LoadDraft { key, .. } if *key == TimelineKey::room("!two:x")))
        .expect("draft asked");
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    s.select_room("!one:x");
    s.select_room("!two:x");
    assert!(
        !all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::LoadDraft { key, .. } if *key == TimelineKey::room("!two:x")))
    );
}

#[test]
fn a_kept_draft_should_fill_an_empty_composer() {
    let (mut s, _, id) = two_rooms();
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    assert_eq!(s.composer.edit.text, "from last time");
}

#[test]
fn a_kept_draft_should_not_replace_what_was_typed_meanwhile() {
    let (mut s, _, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "new words");
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    assert_eq!(s.composer.edit.text, "new words");
}

#[test]
fn a_kept_draft_for_a_room_no_longer_shown_should_wait_for_the_next_visit() {
    let (mut s, _, id) = two_rooms();
    s.select_room("!two:x");
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    assert_eq!(s.composer.edit.text, "");
    s.select_room("!one:x");
    assert_eq!(s.composer.edit.text, "from last time");
}

#[test]
fn a_draft_coming_back_should_not_tell_the_room_the_user_is_typing() {
    let (mut s, mut commands, id) = two_rooms();
    s.poll(&mut Tx::default());
    drain(&mut commands);
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    s.poll(&mut Tx::default());
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::Typing { typing: true, .. })));
}

#[test]
fn saving_a_message_should_ask_the_engine_to_save_it() {
    let (mut s, mut commands, id) = two_rooms();
    s.set_message_saved(&id, "!one:x", "$m", true);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SetSaved { account, room_id, event_id, saved: true }
        if *account == id && room_id == "!one:x" && event_id == "$m")));
}

#[test]
fn opening_saved_messages_should_list_them() {
    let (mut s, mut commands, id) = two_rooms();
    s.open_saved();
    assert!(matches!(&s.modal, Some(Modal::Saved(list)) if list.account == id));
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ListSavedMessages { account } if *account == id))
    );
}

fn saved_message(room_id: &str, event_id: &str) -> matrix_core::SavedMessage {
    matrix_core::SavedMessage {
        room_id: room_id.into(),
        saved_at_ms: Some(1),
        preview: matrix_core::MessagePreview {
            event_id: event_id.into(),
            sender_name: "Grace".into(),
            sender_id: "@grace:x".into(),
            sender_avatar: None,
            timestamp_ms: Some(1),
            body: Some("Remember this".into()),
            thread: None,
        },
    }
}

fn set_saved_ids(s: &mut State, id: &AccountId, room_id: &str, saved: &[&str]) {
    let data = s.accounts.get(id).expect("account");
    let (mut rooms, spaces) = (data.rooms.clone(), data.spaces.clone());
    rooms.iter_mut().find(|r| r.room_id == room_id).expect("room").saved =
        saved.iter().map(|id| (*id).to_owned()).collect();
    apply(s, Event::RoomsUpdated { account: id.clone(), list: RoomList { rooms, spaces, invitations: Vec::new() } });
}

#[test]
fn a_message_no_longer_saved_should_leave_the_list_at_once() {
    let (mut s, _, id) = two_rooms();
    set_saved_ids(&mut s, &id, "!one:x", &["$a", "$b"]);
    apply(
        &mut s,
        Event::SavedMessages {
            account: id.clone(),
            messages: vec![saved_message("!one:x", "$a"), saved_message("!one:x", "$b")],
        },
    );
    set_saved_ids(&mut s, &id, "!one:x", &["$b"]);
    let listed: Vec<_> =
        s.accounts.get(&id).expect("account").saved_messages().map(|m| m.preview.event_id.as_str()).collect();
    assert_eq!(listed, ["$b"]);
}

#[test]
fn a_message_saved_elsewhere_should_join_the_open_list() {
    let (mut s, mut commands, id) = two_rooms();
    s.open_saved();
    let (request, _) = drain(&mut commands).pop().expect("listed");
    apply(&mut s, Event::SavedMessages { account: id.clone(), messages: Vec::new() });
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    set_saved_ids(&mut s, &id, "!two:x", &["$new"]);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::ListSavedMessages { .. })));
}

#[test]
fn opening_a_saved_message_should_show_its_room() {
    let (mut s, _, _) = two_rooms();
    s.open_saved();
    s.open_saved_message(&AccountId::new("@a:example.org"), "!two:x", None, "$m");
    assert_eq!(s.modal, None);
    assert_eq!(s.active_room_id(), Some("!two:x"));
}

#[test]
fn a_kept_draft_should_not_return_once_the_user_typed_and_cleared_meanwhile() {
    let (mut s, mut commands, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "new words");
    s.poll(&mut Tx::default());
    type_into(&mut s, ComposerTarget::Room, "");
    s.poll(&mut Tx::default());
    drain(&mut commands);
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    assert_eq!(s.composer.edit.text, "");
    s.poll(&mut Tx::default());
    // What the user left (nothing) replaces the stored draft too.
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { key, draft: None, .. } if *key == TimelineKey::room("!one:x"))));
}

#[test]
fn losing_focus_should_write_a_changed_draft_at_once() {
    let (mut s, mut commands, _) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "almost done");
    s.poll(&mut Tx::default());
    drain(&mut commands);
    s.focus_changed(false);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { draft: Some(draft), .. } if draft.body == "almost done")));
}

#[test]
fn a_draft_changed_after_it_was_written_should_be_written_again() {
    let (mut s, mut commands, _) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "almost");
    s.focus_changed(false);
    drain(&mut commands);
    s.composer.edit.insert(" done");
    s.focus_changed(false);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { draft: Some(draft), .. } if draft.body == "almost done")));
}

#[test]
fn closing_a_thread_typed_in_should_tell_the_room_typing_stopped() {
    let (mut s, mut commands, _) = two_rooms();
    s.open_thread("$root");
    s.poll(&mut Tx::default());
    type_into(&mut s, ComposerTarget::Thread, "in the thread");
    s.poll(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::Typing { typing: true, .. })));
    s.close_thread();
    s.poll(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::Typing { typing: false, .. })));
}

#[test]
fn a_message_saved_while_the_list_loads_should_be_listed_after() {
    let (mut s, mut commands, id) = two_rooms();
    s.open_saved();
    let (request, _) = drain(&mut commands).pop().expect("listed");
    // Saved while the list was on its way: the list can't have it.
    set_saved_ids(&mut s, &id, "!two:x", &["$new"]);
    apply(&mut s, Event::SavedMessages { account: id.clone(), messages: Vec::new() });
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::ListSavedMessages { .. })));
}

#[test]
fn a_saved_message_of_another_account_should_open_on_that_account() {
    let (mut s, _, a) = two_rooms();
    let b = AccountId::new("@b:example.org");
    with_rooms(&mut s, &b, &["!b-room:x"], Vec::new());
    s.select_account(&b);
    s.open_saved_message(&a, "!two:x", None, "$m");
    assert_eq!(s.nav.account, Some(a));
    assert_eq!(s.active_room_id(), Some("!two:x"));
}

#[test]
fn removing_a_saved_message_should_use_the_lists_account() {
    let (mut s, mut commands, a) = two_rooms();
    let b = AccountId::new("@b:example.org");
    with_rooms(&mut s, &b, &["!two:x"], Vec::new());
    s.select_account(&b);
    drain(&mut commands);
    s.set_message_saved(&a, "!two:x", "$m", false);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SetSaved { account, saved: false, .. } if *account == a))
    );
}

#[test]
fn a_draft_cleared_before_its_room_was_left_should_not_come_back_from_a_late_read() {
    let (mut s, mut commands, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "new words");
    s.poll(&mut Tx::default());
    type_into(&mut s, ComposerTarget::Room, "");
    s.poll(&mut Tx::default());
    s.select_room("!two:x");
    drain(&mut commands);
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { key, draft: None, .. } if *key == TimelineKey::room("!one:x"))));
}

#[test]
fn a_kept_draft_should_go_under_an_edit_started_before_it_came() {
    let (mut s, _) = state();
    let id = with_own_message(&mut s);
    s.edit_last(ComposerTarget::Room, &mut Tx::default());
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    s.cancel_edit(ComposerTarget::Room);
    assert_eq!(s.composer.edit.text, "from last time");
}

#[test]
fn a_kept_draft_should_join_a_reply_picked_before_it_came() {
    let (mut s, _, id) = two_rooms();
    s.composer.reply_to =
        Some(ReplyTarget { event_id: "$q".into(), sender_name: "Grace".into(), excerpt: "Lunch?".into() });
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    assert_eq!(s.composer.edit.text, "from last time");
    assert!(s.composer.reply_to.is_some());
}

#[test]
fn a_read_answered_after_a_write_should_change_nothing() {
    let (mut s, mut commands, id) = two_rooms();
    type_into(&mut s, ComposerTarget::Room, "replacement");
    s.focus_changed(false);
    type_into(&mut s, ComposerTarget::Room, "original");
    let draft = matrix_core::Draft { body: "original".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    drain(&mut commands);
    s.focus_changed(false);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { draft: Some(draft), .. } if draft.body == "original")));
}

#[test]
fn switching_to_a_thread_with_a_draft_should_tell_the_room_typing_stopped() {
    let (mut s, mut commands, _) = two_rooms();
    s.open_thread("$b");
    type_into(&mut s, ComposerTarget::Thread, "kept in b");
    s.open_thread("$a");
    s.poll(&mut Tx::default());
    type_into(&mut s, ComposerTarget::Thread, "typing in a");
    s.poll(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::Typing { typing: true, .. })));
    s.open_thread("$b");
    s.poll(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c, Command::Typing { typing: false, .. })));
}

#[test]
fn a_kept_draft_should_join_a_reply_left_in_its_room_before_it_came() {
    let (mut s, _, id) = two_rooms();
    s.composer.reply_to =
        Some(ReplyTarget { event_id: "$q".into(), sender_name: "Grace".into(), excerpt: "Lunch?".into() });
    s.select_room("!two:x");
    let draft = matrix_core::Draft { body: "from last time".into(), html: None };
    apply(
        &mut s,
        Event::DraftLoaded { request: RequestId(0), account: id, key: TimelineKey::room("!one:x"), draft: Some(draft) },
    );
    s.select_room("!one:x");
    assert_eq!(s.composer.edit.text, "from last time");
    assert!(s.composer.reply_to.is_some());
}

#[test]
fn switching_threads_while_recording_should_not_mix_their_drafts() {
    let (mut s, _) = state();
    let id = with_own_message(&mut s);
    // Thread B: an edit left unfinished, set aside when its thread closed.
    s.open_thread("$b");
    let edited =
        composer::EditTarget { account: id, key: TimelineKey::thread("!one:x", "$b"), event_id: "$mine".into() };
    s.thread_composer.start_edit(edited, "helo", None);
    s.open_thread("$a");
    // Thread A: a draft, and a memo recording.
    type_into(&mut s, ComposerTarget::Thread, "draft in a");
    s.start_voice_memo(ComposerTarget::Thread);
    s.open_thread("$b");
    assert!(s.thread_composer.editing.is_some());
    s.cancel_edit(ComposerTarget::Thread);
    assert_eq!(s.thread_composer.edit.text, "");
    s.open_thread("$a");
    assert_eq!(s.thread_composer.edit.text, "draft in a");
}

/// A timeline holding a date divider and then `messages`.
fn history_timeline(messages: &[&str]) -> RoomTimeline {
    let mut timeline = RoomTimeline::default();
    let mut entries = vec![history_entry("day", EntryKind::DateDivider(0))];
    entries.extend(messages.iter().map(|id| history_message(id)));
    timeline.apply(vec![TimelineDiff::Reset(entries)]);
    timeline
}

fn history_entry(id: &str, kind: EntryKind) -> TimelineEntry {
    TimelineEntry { id: id.to_owned(), kind }
}

fn history_message(id: &str) -> TimelineEntry {
    history_entry(id, EntryKind::Message(Box::new(Message { event_id: format!("${id}"), ..Message::default() })))
}

#[test]
fn older_messages_above_the_first_should_count_as_history() {
    let timeline = history_timeline(&["a", "b"]);
    assert!(timeline.adds_history(&[TimelineDiff::PushFront(history_message("older"))]));
    assert!(timeline.adds_history(&[TimelineDiff::Insert { index: 1, entry: history_message("older") }]));
}

#[test]
fn a_new_message_at_the_end_should_not_count_as_history() {
    let timeline = history_timeline(&["a", "b"]);
    assert!(!timeline.adds_history(&[TimelineDiff::PushBack(history_message("new"))]));
    assert!(!timeline.adds_history(&[
        TimelineDiff::Remove { index: 2 },
        TimelineDiff::Insert { index: 2, entry: history_message("b") },
    ]));
}

#[test]
fn a_timelines_first_messages_should_count_as_history() {
    let timeline = history_timeline(&[]);
    assert!(timeline.adds_history(&[TimelineDiff::Append(vec![history_message("a"), history_message("b")])]));
}

#[test]
fn history_after_a_removed_divider_should_still_count_as_history() {
    let timeline = history_timeline(&["a"]);
    assert!(timeline.adds_history(&[
        TimelineDiff::Remove { index: 0 },
        TimelineDiff::Insert { index: 0, entry: history_message("older") },
    ]));
}

#[test]
fn a_read_marker_above_the_first_message_should_not_count_as_history() {
    let timeline = history_timeline(&["a"]);
    assert!(!timeline.adds_history(&[
        TimelineDiff::Insert { index: 1, entry: history_entry("marker", EntryKind::ReadMarker) },
        TimelineDiff::PushBack(history_message("new")),
    ]));
}

#[test]
fn history_above_the_next_message_should_count_once_the_first_is_removed() {
    let mut timeline = history_timeline(&["a"]);
    timeline.apply(vec![
        TimelineDiff::PushBack(history_entry("day-2", EntryKind::DateDivider(1))),
        TimelineDiff::PushBack(history_message("b")),
    ]);
    assert!(timeline.adds_history(&[
        TimelineDiff::Remove { index: 1 },
        TimelineDiff::Insert { index: 2, entry: history_message("older") },
    ]));
}

#[test]
fn an_insert_past_the_end_should_not_count_as_history() {
    let timeline = history_timeline(&[]);
    assert!(!timeline.adds_history(&[TimelineDiff::Insert { index: 9, entry: history_message("stray") }]));
}

#[test]
fn opening_someones_profile_should_fetch_their_picture() {
    let (mut s, mut commands) = state();
    s.media.attach(Arc::new(|| {}));
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    let avatar = MediaRef::opaque("person-avatar");
    s.show_side(SidePanel::Person(matrix_core::Person {
        id: "@b:x".into(),
        name: "B".into(),
        avatar: Some(avatar.clone()),
    }));
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command,
        Command::FetchMedia { account: owner, media, .. } if owner == &account && media == &avatar
    )));
}

#[test]
fn opening_someones_profile_should_request_the_complete_member_list() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.show_side(SidePanel::Person(matrix_core::Person { id: "@b:x".into(), ..Default::default() }));
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::ListMembers { room_id, all: true, .. } if room_id == "!one:x"))
    );
}

/// Signed in, `!one:x` on screen, its composer focused, the commands so far drained.
fn writing(s: &mut State, commands: &mut DetachedCommands) -> AccountId {
    let id = AccountId::new("@a:example.org");
    with_rooms(s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.composer.edit.focused = true;
    drain(commands);
    id
}

fn sent(commands: &mut DetachedCommands) -> Vec<Outgoing> {
    all_commands(commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::Send { message, .. } => Some(message),
            _ => None,
        })
        .collect()
}

fn room_member(id: &str, name: &str) -> matrix_core::RoomMember {
    matrix_core::RoomMember {
        person: matrix_core::Person { id: id.into(), name: name.into(), avatar: None },
        role: matrix_core::MemberRole::Member,
        presence: matrix_core::Presence::Online,
        status_message: None,
        verified: false,
        level: 0,
    }
}

#[test]
fn a_mention_should_be_sent_as_a_link_and_in_m_mentions() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert_pill("user:@grace:x", "Grace");
    s.composer.edit.insert(" hi");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let messages = sent(&mut commands);
    let [Outgoing::Text { body, html: Some(html), mentions }] = messages.as_slice() else { panic!("{messages:?}") };
    assert_eq!(body, "Grace hi");
    assert!(html.contains("<a href=\"https://matrix.to/#/@grace:x\">Grace</a>"), "{html}");
    assert_eq!(mentions.user_ids, ["@grace:x"]);
}

#[test]
fn a_room_mention_should_mention_everyone() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert_pill("everyone", "@room");
    s.composer.edit.insert(" release is out");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Text { mentions, .. }] if mentions.room));
}

#[test]
fn typing_an_at_sign_should_suggest_room_members() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    let members = matrix_core::Members {
        people: vec![room_member("@grace:x", "Grace Hopper"), room_member("@alan:x", "Alan Turing")],
        complete: true,
        ..Default::default()
    };
    apply(&mut s, Event::Members { request: None, account: id, room_id: "!one:x".into(), members });
    s.composer.edit.insert("thanks @gr");
    let (_, found) = s.suggestions(ComposerTarget::Room).expect("suggestions");
    assert!(matches!(found.as_slice(), [Suggestion::Person { user_id, .. }] if user_id == "@grace:x"));
}

#[test]
fn typing_an_at_sign_should_load_members_the_room_lacks() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.composer.edit.focused = true;
    // The list opening the room asked for failed.
    let asked = drain(&mut commands).into_iter().find(|(_, command)| matches!(command, Command::ListMembers { .. }));
    let (request, _) = asked.expect("members asked for as the room opened");
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    s.composer.edit.insert("@");
    s.poll(&mut Tx::default());
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::ListMembers { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn enter_should_take_the_picked_suggestion_as_a_pill() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    let members = matrix_core::Members { people: vec![room_member("@grace:x", "Grace Hopper")], ..Default::default() };
    apply(&mut s, Event::Members { request: None, account: id, room_id: "!one:x".into(), members });
    s.composer.edit.insert("hi @gr");
    let enter = rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() };
    assert!(s.suggestion_key(ComposerTarget::Room, &enter));
    assert_eq!(s.composer.edit.text, "hi Grace Hopper ");
    let pills: Vec<_> = s.composer.edit.pills().map(|(_, id)| id.to_owned()).collect();
    assert_eq!(pills, ["user:@grace:x"]);
}

#[test]
fn escape_should_hide_the_suggestions_for_the_word() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/");
    let escape = rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() };
    assert!(s.suggestion_key(ComposerTarget::Room, &escape));
    assert!(s.suggestions(ComposerTarget::Room).is_none());
}

#[test]
fn me_should_send_an_emote() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/me waves");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Emote { body, .. }] if body == "waves"));
}

#[test]
fn with_emoticons_as_typed_a_sent_message_should_keep_them() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.set_emoticons(crate::state::Emoticons::AsTyped);
    s.composer.edit.insert("nice :D");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Text { body, .. }] if body == "nice :D"));
}

#[test]
fn plain_should_send_code_fences_as_typed() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/plain ```\ncode\n```");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let messages = sent(&mut commands);
    assert!(
        matches!(
            messages.as_slice(),
            [Outgoing::Text { body, html: Some(html), .. }] if body == "```\ncode\n```" && html == "```<br>code<br>```"
        ),
        "{messages:?}"
    );
}

#[test]
fn plain_markdown_should_show_as_typed() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/plain **a** <b>");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let messages = sent(&mut commands);
    let [Outgoing::Text { body, html, .. }] = messages.as_slice() else { panic!("{messages:?}") };
    let shown = super::accounts::rich_body(body, html.as_deref()).and_then(|rich| rich.markdown);
    assert_eq!(shown.as_deref(), Some("\\*\\*a\\*\\* \\<b\\>"));
}

#[test]
fn shrug_should_add_its_face_to_the_message() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/shrug fine");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Text { body, .. }] if body == "fine ¯\\_(ツ)_/¯"));
}

#[test]
fn spoiler_should_hide_the_message_from_the_plain_body() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/spoiler the butler did it");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let messages = sent(&mut commands);
    let [Outgoing::Text { body, html: Some(html), .. }] = messages.as_slice() else { panic!("{messages:?}") };
    assert_eq!(body, "[Spoiler]");
    assert!(html.contains("<span data-mx-spoiler>the butler did it</span>"), "{html}");
}

#[test]
fn an_unknown_command_should_keep_the_text_and_send_nothing() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/frobnicate now");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(sent(&mut commands).is_empty());
    assert_eq!(s.composer.edit.text, "/frobnicate now");
    assert!(s.notice.is_some());
}

#[test]
fn two_slashes_should_send_one() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("//me is literal");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Text { body, .. }] if body == "/me is literal"));
}

#[test]
fn topic_should_set_the_rooms_topic() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/topic Release week");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(
        |command| matches!(command, Command::ChangeRoom { room_id, setting: matrix_core::RoomSetting::Topic(topic), .. } if room_id == "!one:x" && topic == "Release week")
    ));
    assert!(s.composer.is_empty());
}

/// Writing in a room where the homeserver offers meetings, or not.
fn writing_where_meetings(s: &mut State, commands: &mut DetachedCommands, offered: bool) {
    let id = AccountId::new("@a:example.org");
    with_summaries(s, &id, vec![RoomSummary { can_start_meeting: offered, ..room("!one:x") }]);
    s.select_room("!one:x");
    s.composer.edit.focused = true;
    drain(commands);
}

/// The commands suggested for what the composer holds.
fn commands_suggested(s: &State) -> Vec<slash::SlashCommand> {
    let found = s.suggestions(ComposerTarget::Room).map(|(_, found)| found).unwrap_or_default();
    found
        .into_iter()
        .filter_map(|suggestion| match suggestion {
            Suggestion::Command(command) => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn meet_should_be_suggested_where_the_homeserver_offers_meetings() {
    let (mut s, mut commands) = state();
    writing_where_meetings(&mut s, &mut commands, true);
    s.composer.edit.insert("/mee");
    assert_eq!(commands_suggested(&s), [slash::SlashCommand::Meet]);
}

#[test]
fn meet_should_not_be_suggested_where_meetings_arent_offered() {
    let (mut s, mut commands) = state();
    writing_where_meetings(&mut s, &mut commands, false);
    s.composer.edit.insert("/m");
    assert_eq!(commands_suggested(&s), [slash::SlashCommand::Me]);
}

#[test]
fn meet_should_start_a_video_meeting_in_the_browser() {
    let (mut s, mut commands) = state();
    writing_where_meetings(&mut s, &mut commands, true);
    s.composer.edit.insert("/meet");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert_eq!(
        all_commands(&mut commands),
        [Command::StartMeeting {
            account: AccountId::new("@a:example.org"),
            room_id: "!one:x".into(),
            video: true,
            browser: true
        }]
    );
    assert!(s.composer.is_empty());
}

#[test]
fn meet_where_meetings_arent_offered_should_stop_with_a_notice() {
    let (mut s, mut commands) = state();
    writing_where_meetings(&mut s, &mut commands, false);
    s.composer.edit.insert("/meet");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert_eq!(all_commands(&mut commands), []);
    assert_eq!(s.notice.as_deref(), Some("Meetings aren't available on your homeserver."));
}

#[test]
fn a_command_hidden_in_a_spoiler_should_be_sent_as_a_spoiler() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert_pill("spoiler", "/topic confidential");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let all = all_commands(&mut commands);
    assert!(!all.iter().any(|command| matches!(command, Command::ChangeRoom { .. })));
    assert!(all.iter().any(|command| matches!(command, Command::Send { message: Outgoing::Text { body, .. }, .. } if !body.contains("confidential"))));
}

#[test]
fn a_topic_holding_a_spoiler_should_not_be_set() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/topic ");
    s.composer.edit.insert_pill("spoiler", "confidential");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(!all_commands(&mut commands).iter().any(|command| matches!(command, Command::ChangeRoom { .. })));
    assert!(s.notice.is_some());
    assert!(!s.composer.is_empty());
}

#[test]
fn invite_should_invite_the_mentioned_person() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/invite ");
    s.composer.edit.insert_pill("user:@grace:x", "Grace");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::Invite { user_id, .. } if user_id == "@grace:x"))
    );
}

#[test]
fn scheduling_should_hand_the_message_to_the_server_and_empty_the_composer() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("later");
    s.schedule_message(ComposerTarget::Room, When::Hour);
    let scheduled = all_commands(&mut commands).into_iter().find_map(|command| match command {
        Command::Schedule { message: Outgoing::Text { body, .. }, delay_ms, .. } => Some((body, delay_ms)),
        _ => None,
    });
    let (body, delay) = scheduled.expect("a scheduled message");
    assert_eq!(body, "later");
    assert!((3_590_000..=3_600_000).contains(&delay), "{delay}");
    assert!(s.composer.is_empty());
}

#[test]
fn a_message_with_attachments_should_not_be_scheduled() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("look");
    s.composer.attach([PathBuf::from("/a.png")]);
    assert!(!s.can_schedule(ComposerTarget::Room));
}

#[test]
fn the_rooms_scheduled_messages_should_be_listed_for_it_alone() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    let message = |delay_id: &str, room_id: &str| matrix_core::ScheduledMessage {
        delay_id: delay_id.into(),
        room_id: room_id.into(),
        send_at_ms: 1,
        body: None,
        failed: None,
    };
    apply(
        &mut s,
        Event::ScheduledMessages { account: id, messages: vec![message("d1", "!one:x"), message("d2", "!two:x")] },
    );
    let listed: Vec<_> = s.scheduled_here().iter().map(|message| message.delay_id.clone()).collect();
    assert_eq!(listed, ["d1"]);
}

#[test]
fn a_link_to_a_message_should_ask_where_it_shows() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_permalink("https://matrix.to/#/!one:x/$far?via=x");
    assert!(all_commands(&mut commands).iter().any(
        |command| matches!(command, Command::LocateMessage { room_id, event_id, .. } if room_id == "!one:x" && event_id == "$far")
    ));
}

#[test]
fn a_message_found_in_a_thread_should_open_its_thread() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    s.jump_to_message(&id, "!one:x", "$reply");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::LocateMessage { .. }))
        .expect("a lookup");
    let key = TimelineKey::thread("!one:x", "$root");
    apply(&mut s, Event::MessageLocated { request, account: id, key: key.clone(), event_id: "$reply".into() });
    assert_eq!(s.active_thread(), Some("$root"));
    assert!(s.message_jump.as_ref().is_some_and(|jump| jump.key == key && jump.event_id == "$reply"));
}

#[test]
fn edit_history_should_show_the_versions_of_its_message() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_edit_history("!one:x", "$m");
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::ListEdits { event_id, .. } if event_id == "$m"))
    );
    let version = matrix_core::EditVersion { event_id: "$m".into(), body: "v1".into(), html: None, timestamp_ms: 1 };
    apply(
        &mut s,
        Event::EditHistory {
            account: AccountId::new("@a:example.org"),
            room_id: "!one:x".into(),
            event_id: "$m".into(),
            versions: vec![version],
        },
    );
    assert!(
        matches!(&s.modal, Some(Modal::EditHistory(history)) if history.versions.as_ref().is_some_and(|v| v.len() == 1))
    );
}

#[test]
fn typed_coordinates_should_be_chosen_without_a_search() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_location(ComposerTarget::Room);
    s.location.search.insert("52.5163, 13.3777");
    s.search_places();
    assert!(all_commands(&mut commands).iter().all(|command| !matches!(command, Command::SearchPlaces { .. })));
    assert_eq!(s.location.chosen.as_ref().map(|place| place.geo_uri.as_str()), Some("geo:52.5163,13.3777"));
}

#[test]
fn a_late_ip_estimate_should_leave_a_manually_chosen_place_selected() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_location(ComposerTarget::Room);
    let request = s.location.locating.unwrap();
    s.location.search.insert("52.5, 13.4");
    s.search_places();
    apply(&mut s, Event::PositionFound { request, geo_uri: "geo:1,2".into(), estimated: true });
    assert_eq!(s.location.chosen.unwrap().geo_uri, "geo:52.5,13.4");
}

#[test]
fn an_ip_estimate_should_be_available_to_send_but_never_start_tracking() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_location(ComposerTarget::Room);
    let request = s.location.locating.unwrap();
    apply(&mut s, Event::PositionFound { request, geo_uri: "geo:1,2".into(), estimated: true });
    s.start_live_location(matrix_core::LiveDuration::Hour);
    assert!(all_commands(&mut commands).iter().all(|command| !matches!(command, Command::ShareLiveLocation { .. })));
    s.send_location(&mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Location { geo_uri, .. }] if geo_uri == "geo:1,2"));
}

#[test]
fn a_place_should_be_searched_by_name_and_sent() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_location(ComposerTarget::Room);
    s.location.search.insert("Brandenburger Tor");
    s.search_places();
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::SearchPlaces { query, .. } if query == "Brandenburger Tor"))
        .expect("a search");
    let place = matrix_core::Place { name: "Brandenburger Tor".into(), geo_uri: "geo:52.5,13.4".into(), map: None };
    apply(&mut s, Event::PlacesFound { request, places: vec![place] });
    s.send_location(&mut Tx::default());
    assert!(matches!(
        sent(&mut commands).as_slice(),
        [Outgoing::Location { geo_uri, description: Some(name) }] if geo_uri == "geo:52.5,13.4" && name == "Brandenburger Tor"
    ));
}

#[test]
fn a_place_should_go_to_the_room_it_was_chosen_for_after_switching_rooms() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.open_location(ComposerTarget::Room);
    let request = s.location.locating.unwrap();
    apply(&mut s, Event::PositionFound { request, geo_uri: "geo:1,2".into(), estimated: false });
    // A notification's Reply opens another room behind the dialog.
    s.open_room(&id, "!two:x");
    drain(&mut commands);
    s.send_location(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().any(|c| matches!(
        c,
        Command::Send { key, message: Outgoing::Location { .. }, .. } if key.room_id == "!one:x"
    )));
}

#[test]
fn a_live_share_should_go_to_the_room_it_was_started_for_after_switching_rooms() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    let list = RoomList {
        rooms: ["!one:x", "!two:x"].map(|r| RoomSummary { can_share_live_location: true, ..room(r) }).to_vec(),
        spaces: Vec::new(),
        invitations: Vec::new(),
    };
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    apply(&mut s, Event::RoomsUpdated { account: id.clone(), list });
    s.select_room("!one:x");
    s.open_location(ComposerTarget::Room);
    let request = s.location.locating.unwrap();
    apply(&mut s, Event::PositionFound { request, geo_uri: "geo:1,2".into(), estimated: false });
    s.open_room(&id, "!two:x");
    drain(&mut commands);
    s.start_live_location(matrix_core::LiveDuration::Hour);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ShareLiveLocation { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn pressing_a_spoiler_should_reveal_it_rather_than_open_a_link() {
    let (mut s, _) = state();
    let link = format!("{SPOILER_LINK}$m/4");
    s.open_link(&link, &mut Tx::default());
    assert!(s.revealed.contains(&link));
}

#[test]
fn a_sticker_should_be_sent_from_its_composer() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    let image = matrix_core::PackImage {
        shortcode: "wave".into(),
        body: "wave".into(),
        url: "mxc://x/wave".into(),
        media: MediaRef::opaque("wave"),
        emoticon: false,
        sticker: true,
        dimensions: None,
        mimetype: None,
    };
    s.send_sticker(ComposerTarget::Room, image, &mut Tx::default());
    assert!(matches!(sent(&mut commands).as_slice(), [Outgoing::Sticker(image)] if image.url == "mxc://x/wave"));
}

fn wave() -> matrix_core::PackImage {
    matrix_core::PackImage {
        shortcode: "wave".into(),
        body: "wave".into(),
        url: "mxc://x/wave".into(),
        media: MediaRef::opaque("wave"),
        emoticon: false,
        sticker: true,
        dimensions: None,
        mimetype: None,
    }
}

#[test]
fn a_sent_sticker_should_lead_the_recent_ones() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.send_sticker(ComposerTarget::Room, wave(), &mut Tx::default());
    let account = AccountId::new("@a:example.org");
    assert_eq!(s.recent_stickers.images(&account).first().map(|image| image.url.as_str()), Some("mxc://x/wave"));
}

#[test]
fn a_recent_sticker_should_stay_with_its_account() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.send_sticker(ComposerTarget::Room, wave(), &mut Tx::default());
    assert!(s.recent_stickers.images(&AccountId::new("@other:example.org")).is_empty());
}

#[test]
fn a_recent_sticker_should_be_offered_as_its_pack_has_it_now() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.send_sticker(ComposerTarget::Room, wave(), &mut Tx::default());
    let renamed = matrix_core::PackImage { body: "A wave".into(), ..wave() };
    let pack = matrix_core::ImagePack {
        id: "user".into(),
        name: String::new(),
        avatar: None,
        avatar_url: None,
        images: vec![renamed],
        place: matrix_core::PackPlace::User,
        editable: true,
        everywhere: false,
    };
    let account = AccountId::new("@a:example.org");
    apply(
        &mut s,
        Event::ImagePacks {
            account: account.clone(),
            room_id: Some("!one:x".into()),
            packs: vec![pack],
            may_add: false,
        },
    );
    let recent = s.recent_stickers_here(&account, "!one:x");
    assert_eq!(recent.first().map(|image| image.body.as_str()), Some("A wave"));
}

#[test]
fn a_recent_sticker_no_longer_in_a_pack_here_should_not_be_offered() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.send_sticker(ComposerTarget::Room, wave(), &mut Tx::default());
    let account = AccountId::new("@a:example.org");
    assert!(s.recent_stickers_here(&account, "!one:x").is_empty());
}

/// The picker open on its GIF tab, with a GIPHY key or not.
fn picking_gifs(s: &mut State, commands: &mut DetachedCommands, key: &str) {
    writing(s, commands);
    s.picker.giphy =
        if key.is_empty() { crate::state::GifKey::Missing } else { crate::state::GifKey::Kept(key.into()) };
    s.open_stickers(ComposerTarget::Room);
    s.show_picker_tab(crate::state::PickerTab::Gifs);
}

#[test]
fn the_gif_tab_should_show_whats_trending_with_the_users_key() {
    let (mut s, mut commands) = state();
    picking_gifs(&mut s, &mut commands, "my-key");
    assert!(all_commands(&mut commands).iter().any(
        |command| matches!(command, Command::SearchGifs { key, query, offset: 0, .. } if key == "my-key" && query.is_empty())
    ));
}

#[test]
fn the_gif_tab_without_a_key_should_ask_giphy_nothing() {
    let (mut s, mut commands) = state();
    picking_gifs(&mut s, &mut commands, "");
    s.poll(&mut Tx::default());
    assert!(all_commands(&mut commands).iter().all(|command| !matches!(command, Command::SearchGifs { .. })));
}

#[test]
fn reopening_the_picker_should_ask_giphy_afresh() {
    let (mut s, mut commands) = picking_with_gifs();
    s.popover = None;
    s.open_stickers(ComposerTarget::Room);
    assert!(s.picker.gifs.gifs.is_empty());
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::SearchGifs { .. })));
}

#[test]
fn leaving_the_gif_tab_should_let_its_previews_go() {
    let (mut s, _commands) = picking_with_gifs();
    s.show_picker_tab(crate::state::PickerTab::Stickers);
    assert!(s.picker.players.wants(&gif().preview, std::time::Instant::now()));
}

#[test]
fn closing_the_picker_should_let_its_previews_go() {
    let (mut s, _commands) = picking_with_gifs();
    s.close_popover();
    assert!(s.picker.players.wants(&gif().preview, std::time::Instant::now()));
}

#[test]
fn a_sticker_should_load_as_its_file_in_the_picker_as_in_the_timeline() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    let pack = matrix_core::ImagePack {
        id: "user".into(),
        name: String::new(),
        avatar: None,
        avatar_url: None,
        images: vec![wave()],
        place: matrix_core::PackPlace::User,
        editable: true,
        everywhere: false,
    };
    apply(
        &mut s,
        Event::ImagePacks {
            account: AccountId::new("@a:example.org"),
            room_id: Some("!one:x".into()),
            packs: vec![pack],
            may_add: false,
        },
    );
    s.media.attach(Arc::new(|| {}));
    drain(&mut commands);
    s.open_stickers(ComposerTarget::Room);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::FetchMedia { media, size: matrix_core::MediaSize::Original, .. } if *media == MediaRef::opaque("wave")
    )));
}

#[test]
fn gifs_found_should_show_in_the_gif_tab() {
    let (mut s, mut commands) = state();
    picking_gifs(&mut s, &mut commands, "k");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::SearchGifs { .. }))
        .expect("a search");
    let page = matrix_core::GifPage { gifs: vec![gif()], next: Some(24) };
    apply(&mut s, Event::GifsFound { request, query: String::new(), offset: 0, page });
    assert_eq!((s.picker.gifs.gifs.len(), s.picker.gifs.next), (1, Some(24)));
}

fn gif() -> matrix_core::FoundGif {
    matrix_core::FoundGif {
        id: "a1".into(),
        title: "A cat".into(),
        url: "https://giphy.com/gifs/cat-a1".into(),
        preview: "https://media.giphy.com/media/a1/200w.gif?cid=x".into(),
        preview_size: Some((200, 150)),
        sent_ping: None,
    }
}

#[test]
fn gif_previews_should_load_into_the_pickers_own_players() {
    let (s, mut commands) = picking_with_gifs();
    let fetched: Vec<Command> = all_commands(&mut commands);
    assert!(fetched.iter().any(|command| matches!(command, Command::FetchGif { url } if *url == gif().preview)));
    assert!(!s.picker.players.wants(&gif().preview, std::time::Instant::now()));
    assert!(s.gifs.wants(&gif().preview, std::time::Instant::now()), "the timelines' players stay apart");
}

/// The picker on its GIF tab, showing one GIF found.
fn picking_with_gifs() -> (State, DetachedCommands) {
    let (mut s, mut commands) = state();
    picking_gifs(&mut s, &mut commands, "k");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::SearchGifs { .. }))
        .expect("a search");
    let page = matrix_core::GifPage { gifs: vec![gif()], next: None };
    apply(&mut s, Event::GifsFound { request, query: String::new(), offset: 0, page });
    (s, commands)
}

#[test]
fn a_picture_from_an_encrypted_message_should_be_asked_about_before_it_joins_the_stickers() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    let encrypted = MediaRef::opaque(
        r#"{"file":{"url":"mxc://x.org/secret","key":{"kty":"oct","key_ops":["encrypt","decrypt"],"alg":"A256CTR","k":"qcHVMSgYg-71CauWBezXI5qkaRb0LuIy-Wx5kIaHMIA","ext":true},"iv":"X85+XgHN+HEAAAAAAAAAAA","hashes":{"sha256":"aWOHudBnDkJ9IwaR1Nd8XKoI7DOrqDTwt6xDPfVGN6Q"},"v":"v2"}}"#,
    );
    s.add_to_my_stickers(encrypted, "photo.jpg".into(), None);
    assert!(matches!(s.modal, Some(Modal::Confirm(Confirm::CopyToStickers { .. }))));
    assert!(all_commands(&mut commands).iter().all(|command| !matches!(command, Command::EditImagePack { .. })));
    s.confirm();
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::EditImagePack { .. })));
}

#[test]
fn a_picked_gif_should_be_sent_and_close_the_picker() {
    let (mut s, mut commands) = state();
    picking_gifs(&mut s, &mut commands, "k");
    s.send_gif(ComposerTarget::Room, gif(), &mut Tx::default());
    assert!(s.popover.is_none());
    assert!(
        matches!(sent(&mut commands).as_slice(), [Outgoing::Gif(gif)] if gif.url == "https://giphy.com/gifs/cat-a1")
    );
}

#[test]
fn a_saved_gif_key_should_be_used_for_the_next_search() {
    let (mut s, mut commands) = state();
    picking_gifs(&mut s, &mut commands, "");
    s.picker.key = rune::TextEdit::new("  new-key ");
    s.save_gif_key();
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::SearchGifs { key, .. } if key == "new-key"))
    );
}

#[test]
fn pictures_picked_should_be_added_to_the_users_pack_as_stickers() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_pack_manager();
    s.files_picked(
        crate::state::PickFor::PackImages {
            account: AccountId::new("@a:example.org"),
            pack: matrix_core::PackPlace::User,
        },
        &[PathBuf::from("/tmp/cat.png")],
    );
    let edits: Vec<Command> = all_commands(&mut commands)
        .into_iter()
        .filter(|command| matches!(command, Command::EditImagePack { .. }))
        .collect();
    assert!(matches!(
        edits.as_slice(),
        [Command::EditImagePack { pack: matrix_core::PackPlace::User, edit: matrix_core::PackEdit::AddImages(images), .. }]
            if images.len() == 1 && images[0].sticker && !images[0].emoticon
    ));
}

#[test]
fn a_pack_change_going_through_should_list_the_packs_again() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_pack_manager();
    drain(&mut commands);
    s.add_to_my_stickers(MediaRef::opaque("cat"), "cat.png".into(), Some((64, 64)));
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::EditImagePack { .. }))
        .expect("an edit");
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListImagePacks { .. })));
    assert!(s.notice.is_some());
}

#[test]
fn a_pack_image_should_keep_at_least_one_use() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_pack_manager();
    let room = s.active_room_id().map(str::to_owned).unwrap_or_default();
    let pack = matrix_core::ImagePack {
        id: "user".into(),
        name: String::new(),
        avatar: None,
        avatar_url: None,
        images: vec![wave()],
        place: matrix_core::PackPlace::User,
        editable: true,
        everywhere: false,
    };
    apply(
        &mut s,
        Event::ImagePacks {
            account: AccountId::new("@a:example.org"),
            room_id: Some(room),
            packs: vec![pack],
            may_add: false,
        },
    );
    s.open_pack_image("wave");
    s.toggle_pack_image_use(true);
    let form = s.pack_manager.as_ref().and_then(|manager| manager.image.as_ref()).expect("the image's details");
    assert!(form.sticker && !form.emoticon);
}

#[test]
fn deleting_a_pack_should_not_show_it_again_once_deleted() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_pack_manager();
    let room = matrix_core::PackPlace::Room { room_id: "!one:x".into(), state_key: "cats".into() };
    if let Some(manager) = &mut s.pack_manager {
        manager.selected = "user".into();
        manager.busy = Some(RequestId(7));
    }
    apply(
        &mut s,
        Event::ImagePackEdited { request: RequestId(7), account: AccountId::new("@a:example.org"), pack: room },
    );
    assert_eq!(s.pack_manager.as_ref().map(|manager| manager.selected.as_str()), Some("user"));
}

#[test]
fn a_new_pack_should_show_once_made() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_pack_manager();
    if let Some(manager) = &mut s.pack_manager {
        manager.new_pack = Some(rune::TextEdit::new("Cats"));
    }
    s.create_pack();
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::EditImagePack { edit: matrix_core::PackEdit::Create(_), .. }))
        .expect("a new pack");
    let made = matrix_core::PackPlace::Room { room_id: "!one:x".into(), state_key: "cats-a1b2c3".into() };
    apply(&mut s, Event::ImagePackEdited { request, account: AccountId::new("@a:example.org"), pack: made });
    assert_eq!(s.pack_manager.as_ref().map(|manager| manager.selected.as_str()), Some("!one:x/cats-a1b2c3"));
}

#[test]
fn a_command_that_sends_nothing_should_not_be_scheduled() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("/topic Release week");
    s.schedule_message(ComposerTarget::Room, When::Hour);
    let sent = all_commands(&mut commands);
    assert!(sent.iter().all(|command| !matches!(command, Command::ChangeRoom { .. } | Command::Schedule { .. })));
    assert_eq!(s.composer.edit.text, "/topic Release week");
    assert!(s.notice.is_some());
}

#[test]
fn a_refused_scheduled_message_should_come_back_with_its_reply() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    let answered = Message { event_id: "$q".into(), sender_name: "Grace".into(), ..Message::default() };
    s.start_reply(ComposerTarget::Room, &answered, &mut Tx::default());
    s.composer.edit.insert("later");
    s.schedule_message(ComposerTarget::Room, When::Hour);
    assert!(s.composer.is_empty());
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Schedule { .. }))
        .expect("a scheduled message");
    apply(&mut s, Event::Finished { request, result: Err("delay too long".into()) });
    assert_eq!(s.composer.edit.text, "later");
    assert_eq!(s.composer.reply_to.as_ref().map(|reply| reply.event_id.as_str()), Some("$q"));
}

#[test]
fn a_scheduled_message_refused_after_leaving_should_be_kept_as_a_draft() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    s.composer.edit.insert("later");
    s.schedule_message(ComposerTarget::Room, When::Hour);
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Schedule { .. }))
        .expect("a scheduled message");
    s.open_drafts();
    apply(&mut s, Event::Finished { request, result: Err("delay too long".into()) });
    assert_eq!(drafts_of(&s, &id), [(TimelineKey::room("!one:x"), "later".into())]);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(c,
        Command::SaveDraft { draft: Some(draft), .. } if draft.body == "later")));
}

#[test]
fn a_scheduled_message_coming_due_should_list_them_again() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    s.poll(&mut Tx::default());
    let message = matrix_core::ScheduledMessage {
        delay_id: "d1".into(),
        room_id: "!one:x".into(),
        send_at_ms: 1,
        body: None,
        failed: None,
    };
    apply(&mut s, Event::ScheduledMessages { account: id, messages: vec![message] });
    drain(&mut commands);
    s.poll(&mut Tx::default());
    s.poll(&mut Tx::default());
    let listed = all_commands(&mut commands)
        .into_iter()
        .filter(|command| matches!(command, Command::ListScheduled { .. }))
        .count();
    assert_eq!(listed, 1);
}

fn failed_scheduled(reason: &str) -> matrix_core::ScheduledMessage {
    matrix_core::ScheduledMessage {
        delay_id: "d1".into(),
        room_id: "!one:x".into(),
        send_at_ms: 1,
        body: Some("later".into()),
        failed: Some(reason.into()),
    }
}

#[test]
fn a_scheduled_message_that_failed_should_say_so_once() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    apply(&mut s, Event::ScheduledMessages { account: id.clone(), messages: vec![failed_scheduled("No posting")] });
    assert!(s.notice.as_deref().is_some_and(|notice| notice.contains("No posting")));
    s.notice = None;
    apply(&mut s, Event::ScheduledMessages { account: id, messages: vec![failed_scheduled("No posting")] });
    assert_eq!(s.notice, None);
}

#[test]
fn a_scheduled_message_that_failed_should_not_keep_asking_for_the_list() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    s.poll(&mut Tx::default());
    apply(&mut s, Event::ScheduledMessages { account: id, messages: vec![failed_scheduled("No posting")] });
    drain(&mut commands);
    s.poll(&mut Tx::default());
    assert!(!all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListScheduled { .. })));
}

#[test]
fn a_link_to_a_message_in_a_room_found_by_its_preview_should_go_to_the_message() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.open_permalink("https://matrix.to/#/#one:x/$far");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::PreviewRoom { .. }))
        .expect("a preview asked for");
    let preview = matrix_core::RoomPreview {
        room_id: "!one:x".into(),
        alias: Some("#one:x".into()),
        name: Some("One".into()),
        topic: None,
        avatar: None,
        member_count: 2,
        join_rule: Some(matrix_core::JoinRule::Public),
        space: false,
        joined: true,
        invited: false,
    };
    apply(&mut s, Event::RoomPreview { request, preview: Box::new(preview) });
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::LocateMessage { event_id, .. } if event_id == "$far"))
    );
}

#[test]
fn a_message_found_after_leaving_its_room_should_not_pull_the_user_back() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.jump_to_message(&id, "!one:x", "$m");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::LocateMessage { .. }))
        .expect("a lookup");
    s.select_room("!two:x");
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::MessageLocated { request, account: id, key, event_id: "$m".into() });
    assert_eq!(s.active_room_id(), Some("!two:x"));
    assert!(s.message_jump.is_none());
}

#[test]
fn an_earlier_jump_answering_late_should_not_undo_a_later_one() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    s.jump_to_message(&id, "!one:x", "$first");
    s.jump_to_message(&id, "!one:x", "$second");
    let lookups: Vec<_> = drain(&mut commands)
        .into_iter()
        .filter(|(_, command)| matches!(command, Command::LocateMessage { .. }))
        .map(|(request, _)| request)
        .collect();
    let [first, second] = lookups.as_slice() else { panic!("two lookups") };
    let thread = |root: &str| TimelineKey::thread("!one:x", root);
    apply(
        &mut s,
        Event::MessageLocated { request: *second, account: id.clone(), key: thread("$b"), event_id: "$second".into() },
    );
    apply(&mut s, Event::MessageLocated { request: *first, account: id, key: thread("$a"), event_id: "$first".into() });
    assert_eq!(s.active_thread(), Some("$b"));
}

#[test]
fn spoiler_should_hide_its_words_even_in_a_code_block() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.format(Format::CodeBlock);
    s.composer.edit.insert("/spoiler secret");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let messages = sent(&mut commands);
    let [Outgoing::Text { body, html: Some(html), .. }] = messages.as_slice() else { panic!("{messages:?}") };
    assert_eq!(body, "[Spoiler]");
    assert_eq!(html, "<span data-mx-spoiler>secret</span>");
}

#[test]
fn spoiler_should_send_the_drafts_files_and_reply_too() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    let answered = Message { event_id: "$q".into(), sender_name: "Grace".into(), ..Message::default() };
    s.start_reply(ComposerTarget::Room, &answered, &mut Tx::default());
    s.composer.attach([PathBuf::from("/a.png")]);
    s.composer.edit.insert("/spoiler the ending");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    let sent: Vec<_> = all_commands(&mut commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::Send { message, reply_to, .. } => Some((message, reply_to)),
            _ => None,
        })
        .collect();
    assert!(matches!(&sent[0], (Outgoing::Text { body, .. }, Some(reply)) if body == "[Spoiler]" && reply == "$q"));
    assert!(matches!(&sent[1], (Outgoing::File(_), None)));
}

#[test]
fn a_search_hit_opened_while_a_lookup_waits_should_not_be_undone_by_it() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    s.jump_to_message(&id, "!one:x", "$far");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::LocateMessage { .. }))
        .expect("a lookup");
    s.open_message(&TimelineKey::room("!one:x"), "$hit");
    let key = TimelineKey::thread("!one:x", "$root");
    apply(&mut s, Event::MessageLocated { request, account: id, key, event_id: "$far".into() });
    assert_eq!(s.message_jump.as_ref().map(|jump| jump.event_id.as_str()), Some("$hit"));
}

#[test]
fn a_lookup_failing_after_leaving_its_room_should_say_nothing() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.jump_to_message(&id, "!one:x", "$m");
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::LocateMessage { .. }))
        .expect("a lookup");
    s.select_room("!two:x");
    apply(&mut s, Event::Finished { request, result: Err("not found".into()) });
    assert!(s.notice.is_none());
}

#[test]
fn a_refused_scheduled_draft_should_wait_for_its_composer_to_be_free() {
    let (mut s, mut commands) = state();
    writing(&mut s, &mut commands);
    s.composer.edit.insert("later");
    s.schedule_message(ComposerTarget::Room, When::Hour);
    let (request, _) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::Schedule { .. }))
        .expect("a scheduled message");
    s.composer.edit.insert("next one");
    apply(&mut s, Event::Finished { request, result: Err("delay too long".into()) });
    assert_eq!(s.composer.edit.text, "next one");
    s.send_message(ComposerTarget::Room, &mut Tx::default());
    s.poll(&mut Tx::default());
    assert_eq!(s.composer.edit.text, "later");
}

// ----- developer tools and widgets -----------------------------------------------------------

fn source(event_id: &str) -> matrix_core::EventSource {
    matrix_core::EventSource {
        room_id: "!one:x".into(),
        event_id: event_id.into(),
        json: "{\"type\": \"m.room.message\"}".into(),
        encrypted: None,
    }
}

#[test]
fn viewing_a_source_should_show_it_once_the_engine_answers() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.view_source(id, "!one:x".into(), "$event".into());
    let (request, command) = commands.try_next().expect("a command");
    assert!(matches!(command, Command::ViewSource { event_id, .. } if event_id == "$event"));
    assert_eq!(s.modal, Some(Modal::Source(SourceView::Loading(request))));
    apply(&mut s, Event::EventSource { request, source: source("$event") });
    assert_eq!(s.modal, Some(Modal::Source(SourceView::Shown(Box::new(source("$event"))))));
}

#[test]
fn a_source_arriving_after_its_dialog_closed_should_open_nothing() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.view_source(id, "!one:x".into(), "$event".into());
    let (request, _) = commands.try_next().expect("a command");
    s.close_modal();
    apply(&mut s, Event::EventSource { request, source: source("$event") });
    assert_eq!(s.modal, None);
}

#[test]
fn a_source_that_failed_should_close_its_dialog_and_say_why() {
    let (mut s, mut commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.view_source(id, "!one:x".into(), "$event".into());
    let (request, _) = commands.try_next().expect("a command");
    apply(&mut s, Event::Finished { request, result: Err("gone".into()) });
    assert_eq!(s.modal, None);
    assert!(s.notice.as_deref().is_some_and(|notice| notice.contains("gone")));
}

#[test]
fn showing_hidden_events_should_be_kept_and_replan_timelines() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    let key = TimelineKey::room("!one:x");
    apply(&mut s, Event::TimelineChanged { account: id, key: key.clone(), diffs: Vec::new() });
    let before = s.active_account().and_then(|data| data.timeline(&key)).map(|timeline| timeline.revision);
    s.set_show_hidden_events(true);
    assert!(s.settings.show_hidden_events);
    let after = s.active_account().and_then(|data| data.timeline(&key)).map(|timeline| timeline.revision);
    assert_ne!(before, after, "the timeline plans its rows again");
}

#[test]
fn opening_the_widgets_panel_should_list_the_rooms_widgets() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.select_room("!one:x");
    drain(&mut commands);
    s.show_side(SidePanel::Widgets);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::ListWidgets { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn listed_widgets_should_be_kept_for_their_room() {
    let (mut s, _commands) = state();
    let id = signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    let widgets = matrix_core::Widgets { can_add: true, ..Default::default() };
    apply(&mut s, Event::Widgets { account: id.clone(), room_id: "!one:x".into(), widgets: widgets.clone() });
    assert_eq!(s.accounts.get(&id).and_then(|data| data.widgets.get("!one:x")), Some(&widgets));
}

#[test]
fn adding_a_widget_should_send_its_name_and_address() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.start_add_widget("!one:x");
    s.widget_field(false).text = "Board".into();
    s.widget_field(true).text = " https://board.example ".into();
    drain(&mut commands);
    s.submit_widget();
    assert_eq!(s.modal, None);
    assert!(all_commands(&mut commands).iter().any(|c| matches!(
        c,
        Command::AddWidget { room_id, name, url, .. } if room_id == "!one:x" && name == "Board" && url == "https://board.example"
    )));
}

#[test]
fn a_widget_without_an_address_should_keep_its_form_open() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    s.start_add_widget("!one:x");
    s.widget_field(false).text = "Board".into();
    drain(&mut commands);
    s.submit_widget();
    assert!(matches!(s.modal, Some(Modal::AddWidget { .. })));
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn removing_a_widget_should_ask_first() {
    let (mut s, mut commands) = state();
    signed_in_with(&mut s, matrix_core::SignInMethod::Password);
    drain(&mut commands);
    s.ask_to_remove_widget("!one:x", "w1", "Board");
    assert!(all_commands(&mut commands).is_empty(), "nothing goes before the user confirms");
    s.confirm();
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::RemoveWidget { widget_id, .. } if widget_id == "w1"))
    );
}

fn with_summaries(s: &mut State, id: &AccountId, rooms: Vec<RoomSummary>) {
    apply(s, Event::AccountAdded(account(id.as_str())));
    apply(
        s,
        Event::RoomsUpdated {
            account: id.clone(),
            list: RoomList { rooms, spaces: Vec::new(), invitations: Vec::new() },
        },
    );
}

#[test]
fn the_note_to_self_should_stand_above_the_sections_in_none_of_them() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    // Even a favourite: its tag would put it in Favourites.
    let notes = RoomSummary {
        kind: RoomKind::Direct,
        note_to_self: true,
        priority: matrix_core::RoomPriority::Favourite,
        ..room("!notes:x")
    };
    let chat = RoomSummary { kind: RoomKind::Direct, dm_users: vec!["@b:x".into()], ..room("!dm:x") };
    with_summaries(&mut s, &id, vec![notes, chat, room("!r:x")]);
    let listed: Vec<String> =
        section_ids(&s, &id, &matrix_core::SidebarLayout::default()).into_iter().flat_map(|(_, rooms)| rooms).collect();
    assert!(!listed.iter().any(|room| room == "!notes:x"), "{listed:?}");
    let data = s.accounts.get(&id).unwrap();
    assert_eq!(super::note_to_self(data, &Scope::Home).map(|room| room.room_id.as_str()), Some("!notes:x"));
}

fn section_ids(s: &State, id: &AccountId, layout: &matrix_core::SidebarLayout) -> Vec<(String, Vec<String>)> {
    let data = s.accounts.get(id).unwrap();
    super::sections(data, layout, &Scope::Home)
        .into_iter()
        .map(|view| (view.id, view.rooms.iter().map(|room| room.room_id.clone()).collect()))
        .collect()
}

#[test]
fn favourites_should_come_first_and_low_priority_rooms_last() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    let rooms = vec![
        RoomSummary { priority: matrix_core::RoomPriority::Low, ..room("!low:x") },
        room("!plain:x"),
        RoomSummary { priority: matrix_core::RoomPriority::Favourite, kind: RoomKind::Direct, ..room("!fav:x") },
    ];
    with_summaries(&mut s, &id, rooms);
    let shown = section_ids(&s, &id, &matrix_core::SidebarLayout::default());
    assert_eq!(
        shown,
        [
            (FAVOURITES.to_owned(), vec!["!fav:x".to_owned()]),
            (ROOMS.to_owned(), vec!["!plain:x".to_owned()]),
            (DIRECT.to_owned(), Vec::new()),
            (LOW_PRIORITY.to_owned(), vec!["!low:x".to_owned()]),
        ]
    );
}

#[test]
fn a_favourite_should_leave_the_users_own_section() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_summaries(&mut s, &id, vec![RoomSummary { priority: matrix_core::RoomPriority::Favourite, ..room("!r:x") }]);
    let mut layout = matrix_core::SidebarLayout::default();
    let mine = sections::add_section(&mut layout, &Scope::Home, "Mine");
    sections::move_room(&mut layout, &Scope::Home, "!r:x", &mine, 0);
    let shown = section_ids(&s, &id, &layout);
    assert!(shown.contains(&(FAVOURITES.to_owned(), vec!["!r:x".to_owned()])));
    assert!(shown.contains(&(mine, Vec::new())));
}

#[test]
fn favourites_should_stay_first_under_an_order_saved_before_them() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_summaries(&mut s, &id, vec![RoomSummary { priority: matrix_core::RoomPriority::Favourite, ..room("!r:x") }]);
    let mut layout = matrix_core::SidebarLayout::default();
    let shown = [ROOMS.to_owned(), DIRECT.to_owned()];
    sections::move_section(&mut layout, &Scope::Home, &shown, DIRECT, 0);
    let ids: Vec<String> = section_ids(&s, &id, &layout).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [FAVOURITES, DIRECT, ROOMS, LOW_PRIORITY]);
}

#[test]
fn adding_a_room_to_favourites_should_show_it_there_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    drain(&mut commands);
    s.set_room_priority("!r:x", matrix_core::RoomPriority::Favourite);
    assert_eq!(s.accounts.get(&id).unwrap().room("!r:x").unwrap().priority, matrix_core::RoomPriority::Favourite);
    assert_eq!(
        all_commands(&mut commands),
        [Command::SetRoomPriority {
            account: id,
            room_id: "!r:x".into(),
            priority: matrix_core::RoomPriority::Favourite
        }]
    );
}

#[test]
fn choosing_a_rooms_current_priority_should_send_nothing() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    drain(&mut commands);
    s.set_room_priority("!r:x", matrix_core::RoomPriority::Normal);
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn marking_a_room_unread_should_draw_attention_to_it_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_summaries(&mut s, &id, vec![RoomSummary { unread: 0, ..room("!r:x") }]);
    drain(&mut commands);
    s.set_unread("!r:x", true);
    assert!(wants_attention(s.accounts.get(&id).unwrap().room("!r:x").unwrap()));
    assert_eq!(all_commands(&mut commands), [Command::SetUnread { account: id, room_id: "!r:x".into(), unread: true }]);
}

#[test]
fn marking_a_room_unread_should_drop_the_receipt_held_back_for_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_summaries(&mut s, &id, vec![RoomSummary { unread: 0, ..room("!r:x") }]);
    let (key, now) = (TimelineKey::room("!r:x"), std::time::Instant::now());
    s.receipts.update(id.clone(), key.clone(), Some("$1".into()), true, now);
    s.receipts.sent(&id, &key, RequestId(1));
    s.receipts.update(id.clone(), key.clone(), Some("$2".into()), true, now);
    s.set_unread("!r:x", true);
    drain(&mut commands);
    s.quitting();
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::MarkRead { .. })));
}

#[test]
fn marking_a_room_with_unread_messages_read_should_clear_its_counts_and_read_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    drain(&mut commands);
    s.set_unread("!r:x", false);
    assert!(!wants_attention(s.accounts.get(&id).unwrap().room("!r:x").unwrap()));
    assert_eq!(all_commands(&mut commands), [Command::MarkRoomRead { account: id, room_id: "!r:x".into() }]);
}

#[test]
fn marking_a_room_only_marked_unread_read_should_just_take_the_mark_away() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_summaries(&mut s, &id, vec![RoomSummary { unread: 0, marked_unread: true, ..room("!r:x") }]);
    drain(&mut commands);
    s.set_unread("!r:x", false);
    assert_eq!(
        all_commands(&mut commands),
        [Command::SetUnread { account: id, room_id: "!r:x".into(), unread: false }]
    );
}

#[test]
fn a_refused_favourite_should_show_the_room_where_it_was() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    drain(&mut commands);
    s.set_room_priority("!r:x", matrix_core::RoomPriority::Favourite);
    let (request, _) = drain(&mut commands).pop().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("forbidden".into()) });
    assert_eq!(s.accounts.get(&id).unwrap().room("!r:x").unwrap().priority, matrix_core::RoomPriority::Normal);
    assert!(s.notice.is_some());
}

#[test]
fn a_refused_read_should_show_the_room_unread_again() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    drain(&mut commands);
    s.set_unread("!r:x", false);
    let (request, _) = drain(&mut commands).pop().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("nothing to read".into()) });
    assert!(wants_attention(s.accounts.get(&id).unwrap().room("!r:x").unwrap()));
}

#[test]
fn an_empty_built_in_section_should_not_count_among_those_shown() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    assert_eq!(s.shown_sections(), [ROOMS]);
}

#[test]
fn opening_a_room_marked_unread_should_take_the_mark_away() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_summaries(&mut s, &id, vec![RoomSummary { unread: 0, marked_unread: true, ..room("!r:x") }]);
    drain(&mut commands);
    s.select_room("!r:x");
    assert!(!s.accounts.get(&id).unwrap().room("!r:x").unwrap().marked_unread);
    let unmark = Command::SetUnread { account: id, room_id: "!r:x".into(), unread: false };
    assert!(all_commands(&mut commands).contains(&unmark));
}

#[test]
fn opening_a_room_not_marked_unread_should_not_unmark_it() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!r:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!r:x");
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::SetUnread { .. })));
}

#[test]
fn keywords_from_the_engine_should_show_in_settings() {
    let (mut s, _commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &[], Vec::new());
    apply(&mut s, Event::Keywords { account: id.clone(), keywords: vec!["rust".into()] });
    assert_eq!(s.accounts.get(&id).unwrap().keywords.as_deref(), Some(&["rust".to_owned()][..]));
}

#[test]
fn adding_a_keyword_should_show_it_at_once_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &[], Vec::new());
    apply(&mut s, Event::Keywords { account: id.clone(), keywords: vec!["zebra".into()] });
    drain(&mut commands);
    s.keyword_drafts.insert(id.clone(), TextEdit::new("  Apple "));
    s.add_keyword(&id);
    assert_eq!(s.accounts.get(&id).unwrap().keywords.as_deref(), Some(&["Apple".to_owned(), "zebra".to_owned()][..]));
    assert!(s.keyword_drafts[&id].text.is_empty());
    assert_eq!(
        all_commands(&mut commands),
        [Command::SetKeyword { account: id, keyword: "Apple".into(), enabled: true }]
    );
}

#[test]
fn adding_a_keyword_already_listed_should_still_ask_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &[], Vec::new());
    apply(&mut s, Event::Keywords { account: id.clone(), keywords: vec!["deploy".into()] });
    drain(&mut commands);
    s.keyword_drafts.insert(id.clone(), TextEdit::new("deploy"));
    s.add_keyword(&id);
    assert_eq!(s.accounts.get(&id).unwrap().keywords.as_deref(), Some(&["deploy".to_owned()][..]));
    assert_eq!(
        all_commands(&mut commands),
        [Command::SetKeyword { account: id, keyword: "deploy".into(), enabled: true }]
    );
}

#[test]
fn a_blank_keyword_should_not_be_added() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &[], Vec::new());
    drain(&mut commands);
    s.keyword_drafts.insert(id.clone(), TextEdit::new("   "));
    s.add_keyword(&id);
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn removing_a_keyword_should_hide_it_at_once_and_tell_the_server() {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &[], Vec::new());
    apply(&mut s, Event::Keywords { account: id.clone(), keywords: vec!["rust".into(), "zig".into()] });
    drain(&mut commands);
    s.remove_keyword(&id, "rust");
    assert_eq!(s.accounts.get(&id).unwrap().keywords.as_deref(), Some(&["zig".to_owned()][..]));
    assert_eq!(
        all_commands(&mut commands),
        [Command::SetKeyword { account: id, keyword: "rust".into(), enabled: false }]
    );
}

// ----- administering rooms and spaces ------------------------------------------------------------

/// A room's settings as an admin of level 50 reads them: Ban asks for more than that.
fn admin_settings(room_id: &str) -> matrix_core::RoomSettings {
    use matrix_core::{Permission, PermissionLevel};
    matrix_core::RoomSettings {
        room_id: room_id.into(),
        name: Some("One".into()),
        topic: Some("About one".into()),
        join_rule: Some(matrix_core::JoinRule::Invite),
        server: "example.org".into(),
        version: "10".into(),
        upgrade_to: Some("11".into()),
        permissions: vec![
            PermissionLevel { permission: Permission::Invite, level: 0, editable: true },
            PermissionLevel { permission: Permission::Ban, level: 100, editable: false },
        ],
        own_level: 50,
        rights: matrix_core::RoomRights {
            name: true,
            topic: true,
            join_rule: true,
            permissions: true,
            upgrade: true,
            encryption: true,
            ..matrix_core::RoomRights::default()
        },
        ..matrix_core::RoomSettings::default()
    }
}

/// Signed in with `!one:x`, its settings open and read.
fn settings_open(settings: matrix_core::RoomSettings) -> (State, DetachedCommands, AccountId) {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.open_room_settings("!one:x");
    apply(&mut s, Event::RoomSettings { account: id.clone(), settings: Box::new(settings) });
    drain(&mut commands);
    (s, commands, id)
}

#[test]
fn a_successor_appearing_should_read_the_open_settings_again() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    let mut replaced = room("!one:x");
    replaced.successor = Some(matrix_core::Successor { room_id: "!new:x".into(), reason: None, via: Vec::new() });
    let list = RoomList { rooms: vec![replaced], ..RoomList::default() };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::LoadRoomSettings { room_id, .. } if room_id == "!one:x"))
    );
}

fn settings_dialog(s: &State) -> &RoomSettingsDialog {
    match &s.modal {
        Some(Modal::RoomSettings(dialog)) => dialog,
        other => panic!("no room settings open: {other:?}"),
    }
}

#[test]
fn opening_room_settings_should_read_them() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.open_room_settings("!one:x");
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::LoadRoomSettings { room_id, .. } if room_id == "!one:x"))
    );
}

#[test]
fn read_room_settings_should_be_kept_and_fill_the_fields() {
    let (s, _, id) = settings_open(admin_settings("!one:x"));
    assert!(s.accounts.get(&id).unwrap().room_settings.contains_key("!one:x"));
    let dialog = settings_dialog(&s);
    assert_eq!((dialog.name.text.as_str(), dialog.topic.text.as_str()), ("One", "About one"));
}

#[test]
fn room_settings_should_open_on_a_section_the_user_may_change() {
    let rights = matrix_core::RoomRights { permissions: true, ..matrix_core::RoomRights::default() };
    let (s, _, _) = settings_open(matrix_core::RoomSettings { rights, ..admin_settings("!one:x") });
    assert_eq!(settings_dialog(&s).section, RoomSettingsSection::Permissions);
}

#[test]
fn sections_should_show_only_with_their_rights() {
    let rights = matrix_core::RoomRights { name: true, upgrade: true, ..matrix_core::RoomRights::default() };
    let settings = matrix_core::RoomSettings { rights, ..admin_settings("!one:x") };
    assert_eq!(
        RoomSettingsSection::all_shown(&settings),
        vec![RoomSettingsSection::General, RoomSettingsSection::Advanced]
    );
}

#[test]
fn saving_a_new_name_should_change_the_rooms_name() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Name) = TextEdit::new("Renamed ");
    s.save_room_name();
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom { room_id, setting: matrix_core::RoomSetting::Name(name), .. }
            if room_id == "!one:x" && name == "Renamed"
    )));
}

#[test]
fn an_unchanged_name_should_not_be_saved() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.save_room_name();
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn choosing_back_the_rule_shown_while_another_is_on_its_way_should_still_be_sent() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.change_room(matrix_core::RoomSetting::JoinRule(matrix_core::JoinRule::Public));
    s.change_room(matrix_core::RoomSetting::JoinRule(matrix_core::JoinRule::Invite));
    let sent: Vec<_> = all_commands(&mut commands)
        .into_iter()
        .filter_map(|command| match command {
            Command::ChangeRoom { setting: matrix_core::RoomSetting::JoinRule(rule), .. } => Some(rule),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [matrix_core::JoinRule::Public, matrix_core::JoinRule::Invite]);
}

#[test]
fn text_typed_back_while_a_save_is_on_its_way_should_stay() {
    let (mut s, _, id) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("Replacement");
    s.save_room_topic();
    // Typed back to the old topic before the room confirms the new one.
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("About one");
    let saved = matrix_core::RoomSettings { topic: Some("Replacement".into()), ..admin_settings("!one:x") };
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(saved) });
    assert_eq!(settings_dialog(&s).topic.text, "About one");
}

#[test]
fn saving_the_name_should_leave_an_unsaved_topic_alone() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("Draft topic");
    *s.room_settings_field(SettingsField::Name) = TextEdit::new("Renamed");
    s.save_room_name();
    let (request, _) = drain(&mut commands).pop().unwrap();
    let renamed = matrix_core::RoomSettings { name: Some("Renamed".into()), ..admin_settings("!one:x") };
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(renamed) });
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert_eq!(
        (settings_dialog(&s).name.text.as_str(), settings_dialog(&s).topic.text.as_str()),
        ("Renamed", "Draft topic")
    );
}

#[test]
fn an_earlier_save_answering_should_leave_a_field_to_the_later_one() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("B");
    s.save_room_topic();
    let (first, _) = drain(&mut commands).pop().unwrap();
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("C");
    s.save_room_topic();
    // Typed back to B while both are on their way; C arrives first, then the first save answers.
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("B");
    let latest = matrix_core::RoomSettings { topic: Some("C".into()), ..admin_settings("!one:x") };
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(latest) });
    apply(&mut s, Event::Finished { request: first, result: Ok(()) });
    assert_eq!(settings_dialog(&s).topic.text, "B");
}

#[test]
fn an_older_save_answering_last_should_leave_the_field_alone() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("B");
    s.save_room_topic();
    let (first, _) = drain(&mut commands).pop().unwrap();
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("C");
    s.save_room_topic();
    let (second, _) = drain(&mut commands).pop().unwrap();
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("B");
    let latest = matrix_core::RoomSettings { topic: Some("C".into()), ..admin_settings("!one:x") };
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(latest) });
    apply(&mut s, Event::Finished { request: second, result: Ok(()) });
    apply(&mut s, Event::Finished { request: first, result: Ok(()) });
    assert_eq!(settings_dialog(&s).topic.text, "B");
}

#[test]
fn a_draft_should_survive_a_refresh_after_the_latest_save_failed() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("B");
    s.save_room_topic();
    let (first, _) = drain(&mut commands).pop().unwrap();
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("C");
    s.save_room_topic();
    let (second, _) = drain(&mut commands).pop().unwrap();
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("A");
    let saved_b = matrix_core::RoomSettings { topic: Some("B".into()), ..admin_settings("!one:x") };
    apply(&mut s, Event::RoomSettings { account: id.clone(), settings: Box::new(saved_b.clone()) });
    apply(&mut s, Event::Finished { request: first, result: Ok(()) });
    apply(&mut s, Event::Finished { request: second, result: Err("forbidden".into()) });
    // A later refresh (a name saved, say) still finds the draft the user's.
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(saved_b) });
    assert_eq!(settings_dialog(&s).topic.text, "A");
}

#[test]
fn a_save_replaced_by_a_newer_one_should_not_report_its_failure() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("B");
    s.save_room_topic();
    let (first, _) = drain(&mut commands).pop().unwrap();
    *s.room_settings_field(SettingsField::Topic) = TextEdit::new("C");
    s.save_room_topic();
    apply(&mut s, Event::Finished { request: first, result: Err("forbidden".into()) });
    assert!(s.notice.is_none());
}

#[test]
fn a_failed_save_should_keep_the_draft() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Name) = TextEdit::new("Renamed");
    s.save_room_name();
    let (request, _) = drain(&mut commands).pop().unwrap();
    // The engine reports the settings as they stayed, then the failure.
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(admin_settings("!one:x")) });
    apply(&mut s, Event::Finished { request, result: Err("forbidden".into()) });
    assert_eq!(settings_dialog(&s).name.text, "Renamed");
}

#[test]
fn a_name_changed_elsewhere_should_replace_an_untouched_field_but_not_an_edited_one() {
    let (mut s, _, id) = settings_open(admin_settings("!one:x"));
    let renamed = |name: &str| matrix_core::RoomSettings { name: Some(name.into()), ..admin_settings("!one:x") };
    apply(&mut s, Event::RoomSettings { account: id.clone(), settings: Box::new(renamed("Renamed")) });
    assert_eq!(settings_dialog(&s).name.text, "Renamed");
    *s.room_settings_field(SettingsField::Name) = TextEdit::new("Mine");
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(renamed("Again")) });
    assert_eq!(settings_dialog(&s).name.text, "Mine");
}

#[test]
fn choosing_who_may_join_should_change_the_join_rule() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.change_room(matrix_core::RoomSetting::JoinRule(matrix_core::JoinRule::Knock));
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom { setting: matrix_core::RoomSetting::JoinRule(matrix_core::JoinRule::Knock), .. }
    )));
}

#[test]
fn adding_an_address_should_send_its_local_part() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    *s.room_settings_field(SettingsField::Address) = TextEdit::new("#rust:example.org");
    s.add_room_address();
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom { setting: matrix_core::RoomSetting::AddAddress(local), .. } if local == "rust"
    )));
    assert!(settings_dialog(&s).address.text.is_empty());
}

#[test]
fn a_permission_level_should_go_no_higher_than_the_users_own() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.set_permission_level(matrix_core::Permission::Invite, 100);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom {
            setting: matrix_core::RoomSetting::Permission { permission: matrix_core::Permission::Invite, level: 50 },
            ..
        }
    )));
}

#[test]
fn a_picture_should_go_to_the_room_it_was_picked_for() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    s.pick_room_avatar(&mut Tx::default());
    // Meanwhile another room's settings open.
    s.open_room_settings("!two:x");
    drain(&mut commands);
    let target = PickFor::RoomAvatar { account: id, room_id: "!one:x".into() };
    s.files_picked(target, &[PathBuf::from("/tmp/room.png")]);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom { room_id, setting: matrix_core::RoomSetting::Avatar(Some(_)), .. } if room_id == "!one:x"
    )));
}

#[test]
fn a_permission_that_stops_being_changeable_should_stop_being_edited() {
    let (mut s, _, id) = settings_open(admin_settings("!one:x"));
    s.edit_custom_level(matrix_core::Permission::Invite);
    s.open_select(SelectFor::Permission(matrix_core::Permission::Invite));
    let mut sealed = admin_settings("!one:x");
    sealed.permissions.iter_mut().for_each(|shown| shown.editable = false);
    apply(&mut s, Event::RoomSettings { account: id, settings: Box::new(sealed) });
    assert_eq!((settings_dialog(&s).custom.is_none(), s.popover.is_none()), (true, true));
}

#[test]
fn sending_messages_at_its_shown_level_should_still_be_sent() {
    let mut settings = admin_settings("!one:x");
    settings.permissions.push(matrix_core::PermissionLevel {
        permission: matrix_core::Permission::SendMessages,
        level: 50,
        editable: true,
    });
    let (mut s, mut commands, _) = settings_open(settings);
    s.set_permission_level(matrix_core::Permission::SendMessages, 50);
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom {
            setting: matrix_core::RoomSetting::Permission {
                permission: matrix_core::Permission::SendMessages,
                level: 50
            },
            ..
        }
    )));
}

#[test]
fn a_permission_asking_for_more_than_the_users_level_should_not_change() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.set_permission_level(matrix_core::Permission::Ban, 0);
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn a_custom_level_should_be_sent_as_typed() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.edit_custom_level(matrix_core::Permission::Invite);
    *s.room_settings_field(SettingsField::CustomLevel) = TextEdit::new("25");
    s.save_custom_level();
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeRoom { setting: matrix_core::RoomSetting::Permission { level: 25, .. }, .. }
    )));
    assert!(settings_dialog(&s).custom.is_none());
}

#[test]
fn turning_on_encryption_should_wait_for_the_users_word() {
    let (mut s, mut commands, _) = settings_open(admin_settings("!one:x"));
    s.ask_room_settings(SettingsConfirm::Encrypt);
    assert!(all_commands(&mut commands).is_empty());
    s.confirm_room_settings();
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|command| matches!(command, Command::ChangeRoom { setting: matrix_core::RoomSetting::Encrypt, .. }))
    );
}

#[test]
fn cancelling_a_question_should_go_back_to_the_settings() {
    let (mut s, _, _) = settings_open(admin_settings("!one:x"));
    s.ask_room_settings(SettingsConfirm::Encrypt);
    s.cancel_room_settings_question();
    assert_eq!(settings_dialog(&s).confirm, None);
}

#[test]
fn an_upgrade_should_open_the_new_room_once_made() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    s.ask_room_settings(SettingsConfirm::Upgrade);
    s.confirm_room_settings();
    let (request, command) = drain(&mut commands).into_iter().next().unwrap();
    assert!(matches!(command, Command::UpgradeRoom { room_id, version, .. } if room_id == "!one:x" && version == "11"));
    let list = RoomList { rooms: vec![room("!one:x"), room("!new:x")], ..RoomList::default() };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    apply(&mut s, Event::RoomCreated { request, room_id: "!new:x".into() });
    assert_eq!((s.active_room_id(), s.modal.is_none()), (Some("!new:x"), true));
}

#[test]
fn an_upgrade_finishing_after_the_user_went_elsewhere_should_leave_them_there() {
    let (mut s, mut commands, id) = settings_open(admin_settings("!one:x"));
    s.ask_room_settings(SettingsConfirm::Upgrade);
    s.confirm_room_settings();
    let (request, _) = drain(&mut commands).into_iter().next().unwrap();
    s.close_modal();
    let list = RoomList { rooms: vec![room("!one:x"), room("!two:x"), room("!new:x")], ..RoomList::default() };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    s.select_room("!two:x");
    apply(&mut s, Event::RoomCreated { request, room_id: "!new:x".into() });
    assert_eq!(s.active_room_id(), Some("!two:x"));
}

/// The command the room form sends, after `fill` fills it in.
fn created(form: RoomForm, fill: impl FnOnce(&mut State)) -> matrix_core::NewRoom {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    drain(&mut commands);
    s.open_room_form(form);
    *s.room_form_field(RoomFormField::Name) = TextEdit::new("Rust");
    fill(&mut s);
    s.submit_room_form();
    match all_commands(&mut commands).into_iter().next() {
        Some(Command::CreateRoom { room, .. }) => room,
        other => panic!("no room made: {other:?}"),
    }
}

#[test]
fn a_new_room_should_be_private_and_encrypted() {
    let room = created(RoomForm::NewRoom { space: None }, |_| {});
    assert_eq!(room, matrix_core::NewRoom::private("Rust", false));
}

#[test]
fn a_new_public_room_should_carry_its_address_and_listing_unencrypted() {
    let room = created(RoomForm::NewRoom { space: None }, |s| {
        s.set_room_form_rule(matrix_core::JoinRule::Public);
        *s.room_form_field(RoomFormField::Address) = TextEdit::new("#rust");
        s.toggle_room_form_published();
    });
    assert_eq!(
        (room.join_rule, room.address.as_deref(), room.published, room.encrypted),
        (matrix_core::JoinRule::Public, Some("rust"), true, false)
    );
}

#[test]
fn encryption_the_user_turned_on_should_stay_on_when_choosing_public() {
    let room = created(RoomForm::NewRoom { space: None }, |s| {
        s.toggle_room_form_encryption();
        s.toggle_room_form_encryption();
        s.set_room_form_rule(matrix_core::JoinRule::Public);
    });
    assert!(room.encrypted);
}

#[test]
fn a_new_room_in_a_space_may_let_the_space_members_join() {
    let room = created(RoomForm::NewRoom { space: Some("!space:x".into()) }, |s| {
        s.set_room_form_rule(matrix_core::JoinRule::Restricted);
    });
    assert_eq!((room.join_rule, room.parent.as_deref()), (matrix_core::JoinRule::Restricted, Some("!space:x")));
}

#[test]
fn a_new_space_should_never_be_encrypted() {
    let room = created(RoomForm::NewSpace, |s| s.set_room_form_rule(matrix_core::JoinRule::Knock));
    assert_eq!((room.space, room.encrypted, room.join_rule), (true, false, matrix_core::JoinRule::Knock));
}

/// Signed in with rooms `!one:x`, `!two:x` and `!three:x`, and the space `!space:x` listing
/// `!one:x`, `!two:x` and a room not joined.
fn in_a_space() -> (State, DetachedCommands, AccountId) {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    let space = SpaceSummary {
        room_id: "!space:x".into(),
        name: "Space".into(),
        can_add_rooms: true,
        children: vec!["!one:x".into(), "!two:x".into(), "!gone:x".into()],
        ..SpaceSummary::default()
    };
    with_rooms(&mut s, &id, &["!one:x", "!two:x", "!three:x"], vec![space]);
    drain(&mut commands);
    (s, commands, id)
}

#[test]
fn leaving_a_space_should_leave_only_the_chosen_rooms() {
    let (mut s, mut commands, _) = in_a_space();
    s.ask_to_leave_space("!space:x");
    s.toggle_leave_with("!two:x");
    s.leave_space();
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::LeaveSpace { space, rooms, .. } if space == "!space:x" && rooms == &["!two:x".to_owned()]
    )));
}

#[test]
fn choosing_all_should_choose_every_joined_room_of_the_space() {
    let (mut s, _, _) = in_a_space();
    s.ask_to_leave_space("!space:x");
    s.toggle_leave_all();
    assert!(
        matches!(&s.modal, Some(Modal::LeaveSpace { chosen, .. }) if *chosen == ["!one:x".to_owned(), "!two:x".to_owned()])
    );
}

#[test]
fn moving_a_room_up_should_send_the_whole_new_order() {
    let (mut s, mut commands, id) = in_a_space();
    s.open_space_rooms("!space:x");
    s.move_space_room("!two:x", -1);
    let order = ["!two:x", "!one:x", "!gone:x"].map(String::from).to_vec();
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeSpace { change: matrix_core::SpaceChange::Order(sent), .. } if *sent == order
    )));
    assert_eq!(s.accounts.get(&id).unwrap().space("!space:x").unwrap().children, order);
}

#[test]
fn a_refused_order_should_go_back_to_the_one_shown_before() {
    let (mut s, mut commands, id) = in_a_space();
    s.open_space_rooms("!space:x");
    s.move_space_room("!two:x", -1);
    let (request, _) = drain(&mut commands).pop().unwrap();
    apply(&mut s, Event::Finished { request, result: Err("forbidden".into()) });
    let shown = &s.accounts.get(&id).unwrap().space("!space:x").unwrap().children;
    assert_eq!(*shown, ["!one:x", "!two:x", "!gone:x"].map(String::from).to_vec());
}

#[test]
fn a_refused_order_should_not_undo_a_later_one() {
    let (mut s, mut commands, id) = in_a_space();
    s.open_space_rooms("!space:x");
    s.move_space_room("!two:x", -1);
    let (first, _) = drain(&mut commands).pop().unwrap();
    s.move_space_room("!gone:x", -1);
    apply(&mut s, Event::Finished { request: first, result: Err("forbidden".into()) });
    let shown = &s.accounts.get(&id).unwrap().space("!space:x").unwrap().children;
    assert_eq!(*shown, ["!two:x", "!gone:x", "!one:x"].map(String::from).to_vec());
}

#[test]
fn losing_the_right_to_arrange_a_space_should_close_its_rooms() {
    let (mut s, _, id) = in_a_space();
    s.open_space_rooms("!space:x");
    let space = SpaceSummary {
        room_id: "!space:x".into(),
        name: "Space".into(),
        can_add_rooms: false,
        children: vec!["!one:x".into()],
        ..SpaceSummary::default()
    };
    let list = RoomList { rooms: vec![room("!one:x")], spaces: vec![space], invitations: Vec::new() };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    assert!(s.modal.is_none());
}

#[test]
fn adding_a_room_to_a_space_should_send_it() {
    let (mut s, mut commands, _) = in_a_space();
    s.open_space_rooms("!space:x");
    s.add_space_room("!three:x");
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ChangeSpace { change: matrix_core::SpaceChange::Add(room), .. } if room == "!three:x"
    )));
}

/// Signed in with `!old:x` replaced by `!new:x`, which the account may have joined; `!old:x` open.
fn replaced(joined: bool) -> (State, DetachedCommands, AccountId) {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let successor = matrix_core::Successor { room_id: "!new:x".into(), reason: None, via: vec!["x".into()] };
    let mut rooms = vec![RoomSummary { successor: Some(successor), ..room("!old:x") }];
    if joined {
        rooms.push(room("!new:x"));
    }
    apply(&mut s, Event::RoomsUpdated { account: id.clone(), list: RoomList { rooms, ..RoomList::default() } });
    s.select_room("!old:x");
    drain(&mut commands);
    (s, commands, id)
}

#[test]
fn going_to_a_joined_successor_should_open_it() {
    let (mut s, _, _) = replaced(true);
    s.follow_successor();
    assert_eq!(s.active_room_id(), Some("!new:x"));
}

#[test]
fn going_to_a_successor_not_joined_should_join_it_and_then_open_it() {
    let (mut s, mut commands, id) = replaced(false);
    s.follow_successor();
    let (request, command) = drain(&mut commands)
        .into_iter()
        .find(|(_, command)| matches!(command, Command::JoinRoom { .. }))
        .expect("a join");
    assert!(matches!(command, Command::JoinRoom { room_id, via, .. } if room_id == "!new:x" && via == ["x"]));
    assert!(s.following_successor(&id, "!old:x"));
    let successor = matrix_core::Successor { room_id: "!new:x".into(), reason: None, via: Vec::new() };
    let rooms = vec![RoomSummary { successor: Some(successor), ..room("!old:x") }, room("!new:x")];
    apply(&mut s, Event::RoomsUpdated { account: id, list: RoomList { rooms, ..RoomList::default() } });
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert_eq!(s.active_room_id(), Some("!new:x"));
}

/// Signed in with `!one:x` open, where the user (level 50) may answer join requests and set roles.
fn moderating(knocking: Vec<matrix_core::RoomMember>) -> (State, DetachedCommands) {
    let (mut s, mut commands) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    let member = |user_id: &str| matrix_core::RoomMember {
        person: matrix_core::Person { id: user_id.into(), name: user_id.into(), avatar: None },
        role: matrix_core::MemberRole::Member,
        presence: matrix_core::Presence::Unknown,
        status_message: None,
        verified: false,
        level: 0,
    };
    let members = matrix_core::Members {
        people: vec![member("@b:x")],
        knocking,
        complete: true,
        own_level: 50,
        can_invite: true,
        can_kick: true,
        can_set_roles: true,
        ..matrix_core::Members::default()
    };
    apply(&mut s, Event::Members { request: None, account: id, room_id: "!one:x".into(), members });
    drain(&mut commands);
    (s, commands)
}

#[test]
fn approving_a_join_request_should_let_them_in_at_once() {
    let asking = matrix_core::RoomMember {
        person: matrix_core::Person { id: "@k:x".into(), name: "Kim".into(), avatar: None },
        role: matrix_core::MemberRole::Member,
        presence: matrix_core::Presence::Unknown,
        status_message: None,
        verified: false,
        level: 0,
    };
    let (mut s, mut commands) = moderating(vec![asking]);
    s.moderate("@k:x", matrix_core::Moderation::Admit);
    assert!(s.modal.is_none());
    assert!(all_commands(&mut commands).iter().any(|command| matches!(
        command,
        Command::ModerateMember { user_id, action: matrix_core::Moderation::Admit, .. } if user_id == "@k:x"
    )));
}

#[test]
fn a_custom_member_level_should_go_no_higher_than_the_users_own() {
    let (mut s, _) = moderating(Vec::new());
    s.open_member_level("@b:x");
    *s.modal_field() = TextEdit::new("51");
    assert_eq!(s.member_level(), None);
    *s.modal_field() = TextEdit::new("25");
    assert_eq!(s.member_level(), Some(25));
}

#[test]
fn a_custom_member_level_should_be_given_at_once_below_the_users_own() {
    let (mut s, mut commands) = moderating(Vec::new());
    s.open_member_level("@b:x");
    *s.modal_field() = TextEdit::new("25");
    s.submit_member_level();
    assert!(
        all_commands(&mut commands).iter().any(|command| matches!(
            command,
            Command::ModerateMember { action: matrix_core::Moderation::Level(25), .. }
        ))
    );
}

#[test]
fn raising_a_member_to_the_users_own_level_should_ask_first() {
    let (mut s, mut commands) = moderating(Vec::new());
    s.open_member_level("@b:x");
    *s.modal_field() = TextEdit::new("50");
    s.submit_member_level();
    assert!(matches!(s.modal, Some(Modal::Confirm(Confirm::Moderate { .. }))));
    assert!(all_commands(&mut commands).is_empty());
}

#[test]
fn a_permalink_opened_during_a_search_should_leave_search_closed() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    with_rooms(&mut s, &id, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.open_search();
    s.open_permalink("https://matrix.to/#/!two:x");
    s.search_people(std::time::Instant::now());
    assert_eq!(s.popover, None);
}

#[test]
fn a_viewer_should_only_stop_the_beacon_displayed_on_its_card() {
    let (mut s, _) = state();
    let account = AccountId::new("@a:x");
    let request = s.dispatch(
        Command::ShareLiveLocation {
            account: account.clone(),
            room_id: "!one:x".into(),
            geo_uri: "geo:1,2".into(),
            duration: matrix_core::LiveDuration::Hour,
        },
        Purpose::LiveShare(account.clone(), "!one:x".into(), None),
    );
    apply(&mut s, Event::LiveLocationStarted { request, event_id: "$current".into() });
    assert_eq!(s.live_share(&account, "!one:x", Some("$previous")), None);
    assert_eq!(s.live_share(&account, "!one:x", Some("$current")), Some(request));
}

#[test]
fn an_idle_location_card_should_redraw_once_at_expiry() {
    let (mut s, _) = state();
    let mut tx = Tx::default();
    let until = now_ms() + 1000;
    s.watch_location_expiry(until, &mut tx);
    assert!(!s.expire_locations(until - 1, &mut tx));
    assert!(s.expire_locations(until, &mut tx));
    assert!(!s.expire_locations(until + 1, &mut tx));
}

#[test]
fn a_live_share_should_run_for_the_duration_chosen() {
    let (mut s, mut commands) = state();
    let id = writing(&mut s, &mut commands);
    let list = RoomList {
        rooms: vec![RoomSummary { can_share_live_location: true, ..room("!one:x") }],
        spaces: Vec::new(),
        invitations: Vec::new(),
    };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    s.open_location(ComposerTarget::Room);
    let request = s.location.locating.unwrap();
    apply(&mut s, Event::PositionFound { request, geo_uri: "geo:1,2".into(), estimated: false });
    drain(&mut commands);
    s.start_live_location(matrix_core::LiveDuration::Day);
    assert!(matches!(
        all_commands(&mut commands).as_slice(),
        [Command::ShareLiveLocation { duration: matrix_core::LiveDuration::Day, .. }]
    ));
}

/// The map viewer on the demo's three places, centred on Kai's.
fn map_viewer() -> State {
    let (mut s, _) = state();
    crate::demo::location_map(&mut s);
    s
}

#[test]
fn letting_go_of_a_dragged_map_should_leave_it_where_it_was_dragged() {
    let mut s = map_viewer();
    let (latitude, longitude) = s.map_center(s.map_viewer().unwrap()).unwrap();
    s.drag_map(rune::Phase::Move, 100.0, -40.0);
    assert_eq!(s.map_viewer().unwrap().drag, (100.0, -40.0));
    s.drag_map(rune::Phase::Up, 100.0, -40.0);
    let viewer = s.map_viewer().unwrap();
    let Camera::Free { latitude: lat, longitude: lon } = viewer.camera else { panic!("the map stays where it went") };
    let zoom = f64::from(viewer.zoom);
    let (x, y) = matrix_core::geo::project(latitude, longitude, zoom);
    let (moved_x, moved_y) = matrix_core::geo::project(lat, lon, zoom);
    assert!((x - moved_x - 100.0).abs() < 1e-6 && (y - moved_y + 40.0).abs() < 1e-6);
    assert_eq!(viewer.drag, (0.0, 0.0));
}

#[test]
fn zooming_toward_the_pointer_should_keep_the_place_under_it() {
    let mut s = map_viewer();
    let viewer = s.map_viewer().unwrap();
    let (zoom, center) = (f64::from(viewer.zoom), s.map_center(viewer).unwrap());
    let (x, y) = matrix_core::geo::project(center.0, center.1, zoom);
    let under = matrix_core::geo::unproject(x + 200.0, y + 50.0, zoom);
    s.wheel_map(1.0, false, (200.0, 50.0));
    let viewer = s.map_viewer().unwrap();
    let (zoom, center) = (f64::from(viewer.zoom), s.map_center(viewer).unwrap());
    assert_eq!(viewer.zoom, matrix_core::geo::MAP_ZOOM + 1);
    let (x, y) = matrix_core::geo::project(center.0, center.1, zoom);
    let (lat, lon) = matrix_core::geo::unproject(x + 200.0, y + 50.0, zoom);
    assert!((lat - under.0).abs() < 1e-9 && (lon - under.1).abs() < 1e-9);
}

#[test]
fn a_trackpad_should_zoom_a_step_only_once_it_has_moved_far_enough() {
    let mut s = map_viewer();
    s.wheel_map(30.0, true, (0.0, 0.0));
    assert_eq!(s.map_viewer().unwrap().zoom, matrix_core::geo::MAP_ZOOM);
    s.wheel_map(60.0, true, (0.0, 0.0));
    assert_eq!(s.map_viewer().unwrap().zoom, matrix_core::geo::MAP_ZOOM + 1);
}

#[test]
fn choosing_a_person_should_centre_the_map_on_them_at_street_level() {
    let mut s = map_viewer();
    s.drag_map(rune::Phase::Up, 300.0, 0.0);
    s.zoom_map(-3, (0.0, 0.0));
    s.focus_map_pin("@grace:example.org".into());
    let viewer = s.map_viewer().unwrap();
    assert_eq!(
        (viewer.chosen.as_deref(), viewer.camera, viewer.zoom),
        (Some("@grace:example.org"), Camera::Following, 15)
    );
    assert_eq!(s.map_center(viewer), Some((52.5171, 13.3892)));
}

#[test]
fn the_map_should_not_zoom_past_street_detail() {
    let mut s = map_viewer();
    s.zoom_map(40, (0.0, 0.0));
    assert_eq!(s.map_viewer().unwrap().zoom, *MAP_ZOOMS.end());
}

#[test]
fn the_map_should_leave_out_the_places_of_people_the_user_ignores() {
    let mut s = map_viewer();
    if let Some(data) = s.accounts.get_mut(&AccountId::new("@ada:example.org")) {
        data.safety.ignored.push("@grace:example.org".into());
    }
    let viewer = s.map_viewer().unwrap();
    let pins: Vec<&str> = s.map_pins(viewer, now_ms()).iter().map(|pin| pin.message.event_id.as_str()).collect();
    assert_eq!(pins, ["$ada-place", "$place"]);
}

#[test]
fn a_chosen_persons_live_share_should_leave_the_map_once_it_ends() {
    let mut s = map_viewer();
    s.focus_map_pin("@grace:example.org".into());
    let viewer = s.map_viewer().unwrap();
    let later = now_ms() + 2 * 60 * 60_000;
    let pins: Vec<&str> = s.map_pins(viewer, later).iter().map(|pin| pin.message.event_id.as_str()).collect();
    assert!(!pins.contains(&"$grace-live"), "{pins:?}");
    assert!(pins.contains(&"$place"), "the opened card stays: {pins:?}");
}

#[test]
fn the_map_should_turn_to_the_newest_place_once_the_chosen_persons_leaves() {
    let mut s = map_viewer();
    s.focus_map_pin("@grace:example.org".into());
    if let Some(data) = s.accounts.get_mut(&AccountId::new("@ada:example.org")) {
        data.safety.ignored.push("@grace:example.org".into());
    }
    let viewer = s.map_viewer().unwrap();
    assert_eq!(s.map_focus(viewer), Some("@ada:example.org"));
    assert_eq!(s.map_center(viewer), Some((52.5136, 13.3721)));
}

fn demo_reaction(senders: &[&str]) -> matrix_core::Reaction {
    matrix_core::Reaction {
        key: "👍".into(),
        count: u32::try_from(senders.len()).unwrap(),
        mine: senders.contains(&crate::demo::ADA),
        senders: senders.iter().map(|id| (*id).to_owned()).collect(),
    }
}

#[test]
fn a_reactions_names_should_list_everyone_when_three_or_fewer_reacted() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    let reaction = demo_reaction(&["@grace:example.org", crate::demo::ADA]);
    let names = s.active_account().unwrap().reactor_names(crate::demo::DEMO_THREAD.0, &reaction, &s.settings);
    assert_eq!(names.as_deref(), Some("Grace Hopper, You"));
}

#[test]
fn a_reactions_names_should_count_everyone_after_the_first_three() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    let mut senders = vec!["@grace:example.org", crate::demo::ADA, "@alan:example.org"];
    let others: Vec<String> = (0..10).map(|i| format!("@guest-{i}:example.org")).collect();
    senders.extend(others.iter().map(String::as_str));
    let names =
        s.active_account().unwrap().reactor_names(crate::demo::DEMO_THREAD.0, &demo_reaction(&senders), &s.settings);
    assert_eq!(names.as_deref(), Some("Grace Hopper, You, Alan Turing +10 others"));
}

#[test]
fn a_reaction_without_known_reactors_should_have_no_names() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    let reaction = matrix_core::Reaction { key: "👍".into(), count: 2, mine: false, senders: Vec::new() };
    assert_eq!(s.active_account().unwrap().reactor_names(crate::demo::DEMO_THREAD.0, &reaction, &s.settings), None);
}

/// The demo's test plan, which Grace, Ada and Alan reacted to with 👍.
const REACTED: &str = "$demo-@alan:example.org-2";

#[test]
fn opening_a_reactions_list_should_request_the_complete_member_list() {
    let (mut s, mut commands) = state();
    crate::demo::seed(&mut s);
    drain(&mut commands);
    s.toggle_message_people(
        &TimelineKey::room(crate::demo::DEMO_THREAD.0),
        REACTED,
        MessagePeople::Reactors("👍".into()),
    );
    assert!(
        matches!(&s.popover, Some(Popover::MessagePeople { which: MessagePeople::Reactors(key), .. }) if key == "👍")
    );
    assert!(all_commands(&mut commands).iter().any(|command| matches!(command, Command::ListMembers { room_id, all: true, .. } if room_id == crate::demo::DEMO_THREAD.0)));
}

#[test]
fn a_reactions_list_should_close_when_its_reaction_is_gone() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    s.select_room(crate::demo::DEMO_THREAD.0);
    let key = TimelineKey::room(crate::demo::DEMO_THREAD.0);
    s.toggle_message_people(&key, REACTED, MessagePeople::Reactors("🎉".into()));
    let account = s.nav.account.clone().unwrap();
    let timeline = s.active_account().unwrap().timeline(&key).unwrap();
    let index =
        timeline.entries.iter().position(|entry| entry.message().is_some_and(|m| m.event_id == REACTED)).unwrap();
    let entry = &timeline.entries[index];
    let mut message = entry.message().unwrap().clone();
    message.reactions.retain(|reaction| reaction.key != "🎉");
    let entry = TimelineEntry { id: entry.id.clone(), kind: EntryKind::Message(Box::new(message)) };
    s.apply(
        Event::TimelineChanged { account, key, diffs: vec![TimelineDiff::Set { index, entry }] },
        &mut rune::Tx::default(),
    );
    assert!(s.popover.is_none());
}

#[test]
fn another_reactions_list_should_replace_the_open_one_and_the_same_again_should_close_it() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    let key = TimelineKey::room(crate::demo::DEMO_THREAD.0);
    s.toggle_message_people(&key, REACTED, MessagePeople::Reactors("👍".into()));
    s.toggle_message_people(&key, REACTED, MessagePeople::Reactors("🎉".into()));
    assert!(
        matches!(&s.popover, Some(Popover::MessagePeople { which: MessagePeople::Reactors(key), .. }) if key == "🎉")
    );
    s.toggle_message_people(&key, REACTED, MessagePeople::Reactors("🎉".into()));
    assert!(s.popover.is_none());
}

#[test]
fn a_limited_search_should_search_only_the_messages_in_its_rooms_and_from_its_people() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    drain(&mut commands);
    s.select_room("!one:x");
    s.search_in_chat();
    s.search.field.insert_pill("from:@b:example.org", "from B");
    s.search.field.insert(" device");
    rest_search(&mut s);
    let sent = all_commands(&mut commands);
    let scope = matrix_core::MessageScope { rooms: vec!["!one:x".into()], senders: vec!["@b:example.org".into()] };
    assert!(
        sent.iter().any(
            |c| matches!(c, Command::SearchMessages { term, scope: sent, .. } if term == "device" && *sent == scope)
        )
    );
    assert!(!sent.iter().any(|c| matches!(c, Command::SearchPeople { .. } | Command::SearchDirectory { .. })));
}

#[test]
fn a_word_typed_to_pick_a_limit_should_not_be_searched_for() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    drain(&mut commands);
    // A bare `#` offers every room.
    s.search.field.insert("device #");
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SearchMessages { term, .. } if term == "device"))
    );
}

#[test]
fn a_quote_closing_a_phrase_should_stay_searched_after_a_limit_word() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    drain(&mut commands);
    s.search.field.insert("\"deploy to #\"");
    // Picking a room with the caret inside the phrase.
    s.search.field.set_caret(s.search.field.text.len() - 1);
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SearchMessages { term, .. } if term == "\"deploy to \""))
    );
}

#[test]
fn words_after_a_phrase_with_a_limit_word_should_stay_outside_it() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    drain(&mut commands);
    s.search.field.insert("\"deploy to #\", rollback");
    s.search.field.set_caret("\"deploy to #".len());
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SearchMessages { term, .. } if term == "\"deploy to \", rollback"))
    );
}

#[test]
fn changing_the_limits_should_search_again() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.search.field.insert("device");
    rest_search(&mut s);
    drain(&mut commands);
    s.search.field.insert_pill("in:!one:x", "in #one");
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SearchMessages { scope, .. } if scope.rooms == ["!one:x"]))
    );
}

#[test]
fn signing_in_to_another_account_should_leave_the_last_ones_search_behind() {
    let (mut s, mut commands) = state();
    apply(&mut s, Event::AccountAdded(account("@a:example.org")));
    s.search.field.insert_pill("in:!one:x", "in #one");
    s.start_adding_account();
    discover(&mut s, &mut commands, false, true);
    fill_password(&mut s);
    s.submit_password();
    apply(&mut s, Event::AccountAdded(account("@b:example.org")));
    assert!(!s.search.limited());
}

#[test]
fn a_word_whose_offered_limits_were_dismissed_should_be_searched_as_written() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.search.field.insert("release #");
    rest_search(&mut s);
    drain(&mut commands);
    let typed = super::suggest::query(&s.search.field).expect("a word typed for a limit");
    s.search.suggest.dismiss(&typed);
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SearchMessages { term, .. } if term == "release #"))
    );
}

#[test]
fn a_word_that_offers_nothing_should_be_searched_as_written() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    drain(&mut commands);
    s.search.field.insert("release #zzz");
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands)
            .iter()
            .any(|c| matches!(c, Command::SearchMessages { term, .. } if term == "release #zzz"))
    );
}

#[test]
fn an_at_word_should_ask_the_user_directory_for_itself_even_in_a_limited_search() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.search_in_chat();
    s.search.field.insert("@zoe");
    drain(&mut commands);
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands).iter().any(|c| matches!(c, Command::SearchPeople { term, .. } if term == "zoe"))
    );
}

#[test]
fn a_dismissed_list_should_offer_again_once_its_word_is_gone() {
    let (mut s, _) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.search.field.insert("#");
    rest_search(&mut s);
    let typed = super::suggest::query(&s.search.field).expect("a word typed for a limit");
    s.search.suggest.dismiss(&typed);
    s.search.field = TextEdit::new("");
    rest_search(&mut s);
    s.search.field.insert("#");
    assert!(s.search_limit_suggestions().is_some());
}

#[test]
fn a_sender_only_the_user_directory_knows_should_stay_offered_without_searching_again() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.search_in_chat();
    s.search.field.insert("@zoe");
    rest_search(&mut s);
    let request = s.search.request.expect("the directory asked for the word");
    let zoe = matrix_core::Person { id: "@zoe:example.org".into(), name: "Zoe".into(), avatar: None };
    apply(&mut s, Event::PeopleFound { request, people: vec![zoe] });
    drain(&mut commands);
    rest_search(&mut s);
    let (_, offered) = s.search_limit_suggestions().expect("Zoe offered");
    assert!(
        offered
            .iter()
            .any(|offer| matches!(offer, Suggestion::Person { user_id, .. } if user_id == "@zoe:example.org"))
    );
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::SearchPeople { .. })));
}

#[test]
fn ctrl_f_should_start_afresh_when_the_search_also_looks_in_other_rooms() {
    let (mut s, _) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x", "!two:x"], Vec::new());
    s.select_room("!one:x");
    s.search_in_chat();
    s.search.field.insert_pill("in:!two:x", "in #two");
    s.search_in_chat();
    assert_eq!(s.search.scope().rooms, ["!one:x"]);
}

#[test]
fn moving_the_caret_onto_an_at_word_should_ask_the_user_directory_about_it() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.search.field.insert("notes @zoe later");
    rest_search(&mut s);
    drain(&mut commands);
    s.search.field.set_caret("notes @zoe".len());
    rest_search(&mut s);
    assert!(
        all_commands(&mut commands).iter().any(|c| matches!(c, Command::SearchPeople { term, .. } if term == "zoe"))
    );
}

#[test]
fn the_partner_of_a_named_direct_chat_should_be_offered_by_their_id() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let mut chat = room("!dm:x");
    chat.name = "Design".into();
    chat.kind = RoomKind::Direct;
    chat.dm_users = vec!["@u123:example.org".into()];
    let list = RoomList { rooms: vec![chat], spaces: Vec::new(), invitations: Vec::new() };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    s.open_search();
    s.search.field.insert("@u12");
    let (_, offered) = s.search_limit_suggestions().expect("offered limits");
    assert!(offered.iter().any(|offer| matches!(offer, Suggestion::Person { user_id, name, .. }
        if user_id == "@u123:example.org" && name == "@u123:example.org")));
}

#[test]
fn moving_the_caret_in_the_invite_search_should_not_search_again() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@a:example.org");
    with_rooms(&mut s, &account, &["!one:x"], Vec::new());
    s.invite_search.field.insert("@ada");
    let now = std::time::Instant::now();
    s.search_people(now);
    s.search_people(now + search::SEARCH_PAUSE);
    drain(&mut commands);
    s.invite_search.field.set_caret(2);
    s.search_people(now + search::SEARCH_PAUSE * 2);
    s.search_people(now + search::SEARCH_PAUSE * 3);
    assert!(!all_commands(&mut commands).iter().any(|c| matches!(c, Command::SearchPeople { .. })));
}

#[test]
fn every_partner_of_a_group_direct_chat_should_be_offered() {
    let (mut s, _) = state();
    let id = AccountId::new("@a:example.org");
    apply(&mut s, Event::AccountAdded(account(id.as_str())));
    let mut chat = room("!dm:x");
    chat.kind = RoomKind::Direct;
    chat.dm_users = vec!["@u1:example.org".into(), "@u2:example.org".into()];
    let list = RoomList { rooms: vec![chat], spaces: Vec::new(), invitations: Vec::new() };
    apply(&mut s, Event::RoomsUpdated { account: id, list });
    s.open_search();
    s.search.field.insert("@u");
    let (_, offered) = s.search_limit_suggestions().expect("offered limits");
    for partner in ["@u1:example.org", "@u2:example.org"] {
        assert!(offered.iter().any(|offer| matches!(offer, Suggestion::Person { user_id, .. } if user_id == partner)));
    }
}

#[test]
fn a_markdown_paste_should_drop_carriage_returns() {
    let (mut s, _) = state();
    let content = rune::clipboard::ClipboardContent::new("**a**\r\n- b\r\n");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.text, "**a**\n- b\n");
}

#[test]
fn a_copied_draft_with_toolbar_formatting_should_paste_with_it() {
    let (mut s, _) = state();
    s.composer.edit.insert("hello **world**");
    s.composer.edit.set_selection(0, 5);
    s.composer.format(crate::state::Format::Bold);
    let html = s.composer.edit.to_html();
    let sent = |s: &mut State| match s.composer.take_outgoing(crate::state::Emoticons::AsEmoji).1.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    let before = sent(&mut s);
    let content = rune::clipboard::ClipboardContent::new("hello **world**").with_html(&html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(&html, "hello **world**");
    }
    assert_eq!(sent(&mut s), before);
}

#[test]
fn a_copied_draft_with_indented_markdown_should_keep_its_toolbar_formatting() {
    let (mut s, _) = state();
    let text = "Notes\n\n- parent\n  - child\n```rust\n    call();\n```";
    s.composer.edit.insert(text);
    s.composer.edit.set_selection(0, 5);
    s.composer.format(crate::state::Format::Bold);
    s.composer.edit.set_selection(0, text.len());
    let html = s.composer.edit.selected_html();
    let sent = |s: &mut State| match s.composer.take_outgoing(crate::state::Emoticons::AsEmoji).1.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    let before = sent(&mut s);
    let content = rune::clipboard::ClipboardContent::new(text).with_html(&html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(&html, text);
    }
    assert_eq!(s.composer.edit.text, text);
    assert_eq!(sent(&mut s), before);
}

/// A draft's sent HTML before it's copied and after it's pasted into an empty composer.
fn sent_before_and_after_a_copy(s: &mut State) -> (String, String) {
    let sent = |s: &mut State| match s.composer.take_outgoing(crate::state::Emoticons::AsEmoji).1.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_else(|| "<plain>".to_owned()),
        _ => String::new(),
    };
    let text = s.composer.edit.text.clone();
    s.composer.edit.set_selection(0, text.len());
    let html = s.composer.edit.selected_html();
    let before = sent(s);
    let content = rune::clipboard::ClipboardContent::new(text.clone()).with_html(&html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(&html, &text);
    }
    assert_eq!(s.composer.edit.text, text);
    (before, sent(s))
}

#[test]
fn a_copied_draft_with_a_link_and_indented_markdown_should_keep_both() {
    let (mut s, _) = state();
    s.composer.edit.insert("Notes\n\n- parent\n  - child");
    s.composer.edit.set_selection(0, 5);
    s.composer.edit.set_link(Some("https://x.org"));
    let (before, after) = sent_before_and_after_a_copy(&mut s);
    assert_eq!(after, before);
}

#[test]
fn a_copied_draft_with_a_blank_line_before_a_toolbar_list_should_keep_the_list() {
    let (mut s, _) = state();
    s.composer.edit.insert("intro `x`\n\nitem\nitem2");
    s.composer.edit.set_blocks(vec![
        rune::Block::Paragraph,
        rune::Block::Paragraph,
        rune::Block::Bullet(0),
        rune::Block::Bullet(0),
    ]);
    s.composer.edit.set_soft_breaks(vec![1]);
    let (before, after) = sent_before_and_after_a_copy(&mut s);
    assert!(before.contains("<ul>"), "{before}");
    assert_eq!(after, before);
}

#[test]
fn a_copied_draft_mentioning_style_should_keep_its_toolbar_formatting() {
    let (mut s, _) = state();
    s.composer.edit.insert("use `style=x`");
    s.composer.edit.set_selection(0, 3);
    s.composer.format(crate::state::Format::Bold);
    let (before, after) = sent_before_and_after_a_copy(&mut s);
    assert_eq!(after, before);
}

#[test]
fn a_snippet_from_a_toolbar_list_should_paste_into_a_line_as_words() {
    let (mut s, _) = state();
    s.composer.edit.insert("hello world");
    s.composer.edit.set_selection(6, 6);
    let content = rune::clipboard::ClipboardContent::new("`cargo test`").with_html("<ul><li>`cargo test`</li></ul>");
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html("<ul><li>`cargo test`</li></ul>", "`cargo test`");
    }
    assert_eq!(s.composer.edit.blocks(), [rune::Block::Paragraph]);
}

#[test]
fn a_toolbar_list_pasted_after_words_should_leave_their_line_a_paragraph() {
    let (mut s, _) = state();
    s.composer.edit.insert("see ");
    let html = "<ul><li>a **b**</li><li>c</li></ul>";
    let content = rune::clipboard::ClipboardContent::new("a **b**\nc").with_html(html);
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.text, "see a **b**\nc");
    assert_eq!(s.composer.edit.blocks(), [rune::Block::Paragraph, rune::Block::Bullet(0)]);
}

#[test]
fn a_copied_draft_linking_an_address_with_style_in_it_should_keep_its_markdown() {
    let (mut s, _) = state();
    s.composer.edit.insert("Notes\n\n- parent\n  - child");
    s.composer.edit.set_selection(0, 5);
    s.composer.edit.set_link(Some("https://example.com/?style=dark"));
    let (before, after) = sent_before_and_after_a_copy(&mut s);
    assert_eq!(after, before);
}

#[test]
fn a_copied_draft_with_two_toolbar_quotes_parted_by_blank_lines_should_keep_them_apart() {
    let (mut s, _) = state();
    s.composer.edit.insert("one **a**\n\n\nq1\n\n\nq2");
    s.composer.edit.set_blocks(vec![
        rune::Block::Paragraph,
        rune::Block::Paragraph,
        rune::Block::Paragraph,
        rune::Block::Quote,
        rune::Block::Paragraph,
        rune::Block::Paragraph,
        rune::Block::Quote,
    ]);
    s.composer.edit.set_soft_breaks(vec![1, 2, 4, 5]);
    let (before, after) = sent_before_and_after_a_copy(&mut s);
    assert_eq!(before.matches("<blockquote>").count(), 2, "{before}");
    assert_eq!(after, before);
}

#[test]
fn a_copied_draft_pasted_over_a_link_should_not_take_on_its_address() {
    let mut copied = Composer::default();
    copied.edit.insert("guide **today**");
    copied.edit.set_selection(0, 5);
    copied.edit.set_link(Some("https://new.org"));
    copied.edit.set_selection(0, copied.edit.text.len());
    let html = copied.edit.selected_html();
    let (mut s, _) = state();
    s.composer.edit.insert("see link");
    s.composer.edit.set_selection(4, 8);
    s.composer.edit.set_link(Some("https://old.org"));
    s.composer.edit.set_selection(4, 8);
    let content = rune::clipboard::ClipboardContent::new("guide **today**").with_html(&html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(&html, "guide **today**");
    }
    let (_, sent) = s.composer.take_outgoing(crate::state::Emoticons::AsEmoji);
    let html = match sent.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    assert!(!html.contains("old.org"), "{html}");
    assert!(html.contains("<strong>today</strong>"), "{html}");
}

#[test]
fn markdown_pasted_over_a_link_should_not_take_on_its_address() {
    let (mut s, _) = state();
    s.composer.edit.insert("see guide");
    s.composer.edit.set_selection(4, 9);
    s.composer.edit.set_link(Some("https://old.org"));
    s.composer.edit.set_selection(4, 9);
    let content = rune::clipboard::ClipboardContent::new("**today**");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    let (_, sent) = s.composer.take_outgoing(crate::state::Emoticons::AsEmoji);
    let html = match sent.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    assert_eq!(html, "<p>see <strong>today</strong></p>");
}

#[test]
fn markdown_pasted_into_toolbar_code_should_stay_code() {
    let (mut s, _) = state();
    s.composer.edit.insert("foo()");
    s.composer.edit.set_selection(0, 5);
    s.composer.format(crate::state::Format::Code);
    s.composer.edit.set_selection(3, 3);
    let content = rune::clipboard::ClipboardContent::new("__init__");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    let (_, sent) = s.composer.take_outgoing(crate::state::Emoticons::AsEmoji);
    let html = match sent.as_slice() {
        [Outgoing::Text { html, .. }] => html.clone().unwrap_or_default(),
        _ => String::new(),
    };
    assert_eq!(html, "<p><code>foo__init__()</code></p>");
}

/// A field holding a spoiler, then words, with the caret at its start.
fn spoiler_line(s: &mut State) {
    s.composer.edit.insert_pill("spoiler", "the butler did it");
    s.composer.edit.insert(" in the end");
    s.composer.edit.set_selection(0, 0);
}

#[test]
fn a_copied_code_line_pasted_before_a_spoiler_should_keep_it_hidden() {
    let mut copied = Composer::default();
    copied.edit.insert("setup:\nself.__init__()");
    copied.edit.set_blocks(vec![rune::Block::Paragraph, rune::Block::Code]);
    let end = copied.edit.text.len();
    copied.edit.set_selection(6, end);
    let (text, html) = (copied.edit.text[6..].to_owned(), copied.edit.selected_html());
    let (mut s, _) = state();
    spoiler_line(&mut s);
    let content = rune::clipboard::ClipboardContent::new(text).with_html(&html);
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.pills().count(), 1);
    assert!(s.notice.is_some());
}

#[test]
fn a_code_block_pasted_before_a_spoiler_should_keep_it_hidden() {
    let (mut s, _) = state();
    spoiler_line(&mut s);
    let content = rune::clipboard::ClipboardContent::new("print(1)\nprint(2)")
        .with_html("<pre><code>print(1)\nprint(2)</code></pre>");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert_eq!(s.composer.edit.pills().count(), 1);
    assert!(s.notice.is_some());
}

#[test]
fn a_code_block_then_words_pasted_before_a_spoiler_should_paste() {
    let (mut s, _) = state();
    spoiler_line(&mut s);
    let html = "<pre><code>setup</code></pre><p>result</p>";
    let content = rune::clipboard::ClipboardContent::new("setup\nresult").with_html(html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(html, "setup\nresult");
    }
    assert!(s.notice.is_none());
    assert!(s.composer.edit.text.starts_with("setup\nresult"), "{:?}", s.composer.edit.text);
    assert_eq!(s.composer.edit.pills().count(), 1);
}

#[test]
fn a_code_block_held_only_as_html_pasted_before_a_spoiler_should_keep_it_hidden() {
    let (mut s, _) = state();
    spoiler_line(&mut s);
    let html = "<pre><code>git status\ngit diff</code></pre>";
    let content = rune::clipboard::ClipboardContent::new("").with_html(html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(html, "");
    }
    assert_eq!(s.composer.edit.pills().count(), 1);
}

#[test]
fn a_code_block_copied_with_a_last_line_break_pasted_before_a_spoiler_should_keep_it_hidden() {
    for (text, html) in [
        ("git status\ngit diff\n", "<pre><code>git status\ngit diff</code></pre>"),
        ("git status\ngit diff\n", "<pre><code>git status\ngit diff\n</code></pre>"),
        ("a\r\nb\r\n", "<pre><code>a\nb\n</code></pre>"),
        ("a\nb\n", "<pre>a\nb\n</pre>"),
        ("Run:\n\nnpm i\nnpm t\n", "<p>Run:</p><pre><code>npm i\nnpm t\n</code></pre>"),
        ("x\ny\n", "<b>x</b><pre><code>y\n</code></pre>"),
    ] {
        let (mut s, _) = state();
        spoiler_line(&mut s);
        let content = rune::clipboard::ClipboardContent::new(text).with_html(html);
        assert!(s.paste_into_composer(ComposerTarget::Room, &content), "{html}");
        assert_eq!(s.composer.edit.pills().count(), 1, "{html}");
        assert!(s.notice.is_some(), "{html}");
    }
}

#[test]
fn markdown_pasted_as_written_before_a_spoiler_should_paste() {
    let (mut s, _) = state();
    spoiler_line(&mut s);
    let content = rune::clipboard::ClipboardContent::new("# T\ncode").with_html("<h1>T</h1><pre>code</pre>");
    assert!(s.paste_into_composer(ComposerTarget::Room, &content));
    assert!(s.notice.is_none());
    assert!(s.composer.edit.text.starts_with("# T\ncode"), "{:?}", s.composer.edit.text);
    assert_eq!(s.composer.edit.pills().count(), 1);
}

#[test]
fn a_copied_draft_with_code_pasted_up_to_a_spoiler_should_keep_it_hidden() {
    let mut copied = Composer::default();
    copied.edit.insert("Commands:\ncargo build\ncargo test\nafter");
    copied.edit.set_blocks(vec![rune::Block::Paragraph, rune::Block::Code, rune::Block::Code, rune::Block::Paragraph]);
    // Up to the line after the code block: its line break comes along, its words don't.
    let end = copied.edit.text.len() - "after".len();
    copied.edit.set_selection(0, end);
    let (text, html) = (copied.edit.text[..end].to_owned(), copied.edit.selected_html());
    let (mut s, _) = state();
    s.composer.edit.insert("intro\nfinal answer\n");
    s.composer.edit.set_blocks(vec![rune::Block::Paragraph, rune::Block::Code, rune::Block::Paragraph]);
    let pill = s.composer.edit.text.len();
    s.composer.edit.set_selection(pill, pill);
    s.composer.edit.insert_pill("spoiler", "final answer");
    s.composer.edit.insert(" end");
    s.composer.keep_pills();
    s.composer.edit.set_selection(0, pill);
    let content = rune::clipboard::ClipboardContent::new(text.clone()).with_html(&html);
    if !s.paste_into_composer(ComposerTarget::Room, &content) {
        s.composer.edit.paste_html(&html, &text);
    }
    assert_eq!(s.composer.edit.pills().count(), 1);
    assert!(s.notice.is_some());
}

// ----- themes ----------------------------------------------------------------------------------

#[test]
fn each_mode_should_paint_with_the_theme_chosen_for_it() {
    let (mut s, _) = state();
    s.set_theme(false, ThemeId::Preset(Preset::Vercel));
    assert_eq!(s.mode_colors(false, &SystemLook::default()), Preset::Vercel.colors(false));
    assert_eq!(s.mode_colors(true, &SystemLook::default()), default_colors(true));
}

#[test]
fn the_colour_mode_should_pick_which_theme_paints() {
    let (mut s, _) = state();
    s.set_theme(true, ThemeId::Preset(Preset::Claude));
    s.set_appearance(Appearance::Dark);
    assert_eq!(s.theme_colors(false, &SystemLook::default()), Preset::Claude.colors(true));
}

#[test]
fn the_default_theme_should_take_the_systems_accent() {
    let (s, _) = state();
    let accent = rune::oklch(0.65, 0.2, 145.0);
    let look = SystemLook { accent: Some(accent), ..SystemLook::default() };
    assert_eq!(s.mode_colors(false, &look)[Role::Accent], accent);
}

#[test]
fn a_preset_should_keep_its_own_accent_beside_the_systems() {
    let (mut s, _) = state();
    s.set_theme(false, ThemeId::Preset(Preset::Vercel));
    let look = SystemLook { accent: Some(rune::oklch(0.65, 0.2, 145.0)), ..SystemLook::default() };
    assert_eq!(s.mode_colors(false, &look), Preset::Vercel.colors(false));
}

#[test]
fn keeping_the_themes_own_accent_should_leave_the_default_theme_as_it_is() {
    let (mut s, _) = state();
    s.set_system_accent(false);
    let look = SystemLook { accent: Some(rune::oklch(0.65, 0.2, 145.0)), ..SystemLook::default() };
    assert_eq!(s.mode_colors(false, &look), default_colors(false));
}

#[test]
fn a_system_asking_for_more_contrast_should_strengthen_every_theme() {
    let (mut s, _) = state();
    s.set_theme(true, ThemeId::Preset(Preset::Claude));
    let look = SystemLook { more_contrast: true, ..SystemLook::default() };
    assert_eq!(s.mode_colors(true, &look), Preset::Claude.colors(true).with_more_contrast());
}

#[test]
fn the_omarchy_theme_should_be_offered_only_on_omarchy() {
    let (mut s, _) = state();
    assert!(!s.themes().contains(&ThemeId::Omarchy));
    s.omarchy = Some(default_colors(true));
    assert!(s.themes().contains(&ThemeId::Omarchy));
}

#[test]
fn a_failed_omarchy_read_should_keep_the_colours_last_read() {
    let (mut s, _) = state();
    s.omarchy_theme_read(Some(default_colors(true)));
    s.omarchy_theme_read(None);
    assert_eq!(s.omarchy, Some(default_colors(true)));
}

#[test]
fn a_new_theme_should_be_chosen_for_both_modes() {
    let (mut s, _) = state();
    s.create_theme();
    s.save_theme();
    let id = s.settings.themes.first().map(|theme| ThemeId::Custom(theme.id));
    assert_eq!((Some(s.settings.light_theme), Some(s.settings.dark_theme)), (id, id));
}

#[test]
fn saving_a_theme_should_go_back_to_appearance() {
    let (mut s, _) = state();
    s.create_theme();
    s.save_theme();
    assert_eq!(s.modal, Some(Modal::Settings(SettingsSection::Appearance)));
}

#[test]
fn closing_the_theme_editor_should_go_back_to_appearance_without_saving() {
    let (mut s, _) = state();
    s.create_theme();
    s.close_modal();
    assert!(s.settings.themes.is_empty() && s.modal == Some(Modal::Settings(SettingsSection::Appearance)));
}

#[test]
fn a_duplicate_should_start_from_its_themes_colours() {
    let (mut s, _) = state();
    s.duplicate_theme(ThemeId::Preset(Preset::T3Chat));
    s.save_theme();
    let theme = s.settings.themes.first().cloned();
    assert!(theme.is_some_and(|theme| theme.name == "T3 Chat copy"
        && theme.light[Role::Accent].hex() == Preset::T3Chat.colors(false)[Role::Accent].hex()));
}

#[test]
fn editing_a_theme_should_change_it_in_place() {
    let (mut s, _) = state();
    s.create_theme();
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.edit_theme(id);
    *s.theme_field(ThemeField::Name) = TextEdit::new("Renamed");
    s.save_theme();
    assert_eq!(s.settings.themes.iter().map(|theme| theme.name.as_str()).collect::<Vec<_>>(), ["Renamed"]);
}

#[test]
fn choosing_a_base_should_fill_the_editor_with_its_colours() {
    let (mut s, _) = state();
    s.create_theme();
    s.choose_theme_base(ThemeId::Preset(Preset::Vercel));
    let accent = s.theme_editor().and_then(|editor| editor.color(EditMode::Dark, Role::Accent));
    assert!(accent.is_some_and(|c| c.hex() == Preset::Vercel.colors(true)[Role::Accent].hex()));
}

#[test]
fn deleting_a_theme_in_use_should_put_its_modes_back_on_the_default_theme() {
    let (mut s, _) = state();
    s.create_theme();
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.delete_theme(id);
    assert!(s.settings.themes.is_empty());
    assert_eq!((s.settings.light_theme, s.settings.dark_theme), (ThemeId::default(), ThemeId::default()));
}

#[test]
fn deleting_a_theme_should_ask_first() {
    let (mut s, _) = state();
    s.create_theme();
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.edit_theme(id);
    s.ask_delete_theme();
    assert!(matches!(s.modal, Some(Modal::Confirm(Confirm::DeleteTheme { .. }))) && s.settings.themes.len() == 1);
    s.confirm();
    assert!(s.settings.themes.is_empty());
}

#[test]
fn not_deleting_a_theme_should_go_back_to_its_editor_as_left() {
    let (mut s, _) = state();
    s.create_theme();
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.edit_theme(id);
    *s.theme_field(ThemeField::Name) = TextEdit::new("Half renamed");
    s.ask_delete_theme();
    s.close_modal();
    assert!(s.theme_editor().is_some_and(|editor| editor.name.text == "Half renamed"));
    assert_eq!(s.settings.themes.len(), 1);
}

#[test]
fn reopening_a_theme_should_keep_the_colours_set_by_hand_when_a_main_one_changes() {
    let (mut s, _) = state();
    s.create_theme();
    *s.theme_field(ThemeField::Color(Role::OwnBubble)) = TextEdit::new("#ff00ff");
    s.theme_color_typed(Role::OwnBubble);
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.edit_theme(id);
    *s.theme_field(ThemeField::Color(Role::Accent)) = TextEdit::new("#00aa00");
    s.theme_color_typed(Role::Accent);
    let bubble = s
        .theme_editor()
        .and_then(|editor| editor.field(EditMode::Light, Role::OwnBubble))
        .map(|field| field.text.clone());
    assert_eq!(bubble.as_deref(), Some("#ff00ff"));
}

#[test]
fn reopening_a_theme_saved_as_its_base_made_it_should_still_follow_its_main_colours() {
    let (mut s, _) = state();
    s.duplicate_theme(ThemeId::Preset(Preset::Claude));
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.edit_theme(id);
    let surface = |s: &State| {
        s.theme_editor().and_then(|editor| editor.field(EditMode::Light, Role::Surface)).map(|field| field.text.clone())
    };
    let before = surface(&s);
    *s.theme_field(ThemeField::Color(Role::Background)) = TextEdit::new("#101010");
    s.theme_color_typed(Role::Background);
    assert_ne!(surface(&s), before);
}

#[test]
fn a_copy_of_a_users_theme_should_keep_its_colours_set_by_hand() {
    let (mut s, _) = state();
    s.create_theme();
    *s.theme_field(ThemeField::Color(Role::OwnBubble)) = TextEdit::new("#ff00ff");
    s.theme_color_typed(Role::OwnBubble);
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.duplicate_theme(ThemeId::Custom(id));
    *s.theme_field(ThemeField::Color(Role::Accent)) = TextEdit::new("#00aa00");
    s.theme_color_typed(Role::Accent);
    let bubble = s
        .theme_editor()
        .and_then(|editor| editor.field(EditMode::Light, Role::OwnBubble))
        .map(|field| field.text.clone());
    assert_eq!(bubble.as_deref(), Some("#ff00ff"));
}

#[test]
fn deleting_a_theme_should_name_it_as_saved_not_as_half_renamed() {
    let (mut s, _) = state();
    s.create_theme();
    *s.theme_field(ThemeField::Name) = TextEdit::new("Ember");
    s.save_theme();
    let id = s.settings.themes.first().map_or(0, |theme| theme.id);
    s.edit_theme(id);
    *s.theme_field(ThemeField::Name) = TextEdit::new("Vercel");
    s.ask_delete_theme();
    assert!(matches!(&s.modal, Some(Modal::Confirm(Confirm::DeleteTheme { name, .. })) if name == "Ember"));
}

#[test]
fn a_theme_with_a_field_holding_no_colour_should_not_save() {
    let (mut s, _) = state();
    s.create_theme();
    *s.theme_field(ThemeField::Color(Role::Accent)) = TextEdit::new("nope");
    s.save_theme();
    assert!(s.settings.themes.is_empty() && matches!(s.modal, Some(Modal::Theme(_))));
}

/// The demo's account, with Rust Meetup's room added to Home, and the commands it sent since.
fn added_to_home() -> (State, DetachedCommands) {
    let (mut s, mut commands) = state();
    crate::demo::added_to_home(&mut s);
    drain(&mut commands);
    (s, commands)
}

fn listed_in(s: &State, scope: &Scope) -> Vec<String> {
    let Some(account) = s.active_account() else { return Vec::new() };
    account.rooms_in(scope, RoomKind::Group).map(|room| room.room_id.clone()).collect()
}

#[test]
fn a_room_added_to_home_should_be_listed_on_home() {
    let (s, _) = added_to_home();
    assert!(listed_in(&s, &Scope::Home).contains(&"!meetup:example.org".to_owned()));
}

#[test]
fn a_room_added_to_home_should_stay_in_its_space() {
    let (s, _) = added_to_home();
    assert!(listed_in(&s, &Scope::Space("!rust:example.org".into())).contains(&"!meetup:example.org".to_owned()));
}

#[test]
fn a_room_added_to_home_should_name_its_space() {
    let (s, _) = added_to_home();
    let space = s.active_account().and_then(|account| account.home_space("!meetup:example.org"));
    assert_eq!(space.map(|space| space.name.as_str()), Some("Rust Meetup"));
}

#[test]
fn a_room_in_no_space_should_have_no_space_to_name() {
    let (s, _) = added_to_home();
    assert!(s.active_account().is_some_and(|account| account.home_space("!lab:example.org").is_none()));
}

#[test]
fn a_room_listed_twice_in_the_layout_should_be_listed_on_home_once() {
    let (mut s, _) = added_to_home();
    let layout = matrix_core::SidebarLayout {
        home: vec!["!meetup:example.org".into(), "!meetup:example.org".into(), "!lab:example.org".into()],
        ..Default::default()
    };
    apply(&mut s, Event::SidebarLayout { account: AccountId::new(crate::demo::ADA), layout });
    let home = listed_in(&s, &Scope::Home);
    assert_eq!(home.iter().filter(|id| *id == "!meetup:example.org").count(), 1);
    assert_eq!(home.iter().filter(|id| *id == "!lab:example.org").count(), 1);
}

#[test]
fn adding_a_room_to_home_should_save_it_in_the_layout() {
    let (mut s, mut commands) = state();
    crate::demo::seed(&mut s);
    apply(
        &mut s,
        Event::SidebarLayout {
            account: AccountId::new(crate::demo::ADA),
            layout: matrix_core::SidebarLayout::default(),
        },
    );
    drain(&mut commands);
    s.set_added_to_home("!meetup:example.org", true);
    let Some(Command::SetSidebarLayout { layout, .. }) =
        all_commands(&mut commands).into_iter().find(|c| matches!(c, Command::SetSidebarLayout { .. }))
    else {
        panic!("the layout should be saved");
    };
    assert_eq!(layout.home, vec!["!meetup:example.org".to_owned()]);
    assert_eq!(s.notice.as_deref(), Some(t!("room_menu.added_home")));
}

#[test]
fn removing_a_room_from_home_should_list_it_in_its_space_alone() {
    let (mut s, _) = added_to_home();
    s.set_added_to_home("!meetup:example.org", false);
    assert!(!listed_in(&s, &Scope::Home).contains(&"!meetup:example.org".to_owned()));
    assert_eq!(s.notice.as_deref(), Some(t!("room_menu.removed_home")));
}

#[test]
fn a_hashtag_pressed_should_search_this_devices_messages_alone() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    drain(&mut commands);
    s.search_hashtag("release");
    rest_search(&mut s);
    let sent = all_commands(&mut commands);
    assert!(sent.iter().any(|c| matches!(c, Command::SearchMessages { term, .. } if term == "#release")));
    assert!(
        !sent.iter().any(|c| matches!(c, Command::SearchPeople { .. } | Command::SearchDirectory { .. })),
        "the server hears nothing of it: {sent:?}"
    );
}

#[test]
fn searching_a_hashtag_in_the_open_chat_should_keep_the_hashtag() {
    let (mut s, mut commands) = state();
    with_rooms(&mut s, &AccountId::new("@a:example.org"), &["!one:x"], Vec::new());
    s.select_room("!one:x");
    s.search_hashtag("release");
    s.search_in_chat();
    drain(&mut commands);
    rest_search(&mut s);
    let sent = all_commands(&mut commands);
    assert!(sent.iter().any(|c| matches!(
        c,
        Command::SearchMessages { term, scope, .. } if term == "#release" && scope.rooms == ["!one:x"]
    )));
}

/// An account writing a status message, with its menu open.
fn writing_status(s: &mut State) -> AccountId {
    let id = AccountId::new("@a:example.org");
    apply(s, Event::AccountAdded(account(id.as_str())));
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    id
}

#[test]
fn a_status_message_should_be_remembered_once_the_server_takes_it() {
    let (mut s, mut commands) = state();
    let id = writing_status(&mut s);
    s.status_edit = rune::TextEdit::new("Lunch");
    s.save_status_message();
    assert_eq!(s.recent_status_messages.of(&id).count(), 0, "not before it is saved");
    let [(request, _)] = drain(&mut commands)[..] else { panic!("one command") };
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    assert_eq!(s.recent_status_messages.of(&id).next().map(|recent| recent.message.as_str()), Some("Lunch"));
}

#[test]
fn a_status_message_the_server_refused_should_not_be_remembered() {
    let (mut s, mut commands) = state();
    let id = writing_status(&mut s);
    s.status_edit = rune::TextEdit::new("Lunch");
    s.save_status_message();
    let [(request, _)] = drain(&mut commands)[..] else { panic!("one command") };
    apply(&mut s, Event::Finished { request, result: Err("offline".into()) });
    assert_eq!(s.recent_status_messages.of(&id).count(), 0);
}

#[test]
fn an_emoji_pasted_into_the_status_message_should_go_on_its_button() {
    let (mut s, _) = state();
    writing_status(&mut s);
    s.status_edit.insert("🌴 On vacation");
    s.poll(&mut Tx::default());
    assert_eq!((s.status_emoji.as_deref(), s.status_edit.text.as_str()), (Some("🌴"), "On vacation"));
    assert_eq!(s.status_edit.focus, "On vacation".len(), "the caret stays after the words");
}

#[test]
fn backspace_before_the_words_should_take_the_emoji_off() {
    let (mut s, _) = state();
    writing_status(&mut s);
    s.choose_status_suggestion("🌴 On vacation");
    s.status_edit.set_selection(0, 0);
    let backspace = rune::KeyEvent { key: rune::Key::Backspace, mods: rune::Mods::default() };
    assert!(s.status_message_key(&backspace, &mut Tx::default()));
    assert_eq!(s.status_draft_message(), "On vacation");
}

#[test]
fn a_status_message_a_later_one_overtook_should_not_be_remembered() {
    let (mut s, mut commands) = state();
    let id = writing_status(&mut s);
    s.status_edit = rune::TextEdit::new("Lunch");
    s.save_status_message();
    s.toggle_popover(Popover::AccountSwitcher);
    s.edit_status_message();
    s.status_edit = rune::TextEdit::new("Meeting");
    s.save_status_message();
    let [(lunch, _), (meeting, _)] = drain(&mut commands)[..] else { panic!("two commands") };
    apply(&mut s, Event::Finished { request: meeting, result: Ok(()) });
    apply(&mut s, Event::Finished { request: lunch, result: Ok(()) });
    let recent: Vec<&str> = s.recent_status_messages.of(&id).map(|recent| recent.message.as_str()).collect();
    assert_eq!(recent, ["Meeting"]);
}

#[test]
fn a_custom_deadline_should_not_bring_back_how_long_the_message_lasted_before() {
    let (mut s, mut commands) = state();
    let id = writing_status(&mut s);
    s.recent_status_messages.used(&id, "Lunch", StatusExpiry::Hour);
    s.status_edit = rune::TextEdit::new("Lunch");
    s.choose_status_expiry(StatusExpiry::Custom);
    s.status_expiry.time = rune::TextEdit::new("12:00");
    s.close_status_expiry();
    s.save_status_message();
    let [(request, _)] = drain(&mut commands)[..] else { panic!("one command") };
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    let lunch = s.recent_status_messages.of(&id).next().map(|recent| recent.expiry());
    assert_eq!(lunch, Some(StatusExpiry::Never));
}

#[test]
fn a_second_emoji_should_stay_in_the_words() {
    let (mut s, _) = state();
    writing_status(&mut s);
    s.choose_status_suggestion("🌴 🏖️ Vacation");
    s.poll(&mut Tx::default());
    assert_eq!(s.status_draft_message(), "🌴 🏖️ Vacation");
}

#[test]
fn backspace_in_the_deadline_should_keep_the_emoji() {
    let (mut s, _) = state();
    writing_status(&mut s);
    s.choose_status_suggestion("🌴");
    let backspace = rune::KeyEvent { key: rune::Key::Backspace, mods: rune::Mods::default() };
    assert!(!s.status_expiry_key(&backspace, &mut Tx::default()));
    assert_eq!(s.status_emoji.as_deref(), Some("🌴"));
}

#[test]
fn a_recent_status_message_chosen_after_a_custom_deadline_should_keep_how_long_it_lasts() {
    let (mut s, mut commands) = state();
    let id = writing_status(&mut s);
    s.recent_status_messages.used(&id, "Lunch", StatusExpiry::Hour);
    s.choose_status_expiry(StatusExpiry::Custom);
    s.status_expiry.time = rune::TextEdit::new("12:00");
    s.close_status_expiry();
    let lunch = s.recent_status_messages.of(&id).next().cloned().unwrap();
    s.choose_recent_status_message(&lunch);
    s.save_status_message();
    let [(request, _)] = drain(&mut commands)[..] else { panic!("one command") };
    apply(&mut s, Event::Finished { request, result: Ok(()) });
    let kept = s.recent_status_messages.of(&id).next().map(|recent| recent.expiry());
    assert_eq!(kept, Some(StatusExpiry::Hour));
}
