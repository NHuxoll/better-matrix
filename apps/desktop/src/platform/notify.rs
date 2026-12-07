//! Desktop notifications: Rune's notifier on macOS and Windows, the freedesktop notification
//! service on Linux and BSD. A click on any of them opens the room it came from; a message's
//! notification offers a reply, a call's answer and decline ([`ToastAction`]).

use std::sync::Arc;

use rune::AppHandle;

use crate::state::State;

/// One notification, already worded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    /// Unique per message or ring, so the OS can replace or withdraw it.
    pub id: String,
    pub title: String,
    pub body: String,
    /// The sender's or caller's picture as fetched (PNG or JPEG), shown where the system can.
    pub picture: Option<Arc<[u8]>>,
    /// What its actions act on.
    pub target: ToastTarget,
}

/// What a notification is about, which its actions act on: all of it but its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastTarget {
    pub account: String,
    pub room_id: String,
    pub kind: ToastKind,
}

/// What a notification announces, which decides the actions it offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// A message: replying sends into its conversation, or into `thread_root`'s thread when it
    /// is in one; replying in a thread starts one on `event_id`.
    Message { event_id: String, thread_root: Option<String> },
    /// A ringing call, with video or without.
    Call { video: bool },
}

/// What the user did with a notification, however the system offered it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastAction {
    /// A click on the notification: its room opens.
    Open,
    /// Text typed into the notification's reply box, sent into the conversation (or the
    /// message's thread).
    Reply { text: String },
    /// Text typed into the reply-in-thread box, sent into a thread on the message.
    ReplyInThread { text: String },
    /// The Reply button where the system has no reply box: the conversation opens with its
    /// composer ready.
    ComposeReply,
    /// The Reply in thread button: the message's thread opens with its composer ready.
    ComposeInThread,
    /// Answers the ringing call.
    Answer { video: bool },
    /// Declines the ringing call.
    Decline,
}

impl ToastAction {
    /// Whether the window comes forward: not for what is done from the notification itself.
    pub fn raises(&self) -> bool {
        !matches!(self, Self::Reply { .. } | Self::ReplyInThread { .. } | Self::Decline)
    }
}

/// The ids of a notification's actions, as the systems hand them back.
mod ids {
    /// A click on the notification itself (freedesktop's name for it).
    pub const DEFAULT: &str = "default";
    /// Reply: a text box (macOS, Windows, a freedesktop server with inline replies) or a
    /// button that opens the composer.
    pub const REPLY: &str = "reply";
    /// Reply in thread, the same.
    pub const THREAD: &str = "thread";
    pub const ANSWER: &str = "answer";
    pub const ANSWER_VIDEO: &str = "answer-video";
    pub const DECLINE: &str = "decline";
}

/// The action behind the action id `action` (`None`: the notification itself), with `input`
/// giving the words typed into a text box of that id, if it is one. `None` for an id the app
/// doesn't offer.
fn clicked<'a>(action: Option<&str>, input: impl Fn(&str) -> Option<&'a str>) -> Option<ToastAction> {
    Some(match action {
        None | Some(ids::DEFAULT) => ToastAction::Open,
        Some(ids::REPLY) => match input(ids::REPLY) {
            Some(text) => ToastAction::Reply { text: text.to_owned() },
            None => ToastAction::ComposeReply,
        },
        Some(ids::THREAD) => match input(ids::THREAD) {
            Some(text) => ToastAction::ReplyInThread { text: text.to_owned() },
            None => ToastAction::ComposeInThread,
        },
        Some(ids::ANSWER) => ToastAction::Answer { video: false },
        Some(ids::ANSWER_VIDEO) => ToastAction::Answer { video: true },
        Some(ids::DECLINE) => ToastAction::Decline,
        Some(_) => return None,
    })
}

pub trait Notifier: Send + Sync {
    fn post(&self, toast: &Toast);
    /// Takes the notification `id` back off the screen and out of the history, if it's there.
    fn withdraw(&self, id: &str);
    /// Shows `toast` in place of the notification with its id: the old one taken away and the
    /// new one posted, so it shows afresh, unless the system would leave the old one on screen
    /// beside it, where the old one is updated instead.
    fn replace(&self, toast: &Toast) {
        self.withdraw(&toast.id);
        self.post(toast);
    }
    /// Whether a toast's picture shows: only then is it worth waiting for.
    fn shows_pictures(&self) -> bool {
        false
    }
}

/// Posts nothing: headless runs and platforms without a notification service.
pub struct Silent;

impl Notifier for Silent {
    fn post(&self, _: &Toast) {}
    fn withdraw(&self, _: &str) {}
}

/// What a [`Recording`] notifier was asked to do.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Recorded {
    pub posted: Vec<Toast>,
    /// The ids withdrawn.
    pub withdrawn: Vec<String>,
}

/// Keeps what it would post and withdraw, for tests; shows pictures.
#[cfg(test)]
pub struct Recording(pub std::sync::Arc<std::sync::Mutex<Recorded>>);

#[cfg(test)]
impl Notifier for Recording {
    fn post(&self, toast: &Toast) {
        if let Ok(mut recorded) = self.0.lock() {
            recorded.posted.push(toast.clone());
        }
    }

    fn withdraw(&self, id: &str) {
        if let Ok(mut recorded) = self.0.lock() {
            recorded.withdrawn.push(id.to_owned());
        }
    }

    fn shows_pictures(&self) -> bool {
        true
    }
}

/// Does `action` to `target` in the app, bringing the window forward (with the system's
/// activation `token`) unless the action is done from the notification itself.
fn act(app: &AppHandle<State>, target: ToastTarget, action: ToastAction, token: Option<String>) {
    let raises = action.raises();
    app.update(move |s, tx| crate::state::navigate_now(s, tx, |s| s.toast_action(target, action)));
    if raises {
        app.activate(token.unwrap_or_default());
    }
}

/// What a toast's target is posted as with Rune's notifier: user info that comes back with a
/// click ([`target_of`]).
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
fn info_of(target: &ToastTarget) -> Vec<(&'static str, String)> {
    let mut info = vec![("account", target.account.clone()), ("room", target.room_id.clone())];
    match &target.kind {
        ToastKind::Message { event_id, thread_root } => {
            info.push(("event", event_id.clone()));
            info.extend(thread_root.iter().map(|root| ("thread", root.clone())));
        }
        ToastKind::Call { video } => info.push(("call", if *video { "video" } else { "voice" }.to_owned())),
    }
    info
}

/// The target a click's user info names ([`info_of`]).
#[cfg(any(test, target_os = "macos", target_os = "windows"))]
fn target_of<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<ToastTarget> {
    let kind = match get("call") {
        Some(call) => ToastKind::Call { video: call == "video" },
        None => ToastKind::Message {
            event_id: get("event").unwrap_or_default().to_owned(),
            thread_root: get("thread").map(str::to_owned),
        },
    };
    Some(ToastTarget { account: get("account")?.to_owned(), room_id: get("room")?.to_owned(), kind })
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn system(app: AppHandle<State>) -> Box<dyn Notifier> {
    let _ = rune_notify::register(&rune_notify::Identity::new(crate::APP_ID, "Better Matrix"));
    rune_notify::on_click(move |click| {
        let action = clicked(click.action(), |id| click.input(id));
        if let (Some(target), Some(action)) = (target_of(|key| click.get(key)), action) {
            act(&app, target, action, click.activation_token().map(str::to_owned));
        }
    });
    Box::new(RuneNotify)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct RuneNotify;

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Notifier for RuneNotify {
    /// A message gets reply boxes (in its thread, and one for a new thread when it isn't in
    /// one); a call, answer and decline. Rune's notifier takes no picture of its own.
    fn post(&self, toast: &Toast) {
        use crate::i18n::t;
        let mut n = rune_notify::Notification::new(&toast.id, &toast.title).body(&toast.body);
        for (key, value) in info_of(&toast.target) {
            n = n.info(key, value);
        }
        match &toast.target.kind {
            ToastKind::Message { thread_root, .. } => {
                let placeholder = t!("notify.reply_placeholder");
                n = n.reply(ids::REPLY, placeholder, t!("notify.reply"));
                if thread_root.is_none() {
                    n = n.reply(ids::THREAD, placeholder, t!("notify.reply_thread"));
                }
            }
            ToastKind::Call { video } => {
                n = n.action(ids::ANSWER, t!("call.answer"));
                if *video {
                    n = n.action(ids::ANSWER_VIDEO, t!("call.answer_video"));
                }
                n = n.action(ids::DECLINE, t!("call.decline"));
            }
        }
        rune_notify::post(&n);
    }

    fn withdraw(&self, id: &str) {
        rune_notify::remove(&[id]);
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod freedesktop;

#[cfg(all(unix, not(target_os = "macos")))]
pub fn system(app: AppHandle<State>) -> Box<dyn Notifier> {
    let (requests, queue) = std::sync::mpsc::channel();
    // Showing and hearing clicks both talk D-Bus; keep them off the UI thread.
    let act = move |target, action, token| act(&app, target, action, token);
    let _ = std::thread::Builder::new().name("notifications".into()).spawn(move || freedesktop::serve(queue, act));
    Box::new(freedesktop::Freedesktop { requests })
}

#[cfg(not(any(unix, target_os = "windows")))]
pub fn system(_: AppHandle<State>) -> Box<dyn Notifier> {
    Box::new(Silent)
}

#[cfg(test)]
mod tests {
    use super::{ToastAction, ToastKind, ToastTarget, clicked, info_of, target_of};

    #[test]
    fn a_click_on_the_notification_itself_should_open_it() {
        assert_eq!(clicked(None, |_| None), Some(ToastAction::Open));
        assert_eq!(clicked(Some("default"), |_| None), Some(ToastAction::Open));
    }

    #[test]
    fn words_typed_into_the_reply_box_should_reply_with_them() {
        let action = clicked(Some("reply"), |id| (id == "reply").then_some("on my way"));
        assert_eq!(action, Some(ToastAction::Reply { text: "on my way".into() }));
    }

    #[test]
    fn words_typed_into_the_thread_box_should_reply_in_a_thread() {
        let action = clicked(Some("thread"), |id| (id == "thread").then_some("here"));
        assert_eq!(action, Some(ToastAction::ReplyInThread { text: "here".into() }));
    }

    #[test]
    fn a_reply_button_without_a_box_should_open_the_composer() {
        assert_eq!(clicked(Some("reply"), |_| None), Some(ToastAction::ComposeReply));
        assert_eq!(clicked(Some("thread"), |_| None), Some(ToastAction::ComposeInThread));
    }

    #[test]
    fn the_call_buttons_should_answer_or_decline() {
        assert_eq!(clicked(Some("answer-video"), |_| None), Some(ToastAction::Answer { video: true }));
        assert_eq!(clicked(Some("decline"), |_| None), Some(ToastAction::Decline));
    }

    #[test]
    fn an_action_the_app_never_offered_should_do_nothing() {
        assert_eq!(clicked(Some("inline-reply"), |_| None), None);
    }

    #[test]
    fn replying_and_declining_should_leave_the_window_where_it_is() {
        let stays = [ToastAction::Reply { text: "x".into() }, ToastAction::Decline];
        assert!(stays.iter().all(|action| !action.raises()) && ToastAction::Answer { video: false }.raises());
    }

    fn round_trip(kind: ToastKind) -> Option<ToastTarget> {
        let target = ToastTarget { account: "@me:example.org".into(), room_id: "!room:example.org".into(), kind };
        let info = info_of(&target);
        target_of(|key| info.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str()))
    }

    #[test]
    fn a_messages_target_should_come_back_with_its_click() {
        let kind = ToastKind::Message { event_id: "$event".into(), thread_root: Some("$root".into()) };
        assert_eq!(round_trip(kind.clone()).map(|target| target.kind), Some(kind));
    }

    #[test]
    fn a_calls_target_should_come_back_with_its_click() {
        let kind = ToastKind::Call { video: true };
        assert_eq!(round_trip(kind.clone()).map(|target| target.kind), Some(kind));
    }
}
