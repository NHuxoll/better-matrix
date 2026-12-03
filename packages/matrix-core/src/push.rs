//! Push notifications: this device's pusher on each account, and turning one push into what to
//! show.
//!
//! The homeserver sends the app's push gateway (`packages/push-gateway`) only the room and
//! event IDs of what notified (`event_id_only`), and the gateway hands them to Expo's push
//! service, which delivers through FCM or APNs. Several accounts share the device's one token,
//! so every pusher's `default_payload` carries its account, which the gateway copies into each
//! push. The device then fetches and decrypts the event itself, with the
//! account's own store: through the running engine ([`Command::FetchNotification`]), or, while
//! the app isn't running, without it ([`fetch_without_engine`]: iOS's Notification Service
//! Extension, Android's headless push task). ADR 0010 records the design.
//!
//! [`Command::FetchNotification`]: crate::Command::FetchNotification

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::events::poll::unstable_start::SyncUnstablePollStartEvent;
use matrix_sdk::ruma::events::room::message::SyncRoomMessageEvent;
use matrix_sdk::ruma::events::sticker::SyncStickerEvent;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};
use matrix_sdk::ruma::{EventId, RoomId};
use matrix_sdk_ui::notification_client::{
    NotificationClient, NotificationEvent, NotificationItem, NotificationProcessSetup, NotificationStatus,
    RawNotificationEvent,
};
use serde_json::{Map, Value};

use crate::Error;
use crate::model::{
    AccountId, FetchedPush, MediaRef, MediaSize, Notification, NotificationKind, Person, PushCall, PushContent,
    PushTarget, Pusher,
};
use crate::secrets::SecretStore;

/// The key of `default_payload` that names the account a push is for.
pub const ACCOUNT_KEY: &str = "account";

/// How long a push handled without the engine may take: iOS gives a Notification Service
/// Extension about 30 seconds, and the generic text must still go out after it.
const WITHOUT_ENGINE: Duration = Duration::from_secs(22);

/// The pusher the homeserver keeps for `pusher` on `account`.
pub(crate) fn pusher(
    account: &AccountId,
    pusher: &Pusher,
) -> Result<matrix_sdk::ruma::api::client::push::Pusher, Error> {
    use matrix_sdk::ruma::api::client::push::{PusherIds, PusherInit, PusherKind};
    use matrix_sdk::ruma::push::{HttpPusherData, PushFormat};

    let mut data = HttpPusherData::new(pusher.gateway_url.clone());
    data.format = Some(PushFormat::EventIdOnly);
    data.data.insert("default_payload".to_owned(), Value::Object(default_payload(account, pusher.payload.as_deref())?));
    Ok(PusherInit {
        ids: PusherIds::new(pusher.push_key.clone(), pusher.app_id.clone()),
        kind: PusherKind::Http(data),
        app_display_name: pusher.app_display_name.clone(),
        device_display_name: pusher.device_display_name.clone(),
        profile_tag: None,
        lang: pusher.lang.clone(),
    }
    .into())
}

/// What the gateway puts in every push for this pusher: the app's extra JSON object, and the
/// account.
pub(crate) fn default_payload(account: &AccountId, extra: Option<&str>) -> Result<Map<String, Value>, Error> {
    let mut payload = match extra {
        None => Map::new(),
        Some(json) => match serde_json::from_str(json) {
            Ok(Value::Object(object)) => object,
            Ok(_) => return Err(Error::Push("the pusher's payload must be a JSON object".into())),
            Err(error) => return Err(Error::Push(format!("the pusher's payload isn't JSON: {error}"))),
        },
    };
    payload.insert(ACCOUNT_KEY.to_owned(), Value::String(account.to_string()));
    Ok(payload)
}

impl PushTarget {
    /// The target of a push as the device receives it. The gateway sends the pusher's
    /// `default_payload` (with the account), `room_id`, `event_id` and `unread` as the push's
    /// data; Expo's push service delivers that data under `body` (an object in APNs payloads, a
    /// JSON string in FCM's), and Android's task hands it over as `dataString` too. Counts may be
    /// numbers or strings. `None` when it names no event (a badge-only push, someone else's).
    pub fn parse(payload: &Value) -> Option<Self> {
        let data = data_of(payload)?;
        let text = |key: &str| data.get(key)?.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let count = |key: &str| match data.get(key)? {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        };
        Some(Self {
            account: AccountId::new(text(ACCOUNT_KEY)?),
            room_id: text("room_id")?,
            event_id: text("event_id")?,
            unread: count("unread").or_else(|| count("unread_count")),
        })
    }
}

/// The object holding a push's data: the payload itself, or what Expo nested in it.
fn data_of(payload: &Value) -> Option<std::borrow::Cow<'_, Map<String, Value>>> {
    use std::borrow::Cow;
    let object = payload.as_object()?;
    if object.contains_key(ACCOUNT_KEY) {
        return Some(Cow::Borrowed(object));
    }
    for key in ["body", "dataString"] {
        match object.get(key) {
            Some(Value::Object(nested)) => return Some(Cow::Borrowed(nested)),
            Some(Value::String(json)) => {
                if let Ok(Value::Object(nested)) = serde_json::from_str(json) {
                    return Some(Cow::Owned(nested));
                }
            }
            _ => {}
        }
    }
    None
}

/// What `event_id` in `room_id` should show, fetched and decrypted with `client`'s store.
/// Anything that can't be read shows as [`PushContent::Hidden`] rather than failing: a push
/// always says something unless the event really doesn't notify.
pub(crate) async fn fetch(
    client: &Client,
    account: &AccountId,
    room_id: &str,
    event_id: &str,
) -> Result<PushContent, Error> {
    let (room, event) = (RoomId::parse(room_id)?, EventId::parse(event_id)?);
    let hidden = || PushContent::Hidden {
        account: account.clone(),
        room_id: room_id.to_owned(),
        room_name: client.get_room(&room).and_then(|room| room.cached_display_name()).map(|name| name.to_string()),
        event_id: event_id.to_owned(),
    };
    // Fetching a push is no sign of the user: its syncs mark no one present, whatever the status
    // (`crate::status`). This sets the default for the syncs the SDK makes itself; the engine's
    // own sync says its presence each time.
    let _ = client.set_presence(matrix_sdk::ruma::presence::PresenceState::Offline, None, false).await;
    // Multiple processes: the engine's own sync or another process may run beside it, so its
    // writes to the crypto store go through the SDK's cross-process lock.
    let notifications = match NotificationClient::new(client.clone(), NotificationProcessSetup::MultipleProcesses).await
    {
        Ok(notifications) => notifications,
        Err(error) => {
            eprintln!("matrix-core: could not start fetching a push: {error}");
            return Ok(hidden());
        }
    };
    // Sliding sync first (it also brings invites); servers without it answer through
    // `/context`.
    let status = match notifications.get_notification_with_sliding_sync(&room, &event).await {
        Ok(NotificationStatus::EventNotFound) | Err(_) => {
            notifications.get_notification_with_context(&room, &event).await
        }
        found => found,
    };
    let content = match status {
        Ok(NotificationStatus::Event(item))
            if matches!(item.event, NotificationEvent::Invite(_))
                && crate::safety::hides_invite_from(client, item.event.sender()).await =>
        {
            PushContent::Nothing
        }
        Ok(NotificationStatus::Event(item)) => {
            let one_to_one = notifications.get_room(&room).or_else(|| client.get_room(&room)).as_ref().map_or(
                item.is_direct_message_room && item.joined_members_count == 2,
                crate::convert::one_to_one_direct_chat,
            );
            let me = client.user_id().map(ToString::to_string).unwrap_or_default();
            content_of(account, room_id, event_id, one_to_one, &me, crate::engine::now_ms(), *item)
        }
        Ok(NotificationStatus::EventFilteredOut | NotificationStatus::EventRedacted) => PushContent::Nothing,
        Ok(NotificationStatus::EventNotFound) => hidden(),
        Err(error) => {
            eprintln!("matrix-core: could not fetch a push's event: {error}");
            hidden()
        }
    };
    // An invitation whose event couldn't be read is still known by its room.
    let invited = || notifications.get_room(&room).or_else(|| client.get_room(&room));
    if matches!(content, PushContent::Hidden { .. }) && crate::safety::hides_invitation(client, invited()).await {
        return Ok(PushContent::Nothing);
    }
    Ok(content)
}

/// What a fetched notification shows; `me` is the account's user ID, `now` the time in
/// milliseconds since the epoch (a ring already over doesn't ring).
fn content_of(
    account: &AccountId,
    room_id: &str,
    event_id: &str,
    one_to_one: bool,
    me: &str,
    now: u64,
    item: NotificationItem,
) -> PushContent {
    let sender_name = item.sender_display_name.clone().unwrap_or_else(|| item.event.sender().to_string());
    let sender_id = item.event.sender().to_string();
    let sender_avatar =
        item.sender_avatar_url.as_deref().map(matrix_sdk::ruma::OwnedMxcUri::from).and_then(crate::convert::avatar);
    let room_name = item.room_computed_display_name;
    let hidden = |room_name: String| PushContent::Hidden {
        account: account.clone(),
        room_id: room_id.to_owned(),
        room_name: Some(room_name),
        event_id: event_id.to_owned(),
    };
    match item.event {
        NotificationEvent::Invite(_) => PushContent::Invite {
            account: account.clone(),
            room_id: room_id.to_owned(),
            room_name,
            event_id: event_id.to_owned(),
            sender_name,
        },
        NotificationEvent::Timeline(event) => {
            if let Some(ring) = ring_in(&item.raw_event, me) {
                // A ring that is over, or the user's own from another device, says nothing.
                if ring.until <= now || sender_id == me {
                    return PushContent::Nothing;
                }
                return PushContent::Call(PushCall {
                    account: account.clone(),
                    room_id: room_id.to_owned(),
                    room_name,
                    event_id: event_id.to_owned(),
                    caller: Person { id: sender_id, name: sender_name, avatar: sender_avatar },
                    video: ring.video,
                    // No longer than the engine would ring it.
                    until_ms: crate::calls::ring_deadline(ring.until, now),
                    call_id: ring.call_id,
                });
            }
            match preview_of(&event) {
                Some((kind, body, thread_root)) => PushContent::Message(Notification {
                    account: account.clone(),
                    room_id: room_id.to_owned(),
                    room_name,
                    one_to_one,
                    event_id: event_id.to_owned(),
                    sender_name,
                    sender_id,
                    sender_avatar,
                    kind,
                    body,
                    thread_root: thread_root.or_else(|| item.thread_id.map(|id| id.to_string())),
                    sent_ms: u64::from(event.origin_server_ts().0),
                }),
                None => hidden(room_name),
            }
        }
    }
}

/// The ring a fetched event is, if it is one.
fn ring_in(raw: &RawNotificationEvent, me: &str) -> Option<crate::calls::Ringing> {
    let RawNotificationEvent::Timeline(raw) = raw else { return None };
    crate::calls::ring_of(&raw.deserialize_as_unchecked::<Value>().ok()?, me)
}

/// How a message or sticker reads in a notification, as the sync's notifications say it: its
/// kind, its words and the thread it is in. `None` for anything else, an event still encrypted
/// included.
fn preview_of(event: &AnySyncTimelineEvent) -> Option<(NotificationKind, String, Option<String>)> {
    let AnySyncTimelineEvent::MessageLike(event) = event else { return None };
    match event {
        AnySyncMessageLikeEvent::RoomMessage(SyncRoomMessageEvent::Original(message)) => {
            let (kind, body) = crate::convert::notification_text(&message.content.msgtype);
            Some((kind, body, crate::convert::thread_root(message.content.relates_to.as_ref())))
        }
        AnySyncMessageLikeEvent::Sticker(SyncStickerEvent::Original(sticker)) => Some((
            NotificationKind::Sticker,
            String::new(),
            crate::convert::thread_root(sticker.content.relates_to.as_ref()),
        )),
        // As this app sends them (MSC3381): the question says it.
        AnySyncMessageLikeEvent::UnstablePollStart(SyncUnstablePollStartEvent::Original(poll)) => {
            use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollStartEventContent;
            use matrix_sdk::ruma::events::room::message::RelationWithoutReplacement;
            let thread_root = match &poll.content {
                UnstablePollStartEventContent::New(content) => match &content.relates_to {
                    Some(RelationWithoutReplacement::Thread(thread)) => Some(thread.event_id.to_string()),
                    _ => None,
                },
                _ => None,
            };
            Some((NotificationKind::Poll, poll.content.poll_start().question.text.clone(), thread_root))
        }
        _ => None,
    }
}

/// The file a person's picture is copied to under `data_dir`, named by the picture: the same
/// picture is fetched once.
fn picture_file(data_dir: &Path, picture: &MediaRef) -> std::path::PathBuf {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(picture.0.as_bytes());
    let name: String = digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect();
    data_dir.join(PICTURES).join(name)
}

/// The folder under the data directory that pictures for notifications are copied to.
pub const PICTURES: &str = "notification-pictures";

/// The size pictures for notifications are fetched at: enough for a phone's largest avatar.
const PICTURE_SIZE: u32 = 192;

/// Copies `picture` to a file under `data_dir` (once), for a notification to draw; `None` when
/// it can't be fetched or written.
pub(crate) async fn picture(client: &Client, data_dir: &Path, picture: &MediaRef) -> Option<String> {
    let file = picture_file(data_dir, picture);
    if tokio::fs::try_exists(&file).await.unwrap_or(false) {
        return Some(file.to_string_lossy().into_owned());
    }
    let request = matrix_sdk::media::MediaRequestParameters {
        source: crate::convert::media_source(picture).ok()?,
        format: crate::convert::media_format(MediaSize::Thumbnail { width: PICTURE_SIZE, height: PICTURE_SIZE }),
    };
    let bytes = client.media().get_media_content(&request, true).await.ok()?;
    tokio::fs::create_dir_all(file.parent()?).await.ok()?;
    // Written whole before it takes its name: a reader never sees half a picture.
    let partial = file.with_extension("part");
    tokio::fs::write(&partial, bytes).await.ok()?;
    tokio::fs::rename(&partial, &file).await.ok()?;
    let folder = file.parent()?.to_owned();
    let _ = tokio::task::spawn_blocking(move || prune_pictures(&folder, KEPT_PICTURES)).await;
    Some(file.to_string_lossy().into_owned())
}

/// How many pictures the folder keeps: a notification has drawn its picture by the time a newer
/// one is copied, and one taken away is fetched again when needed.
const KEPT_PICTURES: usize = 256;

/// Takes the oldest pictures out of `folder` until `keep` are left, so senders' changed or
/// forgotten pictures don't pile up.
fn prune_pictures(folder: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut pictures: Vec<_> =
        entries.flatten().filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path()))).collect();
    if pictures.len() <= keep {
        return;
    }
    pictures.sort_unstable_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in pictures.drain(keep..) {
        let _ = std::fs::remove_file(path);
    }
}

/// Whose picture a push's notification shows: the sender's or the caller's.
fn picture_of(content: &PushContent) -> Option<&MediaRef> {
    match content {
        PushContent::Message(notification) => notification.sender_avatar.as_ref(),
        PushContent::Call(call) => call.caller.avatar.as_ref(),
        _ => None,
    }
}

/// Handles one push without the engine: opens the account's store under `data_dir` with its
/// secrets, fetches and decrypts the event, and closes it again. For a process that doesn't run
/// the engine (iOS's Notification Service Extension) or hasn't started it (Android's headless
/// push task). The account's tokens and crypto store are shared with the engine through the
/// SDK's cross-process locks, so either may run while the other does.
///
/// Gives [`PushContent::Hidden`] when the account's store can't be opened in time.
pub async fn fetch_without_engine(
    data_dir: &Path,
    secrets: Arc<dyn SecretStore>,
    target: &PushTarget,
) -> Result<FetchedPush, Error> {
    let started = tokio::time::Instant::now();
    let work = async {
        let client = crate::account::open_for_push(data_dir, secrets, &target.account).await?;
        let content = fetch(&client, &target.account, &target.room_id, &target.event_id).await?;
        Ok((client, content))
    };
    let without = |content| FetchedPush { content, picture: None };
    match tokio::time::timeout(WITHOUT_ENGINE, work).await {
        Ok(Ok((client, content))) => {
            // The picture is a nicety: it gets what time is left, and the text goes without it.
            let left = WITHOUT_ENGINE.saturating_sub(started.elapsed()).min(PICTURE_WAIT);
            let picture = match picture_of(&content) {
                Some(media) => tokio::time::timeout(left, picture(&client, data_dir, media)).await.ok().flatten(),
                None => None,
            };
            Ok(FetchedPush { content, picture })
        }
        // An account this device doesn't know (any more): nothing of it should show.
        Ok(Err(Error::UnknownAccount(_))) => Ok(without(PushContent::Nothing)),
        Ok(Err(error)) => {
            eprintln!("matrix-core: could not handle a push for {}: {error}", target.account);
            Ok(without(hidden(target)))
        }
        Err(_) => Ok(without(hidden(target))),
    }
}

/// How long a push handled without the engine waits for the sender's picture.
const PICTURE_WAIT: Duration = Duration::from_secs(4);

/// What a notification's actions can do without the engine: answer from the notification, or
/// decline a call ringing on the lock screen.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(serde::Serialize, serde::Deserialize, ts_rs::TS))]
#[cfg_attr(feature = "ffi", serde(tag = "type", content = "data"))]
pub enum PushAction {
    /// Send a reply into a room, or into a thread of it, as the composer formats it.
    Reply {
        /// The sending account.
        account: AccountId,
        /// The room.
        room_id: String,
        /// The thread's root, to answer in a thread.
        thread_root: Option<String>,
        /// The plain-text body, as the composer makes it of what the user typed (a spoiler's
        /// words hidden behind `[Spoiler]`).
        body: String,
        /// Its HTML when the text is formatted, as the composer makes it; `None` for plain text.
        #[cfg_attr(feature = "ffi", serde(default))]
        html: Option<String>,
        /// Sent under this transaction ID when given, so the same reply handed over twice
        /// (Android redelivering it after the app died) is sent once.
        transaction_id: Option<String>,
    },
    /// Decline a ringing call: a one-to-one invite is rejected; a MatrixRTC ring only stops
    /// ringing here, as the engine's `DeclineCall` does.
    Decline {
        /// Whose.
        account: AccountId,
        /// Where it rings.
        room_id: String,
        /// The invite's call ID; `None` for a MatrixRTC ring.
        call_id: Option<String>,
    },
}

impl PushAction {
    pub(crate) fn account(&self) -> &AccountId {
        match self {
            Self::Reply { account, .. } | Self::Decline { account, .. } => account,
        }
    }

    fn room_id(&self) -> &str {
        match self {
            Self::Reply { room_id, .. } | Self::Decline { room_id, .. } => room_id,
        }
    }
}

/// How long the running engine waits for a room its sync hasn't brought yet (a push can name a
/// room this device joined elsewhere a moment ago).
pub(crate) const ROOM_WAIT: Duration = Duration::from_secs(10);

/// How long the running engine gives a notification's action to go out once its room is known:
/// a reply is carried by a task the system ends (Android's after 60 s, which the app's waits for
/// its account and room, at most 32 s, share), and one that failed must still say so in time. A
/// server asking it to wait longer (429) fails it; its transaction ID makes the reply's next try
/// the same send.
pub(crate) const SEND_WAIT: Duration = Duration::from_secs(15);

/// [`act`] through the running engine, once its sync knows the action's room or `wait` ran out,
/// giving up after `send` more.
pub(crate) async fn act_once_known(
    client: &Client,
    action: &PushAction,
    wait: Duration,
    send: Duration,
) -> Result<(), Error> {
    let room_id = RoomId::parse(action.room_id())?;
    let deadline = tokio::time::Instant::now() + wait;
    while client.get_room(&room_id).is_none() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    tokio::time::timeout(send, act(client, action))
        .await
        .map_err(|_| Error::Push("the notification's action took too long".into()))?
}

/// Carries out `action` without the engine: opens the account's store under `data_dir` with
/// its secrets, sends, and closes it again. For a process the engine doesn't run in (Android's
/// headless task, after a notification's action woke the app). Gives up after 22 s.
pub async fn act_without_engine(
    data_dir: &Path,
    secrets: Arc<dyn SecretStore>,
    action: &PushAction,
) -> Result<(), Error> {
    let work = async {
        let client = crate::account::open_for_push(data_dir, secrets, action.account()).await?;
        act_locked(&client, action, Some(ACT_LOCK_WAIT_MS)).await
    };
    tokio::time::timeout(WITHOUT_ENGINE, work)
        .await
        .map_err(|_| Error::Push("the notification's action took too long".into()))?
}

/// How long a step of waiting for the engine to let go of the crypto store may grow, in
/// milliseconds: the engine holds it through a sync.
const ACT_LOCK_WAIT_MS: u32 = 10_000;

/// Carries out `action` with `client` opened beside the engine (another process may run it on
/// the same store), holding the crypto store's cross-process lock throughout: a reply's
/// encryption and the engine's sync never write it at the same time (ADR 0010). Fails when the
/// lock can't be had within `wait`'s backoff.
pub(crate) async fn act_locked(client: &Client, action: &PushAction, wait: Option<u32>) -> Result<(), Error> {
    client.encryption().enable_cross_process_store_lock(crate::account::push_holder()).await?;
    let _store = client.encryption().spin_lock_store(wait).await?;
    act(client, action).await
}

/// Carries out `action` with `client`, which may not have synced: a reply in an encrypted room
/// shares its key first, as any send does.
pub(crate) async fn act(client: &Client, action: &PushAction) -> Result<(), Error> {
    match action {
        PushAction::Reply { account, room_id, thread_root, body, html, transaction_id } => {
            let room = client
                .get_room(&RoomId::parse(room_id)?)
                .ok_or_else(|| Error::UnknownRoom { account: account.clone(), room_id: room_id.clone() })?;
            // As given: read again here, a spoiler's words would go out in the plain body.
            let message = crate::model::Outgoing::Text {
                body: body.clone(),
                html: html.clone(),
                mentions: crate::model::Mentions::default(),
            };
            let Some(content) = crate::outgoing::event(&message)? else { return Ok(()) };
            let thread = thread_root.as_deref();
            let send = room.send(crate::outgoing::related(content, thread, None, thread)?);
            match transaction_id {
                Some(id) => send.with_transaction_id(id.as_str().into()).await?,
                None => send.await?,
            };
            Ok(())
        }
        PushAction::Decline { room_id, call_id, .. } => {
            #[cfg(feature = "native-media")]
            if let (Some(call_id), Some(room)) =
                (call_id, RoomId::parse(room_id).ok().and_then(|id| client.get_room(&id)))
            {
                let party = client.device_id().map(ToString::to_string).unwrap_or_default();
                crate::calls::reject(&room, call_id, &party).await;
            }
            #[cfg(not(feature = "native-media"))]
            let _ = (room_id, call_id);
            Ok(())
        }
    }
}

/// Installs the TLS provider a process needs before its first request; the engine does this
/// itself, a process handling a push without it calls this first.
pub fn install_tls() {
    crate::tls::install_provider();
}

/// The generic notification for a push whose event couldn't be read.
pub fn hidden(target: &PushTarget) -> PushContent {
    PushContent::Hidden {
        account: target.account.clone(),
        room_id: target.room_id.clone(),
        room_name: None,
        event_id: target.event_id.clone(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn fetching_a_push_should_not_mark_the_user_present() {
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = requests.clone();
        let server = crate::test_server::Server::new(move |request| {
            captured.lock().unwrap().push(request.lines().next().unwrap_or_default().to_owned());
            json!({})
        });
        let account = crate::Account::for_test(&server.url()).await;
        account.client().set_sliding_sync_version(matrix_sdk::sliding_sync::Version::Native);
        let _ = fetch(account.client(), account.id(), "!room:example.org", "$event").await;
        let requests = requests.lock().unwrap();
        let syncs: Vec<_> = requests.iter().filter(|line| line.contains("/sync")).collect();
        assert!(!syncs.is_empty(), "no sync in {requests:?}");
        assert!(syncs.iter().all(|line| line.contains("set_presence=offline")), "{syncs:?}");
    }

    fn account() -> AccountId {
        AccountId::new("@alice:example.org")
    }

    #[test]
    fn every_push_should_carry_its_account() {
        let payload = default_payload(&account(), None).unwrap();
        assert_eq!(payload.get(ACCOUNT_KEY), Some(&json!("@alice:example.org")));
    }

    #[test]
    fn the_apps_payload_should_join_the_account() {
        let payload = default_payload(&account(), Some(r#"{"alert":{"title":"Better Matrix"}}"#)).unwrap();
        assert_eq!(
            Value::Object(payload),
            json!({"alert": {"title": "Better Matrix"}, "account": "@alice:example.org"})
        );
    }

    #[test]
    fn a_payload_that_is_no_json_object_should_be_refused() {
        assert!(matches!(default_payload(&account(), Some("[1]")), Err(Error::Push(_))));
        assert!(matches!(default_payload(&account(), Some("{")), Err(Error::Push(_))));
    }

    #[test]
    fn a_pusher_should_ask_for_event_ids_only() {
        let registered = pusher(
            &account(),
            &Pusher {
                app_id: "chat.bettermatrix.mobile".into(),
                push_key: "ExponentPushToken[x]".into(),
                gateway_url: "https://push.example.org/_matrix/push/v1/notify".into(),
                app_display_name: "Better Matrix".into(),
                device_display_name: "Pixel".into(),
                lang: "de".into(),
                payload: None,
            },
        )
        .unwrap();
        let json = serde_json::to_value(&registered).unwrap();
        assert_eq!(json["kind"], "http");
        assert_eq!(json["data"]["format"], "event_id_only");
        assert_eq!(json["data"]["url"], "https://push.example.org/_matrix/push/v1/notify");
        assert_eq!(json["data"]["default_payload"]["account"], "@alice:example.org");
        assert_eq!((json["pushkey"].as_str(), json["lang"].as_str()), (Some("ExponentPushToken[x]"), Some("de")));
    }

    fn target(unread: Option<u64>) -> PushTarget {
        PushTarget { account: account(), room_id: "!r:example.org".into(), event_id: "$e".into(), unread }
    }

    #[test]
    fn an_apns_push_from_expo_should_name_its_account_and_event() {
        let push = json!({
            "aps": {"alert": {"title": "Better Matrix", "body": "New message"}, "mutable-content": 1},
            "body": {"account": "@alice:example.org", "room_id": "!r:example.org", "event_id": "$e", "unread": 3},
            "experienceId": "@owner/better-matrix",
            "scopeKey": "@owner/better-matrix"
        });
        assert_eq!(PushTarget::parse(&push), Some(target(Some(3))));
    }

    #[test]
    fn an_fcm_push_from_expo_should_read_its_data_from_json() {
        let data = r#"{"account":"@alice:example.org","room_id":"!r:example.org","event_id":"$e","unread":"2"}"#;
        let push = json!({"body": data, "dataString": data, "experienceId": "@owner/better-matrix"});
        assert_eq!(PushTarget::parse(&push), Some(target(Some(2))));
    }

    #[test]
    fn flat_push_data_should_name_its_event() {
        let push = json!({"account": "@alice:example.org", "room_id": "!r:example.org", "event_id": "$e"});
        assert_eq!(PushTarget::parse(&push), Some(target(None)));
    }

    #[test]
    fn a_push_without_an_event_should_name_nothing() {
        assert_eq!(PushTarget::parse(&json!({"account": "@alice:example.org", "unread_count": 0})), None);
    }

    #[test]
    fn a_push_without_an_account_should_name_nothing() {
        assert_eq!(PushTarget::parse(&json!({"room_id": "!r", "event_id": "$e"})), None);
    }

    #[test]
    fn a_message_should_preview_its_text() {
        let event: AnySyncTimelineEvent = serde_json::from_value(json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@bob:example.org",
            "origin_server_ts": 1, "content": {"msgtype": "m.text", "body": "hello"}
        }))
        .unwrap();
        assert_eq!(preview_of(&event), Some((NotificationKind::Text, "hello".to_owned(), None)));
    }

    fn timeline_event(json: Value) -> AnySyncTimelineEvent {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn an_image_should_say_its_kind_rather_than_its_file_name() {
        let event = timeline_event(json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.image", "body": "IMG_2041.png", "url": "mxc://example.org/a"}
        }));
        assert_eq!(preview_of(&event), Some((NotificationKind::Image, String::new(), None)));
    }

    #[test]
    fn a_captioned_image_should_keep_its_caption() {
        let event = timeline_event(json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.image", "body": "look at this", "filename": "IMG_2041.png",
                        "url": "mxc://example.org/a"}
        }));
        assert_eq!(preview_of(&event), Some((NotificationKind::Image, "look at this".to_owned(), None)));
    }

    #[test]
    fn a_captioned_image_should_hide_its_captions_spoiler() {
        let event = timeline_event(json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.image", "body": "he dies sadly", "filename": "IMG_2041.png",
                        "format": "org.matrix.custom.html",
                        "formatted_body": "he <span data-mx-spoiler>dies</span> sadly",
                        "url": "mxc://example.org/a"}
        }));
        assert_eq!(preview_of(&event), Some((NotificationKind::Image, "he [Spoiler] sadly".to_owned(), None)));
    }

    #[test]
    fn a_voice_memo_should_be_told_from_other_audio() {
        let event = timeline_event(json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.audio", "body": "Voice message.ogg", "url": "mxc://example.org/a",
                        "org.matrix.msc3245.voice": {}}
        }));
        assert_eq!(preview_of(&event).map(|(kind, ..)| kind), Some(NotificationKind::Voice));
    }

    #[test]
    fn a_message_in_a_thread_should_name_its_root() {
        let event = timeline_event(json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.text", "body": "same here",
                        "m.relates_to": {"rel_type": "m.thread", "event_id": "$root"}}
        }));
        assert_eq!(preview_of(&event).and_then(|(.., root)| root).as_deref(), Some("$root"));
    }

    #[test]
    fn a_sticker_should_say_it_is_one() {
        let event = timeline_event(json!({
            "type": "m.sticker", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"body": "a cat waving", "url": "mxc://example.org/a", "info": {}}
        }));
        assert_eq!(preview_of(&event).map(|(kind, ..)| kind), Some(NotificationKind::Sticker));
    }

    #[test]
    fn a_sticker_in_a_thread_should_name_its_root() {
        let event = timeline_event(json!({
            "type": "m.sticker", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"body": "a cat waving", "url": "mxc://example.org/a", "info": {},
                        "m.relates_to": {"rel_type": "m.thread", "event_id": "$root"}}
        }));
        assert_eq!(preview_of(&event).and_then(|(.., root)| root).as_deref(), Some("$root"));
    }

    #[test]
    fn a_poll_in_a_thread_should_name_its_root() {
        let event = timeline_event(json!({
            "type": "org.matrix.msc3381.poll.start", "event_id": "$e", "sender": "@bob:example.org",
            "origin_server_ts": 1,
            "content": {
                "org.matrix.msc3381.poll.start": {
                    "question": {"org.matrix.msc1767.text": "Lunch?"},
                    "kind": "org.matrix.msc3381.poll.undisclosed",
                    "max_selections": 1,
                    "answers": [{"id": "a", "org.matrix.msc1767.text": "Yes"}, {"id": "b", "org.matrix.msc1767.text": "No"}]
                },
                "org.matrix.msc1767.text": "Lunch?",
                "m.relates_to": {"rel_type": "m.thread", "event_id": "$root"}
            }
        }));
        assert_eq!(preview_of(&event).and_then(|(.., root)| root).as_deref(), Some("$root"));
    }

    #[test]
    fn a_poll_should_say_its_question() {
        let event = timeline_event(json!({
            "type": "org.matrix.msc3381.poll.start", "event_id": "$e", "sender": "@bob:example.org",
            "origin_server_ts": 1,
            "content": {
                "org.matrix.msc3381.poll.start": {
                    "question": {"org.matrix.msc1767.text": "Lunch?"},
                    "kind": "org.matrix.msc3381.poll.undisclosed",
                    "max_selections": 1,
                    "answers": [
                        {"id": "a", "org.matrix.msc1767.text": "Yes"},
                        {"id": "b", "org.matrix.msc1767.text": "No"}
                    ]
                },
                "org.matrix.msc1767.text": "Lunch?\n1. Yes\n2. No"
            }
        }));
        assert_eq!(preview_of(&event), Some((NotificationKind::Poll, "Lunch?".into(), None)));
    }

    #[test]
    fn a_ring_should_be_read_as_a_call_until_it_lapses() {
        let ring = json!({
            "type": "org.matrix.msc4075.rtc.notification", "sender": "@bob:example.org", "origin_server_ts": 1000,
            "content": {"notification_type": "ring", "lifetime": 30000, "m.call.intent": "video"}
        });
        let read = crate::calls::ring_of(&ring, "@alice:example.org");
        assert_eq!(read, Some(crate::calls::Ringing { video: true, until: 31_000, call_id: None }));
    }

    #[test]
    fn a_ring_from_a_push_should_stop_within_two_minutes() {
        let (now, ten_minutes) = (1_000, 10 * 60 * 1000);
        assert_eq!(crate::calls::ring_deadline(now + ten_minutes, now), now + crate::calls::RING_CAP);
        assert_eq!(crate::calls::ring_deadline(now + 30_000, now), now + 30_000);
    }

    #[test]
    fn a_group_calls_notification_should_not_ring() {
        let notice = json!({
            "type": "m.rtc.notification", "sender": "@bob:example.org", "origin_server_ts": 1000,
            "content": {"notification_type": "notification", "lifetime": 30000}
        });
        assert_eq!(crate::calls::ring_of(&notice, "@alice:example.org"), None);
    }

    #[test]
    fn a_one_to_one_invite_for_someone_else_should_not_ring() {
        let invite = |invitee: &str| {
            json!({
                "type": "m.call.invite", "sender": "@bob:example.org", "origin_server_ts": 1000,
                "content": {"call_id": "c1", "party_id": "p", "version": "1", "lifetime": 60000,
                            "invitee": invitee, "offer": {"type": "offer", "sdp": "v=0\r\nm=audio 9 RTP 111\r\n"}}
            })
        };
        let mine = crate::calls::ring_of(&invite("@alice:example.org"), "@alice:example.org");
        assert_eq!(mine, Some(crate::calls::Ringing { video: false, until: 61_000, call_id: Some("c1".into()) }));
        assert_eq!(crate::calls::ring_of(&invite("@carol:example.org"), "@alice:example.org"), None);
    }

    #[test]
    fn a_reply_should_join_the_thread_it_names() {
        let message = crate::model::Outgoing::Text {
            body: "on it".into(),
            html: None,
            mentions: crate::model::Mentions::default(),
        };
        let content = crate::outgoing::event(&message).unwrap().unwrap();
        let json = serde_json::to_value(crate::outgoing::related(content, Some("$root"), None, Some("$root")).unwrap())
            .unwrap();
        assert_eq!(json["m.relates_to"]["rel_type"], "m.thread");
        assert_eq!(json["m.relates_to"]["event_id"], "$root");
        assert_eq!(json["m.mentions"], json!({}));
    }

    /// The messages a test server saw sent: each one's request line and content.
    type Sent = std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>>;

    /// A server with one unencrypted room that records each message sent.
    fn recording_server() -> (crate::test_server::Server, Sent) {
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = sent.clone();
        let server = crate::test_server::Server::new(move |request| {
            if request.contains("/send/m.room.message/") {
                let line = request.lines().next().unwrap_or_default().to_owned();
                let body = request.split("\r\n\r\n").nth(1).unwrap_or_default();
                captured.lock().unwrap().push((line, serde_json::from_str::<Value>(body).unwrap_or_default()));
                return json!({"event_id": "$sent"});
            }
            if request.contains("/members") {
                return json!({"chunk": []});
            }
            // An unencrypted room.
            if request.contains("/state/m.room.encryption") {
                return json!({"errcode": "M_NOT_FOUND", "error": "none"});
            }
            crate::test_server::thread_response(request)
        });
        (server, sent)
    }

    fn reply(account: &crate::Account, transaction_id: Option<&str>) -> PushAction {
        PushAction::Reply {
            account: account.id().clone(),
            room_id: "!room:example.org".into(),
            thread_root: Some("$root".into()),
            body: "he [Spoiler] sadly".into(),
            html: Some("<p>he <span data-mx-spoiler>dies</span> sadly</p>".into()),
            transaction_id: transaction_id.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn a_reply_from_a_notification_should_land_in_its_thread_without_the_engine() {
        let (server, sent) = recording_server();
        let account = crate::Account::for_test(&server.url()).await;
        let client = account.client();
        client.sync_once(matrix_sdk::config::SyncSettings::default().timeout(Duration::ZERO)).await.expect("sync");
        act(client, &reply(&account, None)).await.expect("sent");
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let (_, content) = &sent[0];
        // As the composer formatted it: the spoiler's words only in the HTML.
        assert_eq!(content["body"], "he [Spoiler] sadly");
        assert_eq!(content["formatted_body"], "<p>he <span data-mx-spoiler>dies</span> sadly</p>");
        assert_eq!(content["m.relates_to"]["rel_type"], "m.thread");
        assert_eq!(content["m.relates_to"]["event_id"], "$root");
    }

    #[tokio::test]
    async fn a_reply_through_the_engine_should_wait_for_a_room_its_sync_has_not_brought() {
        let (server, sent) = recording_server();
        let account = crate::Account::for_test(&server.url()).await;
        let client = account.client().clone();
        let syncing = client.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let _ = syncing.sync_once(matrix_sdk::config::SyncSettings::default().timeout(Duration::ZERO)).await;
        });
        act_once_known(&client, &reply(&account, None), ROOM_WAIT, SEND_WAIT).await.expect("sent once the room came");
        assert_eq!(sent.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_reply_through_the_engine_should_give_up_while_the_server_holds_it_back() {
        let server = crate::test_server::Server::new(|request| {
            if request.contains("/send/m.room.message/") {
                return json!({"errcode": "M_LIMIT_EXCEEDED", "error": "slow down", "retry_after_ms": 120_000});
            }
            if request.contains("/state/m.room.encryption") {
                return json!({"errcode": "M_NOT_FOUND", "error": "none"});
            }
            crate::test_server::thread_response(request)
        });
        let account = crate::Account::for_test(&server.url()).await;
        let client = account.client();
        client.sync_once(matrix_sdk::config::SyncSettings::default().timeout(Duration::ZERO)).await.expect("sync");
        let action = reply(&account, Some("reply-1"));
        let acting = act_once_known(client, &action, ROOM_WAIT, Duration::from_secs(1));
        let result = tokio::time::timeout(Duration::from_secs(10), acting).await.expect("gave up in time");
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn a_reply_handed_over_twice_should_go_under_one_transaction() {
        let (server, sent) = recording_server();
        let account = crate::Account::for_test(&server.url()).await;
        let client = account.client();
        client.sync_once(matrix_sdk::config::SyncSettings::default().timeout(Duration::ZERO)).await.expect("sync");
        act(client, &reply(&account, Some("reply-1"))).await.expect("sent");
        act(client, &reply(&account, Some("reply-1"))).await.expect("sent again");
        let sent = sent.lock().unwrap();
        assert!(sent.iter().all(|(line, _)| line.contains("/send/m.room.message/reply-1 ")), "{sent:?}");
    }

    #[test]
    fn only_the_newest_pictures_should_be_kept() {
        let folder = std::env::temp_dir().join(format!("matrix-core-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let start = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        for (n, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
            let file = std::fs::File::create(folder.join(name)).unwrap();
            file.set_modified(start + Duration::from_secs(n as u64)).unwrap();
        }
        prune_pictures(&folder, 2);
        let mut left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(left, ["c", "d"]);
    }

    #[test]
    fn the_same_picture_should_land_in_the_same_file() {
        let (cat, dog) = (MediaRef::from_mxc("mxc://example.org/cat"), MediaRef::from_mxc("mxc://example.org/dog"));
        let (cat, dog) = (cat.unwrap(), dog.unwrap());
        let dir = Path::new("/data");
        assert_eq!(picture_file(dir, &cat), picture_file(dir, &cat));
        assert_ne!(picture_file(dir, &cat), picture_file(dir, &dog));
        assert!(picture_file(dir, &cat).starts_with(Path::new("/data").join(PICTURES)));
    }

    #[test]
    fn an_encrypted_event_should_have_no_preview() {
        let event: AnySyncTimelineEvent = serde_json::from_value(json!({
            "type": "m.room.encrypted", "event_id": "$e", "sender": "@bob:example.org", "origin_server_ts": 1,
            "content": {"algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "x", "session_id": "s",
                        "sender_key": "k", "device_id": "D"}
        }))
        .unwrap();
        assert_eq!(preview_of(&event), None);
    }

    #[test]
    fn a_push_for_an_unknown_account_should_show_nothing() {
        let data = tempfile_dir();
        let target =
            PushTarget { account: account(), room_id: "!r:example.org".into(), event_id: "$e".into(), unread: None };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let fetched = runtime
            .block_on(fetch_without_engine(&data, Arc::new(crate::secrets::MemorySecrets::default()), &target))
            .unwrap();
        let _ = std::fs::remove_dir_all(&data);
        assert_eq!(fetched, FetchedPush { content: PushContent::Nothing, picture: None });
    }

    fn tempfile_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("matrix-core-push-{}-{:?}", std::process::id(), std::thread::current().id()))
    }
}
