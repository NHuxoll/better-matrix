//! The people at a message: who has read up to it (read indicators, from the SDK's positions)
//! and who reacted with each reaction, named from the room's existing member profiles.

use matrix_core::{AccountId, MediaRef, Person, Reaction, ReadReceipt, TimelineKey};

use super::{AccountData, MemberSubmenu, Popover, Settings, State};
use crate::i18n::{t, tp};

/// The most pictures shown in one message's read indicator.
pub const READER_FACES: usize = 4;

/// The most names a reaction's tooltip lists before "+N others".
const REACTOR_NAMES: usize = 3;

/// Which of a message's people a list shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessagePeople {
    /// Whose latest exposed read position is at the message.
    Readers,
    /// Who reacted with this key.
    Reactors(String),
}

/// The member selected from a message's people list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderMenu {
    pub user_id: String,
    pub submenu: Option<MemberSubmenu>,
}

/// A message's people as a list shows them, in order, with a receipt's time when it has one.
#[derive(Clone, Copy, Debug)]
pub enum Listed<'a> {
    Readers(&'a [ReadReceipt]),
    Reactors(&'a [String]),
}

impl<'a> Listed<'a> {
    pub fn len(self) -> usize {
        match self {
            Listed::Readers(receipts) => receipts.len(),
            Listed::Reactors(senders) => senders.len(),
        }
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// The person at `index`: their user ID, and when they read the message, if known.
    pub fn get(self, index: usize) -> Option<(&'a str, Option<u64>)> {
        match self {
            Listed::Readers(receipts) => receipts.get(index).map(|r| (r.user_id.as_str(), r.timestamp_ms)),
            Listed::Reactors(senders) => senders.get(index).map(|id| (id.as_str(), None)),
        }
    }

    pub fn user_ids(self) -> impl Iterator<Item = &'a str> {
        (0..self.len()).filter_map(move |index| self.get(index).map(|(id, _)| id))
    }
}

impl AccountData {
    /// A reader as the room knows them: a member, else a sender in its timeline, else their ID.
    pub fn reader(&self, room_id: &str, user_id: &str) -> Person {
        if let Some(member) = self.member(room_id, user_id) {
            return member.person.clone();
        }
        self.timeline(&TimelineKey::room(room_id))
            .and_then(|timeline| timeline.sender(user_id))
            .unwrap_or_else(|| Person { id: user_id.to_owned(), name: user_id.to_owned(), avatar: None })
    }

    pub fn readers(&self, key: &TimelineKey, event_id: &str) -> &[ReadReceipt] {
        if key.thread.is_some() {
            return &[];
        }
        self.timeline(key)
            .and_then(|timeline| timeline.messages().find(|m| m.event_id == event_id && !m.pending))
            .map_or(&[], |message| message.read_receipts.as_slice())
    }

    /// Who reacted to a message with `reaction`, earliest first.
    pub fn reactors(&self, key: &TimelineKey, event_id: &str, reaction: &str) -> &[String] {
        self.timeline(key)
            .and_then(|timeline| timeline.messages().find(|m| m.event_id == event_id))
            .and_then(|message| message.reactions.iter().find(|r| r.key == reaction))
            .map_or(&[], |reaction| reaction.senders.as_slice())
    }

    pub fn message_people(&self, key: &TimelineKey, event_id: &str, which: &MessagePeople) -> Listed<'_> {
        match which {
            MessagePeople::Readers => Listed::Readers(self.readers(key, event_id)),
            MessagePeople::Reactors(reaction) => Listed::Reactors(self.reactors(key, event_id, reaction)),
        }
    }

    /// Who reacted, for the reaction's tooltip: the first few names ("You" for the user), then
    /// how many more ("Ada, Grace, Kai +10 others"). None while the reactors are unknown.
    pub fn reactor_names(&self, room_id: &str, reaction: &Reaction, settings: &Settings) -> Option<String> {
        if reaction.senders.is_empty() {
            return None;
        }
        let me = self.summary.id.as_str();
        let names: Vec<_> = reaction
            .senders
            .iter()
            .take(REACTOR_NAMES)
            .map(|id| {
                if id == me {
                    t!("message.reaction_you").to_owned()
                } else {
                    settings.person_name(&self.reader(room_id, id).name).into_owned()
                }
            })
            .collect();
        let mut summary = names.join(", ");
        if let Some(more) = reaction.senders.len().checked_sub(names.len()).filter(|more| *more > 0) {
            summary.push(' ');
            summary.push_str(&tp!("message.reaction_others", more));
        }
        Some(summary)
    }
}

impl State {
    /// Opens (or closes) the list of `which` people at a message, beside what opened it.
    pub fn toggle_message_people(&mut self, key: &TimelineKey, event_id: &str, which: MessagePeople) {
        let open = matches!(&self.popover, Some(Popover::MessagePeople { key: shown, event_id: id, which: list, .. }) if shown == key && id == event_id && *list == which);
        self.popover = None;
        if open || self.active_account().is_none_or(|account| account.message_people(key, event_id, &which).is_empty())
        {
            return;
        }
        self.popover = Some(Popover::MessagePeople {
            key: key.clone(),
            event_id: event_id.to_owned(),
            which,
            member: None,
            shown: 0..8,
        });
        if let Some(account) = self.nav.account.clone() {
            self.load_members(account, key.room_id.clone(), true);
        }
        self.request_avatars();
    }

    /// Closes the list once nobody is left on it, and the member menu of someone who left it.
    pub(super) fn refresh_message_people(&mut self) {
        let Some(Popover::MessagePeople { key, event_id, which, member, .. }) = &self.popover else {
            return;
        };
        let Some(people) = self.active_account().map(|account| account.message_people(key, event_id, which)) else {
            self.popover = None;
            return;
        };
        if people.is_empty() {
            self.popover = None;
        } else if member.as_ref().is_some_and(|menu| people.user_ids().all(|id| id != menu.user_id))
            && let Some(Popover::MessagePeople { member, .. }) = &mut self.popover
        {
            *member = None;
        }
    }

    pub fn toggle_reader_menu(&mut self, user_id: &str) {
        if let Some(Popover::MessagePeople { member, .. }) = &mut self.popover {
            *member = if member.as_ref().is_some_and(|m| m.user_id == user_id) {
                None
            } else {
                Some(ReaderMenu { user_id: user_id.to_owned(), submenu: None })
            };
        }
    }

    pub fn readers_shown(&mut self, range: std::ops::Range<usize>) -> bool {
        let Some(Popover::MessagePeople { shown, .. }) = &mut self.popover else {
            return false;
        };
        if *shown == range {
            return false;
        }
        *shown = range;
        self.request_avatars();
        true
    }

    pub(super) fn reader_pictures(&self) -> Vec<(AccountId, MediaRef)> {
        let (Some(account), Some(Popover::MessagePeople { key, event_id, which, shown, .. })) =
            (self.active_account(), &self.popover)
        else {
            return Vec::new();
        };
        account
            .message_people(key, event_id, which)
            .user_ids()
            .skip(shown.start)
            .take(shown.len())
            .filter_map(|user_id| Some((account.summary.id.clone(), account.reader(&key.room_id, user_id).avatar?)))
            .collect()
    }
}
