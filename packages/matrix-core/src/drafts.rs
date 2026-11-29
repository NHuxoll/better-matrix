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
    /// Keeps `draft` for the timeline `key`, replacing what was kept; `None` forgets it.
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
                room.save_composer_draft(draft, thread.as_deref()).await?;
                self.index_draft(key, Some(crate::engine::now_ms())).await;
            }
            None => {
                room.clear_composer_draft(thread.as_deref()).await?;
                self.index_draft(key, None).await;
            }
        }
        Ok(())
    }

    /// Every draft this account keeps, the one written last first. Drafts of rooms the account
    /// left, or that are gone from the store, leave the index.
    pub async fn drafts(&self) -> Result<Vec<KeptDraft>, Error> {
        let index = self.draft_index().await;
        let mut kept = Vec::new();
        for indexed in &index {
            let key = indexed.key();
            // A room left since, or a draft its room's store no longer holds.
            if let Ok(Some(draft)) = self.load_draft(&key).await {
                kept.push(KeptDraft { key, draft, updated_ms: indexed.updated_ms });
            }
        }
        if kept.len() != index.len() {
            let left: Vec<Indexed> =
                index.into_iter().filter(|indexed| kept.iter().any(|draft| draft.key == indexed.key())).collect();
            self.write_draft_index(&left).await;
        }
        kept.sort_by_key(|kept| std::cmp::Reverse(kept.updated_ms));
        Ok(kept)
    }

    /// Notes in the index that `key` holds a draft written at `updated_ms`, or (`None`) none.
    async fn index_draft(&self, key: &TimelineKey, updated_ms: Option<u64>) {
        let mut index = self.draft_index().await;
        let had = index.len();
        index.retain(|indexed| indexed.room_id != key.room_id || indexed.thread != key.thread);
        if updated_ms.is_none() && index.len() == had {
            return;
        }
        if let Some(updated_ms) = updated_ms {
            index.push(Indexed { room_id: key.room_id.clone(), thread: key.thread.clone(), updated_ms });
        }
        self.write_draft_index(&index).await;
    }

    async fn draft_index(&self) -> Vec<Indexed> {
        match self.client().state_store().get_custom_value(INDEX).await {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    async fn write_draft_index(&self, index: &[Indexed]) {
        let store = self.client().state_store();
        let _ = if index.is_empty() {
            store.remove_custom_value(INDEX).await.map(|_| ())
        } else {
            match serde_json::to_vec(index) {
                Ok(bytes) => store.set_custom_value_no_read(INDEX, bytes).await,
                Err(_) => Ok(()),
            }
        };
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
        account.write_draft_index(&[gone]).await;
        assert_eq!(account.drafts().await.expect("list"), Vec::new());
        assert_eq!(account.draft_index().await, Vec::new());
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
