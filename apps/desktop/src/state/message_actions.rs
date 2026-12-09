//! Message utilities shared by the hover menu and the right-click menu.

use matrix_core::{AccountId, Command, TimelineKey};
use rune::{TextEdit, Tx};
use rune_kit::CopyButtonState;

use super::{Modal, Purpose, State};

/// How long a code block's copy button says it copied, in seconds.
pub const CODE_COPIED_FOR: f64 = 2.0;

impl State {
    /// The copy button of the code block `key` copied its code: it says so a moment.
    pub fn code_copied(&mut self, key: &str, tx: &mut Tx) {
        let mut shown = CopyButtonState::new();
        shown.trigger_tx(CODE_COPIED_FOR, tx);
        self.copied_code = Some((key.to_owned(), shown));
    }

    /// The code block whose copy button says it copied, by its key.
    pub fn copied_code(&self) -> Option<&str> {
        self.copied_code.as_ref().filter(|(_, shown)| shown.is_copied()).map(|(key, _)| key.as_str())
    }

    /// The copy button's moment ends, at `now` on the app's clock. True when it did.
    pub(super) fn expire_copied_code(&mut self, now: f64) -> bool {
        let ended = self.copied_code.as_mut().is_some_and(|(_, shown)| shown.poll(now));
        if ended {
            self.copied_code = None;
        }
        ended
    }

    pub fn set_message_pinned(&mut self, key: &TimelineKey, event_id: &str, pinned: bool) {
        self.popover = None;
        let Some(account) = self.nav.account.clone() else { return };
        self.dispatch(
            Command::SetPinned { account, room_id: key.room_id.clone(), event_id: event_id.to_owned(), pinned },
            Purpose::MessageAction,
        );
    }

    /// Saves a message for the user alone, or stops saving it. Room summaries follow through
    /// sync, and with them the menu and the saved list.
    pub fn set_message_saved(&mut self, account: &AccountId, room_id: &str, event_id: &str, saved: bool) {
        self.popover = None;
        let account = account.clone();
        let command = Command::SetSaved { account, room_id: room_id.to_owned(), event_id: event_id.to_owned(), saved };
        self.dispatch(command, Purpose::MessageAction);
    }

    /// Shows the messages the account on screen saved, listing them afresh, with no search or
    /// filter.
    pub fn open_saved(&mut self) {
        self.popover = None;
        let Some(account) = self.nav.account.clone() else { return };
        self.modal = Some(Modal::Saved(Box::new(super::SavedList::new(account.clone()))));
        self.list_saved(account);
    }

    fn list_saved(&mut self, account: AccountId) {
        self.accounts.listing_saved(&account);
        if !self.pending.values().any(|purpose| *purpose == Purpose::Saved(account.clone())) {
            self.dispatch(Command::ListSavedMessages { account: account.clone() }, Purpose::Saved(account));
        }
    }

    /// Lists the saved messages again: after a failure.
    pub fn retry_saved(&mut self) {
        if let Some(list) = self.saved_list() {
            self.list_saved(list.account.clone());
        }
    }

    /// An account's rooms changed: while its saved messages show, one saved meanwhile (here or
    /// on another session) is listed. One no longer saved leaves on its own
    /// (`AccountData::saved_messages`). After a failure, only Try again lists them, so syncs
    /// don't ask a failing server again and again.
    pub(super) fn saved_changed(&mut self, account: &AccountId) {
        if self.saved_list().is_some_and(|list| list.account == *account)
            && self.accounts.get(account).is_some_and(|data| data.saved_error.is_none() && data.saved_unlisted())
        {
            self.list_saved(account.clone());
        }
    }

    /// Opens a saved message of `account` where it was sent: its room, or its thread.
    pub fn open_saved_message(&mut self, account: &AccountId, room_id: &str, thread: Option<&str>, event_id: &str) {
        self.close_modal();
        if self.nav.account.as_ref() != Some(account) {
            self.select_account(account);
        }
        let key = TimelineKey { room_id: room_id.to_owned(), thread: thread.map(str::to_owned) };
        self.open_message(&key, event_id);
    }

    pub fn start_forward(&mut self, key: TimelineKey, event_id: String) {
        self.popover = None;
        let Some(account) = self.nav.account.clone() else { return };
        self.modal = Some(Modal::Forward { account, key, event_id, search: TextEdit::default(), sending: None });
    }

    pub fn forward_to(&mut self, room_id: String) {
        let Some(Modal::Forward { account, key, event_id, sending, .. }) = &mut self.modal else { return };
        if sending.is_some() {
            return;
        }
        let command =
            Command::Forward { account: account.clone(), key: key.clone(), event_id: event_id.clone(), room_id };
        let request = self.dispatch(command, Purpose::Forward);
        if let Some(Modal::Forward { sending, .. }) = &mut self.modal {
            *sending = Some(request);
        }
    }
}
