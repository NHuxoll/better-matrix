//! The freedesktop notification service, over one session-bus connection the first post opens:
//! one thread shows and withdraws notifications, another hears every click, reply and close,
//! however many stay in the notification history. A failed show closes the connection, which
//! ends its listener, and the next post opens a new one.
//!
//! What a notification offers follows what the server says it can do (`GetCapabilities`, asked
//! once per connection): a reply box where it has inline replies (KDE Plasma), else Reply
//! buttons that open the composer (GNOME, COSMIC, mako, swaync, which lists inline replies even
//! with its reply box turned off, as it is by default); markup escaped where the body is
//! read as markup. Every one carries the sender's picture when there is one: servers that show
//! no images ignore it. A conversation's next notification takes the earlier one away first,
//! except on a server that leaves a card on screen when its app closes it (Quickshell, Omarchy's
//! shell), where it updates that card instead of showing a second one beside it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_lite::future::block_on;
use futures_lite::{Stream, StreamExt};

use super::{Notifier, Toast, ToastAction, ToastKind, ToastTarget, clicked, ids};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The action KDE Plasma and swaync turn into a reply box.
const INLINE_REPLY: &str = "inline-reply";
/// How large a picture shows, in pixels on a side: plenty for any server's icon.
const PICTURE_SIZE: u32 = 96;

/// Hands posts and withdrawals to the notifications thread.
pub(super) struct Freedesktop {
    pub(super) requests: std::sync::mpsc::Sender<Request>,
}

pub(super) enum Request {
    Post(Box<Toast>),
    Withdraw(String),
    /// Shows the toast in place of the one with its id ([`Notifier::replace`]).
    Replace(Box<Toast>),
}

impl Notifier for Freedesktop {
    fn post(&self, toast: &Toast) {
        let _ = self.requests.send(Request::Post(Box::new(toast.clone())));
    }

    fn withdraw(&self, id: &str) {
        let _ = self.requests.send(Request::Withdraw(id.to_owned()));
    }

    fn replace(&self, toast: &Toast) {
        let _ = self.requests.send(Request::Replace(Box::new(toast.clone())));
    }

    fn shows_pictures(&self) -> bool {
        true
    }
}

/// What the notification server can do, as far as the app cares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Capabilities {
    /// Shows actions: buttons, or a menu.
    actions: bool,
    /// Turns the `inline-reply` action into a text box, answering with `NotificationReplied`.
    inline_reply: bool,
    /// Reads the body as markup.
    body_markup: bool,
    /// Takes a notification off the screen when the app closes it (`CloseNotification`). One
    /// that doesn't keeps it up until it times out, so a notification replacing it updates it
    /// in place rather than closing it and showing another beside it.
    closes_shown: bool,
}

/// The server (`GetServerInformation`'s name) that lists inline replies whether or not its
/// reply box is on (off by default): its notifications keep Reply buttons.
const LISTS_REPLIES_UNSHOWN: &str = "SwayNotificationCenter";

/// The server (`GetServerInformation`'s name) whose cards stay on screen when the app closes
/// them: Omarchy's shell keeps a visible card's words after its sender withdraws it.
const KEEPS_CLOSED_SHOWN: &str = "quickshell";

impl Capabilities {
    fn of(listed: &[String], server: &str) -> Self {
        let has = |name: &str| listed.iter().any(|listed| listed == name);
        Self {
            actions: has("actions"),
            inline_reply: has("inline-reply") && server != LISTS_REPLIES_UNSHOWN,
            body_markup: has("body-markup"),
            closes_shown: server != KEEPS_CLOSED_SHOWN,
        }
    }
}

/// A connection, and what its server can do.
struct Bus {
    connection: zbus::Connection,
    capabilities: Capabilities,
    /// The service's owner (its unique bus name) when connected: a daemon restarted since gives
    /// its own ids, so the ones remembered name other notifications.
    owner: Option<String>,
}

/// Who owns the notification service now, if anyone.
fn owner(connection: &zbus::Connection) -> Option<String> {
    block_on(async {
        let reply = connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetNameOwner",
                &(SERVICE,),
            )
            .await?;
        reply.body().deserialize::<String>()
    })
    .ok()
}

/// Whether the server connected to (`then`) still serves: another owner now (a restarted daemon)
/// or none means the ids remembered are another server's.
fn same_server(then: Option<&str>, now: Option<&str>) -> bool {
    then.is_some() && then == now
}

/// Lets go of the connection to a server that went (restarted), with what it showed: its ids
/// would name a new server's notifications, another app's among them.
fn drop_stale(bus: &mut Option<Bus>, shown: &Mutex<Shown>) {
    let stale = bus.as_ref().is_some_and(|bus| !same_server(bus.owner.as_deref(), owner(&bus.connection).as_deref()));
    if stale {
        if let Some(bus) = bus.take() {
            drop(block_on(bus.connection.close()));
        }
        if let Ok(mut shown) = shown.lock() {
            *shown = Shown::default();
        }
    }
}

/// The action labels, worded per toast in the language chosen by then.
pub(super) struct Labels {
    open: &'static str,
    reply: &'static str,
    reply_thread: &'static str,
    reply_placeholder: &'static str,
    answer: &'static str,
    answer_video: &'static str,
    decline: &'static str,
}

impl Labels {
    fn now() -> Self {
        use crate::i18n::t;
        Self {
            open: t!("attachment.open"),
            reply: t!("notify.reply"),
            reply_thread: t!("notify.reply_thread"),
            reply_placeholder: t!("notify.reply_placeholder"),
            answer: t!("call.answer"),
            answer_video: t!("call.answer_video"),
            decline: t!("call.decline"),
        }
    }
}

/// A picture as the `image-data` hint carries it: RGBA rows, 8 bits a channel.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Picture {
    side: u32,
    rgba: Vec<u8>,
}

/// `bytes` (PNG or JPEG) as a round picture `size` pixels on a side at most: its middle square,
/// scaled down, with the corners transparent. `None` when it can't be read.
pub(super) fn round_picture(bytes: &[u8], size: u32) -> Option<Picture> {
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let side = image.width().min(image.height());
    if side == 0 {
        return None;
    }
    let (x, y) = ((image.width() - side) / 2, (image.height() - side) / 2);
    let square = image::imageops::crop_imm(&image, x, y, side, side).to_image();
    let mut square = match side > size {
        true => image::imageops::resize(&square, size, size, image::imageops::FilterType::Triangle),
        false => square,
    };
    let radius = square.width() as f32 / 2.0;
    for (x, y, pixel) in square.enumerate_pixels_mut() {
        let (dx, dy) = (x as f32 + 0.5 - radius, y as f32 + 0.5 - radius);
        // A pixel straddling the edge keeps the part of it inside, so the edge is smooth.
        let inside = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        pixel[3] = (f32::from(pixel[3]) * inside).round() as u8;
    }
    Some(Picture { side: square.width(), rgba: square.into_raw() })
}

/// Shows each toast posted and withdraws those asked, until the notifier goes; `act` does what
/// the user chose on one (with the activation token the server sent, if any).
pub(super) fn serve(
    queue: std::sync::mpsc::Receiver<Request>,
    act: impl Fn(ToastTarget, ToastAction, Option<String>) + Send + Sync + 'static,
) {
    let (shown, act) = (Arc::new(Mutex::new(Shown::default())), Arc::new(act));
    let mut bus: Option<Bus> = None;
    for request in queue {
        drop_stale(&mut bus, &shown);
        match request {
            Request::Post(toast) => post(&mut bus, &shown, &act, *toast),
            Request::Withdraw(key) => withdraw(bus.as_ref(), &shown, &key),
            Request::Replace(toast) => {
                // Where the old one would stay up, posting the toast with its id updates it.
                if bus.as_ref().is_none_or(|bus| bus.capabilities.closes_shown) {
                    withdraw(bus.as_ref(), &shown, &toast.id);
                }
                post(&mut bus, &shown, &act, *toast);
            }
        }
    }
}

/// Shows `toast`, connecting first if needed; one whose id shows already takes its place.
fn post(
    bus: &mut Option<Bus>,
    shown: &Arc<Mutex<Shown>>,
    act: &Arc<impl Fn(ToastTarget, ToastAction, Option<String>) + Send + Sync + 'static>,
    toast: Toast,
) {
    let labels = Labels::now();
    // Decoded here, off the UI thread.
    let picture = toast.picture.as_deref().and_then(|bytes| round_picture(bytes, PICTURE_SIZE));
    // A toast posted again (a call ringing anew) takes its old one's place.
    let replaces = shown.lock().ok().and_then(|shown| shown.server_id(&toast.id)).unwrap_or(0);
    let id = deliver(
        bus,
        || connect(shown, act),
        |bus| block_on(show(bus, &toast, &labels, replaces, picture.as_ref())),
        // The server answering with an error (Plasma turning down a repeat of the
        // last notification) still serves the notifications it shows.
        |error| matches!(error, zbus::Error::MethodError(..)),
        // Closing ends the listener's stream, so its thread goes with the connection.
        |bus| drop(block_on(bus.connection.close())),
    );
    if let Some(id) = id
        && let Ok(mut shown) = shown.lock()
    {
        shown.remember(id, toast.id, toast.target);
    }
}

/// Closes the notification of the toast `key`, if it shows.
fn withdraw(bus: Option<&Bus>, shown: &Mutex<Shown>, key: &str) {
    let id = shown.lock().ok().and_then(|mut shown| shown.forget(key));
    if let (Some(id), Some(bus)) = (id, bus) {
        let _ = block_on(bus.connection.call_method(Some(SERVICE), PATH, Some(SERVICE), "CloseNotification", &(id,)));
    }
}

/// Connects, asks what the server can do, and hears the service's signals on a thread of its
/// own until the connection closes.
fn connect(
    shown: &Arc<Mutex<Shown>>,
    act: &Arc<impl Fn(ToastTarget, ToastAction, Option<String>) + Send + Sync + 'static>,
) -> Option<Bus> {
    let connection = block_on(zbus::Connection::session()).ok()?;
    // A server that can't say offers the plainest notifications. Asking starts one that starts
    // on demand, so it has an owner below.
    let listed: Vec<String> = block_on(async {
        connection.call_method(Some(SERVICE), PATH, Some(SERVICE), "GetCapabilities", &()).await?.body().deserialize()
    })
    .unwrap_or_else(|_: zbus::Error| Vec::new());
    let server: String = block_on(async {
        let (name, _vendor, _version, _spec): (String, String, String, String) = connection
            .call_method(Some(SERVICE), PATH, Some(SERVICE), "GetServerInformation", &())
            .await?
            .body()
            .deserialize()?;
        zbus::Result::Ok(name)
    })
    .unwrap_or_default();
    // Clicks are heard from this server alone: one started in its place numbers its own
    // notifications, which the ids remembered would take for the app's.
    let owner = owner(&connection);
    let signals = block_on(async {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(owner.as_deref().unwrap_or(SERVICE))
            .interface(SERVICE)
            .path(PATH)
            .build()?;
        zbus::MessageStream::for_match_rule(rule, &connection, None).await
    })
    .ok()?;
    let (act, shown) = (Arc::clone(act), Arc::clone(shown));
    let _ = std::thread::Builder::new()
        .name("notification-clicks".into())
        .spawn(move || block_on(hear(signals, &shown, |target, action, token| act(target, action, token))));
    Some(Bus { connection, capabilities: Capabilities::of(&listed, &server), owner })
}

/// Does what the user chose on each notification, and forgets those closed, until `signals`
/// ends. A message that can't be read is skipped: one bad message doesn't end the clicks.
pub(super) async fn hear(
    mut signals: impl Stream<Item = zbus::Result<zbus::Message>> + Unpin,
    shown: &Mutex<Shown>,
    act: impl Fn(ToastTarget, ToastAction, Option<String>),
) {
    while let Some(message) = signals.next().await {
        let Ok(message) = message else { continue };
        let header = message.header();
        let body = message.body();
        let (id, action) = match header.member().map(|member| member.as_str()) {
            Some("ActionInvoked") => {
                let Ok((id, key)) = body.deserialize::<(u32, String)>() else { continue };
                // An action the app never offered leaves the notification be.
                let Some(action) = clicked(Some(&key), |_| None) else { continue };
                (id, Some(action))
            }
            Some("NotificationReplied") => {
                let Ok((id, text)) = body.deserialize::<(u32, String)>() else { continue };
                (id, Some(ToastAction::Reply { text }))
            }
            Some("ActivationToken") => {
                if let Ok((id, token)) = body.deserialize::<(u32, String)>()
                    && let Ok(mut shown) = shown.lock()
                {
                    shown.set_token(id, token);
                }
                continue;
            }
            Some("NotificationClosed") => {
                let Ok((id, _)) = body.deserialize::<(u32, u32)>() else { continue };
                (id, None)
            }
            _ => continue,
        };
        let toast = shown.lock().ok().and_then(|mut shown| shown.take(id));
        if let (Some(toast), Some(action)) = (toast, action) {
            act(toast.target, action, toast.token);
        }
    }
}

/// The actions `kind` offers, as `Notify` takes them: id and label in turn. Always the default
/// one (a click opens the room); for a message, a reply box where the server has them, else
/// Reply buttons; for a call, answer (with video too for a video call) and decline.
pub(super) fn actions(kind: &ToastKind, capabilities: Capabilities, labels: &Labels) -> Vec<&'static str> {
    let mut actions = vec![ids::DEFAULT, labels.open];
    if !capabilities.actions {
        return actions;
    }
    match kind {
        ToastKind::Message { thread_root, .. } => {
            let reply = if capabilities.inline_reply { INLINE_REPLY } else { ids::REPLY };
            actions.extend([reply, labels.reply]);
            if thread_root.is_none() {
                actions.extend([ids::THREAD, labels.reply_thread]);
            }
        }
        ToastKind::Call { video } => {
            actions.extend([ids::ANSWER, labels.answer]);
            if *video {
                actions.extend([ids::ANSWER_VIDEO, labels.answer_video]);
            }
            actions.extend([ids::DECLINE, labels.decline]);
        }
    }
    actions
}

/// `Notify`'s hints for `toast`: what it is (a call is critical, so it stays until answered or
/// withdrawn), the app's desktop entry, the reply box's placeholder, and the picture.
pub(super) fn hints<'a>(
    kind: &ToastKind,
    capabilities: Capabilities,
    labels: &Labels,
    picture: Option<&'a Picture>,
) -> HashMap<&'static str, zbus::Variant<'a>> {
    let mut hints = HashMap::new();
    hints.insert("desktop-entry", zbus::Variant::from(crate::APP_ID));
    let (category, urgency) = match kind {
        ToastKind::Message { .. } => ("im.received", 1u8),
        ToastKind::Call { .. } => ("call.incoming", 2u8),
    };
    hints.insert("category", zbus::Variant::from(category));
    hints.insert("urgency", zbus::Variant::from(urgency));
    if capabilities.inline_reply && matches!(kind, ToastKind::Message { .. }) {
        hints.insert("x-kde-reply-placeholder-text", zbus::Variant::from(labels.reply_placeholder));
    }
    if let Some(picture) = picture {
        let side = i32::try_from(picture.side).unwrap_or(0);
        // Width, height, row stride, alpha, bits per sample, channels, the pixels.
        let data = (side, side, side * 4, true, 8i32, 4i32, picture.rgba.as_slice());
        hints.insert("image-data", zbus::Variant::from(data));
    }
    hints
}

/// The body as the server reads it: escaped where it reads markup, so `<` stays a `<`.
fn body_text(body: &str, capabilities: Capabilities) -> Cow<'_, str> {
    if !capabilities.body_markup || !body.contains(['&', '<', '>']) {
        return Cow::Borrowed(body);
    }
    Cow::Owned(body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"))
}

/// `Notify`'s arguments for `toast`: app name, the id it replaces (0 for none), icon, summary,
/// body, actions, hints, and the server's own timeout.
pub(super) fn notify<'a>(
    toast: &'a Toast,
    capabilities: Capabilities,
    labels: &Labels,
    replaces: u32,
    picture: Option<&'a Picture>,
) -> impl serde::Serialize + zbus::DynamicType + 'a {
    let actions = actions(&toast.target.kind, capabilities, labels);
    let hints = hints(&toast.target.kind, capabilities, labels, picture);
    let body = body_text(&toast.body, capabilities);
    ("Better Matrix", replaces, "", &toast.title, body, actions, hints, -1i32)
}

/// Shows `toast`; the service's id for it.
async fn show(
    bus: &Bus,
    toast: &Toast,
    labels: &Labels,
    replaces: u32,
    picture: Option<&Picture>,
) -> zbus::Result<u32> {
    let arguments = notify(toast, bus.capabilities, labels, replaces, picture);
    bus.connection.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &arguments).await?.body().deserialize()
}

/// Shows something over `bus`, connecting first when there is none. A show that failed on the
/// way lets go of the connection (`close`), so the next one connects anew rather than failing on
/// a dead bus; one the server `refused` keeps it, with the clicks it brings on what showed.
fn deliver<C, T, E>(
    bus: &mut Option<C>,
    connect: impl FnOnce() -> Option<C>,
    show: impl FnOnce(&C) -> Result<T, E>,
    refused: impl FnOnce(&E) -> bool,
    close: impl FnOnce(C),
) -> Option<T> {
    if bus.is_none() {
        *bus = connect();
    }
    let shown = show(bus.as_ref()?);
    if shown.as_ref().is_err_and(|error| !refused(error))
        && let Some(connection) = bus.take()
    {
        close(connection);
    }
    shown.ok()
}

/// The notifications still on screen or in the history, by the id the notification service
/// gave them: what an action on one acts on. Past [`Shown::MAX`], the oldest are forgotten.
#[derive(Debug, Default)]
pub(super) struct Shown(std::collections::VecDeque<ShownToast>);

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ShownToast {
    id: u32,
    /// The toast's own id ([`Toast::id`]), which a withdrawal names.
    key: String,
    target: ToastTarget,
    token: Option<String>,
}

impl Shown {
    const MAX: usize = 256;

    fn remember(&mut self, id: u32, key: String, target: ToastTarget) {
        self.0.retain(|shown| shown.id != id && shown.key != key);
        if self.0.len() >= Self::MAX {
            self.0.pop_front();
        }
        self.0.push_back(ShownToast { id, key, target, token: None });
    }

    fn set_token(&mut self, id: u32, token: String) {
        if let Some(toast) = self.0.iter_mut().find(|shown| shown.id == id) {
            toast.token = (!token.is_empty()).then_some(token);
        }
    }

    /// The service's id for the toast `key`, while it shows.
    fn server_id(&self, key: &str) -> Option<u32> {
        self.0.iter().find(|shown| shown.key == key).map(|shown| shown.id)
    }

    /// The notification was acted on or closed.
    fn take(&mut self, id: u32) -> Option<ShownToast> {
        let at = self.0.iter().position(|shown| shown.id == id)?;
        self.0.remove(at)
    }

    /// The toast `key` is withdrawn: the service's id to close.
    fn forget(&mut self, key: &str) -> Option<u32> {
        let at = self.0.iter().position(|shown| shown.key == key)?;
        self.0.remove(at).map(|shown| shown.id)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_restarted_notification_server_should_not_be_taken_for_the_one_connected_to() {
        use super::same_server;
        assert!(same_server(Some(":1.20"), Some(":1.20")));
        assert!(!same_server(Some(":1.20"), Some(":1.88")));
        assert!(!same_server(Some(":1.20"), None));
        assert!(!same_server(None, None));
    }

    use std::sync::Mutex;

    use super::*;

    fn target(room_id: &str, kind: ToastKind) -> ToastTarget {
        ToastTarget { account: "@me:example.org".into(), room_id: room_id.into(), kind }
    }

    fn message(room_id: &str) -> ToastTarget {
        target(room_id, ToastKind::Message { event_id: "$event".into(), thread_root: None })
    }

    fn labels() -> Labels {
        Labels {
            open: "Open",
            reply: "Reply",
            reply_thread: "Reply in thread",
            reply_placeholder: "Write a reply…",
            answer: "Answer",
            answer_video: "Answer with video",
            decline: "Decline",
        }
    }

    fn toast(kind: ToastKind) -> Toast {
        Toast {
            id: "$event".into(),
            title: "Alice".into(),
            body: "hi".into(),
            picture: None,
            target: target("!room:example.org", kind),
        }
    }

    const GNOME: Capabilities =
        Capabilities { actions: true, inline_reply: false, body_markup: true, closes_shown: true };
    const PLASMA: Capabilities =
        Capabilities { actions: true, inline_reply: true, body_markup: true, closes_shown: true };

    #[test]
    fn a_failed_show_should_let_go_of_the_connection() {
        let (mut bus, mut closed) = (None, Vec::new());
        let shown =
            deliver(&mut bus, || Some(1), |_| Err::<u32, ()>(()), |_| false, |connection| closed.push(connection));
        assert_eq!((shown, bus, closed), (None, None, vec![1]));
    }

    #[test]
    fn a_show_the_server_refused_should_keep_the_connection() {
        let (mut bus, mut closed) = (None, Vec::new());
        let shown =
            deliver(&mut bus, || Some(1), |_| Err::<u32, ()>(()), |_| true, |connection| closed.push(connection));
        assert_eq!((shown, bus, closed), (None, Some(1), vec![]));
    }

    #[test]
    fn the_show_after_a_failed_one_should_connect_again() {
        let (mut bus, mut connects) = (None, 0);
        deliver(&mut bus, || Some(1), |_| Err::<u32, ()>(()), |_| false, drop);
        let shown = deliver(
            &mut bus,
            || {
                connects += 1;
                Some(2)
            },
            |connection| Ok::<u32, ()>(*connection),
            |_| false,
            drop,
        );
        assert_eq!((shown, connects), (Some(2), 1));
    }

    #[test]
    fn a_shown_notification_should_keep_its_connection() {
        let mut bus = None;
        deliver(&mut bus, || Some(1), |_| Ok::<u32, ()>(7), |_| false, drop);
        let shown = deliver(&mut bus, || Some(2), |connection| Ok::<u32, ()>(*connection), |_| false, drop);
        assert_eq!(shown, Some(1));
    }

    #[test]
    fn a_clicked_notification_should_give_its_room_once() {
        let mut shown = Shown::default();
        shown.remember(7, "$event".into(), message("!room:example.org"));
        let first = shown.take(7).map(|toast| toast.target.room_id);
        assert_eq!((first, shown.take(7)), (Some("!room:example.org".into()), None));
    }

    #[test]
    fn notifications_past_the_bound_should_forget_the_oldest() {
        let mut shown = Shown::default();
        for id in 0..=Shown::MAX as u32 {
            shown.remember(id, format!("${id}"), message(&format!("!{id}:example.org")));
        }
        assert_eq!((shown.0.len(), shown.take(0), shown.take(1).is_some()), (Shown::MAX, None, true));
    }

    #[test]
    fn a_withdrawn_toast_should_give_the_id_to_close_once() {
        let mut shown = Shown::default();
        shown.remember(7, "ring".into(), target("!room:example.org", ToastKind::Call { video: false }));
        assert_eq!((shown.forget("ring"), shown.forget("ring")), (Some(7), None));
    }

    #[test]
    fn a_toast_posted_again_should_replace_its_old_notification() {
        let mut shown = Shown::default();
        shown.remember(7, "ring".into(), message("!room:example.org"));
        shown.remember(8, "ring".into(), message("!room:example.org"));
        assert_eq!((shown.server_id("ring"), shown.0.len()), (Some(8), 1));
    }

    #[test]
    fn a_notification_should_carry_the_arguments_the_service_expects() {
        let toast = toast(ToastKind::Message { event_id: "$event".into(), thread_root: None });
        let picture = Picture { side: 2, rgba: vec![0; 16] };
        let message = zbus::Message::method_call("/org/freedesktop/Notifications", "Notify").build(&notify(
            &toast,
            PLASMA,
            &labels(),
            0,
            Some(&picture),
        ));
        let signature = message.map(|message| message.body().signature().to_string());
        // The body as one struct: `susssasa{sv}i` on the wire.
        assert_eq!(signature.ok().as_deref(), Some("(susssasa{sv}i)"));
    }

    #[test]
    fn a_picture_should_go_as_the_image_data_the_spec_describes() {
        let picture = Picture { side: 2, rgba: vec![0; 16] };
        let hints = hints(&ToastKind::Call { video: false }, GNOME, &labels(), Some(&picture));
        let signature = hints.get("image-data").map(|data| data.value_signature().to_string());
        assert_eq!(signature.as_deref(), Some("(iiibiiay)"));
    }

    #[test]
    fn a_server_without_actions_should_get_only_the_click() {
        let kind = ToastKind::Message { event_id: "$event".into(), thread_root: None };
        assert_eq!(actions(&kind, Capabilities::default(), &labels()), ["default", "Open"]);
    }

    #[test]
    fn a_server_without_reply_boxes_should_get_reply_buttons() {
        let kind = ToastKind::Message { event_id: "$event".into(), thread_root: None };
        assert_eq!(
            actions(&kind, GNOME, &labels()),
            ["default", "Open", "reply", "Reply", "thread", "Reply in thread"]
        );
    }

    #[test]
    fn a_server_with_reply_boxes_should_get_one_with_its_placeholder() {
        let kind = ToastKind::Message { event_id: "$event".into(), thread_root: None };
        let hints = hints(&kind, PLASMA, &labels(), None);
        assert_eq!(actions(&kind, PLASMA, &labels())[2..4], ["inline-reply", "Reply"]);
        assert!(hints.contains_key("x-kde-reply-placeholder-text"));
    }

    #[test]
    fn a_message_in_a_thread_should_not_offer_another_thread() {
        let kind = ToastKind::Message { event_id: "$event".into(), thread_root: Some("$root".into()) };
        assert!(!actions(&kind, GNOME, &labels()).contains(&"thread"));
    }

    #[test]
    fn a_video_call_should_offer_answer_answer_with_video_and_decline() {
        assert_eq!(
            actions(&ToastKind::Call { video: true }, GNOME, &labels())[2..],
            ["answer", "Answer", "answer-video", "Answer with video", "decline", "Decline"]
        );
    }

    #[test]
    fn a_call_should_be_critical_and_say_it_is_one() {
        let hints = hints(&ToastKind::Call { video: false }, GNOME, &labels(), None);
        let urgency = hints.get("urgency").and_then(|urgency| u8::try_from(urgency).ok());
        let category = hints.get("category").and_then(|category| <&str>::try_from(category).ok());
        assert_eq!((urgency, category), (Some(2), Some("call.incoming")));
    }

    #[test]
    fn a_message_should_name_the_app_and_say_it_is_a_message() {
        let kind = ToastKind::Message { event_id: "$event".into(), thread_root: None };
        let hints = hints(&kind, GNOME, &labels(), None);
        let text = |key| hints.get(key).and_then(|value| <&str>::try_from(value).ok());
        assert_eq!((text("desktop-entry"), text("category")), (Some(crate::APP_ID), Some("im.received")));
    }

    #[test]
    fn a_body_read_as_markup_should_be_escaped() {
        assert_eq!(body_text("a <b> & c", GNOME), "a &lt;b&gt; &amp; c");
        assert_eq!(body_text("a <b>", Capabilities::default()), "a <b>");
    }

    #[test]
    fn the_capabilities_listed_should_be_read() {
        let listed = ["actions", "body", "inline-reply"].map(String::from);
        assert_eq!(
            Capabilities::of(&listed, "Plasma"),
            Capabilities { actions: true, inline_reply: true, body_markup: false, closes_shown: true }
        );
    }

    #[test]
    fn omarchys_shell_should_have_its_notifications_updated_in_place() {
        let listed = ["actions", "body", "persistence"].map(String::from);
        assert!(!Capabilities::of(&listed, "quickshell").closes_shown);
        assert!(Capabilities::of(&listed, "gnome-shell").closes_shown);
    }

    #[test]
    fn swaync_should_keep_reply_buttons_since_its_reply_box_is_off_by_default() {
        let listed = ["actions", "body", "inline-reply"].map(String::from);
        assert!(!Capabilities::of(&listed, "SwayNotificationCenter").inline_reply);
    }

    #[test]
    fn a_picture_should_be_cropped_square_and_round() {
        let mut png = Vec::new();
        let wide = image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 10, 10, 255]));
        let written = wide.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
        let picture = written.ok().and_then(|()| round_picture(&png, PICTURE_SIZE)).expect("a picture");
        let alpha = |x: u32, y: u32| picture.rgba[((y * picture.side + x) * 4 + 3) as usize];
        let middle = PICTURE_SIZE / 2;
        assert_eq!((picture.side, alpha(0, 0), alpha(middle, middle)), (PICTURE_SIZE, 0, 255));
    }

    #[test]
    fn bytes_that_are_no_picture_should_give_none() {
        assert_eq!(round_picture(b"not a picture", PICTURE_SIZE), None);
    }

    /// The service's signal `member` with `body`, as the listener hears it.
    fn signal<B: serde::Serialize + zbus::DynamicType>(member: &str, body: &B) -> zbus::Result<zbus::Message> {
        zbus::Message::signal("/org/freedesktop/Notifications", "org.freedesktop.Notifications", member).build(body)
    }

    /// What `hear` does with `signals`, for notifications `shown`.
    fn heard(shown: Shown, signals: Vec<zbus::Result<zbus::Message>>) -> Vec<(String, ToastAction, Option<String>)> {
        let acted = std::cell::RefCell::new(Vec::new());
        block_on(hear(futures_lite::stream::iter(signals), &Mutex::new(shown), |target, action, token| {
            acted.borrow_mut().push((target.room_id, action, token));
        }));
        acted.into_inner()
    }

    #[test]
    fn a_bad_message_should_not_stop_hearing_clicks() {
        let mut shown = Shown::default();
        shown.remember(7, "$event".into(), message("!room:example.org"));
        let broken = Err(zbus::Error::Failure("unreadable".into()));
        let acted = heard(shown, vec![broken, signal("ActionInvoked", &(7u32, "default"))]);
        assert_eq!(acted, [("!room:example.org".to_owned(), ToastAction::Open, None)]);
    }

    #[test]
    fn a_notification_click_should_take_its_own_activation_token() {
        let mut shown = Shown::default();
        shown.remember(7, "$a".into(), message("!room:example.org"));
        shown.remember(8, "$b".into(), message("!other:example.org"));
        let acted = heard(
            shown,
            vec![
                signal("ActivationToken", &(7u32, "activation")),
                signal("ActionInvoked", &(8u32, "default")),
                signal("ActionInvoked", &(7u32, "default")),
            ],
        );
        assert_eq!(
            acted,
            [
                ("!other:example.org".into(), ToastAction::Open, None),
                ("!room:example.org".into(), ToastAction::Open, Some("activation".into())),
            ]
        );
    }

    #[test]
    fn the_reply_buttons_should_open_the_composer() {
        let mut shown = Shown::default();
        shown.remember(7, "$a".into(), message("!room:example.org"));
        shown.remember(8, "$b".into(), message("!room:example.org"));
        let acted =
            heard(shown, vec![signal("ActionInvoked", &(7u32, "reply")), signal("ActionInvoked", &(8u32, "thread"))]);
        let actions: Vec<ToastAction> = acted.into_iter().map(|(_, action, _)| action).collect();
        assert_eq!(actions, [ToastAction::ComposeReply, ToastAction::ComposeInThread]);
    }

    #[test]
    fn an_inline_reply_should_send_its_words() {
        let mut shown = Shown::default();
        shown.remember(7, "$a".into(), message("!room:example.org"));
        // Plasma names the action before it hands over the words: the notification waits for them.
        let acted = heard(
            shown,
            vec![signal("ActionInvoked", &(7u32, "inline-reply")), signal("NotificationReplied", &(7u32, "on my way"))],
        );
        assert_eq!(acted, [("!room:example.org".into(), ToastAction::Reply { text: "on my way".into() }, None)]);
    }

    #[test]
    fn the_call_buttons_should_answer_and_decline() {
        let mut shown = Shown::default();
        let call = |room: &str| target(room, ToastKind::Call { video: true });
        shown.remember(7, "ring-a".into(), call("!a:example.org"));
        shown.remember(8, "ring-b".into(), call("!b:example.org"));
        let acted = heard(
            shown,
            vec![signal("ActionInvoked", &(7u32, "answer-video")), signal("ActionInvoked", &(8u32, "decline"))],
        );
        let actions: Vec<ToastAction> = acted.into_iter().map(|(_, action, _)| action).collect();
        assert_eq!(actions, [ToastAction::Answer { video: true }, ToastAction::Decline]);
    }

    #[test]
    fn a_closed_notification_should_be_forgotten_without_acting() {
        let mut shown = Shown::default();
        shown.remember(7, "$a".into(), message("!room:example.org"));
        let acted = heard(
            shown,
            vec![signal("NotificationClosed", &(7u32, 2u32)), signal("ActionInvoked", &(7u32, "default"))],
        );
        assert!(acted.is_empty());
    }
}
