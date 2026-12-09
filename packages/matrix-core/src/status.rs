//! The status the user sets for an account: online, away, or hidden (shown as offline). Kept in
//! the account's data on the homeserver, so every session of this app syncs with the same one:
//! Matrix presence belongs to the user, not to one device, and one session left online would
//! show the user online.

use std::{sync::Arc, time::Duration};

use matrix_sdk::ruma::api::client::presence::{get_presence, set_presence};
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::presence::PresenceState;
use matrix_sdk::ruma::serde::Raw;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::account::Account;

/// The account data event the status is stored in.
const EVENT_TYPE: &str = "chat.bettermatrix.status";
const EXPIRY_KEY: &[u8] = b"chat.bettermatrix.status_message_expiry";
/// Recheck the wall clock after sleep or a clock change, and retry a failed clear.
const EXPIRY_CHECK: Duration = Duration::from_secs(60);

/// How long announcing presence may take, retries and waits the server asks for included: it
/// runs between syncs, so a server whose presence is down holds them only briefly. The next sync
/// tries again.
const ANNOUNCE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// What others see of the user, as the user set it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(ts_rs::TS))]
pub enum Status {
    /// Shown as online while a session runs.
    #[default]
    Online,
    /// Shown as away.
    Away,
    /// Shown as offline, while the sessions keep working.
    Hidden,
}

/// A status message this device will clear at a chosen time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ffi", derive(ts_rs::TS))]
pub struct StatusMessageExpiry {
    /// The message that must still be present when it is time to clear.
    pub message: String,
    /// The deadline, in milliseconds since the Unix epoch.
    pub clear_at_ms: u64,
}

impl Status {
    /// The Matrix presence this status announces.
    pub(crate) fn presence(self) -> PresenceState {
        match self {
            Self::Online => PresenceState::Online,
            Self::Away => PresenceState::Unavailable,
            Self::Hidden => PresenceState::Offline,
        }
    }
}

/// The account data event's content.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Content {
    status: Status,
    /// When it was chosen, in milliseconds since the Unix epoch: of two, the later one wins.
    #[serde(default)]
    changed_at: u64,
}

/// One account's status as this session knows it. Saves and syncs both settle it here, under one
/// lock, by `changed_at`: a save answered late, a sync answered before a save, and choices that
/// run out of order all lose to what was chosen later.
#[derive(Debug, Default)]
pub(crate) struct Known {
    /// Whether `saved` was read from this device's copy of the account data yet.
    loaded: bool,
    /// The latest status chosen, here or on another session.
    saved: Option<Content>,
    /// What this session last announced as presence, if that went through.
    announced: Option<Status>,
    /// Away was announced again and the server still showed online: another session is likely
    /// online (the server shows the most present one), or this one was active meanwhile. No
    /// correction until the backoff passes, or the server shows otherwise.
    outvoted: Option<Outvoted>,
    /// Whether a sync has brought the status yet: until then `saved` may be stale.
    synced: bool,
    /// The number of the latest status message set ([`Account::set_status_message`]).
    message_number: u64,
    /// How many status messages were saved: a read of the user's presence that one went through
    /// during is older than what the save reported.
    messages_saved: u64,
    expiry_loaded: bool,
    expiry: Option<StatusMessageExpiry>,
    expiry_changed: Arc<tokio::sync::Notify>,
}

/// When Away may be announced again after the server kept showing online.
#[derive(Clone, Copy, Debug)]
struct Outvoted {
    retry_at: tokio::time::Instant,
    backoff: Duration,
}

/// The first wait after the server kept showing online, doubled each time, up to the last.
const OUTVOTED_FIRST: Duration = Duration::from_secs(30);
const OUTVOTED_LAST: Duration = Duration::from_secs(600);

impl Outvoted {
    fn after(before: Option<Self>) -> Self {
        let backoff = before.map_or(OUTVOTED_FIRST, |before| (before.backoff * 2).min(OUTVOTED_LAST));
        Self { retry_at: tokio::time::Instant::now() + backoff, backoff }
    }
}

impl Account {
    /// The status the user chose last: from this device's copy of the account data until a save
    /// or a sync says otherwise; `None` when there is none (never set, or not synced yet).
    pub async fn status(&self) -> Option<Status> {
        self.known().await.saved.map(|saved| saved.status)
    }

    async fn known(&self) -> tokio::sync::MutexGuard<'_, Known> {
        let mut known = self.status.lock().await;
        if !known.loaded {
            let account = self.client().account();
            if let Ok(raw) = account.account_data_raw(GlobalAccountDataEventType::from(EVENT_TYPE)).await {
                known.saved = raw.and_then(|raw| serde_json::from_str(raw.json().get()).ok());
                known.loaded = true;
            }
        }
        known
    }

    /// Saves a status chosen at `changed_at` (ms since the epoch) to the account's data and
    /// announces it, unless a later one was chosen meanwhile; `report` hears the status that
    /// holds afterwards. Saves go one at a time, without holding up syncs.
    pub async fn set_status(&self, status: Status, changed_at: u64, report: impl Fn(Status)) -> Result<(), Error> {
        let _one_at_a_time = self.status_saves.lock().await;
        let mut content = Content { status, changed_at };
        {
            let known = self.known().await;
            if let Some(later) = known.saved.filter(|saved| saved.changed_at >= changed_at) {
                report(later.status);
                return Ok(());
            }
        }
        loop {
            let raw = Raw::new(&content).map_err(|e| Error::Storage(e.into()))?.cast_unchecked();
            self.client().account().set_account_data_raw(GlobalAccountDataEventType::from(EVENT_TYPE), raw).await?;
            let mut known = self.known().await;
            match known.saved.filter(|saved| saved.changed_at > content.changed_at) {
                // A later status synced in while this one was saved, and this save replaced it on
                // the server: put the later one back.
                Some(later) => content = later,
                None => {
                    known.saved = Some(content);
                    self.settle(&mut known, false).await;
                    report(content.status);
                    return Ok(());
                }
            }
        }
    }

    /// Sets the status message others see beside the user's presence, or clears it with `None`,
    /// and `report`s what the user shows then. `number` orders the messages as they were set: one
    /// whose task runs after a later one's is dropped. It goes with the presence of the status
    /// that holds (Online when none was ever set), or offline until a sync has brought the status,
    /// which could be Hidden; the sync's announcement then sets the presence, keeping the message.
    /// Under the status's lock, so an announcement can't put the old message back.
    pub async fn set_status_message(
        &self,
        message: Option<&str>,
        clear_at_ms: Option<u64>,
        number: u64,
        report: impl Fn(crate::PersonPresence, Option<StatusMessageExpiry>),
    ) -> Result<(), Error> {
        let me = self.user_id()?;
        let message = crate::people::status_message(message);
        // After an Away being announced again, which puts back the message it read.
        let _one_at_a_time = self.status_saves.lock().await;
        let mut known = self.known().await;
        if known.message_number > number {
            return Ok(());
        }
        known.message_number = number;
        let clear_at_ms = clear_at_ms.filter(|at| *at > crate::engine::now_ms());
        let presence = sync_presence(known.saved.map(|saved| saved.status), known.synced);
        let mut request = set_presence::v3::Request::new(me.clone(), presence.clone());
        request.status_msg = message.clone();
        // Syncs wait for the lock: a server asking to retry later must not hold them up long.
        tokio::time::timeout(ANNOUNCE_WAIT, self.client().send(request)).await.map_err(|_| Error::TimedOut)??;
        known.messages_saved += 1;
        let expiry = clear_at_ms
            .zip(message.as_ref())
            .map(|(clear_at_ms, message)| StatusMessageExpiry { message: message.clone(), clear_at_ms });
        let saved = self.keep_expiry(&mut known, expiry).await;
        known.expiry_changed.notify_one();
        report(
            crate::PersonPresence {
                user_id: me.to_string(),
                presence: crate::people::presence(&presence),
                status_message: message,
            },
            known.expiry.clone(),
        );
        saved
    }

    async fn keep_expiry(&self, known: &mut Known, expiry: Option<StatusMessageExpiry>) -> Result<(), Error> {
        let store = self.client().state_store();
        let result = if let Some(expiry) = &expiry {
            let bytes = serde_json::to_vec(expiry).map_err(|error| Error::Storage(error.into()))?;
            store.set_custom_value_no_read(EXPIRY_KEY, bytes).await
        } else if !known.expiry_loaded || known.expiry.is_some() {
            store.remove_custom_value(EXPIRY_KEY).await.map(|_| ())
        } else {
            Ok(())
        };
        known.expiry_loaded = true;
        known.expiry = expiry;
        result.map_err(|error| Error::Storage(std::io::Error::other(error)))
    }

    /// Lives with the account. With no expiry it waits for a status-message write.
    pub(crate) async fn watch_status_message(
        &self,
        report_expiry: impl Fn(Option<StatusMessageExpiry>),
        report_presence: impl Fn(crate::PersonPresence),
    ) {
        let changed = {
            let mut known = self.known().await;
            if !known.expiry_loaded {
                match self.client().state_store().get_custom_value(EXPIRY_KEY).await {
                    Ok(bytes) => known.expiry = bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()),
                    Err(error) => tracing::warn!(%error, "could not load the status message expiry"),
                }
                known.expiry_loaded = true;
                if known.expiry.is_some() {
                    report_expiry(known.expiry.clone());
                }
            }
            Arc::clone(&known.expiry_changed)
        };
        loop {
            let wait = {
                // After an Away being announced again, which puts back the message it read.
                let _one_at_a_time = self.status_saves.lock().await;
                let mut known = self.known().await;
                if let Some(expiry) = &known.expiry {
                    let remaining = Duration::from_millis(expiry.clear_at_ms.saturating_sub(crate::engine::now_ms()));
                    if remaining.is_zero() {
                        let presence = sync_presence(known.saved.map(|saved| saved.status), known.synced);
                        match self.expire_status_message(&expiry.message, presence).await {
                            Ok(shown) => {
                                known.messages_saved += 1;
                                if let Err(error) = self.keep_expiry(&mut known, None).await {
                                    tracing::warn!(%error, "could not forget the status message expiry");
                                }
                                report_presence(shown);
                                report_expiry(None);
                                None
                            }
                            Err(error) => {
                                tracing::warn!(%error, "could not clear the status message");
                                Some(EXPIRY_CHECK)
                            }
                        }
                    } else {
                        Some(remaining.min(EXPIRY_CHECK))
                    }
                } else {
                    None
                }
            };
            if let Some(wait) = wait {
                tokio::select! {
                    () = changed.notified() => {}
                    () = tokio::time::sleep(wait) => {}
                }
            } else {
                changed.notified().await;
            }
        }
    }

    /// Read before clearing so a different message from another client survives.
    async fn expire_status_message(
        &self,
        expected: &str,
        presence: PresenceState,
    ) -> Result<crate::PersonPresence, Error> {
        let me = self.user_id()?;
        let check = async {
            let current = self.client().send(get_presence::v3::Request::new(me.clone())).await?;
            let (shown, message) = if current.status_msg.as_deref() == Some(expected) {
                let request = set_presence::v3::Request::new(me.clone(), presence.clone());
                self.client().send(request).await?;
                (presence, None)
            } else {
                (current.presence, crate::people::status_message(current.status_msg.as_deref()))
            };
            let presence = crate::people::presence(&shown);
            Ok::<_, Error>(crate::PersonPresence {
                user_id: me.to_string(),
                presence,
                status_message: message.filter(|_| presence != crate::Presence::Unknown),
            })
        };
        tokio::time::timeout(ANNOUNCE_WAIT, check).await.map_err(|_| Error::TimedOut)?
    }

    /// `report`s what the user shows as the server says now: at start, and when a sync brings a
    /// change, as what a sync or this device's store says may be older than a status message
    /// saved meanwhile. Read without the status's lock, which syncs wait for; a message saved
    /// while reading reported itself, so the read is then dropped. Nothing when the server
    /// can't be read.
    ///
    /// Synapse turns Away back into online whenever the user sends, types or reads: when the
    /// user chose Away and this session announced it, it announces Away again (with saves and
    /// status-message writes held, outside the status's lock) and reports what the server shows
    /// after. While the server keeps showing online, the time to read again and retry.
    pub(crate) async fn report_own_presence(&self, report: impl Fn(crate::PersonPresence)) -> Option<Duration> {
        let me = self.user_id().ok()?;
        let before = self.known().await.messages_saved;
        let Some(mut current) = self.read_own_presence(&me).await else { return self.read_failed(false).await };
        if current.presence == PresenceState::Online && self.away_overridden().await {
            let _one_at_a_time = self.status_saves.lock().await;
            if self.away_overridden().await {
                let announced = self.announce_status(Status::Away).await;
                let mut known = self.known().await;
                // Another status synced in meanwhile, or this failed: the next sync announces, and
                // no backoff waits on it.
                if !announced || known.saved.is_none_or(|saved| saved.status != Status::Away) {
                    known.announced = None;
                    known.outvoted = None;
                }
                drop(known);
                if announced {
                    let Some(again) = self.read_own_presence(&me).await else { return self.read_failed(true).await };
                    current = again;
                    let mut known = self.known().await;
                    // Still Away as chosen (another choice may have synced in meanwhile).
                    let online = current.presence == PresenceState::Online && away_holds(&known);
                    known.outvoted = online.then(|| Outvoted::after(known.outvoted));
                }
            }
        } else if current.presence != PresenceState::Online {
            self.known().await.outvoted = None;
        }
        let presence = crate::people::presence(&current.presence);
        let status_message = match presence {
            crate::Presence::Unknown => None,
            _ => crate::people::status_message(current.status_msg.as_deref()),
        };
        let shown = crate::PersonPresence { user_id: me.to_string(), presence, status_message };
        self.report_read_presence(before, shown, report).await;
        let mut known = self.known().await;
        if !away_holds(&known) {
            known.outvoted = None;
        }
        known.outvoted.map(|outvoted| outvoted.retry_at.saturating_duration_since(tokio::time::Instant::now()))
    }

    /// The user's own presence as the server says now; `None` when it can't be read.
    async fn read_own_presence(&self, me: &matrix_sdk::ruma::UserId) -> Option<get_presence::v3::Response> {
        let read = self.client().send(get_presence::v3::Request::new(me.to_owned()));
        match tokio::time::timeout(ANNOUNCE_WAIT, read).await {
            Ok(Ok(current)) => Some(current),
            Ok(Err(error)) => {
                eprintln!("matrix-engine: could not read the presence of {}: {error}", self.id());
                None
            }
            Err(_) => {
                eprintln!("matrix-engine: reading the presence of {} took too long", self.id());
                None
            }
        }
    }

    /// After a presence read failed, while Away holds: the next wait when corrections back off
    /// (longer), or when `start`ing them (a read after announcing Away again); else none (the
    /// next change the server reports reads again).
    async fn read_failed(&self, start: bool) -> Option<Duration> {
        let mut known = self.known().await;
        if !away_holds(&known) || (known.outvoted.is_none() && !start) {
            known.outvoted = None;
            return None;
        }
        let outvoted = Outvoted::after(known.outvoted);
        known.outvoted = Some(outvoted);
        Some(outvoted.backoff)
    }

    /// Whether the user chose Away, this session announced it, and no other session outvotes it.
    async fn away_overridden(&self) -> bool {
        let known = self.known().await;
        let due = known.outvoted.is_none_or(|outvoted| tokio::time::Instant::now() >= outvoted.retry_at);
        away_holds(&known) && due
    }

    /// `report`s the user's own presence as read when `before` status messages had been saved,
    /// unless one was saved since; under the status's lock, so no save reports in between.
    async fn report_read_presence(
        &self,
        before: u64,
        shown: crate::PersonPresence,
        report: impl Fn(crate::PersonPresence),
    ) {
        let known = self.known().await;
        if known.messages_saved == before {
            report(shown);
        }
        drop(known);
    }

    /// `report`s the status known now, if any: at start, in turn with saves and syncs.
    pub(crate) async fn report_status(&self, report: impl Fn(Status)) {
        if let Some(saved) = self.known().await.saved {
            report(saved.status);
        }
    }

    /// After each sync, which `sent` this presence: takes the status it brought (set here or on
    /// another session) unless a later one is known, and `report`s it. Announces the status when
    /// one came, when the sync sent another presence (it was asked for before a save here, and
    /// may have reached the server after the save's announcement), or when this session hasn't
    /// announced it yet (the first sync, an announcement that failed). Syncing as offline leaves
    /// a session's presence as it was, so hiding needs this on every UI session. Terminal sync
    /// passes no presence to apply saved status without announcing it.
    pub(crate) async fn follow_status(
        &self,
        account_data: &[Raw<matrix_sdk::ruma::events::AnyGlobalAccountDataEvent>],
        sent: Option<&PresenceState>,
        report: impl Fn(Status),
    ) {
        let synced = account_data
            .iter()
            .rev()
            .filter(|raw| raw.get_field::<String>("type").ok().flatten().as_deref() == Some(EVENT_TYPE))
            .find_map(|raw| raw.get_field::<Content>("content").ok().flatten());
        let mut known = self.known().await;
        let came = synced.filter(|synced| known.saved.is_none_or(|saved| saved.changed_at <= synced.changed_at));
        if came.is_some() {
            known.saved = came;
        }
        known.synced = true;
        if let Some(sent) = sent {
            let raced = known.saved.is_some_and(|saved| saved.status.presence() != *sent);
            self.settle(&mut known, came.is_some() || raced).await;
        }
        if let Some(came) = came {
            report(came.status);
        }
    }

    /// After a sync that failed, which `sent` this presence: the server may have applied it
    /// before failing, so when it isn't the current status's, the next sync announces again.
    pub(crate) async fn sync_failed(&self, sent: &PresenceState) {
        let mut known = self.known().await;
        if known.saved.is_some_and(|saved| saved.status.presence() != *sent) {
            known.announced = None;
        }
    }

    /// Announces the latest status if this session hasn't yet, or again when `again`.
    async fn settle(&self, known: &mut Known, again: bool) {
        let Some(saved) = known.saved else { return };
        if again || known.announced != Some(saved.status) {
            known.announced = self.announce_status(saved.status).await.then_some(saved.status);
            known.outvoted = None;
        }
    }

    /// Sets this session's presence to `status` now; false when that failed or took longer than
    /// [`ANNOUNCE_WAIT`]. The status message another client set is kept, so without reading it
    /// first nothing is sent.
    async fn announce_status(&self, status: Status) -> bool {
        let Some(me) = self.client().user_id() else { return false };
        let announced = async {
            let current = self.client().send(get_presence::v3::Request::new(me.to_owned())).await?;
            let mut request = set_presence::v3::Request::new(me.to_owned(), status.presence());
            request.status_msg = current.status_msg;
            self.client().send(request).await.map(|_| ())
        };
        match tokio::time::timeout(ANNOUNCE_WAIT, announced).await {
            Ok(Ok(())) => true,
            Ok(Err(error)) => {
                eprintln!("matrix-engine: could not set the presence of {}: {error}", self.id());
                false
            }
            Err(_) => {
                eprintln!("matrix-engine: setting the presence of {} took too long", self.id());
                false
            }
        }
    }
}

/// Whether the user chose Away and this session announced it: what corrections keep.
fn away_holds(known: &Known) -> bool {
    known.saved.is_some_and(|saved| saved.status == Status::Away) && known.announced == Some(Status::Away)
}

/// The presence a sync announces. Until the first sync has caught up, none (offline marks no
/// one): the status saved here may be stale, and one set elsewhere meanwhile could be Hidden.
/// After that the saved status, or Online when none was ever set.
pub(crate) fn sync_presence(saved: Option<Status>, caught_up: bool) -> PresenceState {
    match saved {
        _ if !caught_up => PresenceState::Offline,
        Some(status) => status.presence(),
        None => PresenceState::Online,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn each_status_should_announce_its_matrix_presence() {
        assert_eq!(Status::Online.presence(), PresenceState::Online);
        assert_eq!(Status::Away.presence(), PresenceState::Unavailable);
        assert_eq!(Status::Hidden.presence(), PresenceState::Offline);
    }

    #[test]
    fn a_sync_before_the_status_is_known_should_not_announce_the_user_online() {
        assert_eq!(sync_presence(None, false), PresenceState::Offline);
    }

    #[test]
    fn a_sync_after_catching_up_without_a_saved_status_should_announce_the_user_online() {
        assert_eq!(sync_presence(None, true), PresenceState::Online);
    }

    #[test]
    fn a_saved_status_should_decide_every_sync_after_catching_up() {
        assert_eq!(sync_presence(Some(Status::Hidden), true), PresenceState::Offline);
        assert_eq!(sync_presence(Some(Status::Away), true), PresenceState::Unavailable);
    }

    #[test]
    fn a_stale_saved_status_should_not_be_announced_before_catching_up() {
        assert_eq!(sync_presence(Some(Status::Online), false), PresenceState::Offline);
    }

    #[test]
    fn the_status_should_be_stored_by_name_with_when_it_changed() {
        let json = serde_json::to_value(Content { status: Status::Hidden, changed_at: 7 }).unwrap();
        assert_eq!(json, json!({ "status": "Hidden", "changed_at": 7 }));
    }

    #[test]
    fn a_status_saved_without_a_time_should_still_be_read() {
        let content: Content = serde_json::from_value(json!({ "status": "Away" })).unwrap();
        assert_eq!((content.status, content.changed_at), (Status::Away, 0));
    }

    /// A homeserver for status tests: each sync brings `synced` as the status event (none when
    /// `Value::Null`), presence reads answer with `message` (or fail when `readable` says so), and
    /// every PUT is recorded as (request line, JSON body).
    struct Homeserver {
        server: crate::test_server::Server,
        writes: Arc<Mutex<Vec<(String, Value)>>>,
    }

    impl Homeserver {
        fn new(synced: Value, message: Option<&'static str>, readable: impl Fn() -> bool + Send + 'static) -> Self {
            let writes = Arc::new(Mutex::new(Vec::new()));
            let captured = writes.clone();
            let server = crate::test_server::Server::new(move |request| {
                if request.starts_with("PUT") {
                    let line = request.lines().next().unwrap_or_default().to_owned();
                    let body = request.split("\r\n\r\n").nth(1).unwrap_or_default();
                    captured.lock().unwrap().push((line, serde_json::from_str(body).unwrap()));
                    return json!({});
                }
                if request.starts_with("GET") && request.contains("/presence/") {
                    return if readable() { json!({ "presence": "online", "status_msg": message }) } else { json!({}) };
                }
                let mut response = crate::test_server::thread_response(request);
                if request.contains("/sync?") && !synced.is_null() {
                    response["account_data"] = json!({ "events": [{ "type": EVENT_TYPE, "content": synced }] });
                }
                response
            });
            Self { server, writes }
        }

        fn plain() -> Self {
            Self::new(Value::Null, None, || true)
        }

        async fn account(&self) -> Account {
            Account::for_test(&self.server.url()).await
        }

        /// The bodies of the PUTs whose request line contains `path`.
        fn sent(&self, path: &str) -> Vec<Value> {
            let writes = self.writes.lock().unwrap();
            writes.iter().filter(|(line, _)| line.contains(path)).map(|(_, body)| body.clone()).collect()
        }

        fn presence(&self) -> Vec<Value> {
            self.sent("/presence/").into_iter().map(|body| body["presence"].clone()).collect()
        }
    }

    async fn sync(account: &Account) -> matrix_sdk::sync::SyncResponse {
        let settings = matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO);
        account.client().sync_once(settings).await.unwrap()
    }

    /// A presence `report` that keeps what it hears.
    fn shown() -> (Arc<Mutex<Vec<crate::PersonPresence>>>, impl Fn(crate::PersonPresence)) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let keep = heard.clone();
        (heard, move |me| keep.lock().unwrap().push(me))
    }

    /// A `report` that keeps what it hears.
    fn reports() -> (Arc<Mutex<Vec<Status>>>, impl Fn(Status)) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let keep = heard.clone();
        (heard, move |status| keep.lock().unwrap().push(status))
    }

    #[tokio::test]
    async fn setting_a_status_should_save_it_announce_it_and_report_it() {
        let server = Homeserver::plain();
        let account = server.account().await;
        let (heard, report) = reports();
        account.set_status(Status::Hidden, 10, report).await.unwrap();
        assert_eq!(server.sent("/account_data/chat.bettermatrix.status")[0]["status"], "Hidden");
        assert_eq!(server.presence(), vec![json!("offline")]);
        assert_eq!(*heard.lock().unwrap(), vec![Status::Hidden]);
    }

    #[tokio::test]
    async fn setting_a_status_should_keep_the_status_message_set_elsewhere() {
        let server = Homeserver::new(Value::Null, Some("On a train"), || true);
        server.account().await.set_status(Status::Away, 10, |_| {}).await.unwrap();
        assert_eq!(server.sent("/presence/")[0]["status_msg"], "On a train");
    }

    #[tokio::test]
    async fn a_status_message_that_cannot_be_read_should_not_be_overwritten() {
        let server = Homeserver::new(Value::Null, None, || false);
        server.account().await.set_status(Status::Away, 10, |_| {}).await.unwrap();
        assert!(server.presence().is_empty());
    }

    #[tokio::test]
    async fn the_status_should_come_from_this_devices_copy_at_first() {
        let server = Homeserver::new(json!({ "status": "Away" }), None, || true);
        let account = server.account().await;
        sync(&account).await;
        assert_eq!(account.status().await, Some(Status::Away));
    }

    #[tokio::test]
    async fn an_earlier_choice_saved_after_a_later_one_should_not_win() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Hidden, 20, |_| {}).await.unwrap();
        let (heard, report) = reports();
        account.set_status(Status::Online, 10, report).await.unwrap();
        assert_eq!(server.sent("/account_data/").len(), 1);
        assert_eq!(*heard.lock().unwrap(), vec![Status::Hidden]);
        assert_eq!(account.status().await, Some(Status::Hidden));
    }

    #[tokio::test]
    async fn a_later_status_synced_while_saving_should_be_put_back_on_the_server() {
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (released, saving) = (Mutex::new(released), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let writes = Arc::new(Mutex::new(Vec::new()));
        let (seen, captured) = (saving.clone(), writes.clone());
        let server = crate::test_server::Server::new(move |request| {
            if request.starts_with("PUT") && request.contains("/account_data/") {
                let body = request.split("\r\n\r\n").nth(1).unwrap_or_default();
                captured.lock().unwrap().push(serde_json::from_str::<Value>(body).unwrap());
                // The first save waits until the test let a later status in.
                if !seen.swap(true, Ordering::Relaxed) {
                    released.lock().unwrap().recv().unwrap();
                }
            }
            json!({})
        });
        let account = Account::for_test(&server.url()).await;
        let (heard, report) = reports();
        let later_status_syncs = async {
            while !saving.load(Ordering::Relaxed) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let mut known = account.status.lock().await;
            known.saved = Some(Content { status: Status::Hidden, changed_at: 50 });
            drop(known);
            release.send(()).unwrap();
        };
        let (saved, ()) = tokio::join!(account.set_status(Status::Online, 10, report), later_status_syncs);
        saved.unwrap();
        let statuses: Vec<Value> = writes.lock().unwrap().iter().map(|body| body["status"].clone()).collect();
        assert_eq!(statuses, vec![json!("Online"), json!("Hidden")]);
        assert_eq!(*heard.lock().unwrap(), vec![Status::Hidden]);
    }

    #[tokio::test]
    async fn a_save_older_than_a_synced_status_should_keep_the_synced_one() {
        let server = Homeserver::new(json!({ "status": "Hidden", "changed_at": 50 }), None, || true);
        let account = server.account().await;
        account.follow_status(&sync(&account).await.account_data, Some(&PresenceState::Offline), |_| {}).await;
        let (heard, report) = reports();
        account.set_status(Status::Online, 10, report).await.unwrap();
        assert_eq!(*heard.lock().unwrap(), vec![Status::Hidden]);
        assert_eq!(server.presence(), vec![json!("offline")]);
    }

    #[tokio::test]
    async fn an_older_status_a_sync_brings_should_not_undo_a_save() {
        let server = Homeserver::new(json!({ "status": "Online", "changed_at": 5 }), None, || true);
        let account = server.account().await;
        account.set_status(Status::Hidden, 10, |_| {}).await.unwrap();
        let (heard, report) = reports();
        account.follow_status(&sync(&account).await.account_data, Some(&PresenceState::Offline), report).await;
        assert!(heard.lock().unwrap().is_empty());
        assert_eq!(account.status().await, Some(Status::Hidden));
        assert_eq!(server.presence(), vec![json!("offline")]);
    }

    #[tokio::test]
    async fn a_sync_answered_before_a_save_should_not_bring_the_old_status_back() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Hidden, 10, |_| {}).await.unwrap();
        account.follow_status(&sync(&account).await.account_data, Some(&PresenceState::Offline), |_| {}).await;
        assert_eq!(account.status().await, Some(Status::Hidden));
        assert_eq!(server.presence(), vec![json!("offline")]);
    }

    #[tokio::test]
    async fn a_sync_that_sent_the_presence_from_before_a_save_should_be_followed_by_the_saved_one() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Hidden, 10, |_| {}).await.unwrap();
        account.follow_status(&[], Some(&PresenceState::Online), |_| {}).await;
        assert_eq!(server.presence(), vec![json!("offline"), json!("offline")]);
    }

    #[tokio::test]
    async fn a_failed_sync_that_sent_the_presence_from_before_a_save_should_be_followed_by_the_saved_one() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Hidden, 10, |_| {}).await.unwrap();
        account.sync_failed(&PresenceState::Online).await;
        account.follow_status(&[], Some(&PresenceState::Offline), |_| {}).await;
        assert_eq!(server.presence(), vec![json!("offline"), json!("offline")]);
    }

    #[tokio::test]
    async fn a_failed_sync_that_sent_the_current_presence_should_not_announce_again() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Hidden, 10, |_| {}).await.unwrap();
        account.sync_failed(&PresenceState::Offline).await;
        account.follow_status(&[], Some(&PresenceState::Offline), |_| {}).await;
        assert_eq!(server.presence(), vec![json!("offline")]);
    }

    #[tokio::test]
    async fn a_status_a_sync_brings_should_be_announced_from_this_session_and_reported() {
        let server = Homeserver::new(json!({ "status": "Hidden", "changed_at": 5 }), None, || true);
        let account = server.account().await;
        let (heard, report) = reports();
        account.follow_status(&sync(&account).await.account_data, Some(&PresenceState::Offline), report).await;
        assert_eq!(*heard.lock().unwrap(), vec![Status::Hidden]);
        assert_eq!(server.presence(), vec![json!("offline")]);
    }

    #[tokio::test]
    async fn a_sync_without_a_status_should_announce_and_report_nothing() {
        let server = Homeserver::plain();
        let account = server.account().await;
        let (heard, report) = reports();
        account.follow_status(&[], Some(&PresenceState::Offline), report).await;
        assert!(heard.lock().unwrap().is_empty() && server.presence().is_empty());
    }

    #[tokio::test]
    async fn an_announcement_that_failed_should_be_tried_again_after_the_next_sync() {
        let reads = Arc::new(AtomicUsize::new(0));
        // The first presence read fails, later ones succeed.
        let server =
            Homeserver::new(json!({ "status": "Hidden" }), None, move || reads.fetch_add(1, Ordering::Relaxed) > 0);
        let account = server.account().await;
        account.follow_status(&sync(&account).await.account_data, Some(&PresenceState::Offline), |_| {}).await;
        assert!(server.presence().is_empty());
        account.follow_status(&[], Some(&PresenceState::Offline), |_| {}).await;
        assert_eq!(server.presence().len(), 1);
        account.follow_status(&[], Some(&PresenceState::Offline), |_| {}).await;
        assert_eq!(server.presence().len(), 1, "announced once it went through");
    }

    #[tokio::test]
    async fn a_status_message_should_be_announced_trimmed_with_the_status_presence() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        account.follow_status(&[], Some(&PresenceState::Unavailable), |_| {}).await;
        let (heard, report) = shown();
        account.set_status_message(Some("  🌴 On vacation "), None, 1, |me, _| report(me)).await.unwrap();
        let sent = server.sent("/presence/");
        assert_eq!(sent.last(), Some(&json!({ "presence": "unavailable", "status_msg": "🌴 On vacation" })));
        let me = heard.lock().unwrap().pop().unwrap();
        assert_eq!((me.presence, me.status_message.as_deref()), (crate::Presence::Away, Some("🌴 On vacation")));
    }

    #[tokio::test]
    async fn a_blank_status_message_should_clear_it() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.follow_status(&[], Some(&PresenceState::Online), |_| {}).await;
        let (heard, report) = shown();
        account.set_status_message(Some("   "), None, 1, |me, _| report(me)).await.unwrap();
        assert_eq!(server.sent("/presence/").last(), Some(&json!({ "presence": "online" })));
        assert_eq!(heard.lock().unwrap().pop().map(|me| me.status_message), Some(None));
    }

    #[tokio::test]
    async fn replacing_a_timed_status_message_should_forget_its_deadline() {
        let server = Homeserver::plain();
        let account = server.account().await;
        let clear_at_ms = crate::engine::now_ms() + 60_000;
        account.set_status_message(Some("Out"), Some(clear_at_ms), 1, |_, _| {}).await.unwrap();
        let store = account.client().state_store();
        let saved = store.get_custom_value(EXPIRY_KEY).await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<StatusMessageExpiry>(&saved).unwrap(),
            StatusMessageExpiry { message: "Out".into(), clear_at_ms },
        );
        account.set_status_message(Some("Back"), None, 2, |_, _| {}).await.unwrap();
        assert_eq!(store.get_custom_value(EXPIRY_KEY).await.unwrap(), None);
    }

    #[tokio::test]
    async fn saving_a_status_message_with_a_past_deadline_should_not_store_an_expiry() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status_message(Some("Out"), Some(1), 1, |_, _| {}).await.unwrap();
        assert_eq!(account.client().state_store().get_custom_value(EXPIRY_KEY).await.unwrap(), None);
    }

    /// Start the worker with an overdue deadline loaded from the store, as on a restart.
    async fn run_overdue_expiry(account: &Account) -> crate::PersonPresence {
        let expiry = StatusMessageExpiry { message: "Out".into(), clear_at_ms: 1 };
        let store = account.client().state_store();
        store.set_custom_value_no_read(EXPIRY_KEY, serde_json::to_vec(&expiry).unwrap()).await.unwrap();
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let watch = account.watch_status_message(|_| {}, |shown| send.send(shown).unwrap());
        let shown = tokio::select! {
            () = watch => unreachable!("the account is still running"),
            shown = tokio::time::timeout(Duration::from_secs(5), receive.recv()) => shown.unwrap().unwrap(),
        };
        assert_eq!(store.get_custom_value(EXPIRY_KEY).await.unwrap(), None);
        shown
    }

    #[tokio::test]
    async fn an_overdue_status_message_should_clear_after_the_device_reopens() {
        let server = Homeserver::new(Value::Null, Some("Out"), || true);
        let account = server.account().await;
        account.follow_status(&[], Some(&PresenceState::Online), |_| {}).await;
        let shown = run_overdue_expiry(&account).await;
        assert_eq!(shown.status_message, None);
        assert_eq!(server.sent("/presence/"), [json!({ "presence": "online" })]);
    }

    #[tokio::test]
    async fn an_expiry_should_leave_a_status_message_changed_on_another_client_alone() {
        let server = Homeserver::new(Value::Null, Some("Back"), || true);
        let shown = run_overdue_expiry(&server.account().await).await;
        assert_eq!(shown.status_message.as_deref(), Some("Back"));
        assert!(server.sent("/presence/").is_empty());
    }

    #[tokio::test]
    async fn the_users_own_presence_should_be_read_from_the_server() {
        let server = Homeserver::new(Value::Null, Some("🌴 Out"), || true);
        let account = server.account().await;
        let (heard, report) = shown();
        account.report_own_presence(report).await;
        let me = heard.lock().unwrap().pop().unwrap();
        assert_eq!((me.presence, me.status_message.as_deref()), (crate::Presence::Online, Some("🌴 Out")));
    }

    #[tokio::test]
    async fn own_presence_read_before_a_status_message_was_saved_should_be_dropped() {
        let server = Homeserver::plain();
        let account = server.account().await;
        let read =
            crate::PersonPresence { user_id: "@me:x".into(), presence: crate::Presence::Online, status_message: None };
        account.set_status_message(Some("Out"), None, 1, |_, _| {}).await.unwrap();
        let (heard, report) = shown();
        account.report_read_presence(0, read, report).await;
        assert!(heard.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_rejected_status_message_should_not_drop_a_presence_read() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.known().await.message_number = 1;
        let read =
            crate::PersonPresence { user_id: "@me:x".into(), presence: crate::Presence::Online, status_message: None };
        let (heard, report) = shown();
        account.report_read_presence(0, read, report).await;
        assert_eq!(heard.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reading_own_presence_should_not_hold_the_status_for_syncs() {
        // The server says when a presence read arrives, and answers it only once told to.
        let (arrived, arrival) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel::<()>();
        let (arrived, answered) = (Mutex::new(arrived), Mutex::new(answered));
        let server = Homeserver::new(Value::Null, Some("Out"), move || {
            let _ = arrived.lock().unwrap().send(());
            answered.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).is_ok()
        });
        let account = Arc::new(server.account().await);
        let reading = {
            let account = Arc::clone(&account);
            tokio::spawn(async move { account.report_own_presence(|_| {}).await })
        };
        let wait = std::time::Duration::from_secs(5);
        tokio::task::spawn_blocking(move || arrival.recv_timeout(wait)).await.unwrap().unwrap();
        let status = tokio::time::timeout(std::time::Duration::from_secs(1), account.status()).await;
        answer.send(()).unwrap();
        reading.await.unwrap();
        assert!(status.is_ok(), "a sync could read the status while presence was being read");
    }

    /// A homeserver whose presence is what was last put (online at first), with `message`;
    /// `presence` sets it as another request would, Synapse's bump after a message say.
    fn following_presence(message: &'static str) -> (crate::test_server::Server, Arc<Mutex<Vec<String>>>) {
        let presence = Arc::new(Mutex::new(vec!["online".to_owned()]));
        let state = presence.clone();
        let server = crate::test_server::Server::new(move |request| {
            if request.contains("/presence/") && request.starts_with("PUT") {
                let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or_default()).unwrap();
                state.lock().unwrap().push(body["presence"].as_str().unwrap().to_owned());
                return json!({});
            }
            if request.contains("/presence/") {
                return json!({ "presence": state.lock().unwrap().last().unwrap(), "status_msg": message });
            }
            if request.starts_with("PUT") {
                return json!({});
            }
            crate::test_server::thread_response(request)
        });
        (server, presence)
    }

    #[tokio::test]
    async fn away_the_server_turned_online_should_be_announced_again() {
        let (server, presence) = following_presence("Lunch");
        let account = Account::for_test(&server.url()).await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        presence.lock().unwrap().push("online".to_owned());
        let (heard, report) = shown();
        account.report_own_presence(report).await;
        assert_eq!(presence.lock().unwrap().last().map(String::as_str), Some("unavailable"));
        let me = heard.lock().unwrap().pop().unwrap();
        assert_eq!((me.presence, me.status_message.as_deref()), (crate::Presence::Away, Some("Lunch")));
    }

    #[tokio::test]
    async fn away_another_session_keeps_online_should_be_announced_again_only_once() {
        // Every read says online, as Synapse does while another of the user's sessions is.
        let server = Homeserver::new(Value::Null, Some("Lunch"), || true);
        let account = server.account().await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let (heard, report) = shown();
        account.report_own_presence(&report).await;
        account.report_own_presence(&report).await;
        assert_eq!(server.presence(), [json!("unavailable"), json!("unavailable")]);
        let shown: Vec<_> = heard.lock().unwrap().iter().map(|me| me.presence).collect();
        assert_eq!(shown, [crate::Presence::Online, crate::Presence::Online], "what others see");
    }

    #[tokio::test]
    async fn announcing_away_again_should_not_hold_the_status_for_syncs() {
        // The third presence read (the one announcing Away again) waits until told to answer.
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let (arrived, arrival) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel::<()>();
        let (arrived, answered) = (Mutex::new(arrived), Mutex::new(answered));
        let server = Homeserver::new(Value::Null, Some("Lunch"), move || {
            if reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2 {
                let _ = arrived.lock().unwrap().send(());
                return answered.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).is_ok();
            }
            true
        });
        let account = Arc::new(server.account().await);
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let reading = {
            let account = Arc::clone(&account);
            tokio::spawn(async move { account.report_own_presence(|_| {}).await })
        };
        let wait = std::time::Duration::from_secs(5);
        tokio::task::spawn_blocking(move || arrival.recv_timeout(wait)).await.unwrap().unwrap();
        let status = tokio::time::timeout(std::time::Duration::from_secs(1), account.status()).await;
        answer.send(()).unwrap();
        reading.await.unwrap();
        assert!(status.is_ok(), "a sync could read the status while Away was announced again");
    }

    #[tokio::test]
    async fn away_still_online_after_its_backoff_should_be_announced_again() {
        let server = Homeserver::new(Value::Null, Some("Lunch"), || true);
        let account = server.account().await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let retry = account.report_own_presence(|_| {}).await;
        assert!(retry.is_some_and(|retry| retry > Duration::from_secs(20)), "{retry:?}");
        if let Some(outvoted) = account.known().await.outvoted.as_mut() {
            outvoted.retry_at = tokio::time::Instant::now();
        }
        account.report_own_presence(|_| {}).await;
        assert_eq!(server.presence(), [json!("unavailable"), json!("unavailable"), json!("unavailable")]);
    }

    #[tokio::test]
    async fn a_failed_away_announcement_after_a_backoff_should_leave_the_retry_to_the_next_sync() {
        let puts = Arc::new(Mutex::new(0));
        let counted = puts.clone();
        let server = crate::test_server::Server::new(move |request| {
            if request.contains("/presence/") && request.starts_with("PUT") {
                let mut puts = counted.lock().unwrap();
                *puts += 1;
                let refused =
                    json!({ crate::test_server::NOT_FOUND_STATUS: true, "errcode": "M_NOT_FOUND", "error": "no" });
                return if *puts == 3 { refused } else { json!({}) };
            }
            if request.contains("/presence/") {
                return json!({ "presence": "online", "status_msg": "Lunch" });
            }
            if request.starts_with("PUT") {
                return json!({});
            }
            crate::test_server::thread_response(request)
        });
        let account = Account::for_test(&server.url()).await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        assert!(account.report_own_presence(|_| {}).await.is_some(), "backing off");
        if let Some(outvoted) = account.known().await.outvoted.as_mut() {
            outvoted.retry_at = tokio::time::Instant::now();
        }
        assert_eq!(account.report_own_presence(|_| {}).await, None, "no read again at once");
    }

    #[tokio::test]
    async fn a_presence_read_failing_while_backing_off_should_wait_longer() {
        let readable = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let reads = readable.clone();
        let server =
            Homeserver::new(Value::Null, Some("Lunch"), move || reads.load(std::sync::atomic::Ordering::SeqCst));
        let account = server.account().await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let first = account.report_own_presence(|_| {}).await.unwrap();
        if let Some(outvoted) = account.known().await.outvoted.as_mut() {
            outvoted.retry_at = tokio::time::Instant::now();
        }
        readable.store(false, std::sync::atomic::Ordering::SeqCst);
        let next = account.report_own_presence(|_| {}).await;
        assert!(next.is_some_and(|next| next > first), "{first:?} then {next:?}");
    }

    /// A homeserver whose presence reads answer as `answer` says by their number, from 0, and
    /// whose fourth read (the one checking an Away announced again) waits until told to answer.
    fn held_check() -> (Homeserver, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let (arrived, arrival) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel::<()>();
        let (arrived, answered) = (Mutex::new(arrived), Mutex::new(answered));
        let server = Homeserver::new(Value::Null, Some("Lunch"), move || {
            if reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 3 {
                let _ = arrived.lock().unwrap().send(());
                return answered.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).is_ok();
            }
            true
        });
        (server, arrival, answer)
    }

    #[tokio::test]
    async fn online_chosen_elsewhere_while_away_is_checked_should_end_the_retries() {
        let (server, arrival, answer) = held_check();
        let account = Arc::new(server.account().await);
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let correcting = {
            let account = Arc::clone(&account);
            tokio::spawn(async move {
                let (heard, report) = shown();
                let retry = account.report_own_presence(report).await;
                let heard = heard.lock().unwrap().pop();
                (retry, heard)
            })
        };
        let wait = std::time::Duration::from_secs(5);
        tokio::task::spawn_blocking(move || arrival.recv_timeout(wait)).await.unwrap().unwrap();
        // As a sync brings it, without announcing: the server answers one request at a time.
        let online = json!({ "type": EVENT_TYPE, "content": { "status": "Online", "changed_at": 20 } });
        account.follow_status(&[Raw::new(&online).unwrap().cast_unchecked()], None, |_| {}).await;
        answer.send(()).unwrap();
        let (retry, heard) = correcting.await.unwrap();
        assert_eq!(retry, None, "Online holds: nothing to retry");
        assert_eq!(heard.map(|me| me.presence), Some(crate::Presence::Online), "the check was read");
    }

    #[tokio::test]
    async fn a_failed_check_of_away_announced_again_should_start_the_backoff() {
        let (server, arrival, answer) = held_check();
        let account = Arc::new(server.account().await);
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let correcting = {
            let account = Arc::clone(&account);
            tokio::spawn(async move { account.report_own_presence(|_| {}).await })
        };
        let wait = std::time::Duration::from_secs(5);
        tokio::task::spawn_blocking(move || arrival.recv_timeout(wait)).await.unwrap().unwrap();
        // Unanswered: the check reads nothing.
        drop(answer);
        let retry = correcting.await.unwrap();
        assert_eq!(retry, Some(OUTVOTED_FIRST));
    }

    #[tokio::test]
    async fn a_failed_away_announcement_should_be_tried_again_after_the_next_sync() {
        let puts = Arc::new(Mutex::new(0));
        let counted = puts.clone();
        let server = crate::test_server::Server::new(move |request| {
            if request.contains("/presence/") && request.starts_with("PUT") {
                let mut puts = counted.lock().unwrap();
                *puts += 1;
                // Refused outright, so the client doesn't retry it.
                let refused =
                    json!({ crate::test_server::NOT_FOUND_STATUS: true, "errcode": "M_NOT_FOUND", "error": "no" });
                return if *puts == 2 { refused } else { json!({}) };
            }
            if request.contains("/presence/") {
                return json!({ "presence": "online", "status_msg": "Lunch" });
            }
            if request.starts_with("PUT") {
                return json!({});
            }
            crate::test_server::thread_response(request)
        });
        let account = Account::for_test(&server.url()).await;
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        account.report_own_presence(|_| {}).await;
        assert_eq!(*puts.lock().unwrap(), 2, "the second announcement failed");
        account.follow_status(&[], Some(&PresenceState::Unavailable), |_| {}).await;
        assert_eq!(*puts.lock().unwrap(), 3);
    }

    #[tokio::test]
    async fn a_status_message_cleared_while_away_is_announced_again_should_stay_cleared() {
        // The third presence read (the one announcing Away again) waits until told to answer.
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let (arrived, arrival) = std::sync::mpsc::channel::<()>();
        let (answer, answered) = std::sync::mpsc::channel::<()>();
        let (arrived, answered) = (Mutex::new(arrived), Mutex::new(answered));
        let server = Homeserver::new(Value::Null, Some("Lunch"), move || {
            if reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2 {
                let _ = arrived.lock().unwrap().send(());
                return answered.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).is_ok();
            }
            true
        });
        let account = Arc::new(server.account().await);
        account.set_status(Status::Away, 10, |_| {}).await.unwrap();
        let correcting = {
            let account = Arc::clone(&account);
            tokio::spawn(async move { account.report_own_presence(|_| {}).await })
        };
        let wait = std::time::Duration::from_secs(5);
        tokio::task::spawn_blocking(move || arrival.recv_timeout(wait)).await.unwrap().unwrap();
        let clearing = {
            let account = Arc::clone(&account);
            tokio::spawn(async move { account.set_status_message(None, None, 1, |_, _| {}).await })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        answer.send(()).unwrap();
        correcting.await.unwrap();
        clearing.await.unwrap().unwrap();
        let last = server.sent("/presence/").pop().unwrap();
        assert_eq!(last.get("status_msg"), None, "the message came back: {last}");
    }

    #[tokio::test]
    async fn online_read_while_online_was_chosen_should_announce_nothing_again() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status(Status::Online, 10, |_| {}).await.unwrap();
        account.report_own_presence(|_| {}).await;
        assert_eq!(server.presence(), [json!("online")]);
    }

    #[tokio::test]
    async fn an_unreadable_own_presence_should_report_nothing() {
        let server = Homeserver::new(Value::Null, Some("🌴 Out"), || false);
        let account = server.account().await;
        let (heard, report) = shown();
        account.report_own_presence(report).await;
        assert!(heard.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_status_message_set_before_a_sync_brought_the_status_should_go_out_offline() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status_message(Some("Out"), None, 1, |_, _| {}).await.unwrap();
        assert_eq!(server.sent("/presence/"), vec![json!({ "presence": "offline", "status_msg": "Out" })]);
    }

    #[tokio::test]
    async fn an_earlier_status_message_saved_after_a_later_one_should_be_dropped() {
        let server = Homeserver::plain();
        let account = server.account().await;
        account.set_status_message(None, None, 2, |_, _| {}).await.unwrap();
        let (heard, report) = shown();
        account.set_status_message(Some("Out"), None, 1, |me, _| report(me)).await.unwrap();
        assert_eq!(server.sent("/presence/").len(), 1);
        assert!(heard.lock().unwrap().is_empty());
    }
}
