//! Room windows (ADR 0005): a room in a window of its own beside the main window, over the same
//! [`State`]. Rune opens it as a shared window; what belongs to one window (where it is, its
//! composers, its popover, its scroll flags, its focus) is that window's [`WindowState`]. Rune's
//! turn scope moves a room window's own state into `State` before each of its turns and the main
//! window's back after, so every view and action runs there unchanged. The dialog and the
//! full-size preview stay shared, as answers for them arrive in the main window's turns: each
//! shows in the window whose turn opened it.
//!
//! A room shows in one window at a time: opening it elsewhere brings its window forward. A room
//! window whose room is gone (left, its account signed out) closes, and closing one keeps its
//! draft for the room's next visit.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use matrix_core::{AccountId, RequestId, TimelineKey};
use rune::{TextEdit, Tx};

use super::{Composer, Nav, NewestJump, Popover, Screen, SidePanel, State, jump, search, typing};

/// The main window's key: Rune's for the primary window.
const MAIN_WINDOW: &str = "main";
/// Room windows' keys: this, then a number.
const ROOM_WINDOW: &str = "room-window-";

/// Whether `key` names a room window.
fn is_room_window(key: &str) -> bool {
    key.starts_with(ROOM_WINDOW)
}

/// What a window keeps of its own while another window's turn runs: the fields of [`State`] of
/// the same names, swapped in for its turns.
#[derive(Debug, Default)]
pub struct WindowState {
    nav: Nav,
    composer: Composer,
    thread_composer: Composer,
    popover: Option<Popover>,
    side: Option<SidePanel>,
    side_loaded: Option<(AccountId, String, SidePanel)>,
    member_search: TextEdit,
    emoji_search: TextEdit,
    near_top: Arc<AtomicBool>,
    at_bottom: Arc<AtomicBool>,
    thread_near_top: Arc<AtomicBool>,
    newest_jump: NewestJump,
    flash: Option<jump::Flash>,
    message_jump: Option<search::MessageJump>,
    locating: Option<(RequestId, AccountId, String)>,
    drop_hover: bool,
    window_focused: bool,
    window_visible: bool,
    typing: typing::Typing,
    log_shown: Range<usize>,
    clock_shown: Option<(Option<u64>, Option<u64>, Option<u64>)>,
}

impl WindowState {
    /// A new window showing `room_id` of `account`, in front.
    fn showing(account: AccountId, room_id: &str) -> Self {
        let mut nav = Nav { account: Some(account.clone()), ..Nav::default() };
        nav.rooms.insert(account, room_id.to_owned());
        Self { nav, window_focused: true, window_visible: true, ..Self::default() }
    }

    /// Trades this window's state with what `s` holds now.
    fn swap(&mut self, s: &mut State) {
        use std::mem::swap;
        swap(&mut self.nav, &mut s.nav);
        swap(&mut self.composer, &mut s.composer);
        swap(&mut self.thread_composer, &mut s.thread_composer);
        swap(&mut self.popover, &mut s.popover);
        swap(&mut self.side, &mut s.side);
        swap(&mut self.side_loaded, &mut s.side_loaded);
        swap(&mut self.member_search, &mut s.member_search);
        swap(&mut self.emoji_search, &mut s.emoji_search);
        swap(&mut self.near_top, &mut s.near_top);
        swap(&mut self.at_bottom, &mut s.at_bottom);
        swap(&mut self.thread_near_top, &mut s.thread_near_top);
        swap(&mut self.newest_jump, &mut s.newest_jump);
        swap(&mut self.flash, &mut s.flash);
        swap(&mut self.message_jump, &mut s.message_jump);
        swap(&mut self.locating, &mut s.locating);
        swap(&mut self.drop_hover, &mut s.drop_hover);
        swap(&mut self.window_focused, &mut s.window_focused);
        swap(&mut self.window_visible, &mut s.window_visible);
        swap(&mut self.typing, &mut s.typing);
        swap(&mut self.log_shown, &mut s.log_shown);
        swap(&mut self.clock_shown, &mut s.clock_shown);
    }

    /// The room this window shows, and its account.
    fn room(&self) -> Option<(&AccountId, &str)> {
        let account = self.nav.account.as_ref()?;
        Some((account, self.nav.rooms.get(account)?.as_str()))
    }

    /// The timelines this window shows (the room's first, then its open thread's), as
    /// [`State::shown_here`] works them out for the window whose turn it is.
    fn shown(&self, s: &State) -> Vec<(AccountId, TimelineKey)> {
        let Some((account, room_id)) = self.room() else { return Vec::new() };
        if s.accounts.get(account).is_none() {
            return Vec::new();
        }
        let mut shown = vec![(account.clone(), TimelineKey::room(room_id))];
        if let Some(root) = self.nav.threads.get(account) {
            shown.push((account.clone(), TimelineKey::thread(room_id, root)));
        }
        shown
    }

    fn shows(&self, account: &AccountId, room_id: &str) -> bool {
        self.room() == Some((account, room_id))
    }
}

/// An open room window, as the app knows it whatever turn runs.
#[derive(Debug)]
struct RoomWindow {
    key: String,
    /// The title it shows, as last set.
    title: String,
}

/// What a window's poll asks of Rune for the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRequest {
    /// Open a room window with this key and title; its state is waiting.
    Open { key: String, title: String },
}

/// The app's windows beside the main one.
#[derive(Debug, Default)]
pub struct Windows {
    /// The room window whose turn it is; `None` in the main window's (or outside any).
    current: Option<String>,
    /// The main window's own state while a room window's turn runs.
    main: Option<Box<WindowState>>,
    /// Each open room window's own state while it isn't its turn.
    stashed: HashMap<String, WindowState>,
    /// The open room windows, oldest first.
    open: Vec<RoomWindow>,
    /// The number the next room window's key takes.
    next: u64,
    /// Windows to open, for the app's poll to hand to Rune.
    requests: Vec<WindowRequest>,
    /// A window to bring forward, by key.
    focus: Option<String>,
    /// Room windows whose first turn hasn't run: it follows their timelines.
    fresh: HashSet<String>,
    /// The room window each request still waiting was sent from: its answer applies there.
    asked: HashMap<RequestId, String>,
    /// The dialog as the turn running found it, engine events' changes included, while room
    /// windows are open: one that differs when the turn ends was opened or changed in that turn,
    /// so it shows in that turn's window.
    modal_seen: Option<Option<super::Modal>>,
    /// The windows the dialog and the preview show in: the one whose turn opened them.
    /// `None` until that turn ends, which counts as the window whose turn it is.
    modal_window: Option<Option<String>>,
    preview_window: Option<Option<String>>,
}

impl Windows {
    /// Whether a room window's turn is running.
    pub fn in_room_window(&self) -> bool {
        self.current.is_some()
    }

    /// Whether an overlay opened in `owner`'s turn shows in the window whose turn it is.
    fn here(&self, owner: Option<&Option<String>>) -> bool {
        owner.is_none_or(|owner| *owner == self.current)
    }

    /// The other windows' own states, whatever window's turn it is.
    fn others(&self) -> impl Iterator<Item = &WindowState> {
        self.main.as_deref().into_iter().chain(self.stashed.values())
    }
}

impl State {
    /// Whether the window whose turn it is is a room window.
    pub fn in_room_window(&self) -> bool {
        self.windows.in_room_window()
    }

    /// Takes the dialog as it is now as seen: a turn ending with it unchanged leaves it where it
    /// shows. Watched only while a room window is open.
    pub(super) fn modal_seen(&mut self) {
        self.windows.modal_seen = (!self.windows.open.is_empty()).then(|| self.modal.clone());
    }

    /// The dialog just opened shows in the window whose turn it is, even when it equals the one
    /// shown before: a form whose fields live beside it (a poll, Settings) replaced.
    pub(super) fn dialog_here(&mut self) {
        self.windows.modal_window = None;
        self.windows.modal_seen = None;
    }

    /// The dialog just opened answers `request`: it shows in the room window that sent it (the
    /// main window when that did, or once the room window closed), whichever turn opened it.
    pub(super) fn dialog_for(&mut self, request: RequestId) {
        let open = |key: &&String| self.windows.open.iter().any(|window| window.key == **key);
        let owner = self.windows.asked.get(&request).filter(open).cloned();
        self.windows.modal_window = Some(owner);
        self.modal_seen();
    }

    /// Runs `run` in the window the dialog shows in (here while it shows here or nowhere yet).
    pub(super) fn in_dialogs_window(&mut self, run: impl FnOnce(&mut State)) {
        match self.windows.modal_window.clone() {
            Some(window) => self.within(window.as_deref(), run),
            None => run(self),
        }
    }

    /// The other window whose message lookup `request` is, if any: `Some(None)` for the main
    /// window.
    pub(super) fn window_locating(&self, request: RequestId) -> Option<Option<String>> {
        let asked = |own: &WindowState| own.locating.as_ref().is_some_and(|(asked, _, _)| *asked == request);
        if self.windows.main.as_deref().is_some_and(asked) {
            return Some(None);
        }
        self.windows.stashed.iter().find(|(_, own)| asked(own)).map(|(key, _)| Some(key.clone()))
    }

    /// Notes that `request` was sent from the room window whose turn it is, if one is.
    pub(super) fn asked_here(&mut self, request: RequestId) {
        if let Some(key) = &self.windows.current {
            self.windows.asked.insert(request, key.clone());
        }
    }

    /// The open room window, other than this one, that sent `request`.
    pub(super) fn window_asked(&self, request: RequestId) -> Option<String> {
        let key = self.windows.asked.get(&request)?;
        let open = self.windows.open.iter().any(|window| window.key == *key);
        (open && self.windows.current.as_ref() != Some(key)).then(|| key.clone())
    }

    /// `request` is answered for good: where it was sent from is forgotten.
    pub(super) fn answered(&mut self, request: RequestId) {
        self.windows.asked.remove(&request);
    }

    /// Brings the main window forward.
    pub(super) fn focus_main_window(&mut self) {
        self.windows.focus = Some(MAIN_WINDOW.to_owned());
    }

    /// The preview just opened shows in the window whose turn it is.
    pub(super) fn preview_shown_here(&mut self) {
        self.windows.preview_window = None;
    }

    /// The room window whose turn it is; `None` for the main window.
    pub(super) fn window_key(&self) -> Option<String> {
        self.windows.current.clone()
    }

    /// Whether what `window`'s turn asked for (`None`: the main window's) shows in the window
    /// whose turn it is: there, or in the main window once that window closed.
    pub(super) fn shows_for(&self, window: Option<&str>) -> bool {
        let current = self.windows.current.as_deref();
        current == window
            || current.is_none() && window.is_some_and(|key| !self.windows.open.iter().any(|open| open.key == key))
    }

    /// Whether `popover` shows in any window.
    pub(super) fn popover_anywhere(&self, popover: impl Fn(&super::Popover) -> bool) -> bool {
        self.popover.as_ref().is_some_and(&popover)
            || self.windows.others().any(|own| own.popover.as_ref().is_some_and(&popover))
    }

    /// The dialog, when it shows in the window whose turn it is.
    pub fn modal_here(&self) -> Option<&super::Modal> {
        self.modal.as_ref().filter(|_| self.windows.here(self.windows.modal_window.as_ref()))
    }

    /// The full-size preview, when it shows in the window whose turn it is.
    pub fn preview_here(&self) -> Option<&super::Preview> {
        self.preview.as_ref().filter(|_| self.windows.here(self.windows.preview_window.as_ref()))
    }

    /// Whether the notice shows in the window whose turn it is: the one in front, or the main
    /// window while none is.
    pub fn notice_here(&self) -> bool {
        self.window_focused || !self.in_room_window() && !self.any_window_focused()
    }

    /// Rune's turn scope, on entering a window's turn: a room window's own state moves in. On
    /// its first turn its timelines are followed and its drafts come back; once its room is gone
    /// (left, its account signed out) it shows none, and its poll closes it.
    pub fn enter_window(&mut self, key: Option<&str>) {
        self.modal_seen();
        let Some(key) = key.filter(|key| is_room_window(key)) else { return };
        if self.windows.current.is_some() {
            self.swap_out();
        }
        self.swap_in(key);
        if self.windows.fresh.remove(key) {
            self.sync_timeline();
            self.request_timeline_media();
        }
        let gone = match (&self.nav.account, self.active_room_id()) {
            (Some(account), Some(room_id)) => self.accounts.get(account).and_then(|data| data.room(room_id)).is_none(),
            _ => false,
        };
        if gone {
            self.nav = Nav::default();
            self.sync_timeline();
        }
    }

    /// Rune's turn scope, on leaving a window's turn: the dialog and preview opened in it are
    /// its, and a room window's own state moves out again for the main window's.
    pub fn leave_window(&mut self, key: Option<&str>) {
        // A dialog opened or changed here shows here, even in place of another window's.
        if self.windows.modal_seen.as_ref().is_none_or(|seen| *seen != self.modal) {
            self.windows.modal_window = None;
        }
        let current = self.windows.current.clone();
        let tag = |shown: bool, owner: &mut Option<Option<String>>| {
            if !shown {
                *owner = None;
            } else if owner.is_none() {
                *owner = Some(current.clone());
            }
        };
        tag(self.modal.is_some(), &mut self.windows.modal_window);
        tag(self.preview.is_some(), &mut self.windows.preview_window);
        if key.is_some_and(is_room_window) && self.windows.current.is_some() {
            self.swap_out();
        }
    }

    /// Moves room window `key`'s own state in, the main window's aside; the main window's must
    /// be in.
    fn swap_in(&mut self, key: &str) {
        // A window gone (its last turns, as it closes) shows nothing.
        let mut own = self.windows.stashed.remove(key).unwrap_or_default();
        own.swap(self);
        self.windows.main = Some(Box::new(own));
        self.windows.current = Some(key.to_owned());
    }

    /// Moves the room window's own state out and the main window's back in; a closed window's
    /// goes.
    fn swap_out(&mut self) {
        let (Some(key), Some(mut main)) = (self.windows.current.take(), self.windows.main.take()) else { return };
        main.swap(self);
        if self.windows.open.iter().any(|window| window.key == key) {
            self.windows.stashed.insert(key, *main);
        }
    }

    /// Runs `run` with `window`'s own state in (`None` for the main window's), then puts back the
    /// state of the window whose turn it is.
    pub(super) fn within(&mut self, window: Option<&str>, run: impl FnOnce(&mut State)) {
        let back = self.windows.current.clone();
        if back.as_deref() == window {
            run(self);
            return;
        }
        if back.is_some() {
            self.swap_out();
        }
        if let Some(window) = window {
            self.swap_in(window);
        }
        let (dialog, preview) = (self.modal.is_some(), self.preview.is_some());
        run(self);
        // A dialog or preview that opened here (an answer to what this window asked) shows here,
        // unless it was given its window (`dialog_for`).
        let given = self.windows.modal_seen.as_ref() == Some(&self.modal);
        if !dialog && self.modal.is_some() && !given {
            self.windows.modal_window = Some(window.map(str::to_owned));
        }
        if !preview && self.preview.is_some() {
            self.windows.preview_window = Some(window.map(str::to_owned));
        }
        if window.is_some() {
            self.swap_out();
        }
        if let Some(back) = back {
            self.swap_in(&back);
        }
    }

    /// Opens `room_id` of the active account in a room window, or brings forward the window
    /// showing it. The room shown here moves there, with its drafts and open thread.
    pub fn open_room_window(&mut self, room_id: &str) {
        self.popover = None;
        let Some(account) = self.nav.account.clone() else { return };
        let Some(room) = self.accounts.get(&account).and_then(|data| data.room(room_id)) else { return };
        let title = self.settings.room_name(room).into_owned();
        if self.focus_room_window(&account, room_id) || self.in_room_window() {
            return;
        }
        let key = format!("{ROOM_WINDOW}{}", self.windows.next);
        self.windows.next += 1;
        let mut own = WindowState::showing(account.clone(), room_id);
        if self.active_room_id() == Some(room_id) {
            std::mem::swap(&mut own.composer, &mut self.composer);
            std::mem::swap(&mut own.thread_composer, &mut self.thread_composer);
            if let Some(root) = self.nav.threads.get(&account) {
                own.nav.threads.insert(account.clone(), root.clone());
            }
            // What this window kept of the room's timeline is for the room it shows next.
            self.near_top.store(false, Ordering::Relaxed);
            self.at_bottom.store(false, Ordering::Relaxed);
            self.newest_jump.timeline_changed();
        }
        own.composer.edit.focused = true;
        self.unmark(&account, room_id);
        self.accounts.mark_seen(&account, room_id);
        self.conversation_seen(&account, room_id);
        self.windows.stashed.insert(key.clone(), own);
        self.windows.fresh.insert(key.clone());
        self.windows.open.push(RoomWindow { key: key.clone(), title: title.clone() });
        self.windows.requests.push(WindowRequest::Open { key, title });
        if self.active_room_id() == Some(room_id) {
            self.show_overview();
        } else {
            self.sync_timeline();
        }
    }

    /// The window other than this one showing `room_id` of `account`, if any: `Some(None)` for
    /// the main window.
    pub(super) fn window_showing(&self, account: &AccountId, room_id: &str) -> Option<Option<String>> {
        if self.windows.main.as_deref().is_some_and(|main| main.shows(account, room_id)) {
            return Some(None);
        }
        self.windows.stashed.iter().find(|(_, own)| own.shows(account, room_id)).map(|(key, _)| Some(key.clone()))
    }

    /// Brings forward the window other than this one showing `room_id` of `account`, if any.
    pub(super) fn focus_room_window(&mut self, account: &AccountId, room_id: &str) -> bool {
        let Some(window) = self.window_showing(account, room_id) else { return false };
        self.windows.focus = Some(window.unwrap_or_else(|| MAIN_WINDOW.to_owned()));
        true
    }

    /// Opens `room_id` of `account` and runs `then` where it shows: in the window showing it
    /// already (brought forward), or here once it opened.
    pub(super) fn open_room_and(&mut self, account: &AccountId, room_id: &str, then: impl FnOnce(&mut State)) {
        if let Some(window) = self.window_showing(account, room_id) {
            self.focus_room_window(account, room_id);
            self.within(window.as_deref(), then);
            return;
        }
        self.open_room(account, room_id);
        if self.nav.account.as_ref() == Some(account) && self.active_room_id() == Some(room_id) {
            then(self);
        }
    }

    /// Runs `run` in the window other than this one showing `room_id` of `account`, and brings
    /// it forward: what goes to a room (a message, a thread, a reply) goes to the window showing
    /// it. False when no other window shows it.
    pub(super) fn in_window_showing(
        &mut self,
        account: &AccountId,
        room_id: &str,
        run: impl FnOnce(&mut State),
    ) -> bool {
        let Some(window) = self.window_showing(account, room_id) else { return false };
        self.focus_room_window(account, room_id);
        self.within(window.as_deref(), run);
        true
    }

    /// The windows to open, for the app to hand to Rune.
    pub fn take_window_requests(&mut self) -> Vec<WindowRequest> {
        std::mem::take(&mut self.windows.requests)
    }

    /// A room window closed: its timelines close unless another window shows them, its drafts
    /// are kept for the room's next visit, and its room hears the user stopped typing.
    pub fn room_window_closed(&mut self) {
        let Some(key) = self.windows.current.clone() else { return };
        self.windows.open.retain(|window| window.key != key);
        self.windows.fresh.remove(&key);
        self.windows.asked.retain(|_, asked| *asked != key);
        // Its dialog and preview go with it. A dialog that closes into another (a theme back to
        // Settings) shows in the main window.
        let mine = Some(Some(key));
        if self.preview.is_some() && self.windows.preview_window == mine {
            self.close_preview();
        }
        if self.modal.is_some() && self.windows.modal_window == mine {
            self.close_modal();
            // Seen as it is now, even with no room window left: what it closed into stays in the
            // main window, and a prompt that came up for another window (`dialog_for`) there.
            if self.windows.modal_window == mine {
                self.windows.modal_window = Some(None);
            }
            self.windows.modal_seen = Some(self.modal.clone());
        }
        self.nav = Nav::default();
        self.sync_timeline();
        self.send_typing();
        self.write_drafts(std::time::Instant::now(), true);
    }

    /// The window poll's part for windows: brings forward the window asked for, and keeps a
    /// room window's title its room's name, closing it once it shows no room.
    pub(super) fn poll_windows(&mut self, tx: &mut Tx) {
        if let Some(key) = self.windows.focus.take() {
            tx.focus_window(key);
        }
        let Some(key) = self.windows.current.clone() else { return };
        let room = (self.screen() == Screen::Chat)
            .then(|| self.active_account().zip(self.active_room_id()))
            .flatten()
            .and_then(|(account, room_id)| account.room(room_id));
        let Some(room) = room else {
            tx.close_window();
            return;
        };
        let title = self.settings.room_name(room).into_owned();
        if let Some(window) = self.windows.open.iter_mut().find(|window| window.key == key)
            && window.title != title
        {
            tx.set_title(title.clone());
            window.title = title;
        }
    }

    /// The timelines the window whose turn it is shows: the room, and its thread when one is
    /// open beside it.
    pub(super) fn shown_here(&self) -> Vec<(AccountId, TimelineKey)> {
        let mut shown = Vec::new();
        if let (Some(account), Some(room_id), Screen::Chat) = (&self.nav.account, self.active_room_id(), self.screen())
        {
            shown.push((account.clone(), TimelineKey::room(room_id)));
            if let Some(root) = self.active_thread() {
                shown.push((account.clone(), TimelineKey::thread(room_id, root)));
            }
        }
        shown
    }

    /// The timelines every window shows, this one's first.
    pub(super) fn shown_anywhere(&self) -> Vec<(AccountId, TimelineKey)> {
        let mut shown = self.shown_here();
        for own in self.windows.others() {
            for timeline in own.shown(self) {
                if !shown.contains(&timeline) {
                    shown.push(timeline);
                }
            }
        }
        shown
    }

    /// Whether a window in front shows the timeline `key` of `account`.
    pub(super) fn focused_on(&self, account: &AccountId, key: &TimelineKey) -> bool {
        let at = (account.clone(), key.clone());
        (self.window_focused && self.shown_here().contains(&at))
            || self.windows.others().any(|own| own.window_focused && own.shown(self).contains(&at))
    }

    /// Whether the user is looking at `room_id`, through whichever account, in any window:
    /// another account in the room hears the same messages the user is reading.
    pub(super) fn looking_at(&self, room_id: &str) -> bool {
        (self.window_focused && self.active_room_id() == Some(room_id))
            || self.windows.others().any(|own| own.window_focused && own.room().is_some_and(|(_, id)| id == room_id))
    }

    /// Whether any window is in front.
    pub(super) fn any_window_focused(&self) -> bool {
        self.window_focused || self.windows.others().any(|own| own.window_focused)
    }

    /// Whether the room timeline `key` of `account` is scrolled to its bottom in the window
    /// showing it.
    pub(super) fn at_bottom_of(&self, account: &AccountId, key: &TimelineKey) -> bool {
        if self.shown_here().first() == Some(&(account.clone(), key.clone())) {
            return self.at_bottom.load(Ordering::Relaxed);
        }
        self.windows
            .others()
            .find(|own| own.shows(account, &key.room_id))
            .is_some_and(|own| own.at_bottom.load(Ordering::Relaxed))
    }

    /// Whether a window on screen other than this one shows the call's stage.
    pub(super) fn call_shown_elsewhere(&self) -> bool {
        let Some(call) = &self.call else { return false };
        self.windows.others().any(|own| own.window_visible && own.shows(&call.info.account, &call.info.room_id))
    }

    /// Every composer of every window.
    pub(super) fn all_composers(&self) -> impl Iterator<Item = &Composer> {
        [&self.composer, &self.thread_composer]
            .into_iter()
            .chain(self.windows.others().flat_map(|own| [&own.composer, &own.thread_composer]))
    }

    /// The other window one of whose composers writes into `at`, if any: `Some(None)` for the
    /// main window.
    pub(super) fn composer_window(&self, at: &super::drafts::Owner) -> Option<Option<String>> {
        let writes =
            |own: &WindowState| [&own.composer, &own.thread_composer].iter().any(|c| c.owner.as_ref() == Some(at));
        // This window's own goes first, so an answer never bounces between windows.
        if [&self.composer, &self.thread_composer].iter().any(|c| c.owner.as_ref() == Some(at)) {
            return None;
        }
        if self.windows.main.as_deref().is_some_and(writes) {
            return Some(None);
        }
        self.windows.stashed.iter().find(|(_, own)| writes(own)).map(|(key, _)| Some(key.clone()))
    }

    /// Runs `run` in every other window, with its own state in.
    pub(super) fn in_other_windows(&mut self, run: fn(&mut State)) {
        let mut windows: Vec<Option<String>> = self.windows.stashed.keys().cloned().map(Some).collect();
        if self.windows.main.is_some() {
            windows.push(None);
        }
        for window in windows {
            self.within(window.as_deref(), run);
        }
    }
}

#[cfg(test)]
mod tests;
