//! Drafts: what the user was writing in a room or thread and left unsent, kept in this device's
//! store (the SDK's composer drafts) so it is still there after leaving, or after a restart.
//! Only the text and its formatting are kept: replies and attachments live with the app's
//! composer while it runs. The SDK can't list the drafts it keeps, so the account keeps an index
//! of the timelines holding one, and when each was last written, beside them in the same store
//! ([`Account::drafts`] lists them for the Drafts page).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use matrix_sdk::{ComposerDraft, ComposerDraftType};
use tokio::sync::{mpsc, oneshot};

use crate::Error;
use crate::account::Account;
use crate::model::TimelineKey;

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Jobs run one at a time in the order they were asked for. One account's draft reads and
/// writes go through one, so a write never lands after a later one (a draft written back after
/// the clear that followed its send) and a read sees every write asked for before it; its room
/// tags, unread marks and keywords go through another (`Account::organising`).
#[derive(Clone, Debug, Default)]
pub(crate) struct DraftQueue(Arc<OnceLock<mpsc::UnboundedSender<Job>>>);

impl DraftQueue {
    /// Queues `job` at once (not when the returned future is first polled); the answer comes once
    /// every job queued before it has run. Call within the engine's runtime.
    pub(crate) fn run<T, F>(&self, job: F) -> impl Future<Output = Result<T, Error>> + use<T, F>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, Error>> + Send + 'static,
    {
        let queue = self.0.get_or_init(|| {
            let (queue, mut jobs) = mpsc::unbounded_channel::<Job>();
            tokio::spawn(async move {
                while let Some(job) = jobs.recv().await {
                    job.await;
                }
            });
            queue
        });
        let (answer, answered) = oneshot::channel();
        let _ = queue.send(Box::pin(async move {
            let _ = answer.send(job.await);
        }));
        async move { answered.await.unwrap_or(Err(Error::Cancelled)) }
    }
}

/// Where the index of timelines holding a draft is kept in the account's store.
const INDEX: &[u8] = b"chat.bettermatrix.drafts";

/// One timeline holding a draft, as the index keeps it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Indexed {
    room_id: String,
    thread: Option<String>,
    /// When the draft was last written, in milliseconds since the epoch.
    updated_ms: u64,
}

/// The index: the timelines holding a draft, and whether the rooms' drafts kept before it existed
/// were looked for. That happens once, at the first listing: every draft written since is indexed
/// as it is written, and the look holds the account's draft queue for a read per known room.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Index {
    scanned: bool,
    entries: Vec<Indexed>,
}

impl Indexed {
    fn key(&self) -> TimelineKey {
        TimelineKey { room_id: self.room_id.clone(), thread: self.thread.clone() }
    }
}

/// A draft kept on this device, for the Drafts page: where it is being written, what it says,
/// and when it was last written.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(serde::Serialize, serde::Deserialize, ts_rs::TS))]
pub struct KeptDraft {
    /// The room or thread written in.
    pub key: TimelineKey,
    /// The text and its formatting.
    pub draft: Draft,
    /// When it was last written, in milliseconds since the epoch.
    pub updated_ms: u64,
}

/// A message being written and not sent yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(serde::Serialize, serde::Deserialize, ts_rs::TS))]
pub struct Draft {
    /// The text.
    pub body: String,
    /// Its formatting as Matrix HTML, when it has any.
    pub html: Option<String>,
}

impl Account {
    /// Keeps `draft` for the timeline `key`, replacing what was kept; `None` forgets it. The
    /// index is written first when keeping and last when forgetting, so a crash between the two
    /// writes leaves at most an index entry without a draft, which listing drops, and never a
    /// draft the Drafts page can't find.
    pub async fn save_draft(&self, key: &TimelineKey, draft: Option<Draft>) -> Result<(), Error> {
        let room = self.room(&key.room_id)?;
        let thread = key.thread.as_deref().map(matrix_sdk::ruma::EventId::parse).transpose()?;
        match draft.filter(|draft| !draft.body.trim().is_empty()) {
            Some(Draft { body, html }) => {
                let draft = ComposerDraft {
                    plain_text: body,
                    html_text: html,
                    draft_type: ComposerDraftType::NewMessage,
                    attachments: Vec::new(),
                };
                self.index_draft(key, Some(crate::engine::now_ms())).await?;
                room.save_composer_draft(draft, thread.as_deref()).await?;
                Ok(())
            }
            None => {
                room.clear_composer_draft(thread.as_deref()).await?;
                self.index_draft(key, None).await
            }
        }
    }

    /// Every draft this account keeps in the rooms it is in, the one written last first. The
    /// index is written back as listed: drafts gone from the store, or of rooms the account no
    /// longer knows, leave it; those of rooms it left stay unlisted, for a rejoin; and at the
    /// first listing, each known room's own draft kept before the index existed joins it, unlisted
    /// while the room isn't joined (a thread's joins when read, [`Account::read_draft`]).
    pub async fn drafts(&self) -> Result<Vec<KeptDraft>, Error> {
        let index = self.draft_index().await?;
        let mut kept = Vec::new();
        let mut away = Vec::new();
        for indexed in &index.entries {
            let key = indexed.key();
            if !self.joined(&key.room_id) {
                if self.room(&key.room_id).is_ok() {
                    away.push(indexed.clone());
                }
            } else if let Some(draft) = self.load_draft(&key).await? {
                kept.push(KeptDraft { key, draft, updated_ms: indexed.updated_ms });
            }
        }
        let now = crate::engine::now_ms();
        // Every room the store knows, joined or not: one left here may have been joined again
        // elsewhere, and its draft shows once this device hears so.
        for room in self.client().rooms().into_iter().filter(|_| !index.scanned) {
            let key = TimelineKey::room(room.room_id().as_str());
            if kept.iter().any(|draft| draft.key == key) || away.iter().any(|indexed| indexed.key() == key) {
                continue;
            }
            if let Some(draft) = self.load_draft(&key).await? {
                if room.state() == matrix_sdk::RoomState::Joined {
                    kept.push(KeptDraft { key, draft, updated_ms: now });
                } else {
                    away.push(Indexed { room_id: key.room_id, thread: None, updated_ms: now });
                }
            }
        }
        let entries: Vec<Indexed> = kept
            .iter()
            .map(|draft| Indexed {
                room_id: draft.key.room_id.clone(),
                thread: draft.key.thread.clone(),
                updated_ms: draft.updated_ms,
            })
            .chain(away)
            .collect();
        if !index.scanned
            || entries.len() != index.entries.len()
            || entries.iter().any(|indexed| !index.entries.contains(indexed))
        {
            self.write_draft_index(&Index { scanned: true, entries }).await?;
        }
        kept.sort_by_key(|kept| std::cmp::Reverse(kept.updated_ms));
        Ok(kept)
    }

    /// The draft kept for the timeline `key`, as a composer reads it: one kept before the index
    /// existed joins the index now (a thread's, which listing can't find).
    pub async fn read_draft(&self, key: &TimelineKey) -> Result<Option<Draft>, Error> {
        let draft = self.load_draft(key).await?;
        if draft.is_some() {
            // The draft still comes back if indexing it fails; the next read tries again.
            let _ = self.index_unindexed(key).await;
        }
        Ok(draft)
    }

    /// Adds `key` to the index, as written now, unless it is there already.
    async fn index_unindexed(&self, key: &TimelineKey) -> Result<(), Error> {
        if self.draft_index().await?.entries.iter().any(|indexed| indexed.key() == *key) {
            return Ok(());
        }
        self.index_draft(key, Some(crate::engine::now_ms())).await
    }

    /// Whether the account is in the room (not invited, left or unknown).
    fn joined(&self, room_id: &str) -> bool {
        matrix_sdk::ruma::RoomId::parse(room_id)
            .ok()
            .and_then(|room_id| self.client().get_room(&room_id))
            .is_some_and(|room| room.state() == matrix_sdk::RoomState::Joined)
    }

    /// Notes in the index that `key` holds a draft written at `updated_ms`, or (`None`) none.
    /// An index that can't be read is left as it is, rather than replaced by this one draft.
    async fn index_draft(&self, key: &TimelineKey, updated_ms: Option<u64>) -> Result<(), Error> {
        let mut index = self.draft_index().await?;
        let had = index.entries.len();
        index.entries.retain(|indexed| indexed.room_id != key.room_id || indexed.thread != key.thread);
        if updated_ms.is_none() && index.entries.len() == had {
            return Ok(());
        }
        if let Some(updated_ms) = updated_ms {
            index.entries.push(Indexed { room_id: key.room_id.clone(), thread: key.thread.clone(), updated_ms });
        }
        self.write_draft_index(&index).await
    }

    async fn draft_index(&self) -> Result<Index, Error> {
        let bytes = self.client().state_store().get_custom_value(INDEX).await.map_err(matrix_sdk::Error::from)?;
        // An index this version can't read is started afresh; the drafts themselves stay.
        Ok(bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default())
    }

    async fn write_draft_index(&self, index: &Index) -> Result<(), Error> {
        if let Ok(bytes) = serde_json::to_vec(index) {
            self.client()
                .state_store()
                .set_custom_value_no_read(INDEX, bytes)
                .await
                .map_err(matrix_sdk::Error::from)?;
        }
        Ok(())
    }

    /// The draft kept for the timeline `key`, if any.
    pub async fn load_draft(&self, key: &TimelineKey) -> Result<Option<Draft>, Error> {
        let room = self.room(&key.room_id)?;
        let thread = key.thread.as_deref().map(matrix_sdk::ruma::EventId::parse).transpose()?;
        let draft = room.load_composer_draft(thread.as_deref()).await?;
        Ok(draft
            .filter(|draft| !draft.plain_text.trim().is_empty())
            .map(|draft| Draft { body: draft.plain_text, html: draft.html_text }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn account() -> (crate::test_server::Server, Account) {
        let server = crate::test_server::Server::new(crate::test_server::thread_response);
        let account = Account::for_test(&server.url()).await;
        account
            .client()
            .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
            .await
            .expect("sync");
        (server, account)
    }

    #[tokio::test]
    async fn queued_draft_changes_should_land_in_the_order_they_were_asked_for() {
        let (_server, account) = account().await;
        let key = TimelineKey::room("!room:example.org");
        let queue = DraftQueue::default();
        let (slow, slow_key) = (account.clone(), key.clone());
        let save = queue.run(async move {
            // The write asked for first is slow to start; the clear asked after it must still
            // land last.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            slow.save_draft(&slow_key, Some(Draft { body: "sent already".into(), html: None })).await
        });
        let (fast, fast_key) = (account.clone(), key.clone());
        let clear = queue.run(async move { fast.save_draft(&fast_key, None).await });
        let (saved, cleared) = tokio::join!(save, clear);
        saved.expect("save");
        cleared.expect("clear");
        assert_eq!(account.load_draft(&key).await.expect("load"), None);
    }

    #[tokio::test]
    async fn a_saved_draft_should_load_again() {
        let (_server, account) = account().await;
        let key = TimelineKey::room("!room:example.org");
        let draft = Draft { body: "Half a thought".into(), html: Some("<b>Half</b> a thought".into()) };
        account.save_draft(&key, Some(draft.clone())).await.expect("save");
        assert_eq!(account.load_draft(&key).await.expect("load"), Some(draft));
    }

    #[tokio::test]
    async fn a_threads_draft_should_be_kept_apart_from_its_rooms() {
        let (_server, account) = account().await;
        let room = TimelineKey::room("!room:example.org");
        let thread = TimelineKey::thread("!room:example.org", "$root");
        account.save_draft(&thread, Some(Draft { body: "In the thread".into(), html: None })).await.expect("save");
        assert_eq!(account.load_draft(&room).await.expect("load"), None);
        assert_eq!(account.load_draft(&thread).await.expect("load").map(|d| d.body).as_deref(), Some("In the thread"));
    }

    #[tokio::test]
    async fn saving_no_draft_should_forget_the_kept_one() {
        let (_server, account) = account().await;
        let key = TimelineKey::room("!room:example.org");
        account.save_draft(&key, Some(Draft { body: "Gone soon".into(), html: None })).await.expect("save");
        account.save_draft(&key, None).await.expect("clear");
        assert_eq!(account.load_draft(&key).await.expect("load"), None);
    }

    #[tokio::test]
    async fn saved_drafts_should_be_listed_the_one_written_last_first() {
        let (_server, account) = account().await;
        let room = TimelineKey::room("!room:example.org");
        let thread = TimelineKey::thread("!room:example.org", "$root");
        account.save_draft(&room, Some(Draft { body: "First".into(), html: None })).await.expect("save");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        account.save_draft(&thread, Some(Draft { body: "Second".into(), html: None })).await.expect("save");
        let listed: Vec<(TimelineKey, String)> =
            account.drafts().await.expect("list").into_iter().map(|kept| (kept.key, kept.draft.body)).collect();
        assert_eq!(listed, [(thread, "Second".into()), (room, "First".into())]);
    }

    #[tokio::test]
    async fn a_forgotten_draft_should_leave_the_list() {
        let (_server, account) = account().await;
        let key = TimelineKey::room("!room:example.org");
        account.save_draft(&key, Some(Draft { body: "Gone soon".into(), html: None })).await.expect("save");
        account.save_draft(&key, None).await.expect("clear");
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
    }

    #[tokio::test]
    async fn a_draft_in_a_room_the_account_is_not_in_should_leave_the_list() {
        let (_server, account) = account().await;
        let gone = Indexed { room_id: "!gone:example.org".into(), thread: None, updated_ms: 1 };
        account.write_draft_index(&Index { scanned: true, entries: vec![gone] }).await.expect("write");
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
        assert_eq!(account.draft_index().await.expect("index").entries, Vec::new());
    }

    /// Keeps a draft the way the SDK did before the index existed.
    async fn kept_unindexed(account: &Account, key: &TimelineKey, body: &str) {
        let room = account.room(&key.room_id).expect("room");
        let thread = key.thread.as_deref().map(|root| matrix_sdk::ruma::EventId::parse(root).expect("root"));
        let draft = ComposerDraft {
            plain_text: body.into(),
            html_text: None,
            draft_type: ComposerDraftType::NewMessage,
            attachments: Vec::new(),
        };
        room.save_composer_draft(draft, thread.as_deref()).await.expect("save");
    }

    #[tokio::test]
    async fn a_rooms_draft_kept_before_the_index_should_be_listed() {
        let (_server, account) = account().await;
        let key = TimelineKey::room("!room:example.org");
        kept_unindexed(&account, &key, "From before").await;
        let listed: Vec<String> =
            account.drafts().await.expect("list").into_iter().map(|kept| kept.draft.body).collect();
        assert_eq!(listed, ["From before"]);
    }

    #[tokio::test]
    async fn rooms_should_be_looked_through_for_old_drafts_only_once() {
        let (_server, account) = account().await;
        account.drafts().await.expect("first list");
        kept_unindexed(&account, &TimelineKey::room("!room:example.org"), "Not from before").await;
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
    }

    #[tokio::test]
    async fn a_threads_draft_kept_before_the_index_should_be_listed_once_read() {
        let (_server, account) = account().await;
        let key = TimelineKey::thread("!room:example.org", "$root");
        kept_unindexed(&account, &key, "From before").await;
        account.read_draft(&key).await.expect("read");
        let listed: Vec<TimelineKey> = account.drafts().await.expect("list").into_iter().map(|kept| kept.key).collect();
        assert_eq!(listed, [key]);
    }

    /// The test server's answers, with `!left:example.org` a room the account left.
    fn with_a_left_room(request: &str) -> serde_json::Value {
        let mut reply = crate::test_server::thread_response(request);
        if request.contains("/sync?") {
            reply["rooms"]["leave"] = serde_json::json!({"!left:example.org": {
                "state": {"events": [
                    {"type":"m.room.create","state_key":"","sender":"@a:example.org","event_id":"$lcreate","origin_server_ts":0,"content":{"creator":"@a:example.org","room_version":"10"}}
                ]},
                "timeline": {"events": [
                    {"type":"m.room.member","state_key":"@a:example.org","sender":"@a:example.org","event_id":"$leave","origin_server_ts":1,"content":{"membership":"leave"}}
                ], "limited": false}
            }});
        }
        reply
    }

    #[tokio::test]
    async fn a_draft_in_a_room_the_account_left_should_leave_the_list() {
        let server = crate::test_server::Server::new(with_a_left_room);
        let account = Account::for_test(&server.url()).await;
        account
            .client()
            .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
            .await
            .expect("sync");
        let left = TimelineKey::room("!left:example.org");
        account.save_draft(&left, Some(Draft { body: "Too late".into(), html: None })).await.expect("save");
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
    }

    #[tokio::test]
    async fn an_old_draft_in_a_room_the_account_left_should_be_indexed_unlisted() {
        let server = crate::test_server::Server::new(with_a_left_room);
        let account = Account::for_test(&server.url()).await;
        account
            .client()
            .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
            .await
            .expect("sync");
        let left = TimelineKey::room("!left:example.org");
        kept_unindexed(&account, &left, "From before").await;
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
        let indexed: Vec<TimelineKey> =
            account.draft_index().await.expect("index").entries.iter().map(Indexed::key).collect();
        assert_eq!(indexed, [left]);
    }

    #[tokio::test]
    async fn a_draft_in_a_room_the_account_left_should_stay_indexed_for_a_rejoin() {
        let server = crate::test_server::Server::new(with_a_left_room);
        let account = Account::for_test(&server.url()).await;
        account
            .client()
            .sync_once(matrix_sdk::config::SyncSettings::default().timeout(std::time::Duration::ZERO))
            .await
            .expect("sync");
        let thread = TimelineKey::thread("!left:example.org", "$root");
        account.save_draft(&thread, Some(Draft { body: "Later".into(), html: None })).await.expect("save");
        account.drafts().await.expect("list");
        let indexed: Vec<TimelineKey> =
            account.draft_index().await.expect("index").entries.iter().map(Indexed::key).collect();
        assert_eq!(indexed, [thread]);
    }

    #[tokio::test]
    async fn an_index_entry_without_its_draft_should_leave_the_list() {
        let (_server, account) = account().await;
        let thread = Indexed { room_id: "!room:example.org".into(), thread: Some("$root".into()), updated_ms: 1 };
        account.write_draft_index(&Index { scanned: true, entries: vec![thread] }).await.expect("write");
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
        assert_eq!(account.draft_index().await.expect("index").entries, Vec::new());
    }

    #[tokio::test]
    async fn a_blank_draft_should_not_be_kept() {
        let (_server, account) = account().await;
        let key = TimelineKey::room("!room:example.org");
        account.save_draft(&key, Some(Draft { body: "Kept".into(), html: None })).await.expect("save");
        account.save_draft(&key, Some(Draft { body: "  \n".into(), html: None })).await.expect("save blank");
        assert_eq!(account.load_draft(&key).await.expect("load"), None);
    }
}
