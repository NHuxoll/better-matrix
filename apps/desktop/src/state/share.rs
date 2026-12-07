//! Sharing a person or a room: copying the link to them (a matrix.to link, which any Matrix
//! client opens) or their address (a Matrix ID, a room's main alias), or showing the link as a
//! QR code for a phone. The profile panel, the room's overview and the context menus all share
//! through here.

use matrix_core::{QrImage, RoomKind, RoomSummary, permalinks};
use rune::Tx;

use super::accounts::AccountData;
use super::{Modal, Notice, Popover, State};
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

impl State {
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
