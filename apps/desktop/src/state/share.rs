//! Sharing a person or a room: copying the link to them (a matrix.to link, which any Matrix
//! client opens) or their address (a Matrix ID, a room's main alias), or showing the link as a
//! QR code for a phone. The profile panel, the room's overview and the context menus all share
//! through here. A message goes to the system's share sheet ([`State::share_message`]).

use matrix_core::{Command, MessageContent, QrImage, RoomKind, RoomSummary, TimelineKey, permalinks};
use rune::{Share, ShareError, ShareResult, Tx};

use super::accounts::AccountData;
use super::{Modal, Notice, Popover, Purpose, State};
use crate::i18n::{t, tf};

/// What the user shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared {
    /// A person, by their Matrix ID.
    Person(String),
    /// A room, by its ID; shared by its main address when it has one.
    Room(String),
}

/// What of a [`Shared`] is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareCopy {
    /// The matrix.to link.
    Link,
    /// The Matrix ID, or the room's address.
    Address,
}

impl Shared {
    /// What sharing a conversation shares: a direct chat with one person shares the person (a
    /// link to the chat opens only for the two of them); the note to self shares nothing.
    pub fn conversation(room: &RoomSummary) -> Option<Self> {
        if room.note_to_self {
            return None;
        }
        match (room.kind, room.dm_users.as_slice()) {
            (RoomKind::Direct, [person]) => Some(Self::Person(person.clone())),
            _ => Some(Self::Room(room.room_id.clone())),
        }
    }

    /// Its address: the Matrix ID, or the room's main alias, else its ID.
    pub fn address(&self, account: &AccountData) -> String {
        match self {
            Self::Person(id) => id.clone(),
            Self::Room(id) => account.room(id).and_then(|room| room.alias.clone()).unwrap_or_else(|| id.clone()),
        }
    }

    /// The link to it that any Matrix client opens.
    pub fn link(&self, account: &AccountData) -> String {
        match self {
            Self::Person(id) => permalinks::id_link(id),
            Self::Room(id) => {
                let alias = account.room(id).and_then(|room| room.alias.as_deref());
                permalinks::room_share_link(id, alias, account.summary.id.as_str())
            }
        }
    }
}

/// Whether the message menu offers the system's share sheet: macOS's. Rune has none on Windows
/// or Linux.
pub const SHARE_SHEET: bool = cfg!(target_os = "macos");

/// What of a message the share sheet takes: its words, or its file.
pub fn shareable(content: &MessageContent) -> bool {
    match content {
        MessageContent::Text { .. } | MessageContent::Notice { .. } => !content.plain().trim().is_empty(),
        MessageContent::Attachment(file) => file.media.is_some(),
        _ => false,
    }
}

/// A message's share sheet, waiting for a frame to show from: what it shares, the row it
/// points at and the window that row is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareSheet {
    pub share: Share,
    pub anchor: String,
    /// The room window it was asked from; `None` for the main window.
    pub window: Option<String>,
}

impl State {
    /// Hands a message to the system's share sheet, beside its row: its words as they show, or
    /// its file, saved to scratch first. A file held back from the user (ADR 0011) is not shared.
    pub fn share_message(&mut self, key: &TimelineKey, event_id: &str, tx: &mut Tx) {
        self.popover = None;
        let Some(account) = self.active_account() else { return };
        let found = account.timeline(key).and_then(|timeline| {
            timeline.entries.iter().find_map(|entry| {
                let message = entry.message().filter(|message| message.event_id == event_id)?;
                Some((entry.id.clone(), message))
            })
        });
        let Some((entry, message)) = found else { return };
        // The message's row, as the timeline keys it.
        let anchor = match key.thread {
            None => format!("msg-{entry}"),
            Some(_) => format!("thread-msg-{entry}"),
        };
        match &message.content {
            content @ (MessageContent::Text { .. } | MessageContent::Notice { .. }) if shareable(content) => {
                tx.share(Share::new().text(content.plain().into_owned()), anchor, State::message_shared);
            }
            MessageContent::Attachment(file) => {
                let held = account.hides_listed_media(&key.room_id, event_id, file, &self.revealed_media)
                    || account.ignores_sender_of(&key.room_id, event_id);
                let Some(media) = file.media.clone().filter(|_| !held) else { return };
                let owner = account.summary.id.clone();
                let path = self.shell.attachment_path(&file.name);
                let share = ShareSheet { share: Share::new().file(path.clone()), anchor, window: self.window_key() };
                self.dispatch(Command::SaveMedia { account: owner, media, path }, Purpose::ShareFile(share));
            }
            _ => {}
        }
    }

    /// Shows a share sheet its file waited for, from a frame's `poll`.
    pub(super) fn show_share_sheet(&mut self, tx: &mut Tx) {
        // Beside its row, in the window it was asked from.
        if self.share_sheet.as_ref().is_some_and(|sheet| self.shows_for(sheet.window.as_deref()))
            && let Some(sheet) = self.share_sheet.take()
        {
            tx.share(sheet.share, sheet.anchor, State::message_shared);
        }
    }

    /// What the share sheet answered: only a failure is said; a closed sheet shared nothing.
    fn message_shared(&mut self, result: ShareResult, _: &mut Tx) {
        match result {
            Ok(_) | Err(ShareError::Busy) => {}
            Err(error) => self.notice = Some(Notice::problem(tf!("notice.share", error = error))),
        }
    }

    /// Opens the share menu below the element keyed `anchor`, or closes it when open there.
    pub fn toggle_share_menu(&mut self, shared: Shared, anchor: &str) {
        let menu = Popover::Share { shared, anchor: anchor.to_owned() };
        self.popover = if self.popover.as_ref() == Some(&menu) { None } else { Some(menu) };
    }

    /// Copies the link to `shared`, or its address, and says which was copied.
    pub fn copy_shared(&mut self, shared: &Shared, what: ShareCopy, tx: &mut Tx) {
        let Some(account) = self.active_account() else { return };
        let (copied, said) = match (what, shared) {
            (ShareCopy::Link, _) => (shared.link(account), t!("share.link_copied")),
            (ShareCopy::Address, Shared::Person(_)) => (shared.address(account), t!("share.id_copied")),
            (ShareCopy::Address, Shared::Room(_)) => (shared.address(account), t!("share.address_copied")),
        };
        tx.copy(copied);
        self.popover = None;
        self.notice = Some(Notice::done(said.to_owned()));
    }

    /// Shows the link to `shared` as a QR code, with the address under it.
    pub fn show_share_code(&mut self, shared: &Shared) {
        let Some(account) = self.active_account() else { return };
        let (link, address) = (shared.link(account), shared.address(account));
        self.popover = None;
        match QrImage::encode(link.as_bytes()) {
            Ok(code) => self.modal = Some(Modal::ShareCode { shared: shared.clone(), address, code }),
            Err(error) => self.notice = Some(Notice::problem(tf!("share.code_failed", error = error))),
        }
    }
}

#[cfg(test)]
mod tests;
