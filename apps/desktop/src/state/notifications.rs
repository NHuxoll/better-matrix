//! The system notifications the app posts for messages and rings ([`Shell::notify`]): their
//! words, holding one a moment for its sender's picture, taking a ring's back once it ends, and
//! what the user does with one ([`State::toast_action`]).
//!
//! [`Shell::notify`]: crate::platform::Shell::notify

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use matrix_core::{AccountId, Command, IncomingCall, MediaRef, Notification, NotificationKind, RequestId, TimelineKey};
use rune::Tx;

use super::accounts::attention_count;
use super::{AVATAR_SIZE, Composer, Purpose, State};

/// How many notification replies failed this run: with the time, each failure's notification
/// is its own, across launches too (one left in the notification center isn't replaced).
static FAILED_REPLIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A reply typed into a notification: the message it answered, where it goes and its words,
/// kept while it waits for its account to be signed back in and while it sends, so a failure can
/// give its words back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToastReply {
    target: ToastTarget,
    account: AccountId,
    key: TimelineKey,
    text: String,
}
use crate::i18n::{t, tf};
use crate::platform::{Toast, ToastAction, ToastKind, ToastTarget};

/// What a message's notification says under its title: the text; for media, its caption, or
/// what was sent (by whom, in a group, whose title names the room); an emote after its sender.
pub(super) fn message_text(kind: NotificationKind, one_to_one: bool, sender: &str, body: &str) -> String {
    use NotificationKind as Kind;
    if kind.is_media() && !body.trim().is_empty() {
        return body.to_owned();
    }
    match (kind, one_to_one) {
        (Kind::Text, _) => body.to_owned(),
        (Kind::Emote, _) => tf!("notify.emote", sender = sender, body = body),
        (Kind::Poll, true) => tf!("notify.kind.poll", body = body),
        (Kind::Poll, false) => tf!("notify.kind_by.poll", sender = sender, body = body),
        (Kind::Image, true) => t!("notify.kind.image").to_owned(),
        (Kind::Image, false) => tf!("notify.kind_by.image", sender = sender),
        (Kind::Video, true) => t!("notify.kind.video").to_owned(),
        (Kind::Video, false) => tf!("notify.kind_by.video", sender = sender),
        (Kind::Audio, true) => t!("notify.kind.audio").to_owned(),
        (Kind::Audio, false) => tf!("notify.kind_by.audio", sender = sender),
        (Kind::Voice, true) => t!("notify.kind.voice").to_owned(),
        (Kind::Voice, false) => tf!("notify.kind_by.voice", sender = sender),
        (Kind::File, true) => t!("notify.kind.file").to_owned(),
        (Kind::File, false) => tf!("notify.kind_by.file", sender = sender),
        (Kind::Sticker, true) => t!("notify.kind.sticker").to_owned(),
        (Kind::Sticker, false) => tf!("notify.kind_by.sticker", sender = sender),
        (Kind::Location, true) => t!("notify.kind.location").to_owned(),
        (Kind::Location, false) => tf!("notify.kind_by.location", sender = sender),
    }
}

/// A message as one line of its conversation's notification: in a group, after its sender
/// unless its words name them already.
fn message_line(kind: NotificationKind, one_to_one: bool, sender: &str, body: &str) -> String {
    let text = message_text(kind, one_to_one, sender, body);
    // Only text and captions leave the sender out.
    let named = kind != NotificationKind::Text && !(kind.is_media() && !body.trim().is_empty());
    if one_to_one || named { text } else { tf!("notify.said", sender = sender, body = text) }
}

/// The id of the notification for a conversation: one per room and account, so its next burst
/// takes its place rather than queuing behind it, and two accounts in one room (who hear the
/// same messages, and reply through their own account) each have theirs.
pub(super) fn message_toast_id(account: &AccountId, room_id: &str) -> String {
    format!("message-{account}-{room_id}")
}

/// What each conversation's notification shows: its newest messages since the user last read or
/// looked at it, up to [`Conversations::SHOWN`].
#[derive(Debug, Default)]
pub(super) struct Conversations {
    unseen: HashMap<(AccountId, String), Unseen>,
    /// The conversations known to have no notification up: seen since launch and not posted
    /// since. Any other seen has its notification taken back, one left from an earlier run too
    /// (macOS and Windows keep them past the app).
    quiet: HashSet<(AccountId, String)>,
}

#[derive(Debug, Default)]
struct Unseen {
    /// By when each was sent, the newest last: one that waited for its key comes in its place.
    /// The newest is what the notification's actions act on and whose sender it pictures.
    lines: VecDeque<Line>,
    /// A one-to-one chat (titled by its sender) or a group (by its room).
    one_to_one: bool,
    room_name: String,
    /// Whether its room was seen to want attention since its newest message came: only its going
    /// back to none (or the room going) afterwards says it was read, not a count or a room list
    /// that hasn't caught up with the message yet.
    counted: bool,
    /// Whether its notification was posted: the next burst's takes it away first.
    posted: bool,
}

/// A message in its conversation's notification.
#[derive(Clone, Debug)]
struct Line {
    sent_ms: u64,
    sender: String,
    /// Its words alone ([`message_text`]), and as one line among others ([`message_line`]).
    text: String,
    line: String,
    /// The message, as the notification's actions take it.
    kind: ToastKind,
    /// Its sender's picture.
    avatar: Option<MediaRef>,
    /// Whether a notification posted showed it.
    shown: bool,
}

impl Conversations {
    pub const SHOWN: usize = 5;

    /// Adds `line` to the conversation `room_id` of `account`, named `room_name`: whether it is
    /// among those shown (one older than all of them isn't, and changes nothing).
    fn add(&mut self, account: &AccountId, room_id: &str, one_to_one: bool, room_name: String, line: Line) -> bool {
        let unseen = self.unseen.entry((account.clone(), room_id.to_owned())).or_default();
        (unseen.one_to_one, unseen.room_name) = (one_to_one, room_name);
        // Read before this message, the room isn't read since until its count has caught up.
        unseen.counted = false;
        let at = unseen.lines.partition_point(|earlier| earlier.sent_ms <= line.sent_ms);
        if at == 0 && unseen.lines.len() == Self::SHOWN {
            return false;
        }
        unseen.lines.insert(at, line);
        if unseen.lines.len() > Self::SHOWN {
            unseen.lines.pop_front();
        }
        true
    }

    /// Notes the conversation's notification posted, showing its lines: whether one was before,
    /// to take away.
    fn posting(&mut self, account: &AccountId, room_id: &str) -> bool {
        let key = (account.clone(), room_id.to_owned());
        self.quiet.remove(&key);
        let Some(unseen) = self.unseen.get_mut(&key) else { return false };
        for line in &mut unseen.lines {
            line.shown = true;
        }
        std::mem::replace(&mut unseen.posted, true)
    }

    /// The user acted on the conversation's notification: what it showed was seen, and leaves
    /// the next one. Those it didn't show (one still waiting out its burst, newer or decrypted
    /// late) stay, and so does the conversation, whose notification its reading takes away.
    /// Whether the newest line changed.
    fn shown_seen(&mut self, account: &AccountId, room_id: &str) -> bool {
        let Some(unseen) = self.unseen.get_mut(&(account.clone(), room_id.to_owned())) else { return false };
        let newest = unseen.lines.back().map(|line| line.kind.clone());
        unseen.lines.retain(|line| !line.shown);
        unseen.lines.back().map(|line| line.kind.clone()) != newest
    }

    /// Starts the conversation afresh: the user saw it. Whether a notification may be up for it.
    fn forget(&mut self, account: &AccountId, room_id: &str) -> bool {
        let key = (account.clone(), room_id.to_owned());
        self.unseen.remove(&key);
        self.quiet.insert(key)
    }
}

/// The id of the notification for a ring in `room_id`: one per room, so ringing again replaces
/// it and its end withdraws it.
pub(super) fn ring_toast_id(account: &AccountId, room_id: &str) -> String {
    format!("ring-{account}-{room_id}")
}

/// Notifications held back a moment: a message's until its burst is over, so the messages that
/// come together post together, and any until its sender's picture comes, fails, or takes longer
/// than [`HeldToasts::WAIT`], so a slow fetch never loses one.
#[derive(Debug, Default)]
pub(super) struct HeldToasts(Vec<Held>);

#[derive(Debug)]
struct Held {
    toast: Toast,
    /// The picture's fetch, while it's on its way.
    request: Option<RequestId>,
    /// Posted no sooner: the end of its burst.
    from: Instant,
    /// Posted no later, its picture come or not.
    until: Instant,
}

impl Held {
    /// When it posts if nothing comes before.
    fn due(&self) -> Instant {
        if self.request.is_some() { self.until } else { self.from }
    }
}

impl HeldToasts {
    pub const WAIT: Duration = Duration::from_millis(1500);
    /// How long a message's notification waits for more of its conversation's: a backlog after
    /// waking, or someone typing in quick lines.
    pub const BURST: Duration = Duration::from_millis(1000);

    /// Holds `toast` until `request` (if any) brings its picture and `burst` is over; one with the
    /// same id held already gives way to it, posting when that one would have.
    fn hold(&mut self, toast: Toast, request: Option<RequestId>, burst: Duration, now: Instant) {
        let (from, until) = match self.0.iter().position(|held| held.toast.id == toast.id) {
            // Never later than the first would have posted: a busy room's doesn't wait on.
            Some(at) => {
                let first = self.0.remove(at);
                (first.from, first.until)
            }
            None => {
                let from = now + burst;
                (from, if request.is_some() { (now + Self::WAIT).max(from) } else { from })
            }
        };
        self.0.push(Held { toast, request, from, until });
    }

    /// The fetch `request` ended, with `picture` or none: the toasts due by `now` since.
    fn picture(&mut self, request: RequestId, picture: Option<Arc<[u8]>>, now: Instant) -> Vec<Toast> {
        let Some(held) = self.0.iter_mut().find(|held| held.request == Some(request)) else { return Vec::new() };
        held.request = None;
        if picture.is_some() {
            held.toast.picture = picture;
        }
        self.overdue(now)
    }

    /// The toasts due by `now`.
    fn overdue(&mut self, now: Instant) -> Vec<Toast> {
        let (due, waiting) = std::mem::take(&mut self.0).into_iter().partition(|held| held.due() <= now);
        self.0 = waiting;
        due.into_iter().map(|held| held.toast).collect()
    }

    /// How long until the next one is due.
    fn wait(&self, now: Instant) -> Option<Duration> {
        self.0.iter().map(|held| held.due().saturating_duration_since(now)).min()
    }

    /// Lets the toast `id` post without a picture: the sender it was fetched for is no longer
    /// the one it pictures.
    fn unpicture(&mut self, id: &str) {
        for held in self.0.iter_mut().filter(|held| held.toast.id == id) {
            (held.request, held.toast.picture) = (None, None);
        }
    }

    /// Drops the toast `id`: what it announced is over before it showed.
    fn forget(&mut self, id: &str) {
        self.0.retain(|held| held.toast.id != id);
    }
}

impl State {
    /// Notifies of a message, unless the user is looking at its room: in its conversation's
    /// notification, which shows the messages unseen there and posts once a burst of them (a
    /// laptop waking to a backlog) is over, rather than one popping up after another.
    pub(super) fn notify_message(&mut self, notification: Notification, tx: &mut Tx) {
        let (account, room_id) = (notification.account, notification.room_id);
        if self.looking_at(&account, &room_id) {
            self.conversation_seen(&account, &room_id);
            return;
        }
        let sender = self.settings.person_name(&notification.sender_name).into_owned();
        let (kind, one_to_one, body) = (notification.kind, notification.one_to_one, notification.body);
        let line = Line {
            sent_ms: notification.sent_ms,
            text: message_text(kind, one_to_one, &sender, &body),
            line: message_line(kind, one_to_one, &sender, &body),
            sender,
            kind: ToastKind::Message { event_id: notification.event_id, thread_root: notification.thread_root },
            avatar: notification.sender_avatar,
            shown: false,
        };
        if !self.conversations.add(&account, &room_id, one_to_one, notification.room_name, line) {
            return;
        }
        if let Some((toast, avatar)) = self.conversation_toast(&account, &room_id) {
            self.post_toast(toast, avatar.map(|media| (account, media)), HeldToasts::BURST, tx);
        }
    }

    /// The notification of the conversation `room_id` of `account` as it stands, and its newest
    /// sender's picture: none once every message in it was seen.
    fn conversation_toast(&self, account: &AccountId, room_id: &str) -> Option<(Toast, Option<MediaRef>)> {
        let unseen = self.conversations.unseen.get(&(account.clone(), room_id.to_owned()))?;
        let newest = unseen.lines.back()?;
        let (conversation, body) = match unseen.lines.len() {
            1 if unseen.one_to_one => (newest.sender.clone(), newest.text.clone()),
            1 => (tf!("notify.message_in_room", sender = newest.sender, room = unseen.room_name), newest.text.clone()),
            _ => {
                let lines = unseen.lines.iter().map(|line| line.line.as_str()).collect::<Vec<_>>().join("\n");
                (if unseen.one_to_one { newest.sender.clone() } else { unseen.room_name.clone() }, lines)
            }
        };
        let title = match self.accounts.get(account) {
            Some(data) if self.accounts.iter().nth(1).is_some() => {
                format!("{conversation} · {}", self.settings.person_name(&data.summary.display_name))
            }
            _ => conversation,
        };
        let target =
            ToastTarget { account: account.to_string(), room_id: room_id.to_owned(), kind: newest.kind.clone() };
        let toast = Toast { id: message_toast_id(account, room_id), title, body, picture: None, target };
        Some((toast, newest.avatar.clone()))
    }

    /// The user saw the conversation `room_id` of `account` (opened or read it here): it starts
    /// afresh, and its notification, held or shown, goes.
    pub(super) fn conversation_seen(&mut self, account: &AccountId, room_id: &str) {
        let up = self.conversations.forget(account, room_id);
        let id = message_toast_id(account, room_id);
        self.held_toasts.forget(&id);
        if up {
            self.shell.withdraw_notification(&id);
        }
    }

    /// Whether the user is looking at `room_id` of `account`.
    fn looking_at(&self, account: &AccountId, room_id: &str) -> bool {
        self.window_focused && self.nav.account.as_ref() == Some(account) && self.active_room_id() == Some(room_id)
    }

    /// Shows `toast`, unless it announces a message in the room the user is looking at by now
    /// (opened while it waited). It takes the place of a conversation's earlier notification,
    /// which goes first where the system allows ([`Shell::replace_notification`]), so the new
    /// one shows afresh (a banner, where a replaced one that had timed out wouldn't show again)
    /// with actions only ever on the message it was posted for.
    ///
    /// [`Shell::replace_notification`]: crate::platform::Shell::replace_notification
    fn show_toast(&mut self, toast: Toast) {
        match toast.target.kind {
            ToastKind::Message { .. } => {
                let account = AccountId::new(&toast.target.account);
                let room_id = toast.target.room_id.clone();
                // Worded as the conversation stands now: what was acted on since has gone.
                let Some((fresh, _)) = self.conversation_toast(&account, &room_id) else { return };
                if self.looking_at(&account, &room_id) {
                    return;
                }
                let toast = Toast { picture: toast.picture, ..fresh };
                if self.conversations.posting(&account, &room_id) {
                    self.shell.replace_notification(&toast);
                } else {
                    self.shell.notify(&toast);
                }
            }
            ToastKind::Call { .. } => self.shell.notify(&toast),
        }
    }

    /// Notifies of a ring.
    pub(super) fn notify_ring(&mut self, ring: &IncomingCall, tx: &mut Tx) {
        let body = if ring.video { t!("call.incoming_video") } else { t!("call.incoming") };
        let toast = Toast {
            id: ring_toast_id(&ring.account, &ring.room_id),
            title: ring.caller.name.clone(),
            body: body.to_owned(),
            picture: None,
            target: ToastTarget {
                account: ring.account.to_string(),
                room_id: ring.room_id.clone(),
                kind: ToastKind::Call { video: ring.video },
            },
        };
        let picture = ring.caller.avatar.clone().map(|media| (ring.account.clone(), media));
        self.post_toast(toast, picture, Duration::ZERO, tx);
    }

    /// Posts `toast` once `burst` is over, first fetching `picture` (which account sees it, and
    /// the picture) where notifications show one.
    fn post_toast(&mut self, toast: Toast, picture: Option<(AccountId, MediaRef)>, burst: Duration, tx: &mut Tx) {
        let request = picture.filter(|_| self.shell.notifications_show_pictures()).map(|(account, media)| {
            self.dispatch(Command::FetchMedia { account, media, size: AVATAR_SIZE }, Purpose::NotificationPicture)
        });
        let now = Instant::now();
        self.held_toasts.hold(toast, request, burst, now);
        self.post_overdue_toasts(now, tx);
    }

    /// The picture fetched by `request` came: its notification posts with it, if its burst is
    /// over.
    pub(super) fn toast_picture_loaded(&mut self, request: RequestId, bytes: Arc<[u8]>) {
        for toast in self.held_toasts.picture(request, Some(bytes), Instant::now()) {
            self.show_toast(toast);
        }
    }

    /// The fetch `request` ended without a picture: its notification posts without one, if its
    /// burst is over.
    pub(super) fn toast_picture_missing(&mut self, request: RequestId) {
        for toast in self.held_toasts.picture(request, None, Instant::now()) {
            self.show_toast(toast);
        }
    }

    /// Posts the notifications held long enough, and wakes when the next one will have been.
    pub(super) fn post_overdue_toasts(&mut self, now: Instant, tx: &mut Tx) {
        for toast in self.held_toasts.overdue(now) {
            self.show_toast(toast);
        }
        if let Some(wait) = self.held_toasts.wait(now) {
            tx.wake_after(wait);
        }
    }

    /// A ring stopped (answered, declined, lapsed, or ended elsewhere): its card, its sound and
    /// its notification go.
    pub(super) fn end_ring(&mut self, account: &AccountId, room_id: &str) {
        self.rings.retain(|ring| !(ring.account == *account && ring.room_id == room_id));
        self.sound_ring();
        let id = ring_toast_id(account, room_id);
        self.held_toasts.forget(&id);
        self.shell.withdraw_notification(&id);
    }

    /// Withdraws the notification of each conversation the user saw since: one whose room they
    /// are looking at, or whose room wanted attention and now wants none (read here or on another
    /// device) or is gone. After each engine event.
    pub(super) fn settle_conversations(&mut self) {
        let mut conversations = std::mem::take(&mut self.conversations.unseen);
        let mut seen = Vec::new();
        for ((account, room_id), unseen) in &mut conversations {
            let attention = self.accounts.get(account).and_then(|data| data.room(room_id)).map(attention_count);
            unseen.counted |= attention.is_some_and(|count| count > 0);
            let read = unseen.counted && attention.is_none_or(|count| count == 0);
            if read || self.looking_at(account, room_id) {
                seen.push((account.clone(), room_id.clone()));
            }
        }
        self.conversations.unseen = conversations;
        for (account, room_id) in seen {
            self.conversation_seen(&account, &room_id);
        }
    }

    /// Does what the user chose on a notification about `target`.
    pub fn toast_action(&mut self, target: ToastTarget, action: ToastAction) {
        let answered = target.clone();
        let ToastTarget { account, room_id, kind } = target;
        let account = AccountId::new(account);
        if matches!(kind, ToastKind::Message { .. }) && self.conversations.shown_seen(&account, &room_id) {
            self.held_toasts.unpicture(&message_toast_id(&account, &room_id));
        }
        let reply = |key, text: String| ToastReply { target: answered, account: account.clone(), key, text };
        match (kind, action) {
            (_, ToastAction::Open) => {
                if self.free_to_navigate() {
                    self.open_room(&account, &room_id);
                }
            }
            (ToastKind::Call { .. }, ToastAction::Answer { video }) => self.answer_call(&account, &room_id, video),
            (ToastKind::Call { .. }, ToastAction::Decline) => self.decline_call(&account, &room_id),
            (ToastKind::Message { thread_root, .. }, ToastAction::Reply { text }) => {
                self.reply_from_toast(reply(TimelineKey { room_id, thread: thread_root }, text));
            }
            (ToastKind::Message { event_id, thread_root: None }, ToastAction::ReplyInThread { text }) => {
                self.reply_from_toast(reply(TimelineKey::thread(&room_id, &event_id), text));
            }
            (ToastKind::Message { thread_root, .. }, ToastAction::ComposeReply) => {
                self.compose_from_toast(&account, &room_id, thread_root.as_deref());
            }
            (ToastKind::Message { event_id, thread_root }, ToastAction::ComposeInThread) => {
                let root = thread_root.unwrap_or(event_id);
                self.compose_from_toast(&account, &room_id, Some(&root));
            }
            _ => {}
        }
    }

    /// Sends a reply typed into a notification into its timeline, as the composer would send
    /// it; nothing when it's blank. While its account is being signed back in (the reply
    /// launched the app) it waits for it; for an account that isn't signed in at all, or a send
    /// that fails, it says it wasn't sent ([`State::reply_not_sent`]).
    fn reply_from_toast(&mut self, reply: ToastReply) {
        if reply.text.trim().is_empty() {
            return;
        }
        if self.accounts.get(&reply.account).is_none() {
            if self.restoring_known && !self.restoring.contains(&reply.account) {
                self.reply_not_sent(&reply);
            } else {
                self.waiting_replies.push(reply);
            }
            return;
        }
        let mut composer = Composer::default();
        composer.edit.insert(&reply.text);
        for message in composer.take_outgoing(self.settings.emoticons).1 {
            let command =
                Command::Send { account: reply.account.clone(), key: reply.key.clone(), reply_to: None, message };
            self.dispatch(command, Purpose::ToastReply(Box::new(reply.clone())));
        }
    }

    /// Says `reply` wasn't sent, with its words: in the window, and in a notification of its own
    /// on the message it answered, which outlasts the window's notice while the app is in the
    /// background and whose Reply box tries again.
    pub(super) fn reply_not_sent(&mut self, reply: &ToastReply) {
        let body = tf!("notify.reply_not_sent", text = reply.text);
        self.notice = Some(super::Notice::problem(body.clone()));
        let room = self.accounts.get(&reply.account).and_then(|account| account.room(&reply.target.room_id));
        let title = room.map_or_else(|| reply.account.to_string(), |room| self.settings.room_name(room).into_owned());
        // Each failure its own, and its Reply box where the reply went: a thread started on the
        // message answered is that message's thread.
        let launched = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let failure = FAILED_REPLIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = format!("reply-not-sent|{}|{failure}", launched.as_millis());
        let kind = match &reply.target.kind {
            ToastKind::Message { event_id, .. } => {
                ToastKind::Message { event_id: event_id.clone(), thread_root: reply.key.thread.clone() }
            }
            other => other.clone(),
        };
        let target = ToastTarget { kind, ..reply.target.clone() };
        // Posted even over the room on screen: the window's notice goes, and the words with it.
        self.shell.notify(&Toast { id, title, body, picture: None, target });
    }

    /// Sends the replies that waited for `account`, now signed in.
    pub(super) fn send_waiting_replies(&mut self, account: &AccountId) {
        let (ready, waiting) =
            std::mem::take(&mut self.waiting_replies).into_iter().partition(|w| w.account == *account);
        self.waiting_replies = waiting;
        for reply in ready {
            self.reply_from_toast(reply);
        }
    }

    /// Gives up on the waiting replies whose account `lost` says won't be signed in, saying so
    /// for each with its words.
    pub(super) fn fail_waiting_replies(&mut self, lost: impl Fn(&AccountId, &Self) -> bool) {
        let (failed, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting_replies)
            .into_iter()
            .partition(|w| self.accounts.get(&w.account).is_none() && lost(&w.account, self));
        self.waiting_replies = waiting;
        for reply in &failed {
            self.reply_not_sent(reply);
        }
    }

    /// Whether something the user did outside the window (a notification's click or Reply, an
    /// answer) may take them elsewhere: dialogs that only show something give way (they close);
    /// an attachment's preview closes too; any other (a form, Settings, a step under way) keeps
    /// the screen, as the app itself doesn't navigate under a dialog, since it acts for the
    /// account and room it was opened over.
    pub(super) fn free_to_navigate(&mut self) -> bool {
        use super::Modal;
        if matches!(
            self.modal,
            Some(Modal::Saved(_) | Modal::Source(_) | Modal::EditHistory(_) | Modal::LocationMap(_))
        ) {
            self.close_modal();
        }
        // A voice memo being recorded holds its composer as a dialog would: going elsewhere would
        // drop it.
        let free = self.modal.is_none() && self.composer.voice.is_none() && self.thread_composer.voice.is_none();
        // An attachment's preview, over everything, only shows something too.
        if free && self.preview.is_some() {
            self.close_preview();
        }
        free
    }

    /// Opens `room_id`, or `thread` in it, with its composer ready to type a new message into
    /// (unless a dialog holds the screen, [`State::free_to_navigate`]); an edit left
    /// unfinished there is set aside, to come back as edits do, so Enter doesn't send the reply
    /// as that edit.
    fn compose_from_toast(&mut self, account: &AccountId, room_id: &str, thread: Option<&str>) {
        if !self.free_to_navigate() {
            return;
        }
        self.open_room(account, room_id);
        let opened = self.nav.account.as_ref() == Some(account) && self.active_room_id() == Some(room_id);
        if !opened {
            return;
        }
        // The call's stage, chat hidden, would hide its room's composer.
        if self
            .call
            .as_ref()
            .is_some_and(|call| !call.chat && call.info.account == *account && call.info.room_id == room_id)
        {
            self.toggle_call_chat();
        }
        let target = match thread {
            Some(root) => {
                self.open_thread(root);
                super::ComposerTarget::Thread
            }
            None => {
                self.thread_composer.edit.focused = false;
                self.composer.edit.focused = true;
                super::ComposerTarget::Room
            }
        };
        let emoticons = self.settings.emoticons;
        if let Some(edit) = self.composer_mut(target).set_aside_edit(emoticons) {
            self.set_edit_aside(edit);
        }
        // The draft that came back has the focus it had then: the composer is to be typed in now.
        self.composer_mut(target).edit.focused = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(body: &str) -> Toast {
        let kind = ToastKind::Message { event_id: "$1".into(), thread_root: None };
        let target = ToastTarget { account: "@a:example.org".into(), room_id: "!two:x".into(), kind };
        Toast { id: "message".into(), title: "general".into(), body: body.into(), picture: None, target }
    }

    #[test]
    fn a_busy_rooms_notification_should_post_when_its_first_message_would_have() {
        let (mut held, start) = (HeldToasts::default(), Instant::now());
        held.hold(toast("first"), Some(RequestId(1)), HeldToasts::BURST, start);
        held.hold(toast("second"), Some(RequestId(2)), HeldToasts::BURST, start + HeldToasts::BURST);
        let posted = held.overdue(start + HeldToasts::WAIT);
        assert_eq!(posted.iter().map(|toast| toast.body.as_str()).collect::<Vec<_>>(), ["second"]);
    }
}
