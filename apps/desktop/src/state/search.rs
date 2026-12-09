//! Finding things: rooms, spaces and direct chats on this device, and people in the homeserver's
//! user directory. The top bar's search and the invite dialog share [`PeopleSearch`].
//!
//! The top bar's search can be limited to rooms, direct chats and people: an `@` (people and
//! rooms) or `#` (rooms) word typed in it offers them, and the one picked becomes a pill in the
//! field (a **search limit**). With any, the search finds only messages: those in the rooms
//! picked, from the people picked. Ctrl+F opens it limited to the open chat.

use std::collections::HashSet;
use std::ops::Range;
use std::time::{Duration, Instant};

use matrix_core::search::QUOTES;
use matrix_core::{DirectoryKind, MessageHit, MessageScope, Person, RequestId, RoomKind, RoomPreview, RoomSummary};
use rune::TextEdit;

use super::suggest::{self, Query, Suggest, Suggestion, Trigger};

/// A search limit pill's id: messages in a room (`in:` and its ID) or from a person (`from:`
/// and their user ID).
pub const LIMIT_IN: &str = "in:";
pub const LIMIT_FROM: &str = "from:";

/// The key prefix of an offered limit's row in the search's list.
pub const LIMIT_OFFER: &str = "search-limit-";

/// The most rooms, and the most people, offered for an `@` word.
const LIMITS_OFFERED: usize = 5;

/// How long the text must rest before it is searched: a word typed letter by letter is one
/// search, not one per letter.
pub const SEARCH_PAUSE: Duration = Duration::from_millis(300);

/// Each search source finishes independently.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum SearchStatus {
    #[default]
    Ready,
    Searching(RequestId),
    Failed,
}

impl SearchStatus {
    pub fn request(&self) -> Option<RequestId> {
        match self {
            Self::Searching(request) => Some(*request),
            _ => None,
        }
    }

    fn finished(&mut self, request: RequestId, failed: bool) {
        if self.request() == Some(request) {
            *self = if failed { Self::Failed } else { Self::Ready };
        }
    }
}

/// No selected filter searches every category in its own section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchFilter {
    #[default]
    All,
    Spaces,
    Rooms,
    People,
    Messages,
}

impl SearchFilter {
    pub fn includes(self, kind: Self) -> bool {
        self == Self::All || self == kind
    }
}

#[derive(Debug, Default)]
pub struct DirectorySearch {
    pub rooms: Vec<RoomPreview>,
    pub status: SearchStatus,
}

/// A query for the user directory as it is typed. A search goes out once the text rests for
/// [`SEARCH_PAUSE`] (the state's `poll` sends it); only the answer to the latest counts.
#[derive(Debug)]
pub struct PeopleSearch {
    pub field: TextEdit,
    /// The text the results are for: `None` while the text has moved on and its search hasn't
    /// gone out yet.
    searched: Option<String>,
    /// Text not searched for yet, and when it was first seen.
    resting: Option<(String, Instant)>,
    /// The search on its way, if any.
    pub request: Option<RequestId>,
    pub people: Vec<Person>,
    pub messages: Vec<MessageHit>,
    pub message_status: SearchStatus,
    pub filter: SearchFilter,
    pub public_rooms: DirectorySearch,
    pub public_spaces: DirectorySearch,
    /// The offered limit picked for the `@` or `#` word being typed, or its list dismissed.
    pub suggest: Suggest,
    /// Whether the `@` or `#` word being typed offers limits to pick: it is then left out of
    /// the message search. Kept up to date by [`super::State::search_destinations`].
    pub picking: bool,
    /// Whether this is the top bar's search, which asks the user directory about the `@` word
    /// being typed: the word is then part of what a search is for. Set by
    /// [`super::State::search_destinations`]; the invite dialog's and new chat's searches leave
    /// it off, so moving the caret in them searches nothing again.
    pub limitable: bool,
}

impl Default for PeopleSearch {
    fn default() -> Self {
        Self {
            field: TextEdit::new(""),
            searched: Some(String::new()),
            resting: None,
            request: None,
            people: Vec::new(),
            messages: Vec::new(),
            message_status: SearchStatus::Ready,
            filter: SearchFilter::All,
            public_rooms: DirectorySearch::default(),
            public_spaces: DirectorySearch::default(),
            suggest: Suggest::default(),
            picking: false,
            limitable: false,
        }
    }
}

impl PeopleSearch {
    /// The text to search for at `now`: when it changed since the last search and has rested
    /// since. Clearing the text clears the results at once; results for no text (suggestions)
    /// stay until something is typed.
    pub fn due(&mut self, now: Instant) -> Option<String> {
        let key = self.key();
        if self.searched.as_deref() == Some(key.as_str()) {
            self.resting = None;
            return None;
        }
        self.messages.clear();
        self.message_status = SearchStatus::Ready;
        self.public_rooms = DirectorySearch::default();
        self.public_spaces = DirectorySearch::default();
        let text = self.query();
        if text.is_empty() {
            self.searched = Some(key);
            self.resting = None;
            self.request = None;
            self.people.clear();
            return None;
        }
        match &self.resting {
            Some((resting, since)) if *resting == key && now.duration_since(*since) >= SEARCH_PAUSE => {}
            Some((resting, _)) if *resting == key => return None,
            _ => {
                // The text moved on: an answer to the last search no longer fits it, and going
                // back to that text searches again.
                self.request = None;
                self.people.clear();
                self.searched = None;
                self.resting = Some((key, now));
                return None;
            }
        }
        self.resting = None;
        self.searched = Some(key);
        Some(text)
    }

    /// How long until the resting text is due, if any is waiting.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.resting.as_ref().map(|(_, since)| SEARCH_PAUSE.saturating_sub(now.duration_since(*since)))
    }

    /// The people found by `request`, if it is still the latest search.
    pub fn found(&mut self, request: RequestId, people: Vec<Person>) {
        if self.request == Some(request) && self.searched.as_deref() == Some(self.key().as_str()) {
            self.people = people;
        }
    }

    pub fn messages_found(&mut self, request: RequestId, messages: Vec<MessageHit>) {
        if self.message_request() == Some(request) && self.searched.as_deref() == Some(self.key().as_str()) {
            self.messages = messages;
        }
    }

    pub fn message_request(&self) -> Option<RequestId> {
        self.message_status.request()
    }

    pub fn directory(&self, kind: DirectoryKind) -> &DirectorySearch {
        match kind {
            DirectoryKind::Rooms => &self.public_rooms,
            DirectoryKind::Spaces => &self.public_spaces,
        }
    }

    pub fn directory_mut(&mut self, kind: DirectoryKind) -> &mut DirectorySearch {
        match kind {
            DirectoryKind::Rooms => &mut self.public_rooms,
            DirectoryKind::Spaces => &mut self.public_spaces,
        }
    }

    pub fn directory_found(&mut self, request: RequestId, rooms: Vec<RoomPreview>) {
        if self.searched.as_deref() != Some(self.key().as_str()) {
            return;
        }
        for source in [&mut self.public_rooms, &mut self.public_spaces] {
            if source.status.request() == Some(request) {
                source.rooms = rooms;
                break;
            }
        }
    }

    pub fn requests(&self) -> Vec<RequestId> {
        [self.request, self.message_request(), self.public_rooms.status.request(), self.public_spaces.status.request()]
            .into_iter()
            .flatten()
            .collect()
    }

    pub fn finished(&mut self, request: RequestId, failed: bool) {
        self.message_status.finished(request, failed);
        self.public_rooms.status.finished(request, failed);
        self.public_spaces.status.finished(request, failed);
        if self.request == Some(request) {
            self.request = None;
        }
    }

    /// What was typed, trimmed, without the limit pills.
    pub fn query(&self) -> String {
        self.typed(None)
    }

    /// The words the message search looks for: the query less an `@` or `#` word being typed to
    /// pick a limit with. A word that offers nothing, or whose list was dismissed, is searched
    /// for as written.
    pub fn message_words(&self) -> String {
        let picking = suggest::query(&self.field).filter(|query| self.picking && self.offers_limits(query));
        self.typed(picking.map(|query| self.word(&query)))
    }

    /// Whether a typed word offers limits: an `@` or `#` word, but not a full address
    /// (`@ada:example.org`, `#rust:matrix.org`, wherever the caret is in it), which stays a
    /// typed link to open.
    pub fn offers_limits(&self, query: &Query) -> bool {
        matches!(query.trigger, Trigger::Person | Trigger::Room)
            && self.field.text.get(self.word(query)).is_some_and(|word| !word.contains(':'))
    }

    /// Where the `@` or `#` word being typed runs: from its sigil past the caret to its end (a
    /// space or a quote), or to a pill right after it. A pick replaces all of it.
    fn word(&self, query: &Query) -> Range<usize> {
        let field = &self.field;
        let pill = field.pills().map(|(range, _)| range.start).filter(|start| *start >= query.range.end).min();
        // A quote closing a phrase (`"deploy to #general", rollback`) ends the word too.
        let word = field.text[query.range.end..]
            .find(|c: char| c.is_whitespace() || QUOTES.contains(&c))
            .map(|at| query.range.end + at);
        let end = word.into_iter().chain(pill).min().unwrap_or(field.text.len());
        // With the caret past it, the quote is still not the word's.
        let sigil = query.range.start + 1;
        let word = field.text.get(sigil..end).unwrap_or_default().trim_end_matches(QUOTES);
        query.range.start..sigil + word.len()
    }

    /// The `@` word being typed, without its `@`, that the user directory is asked about.
    pub fn person_word(&self) -> Option<String> {
        suggest::query(&self.field)
            .filter(|query| query.trigger == Trigger::Person && self.offers_limits(query))
            .filter(|query| !query.text.is_empty() && !self.suggest.is_dismissed(query))
            .map(|query| query.text)
    }

    /// The field's text less its pills and the byte range `skip`, trimmed; with either taken
    /// out, runs of spaces close up.
    fn typed(&self, skip: Option<Range<usize>>) -> String {
        let text = &self.field.text;
        let mut cuts: Vec<Range<usize>> = self.field.pills().map(|(range, _)| range).chain(skip).collect();
        if cuts.is_empty() {
            return text.trim().to_owned();
        }
        cuts.sort_by_key(|range| range.start);
        let mut kept = String::new();
        let mut at = 0;
        for cut in cuts {
            kept.push_str(text.get(at..cut.start.max(at)).unwrap_or_default());
            kept.push(' ');
            at = at.max(cut.end);
        }
        kept.push_str(text.get(at..).unwrap_or_default());
        kept.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The search limits in the field, as the pill ids say: `in:` rooms and `from:` people.
    pub fn limits(&self) -> impl Iterator<Item = &str> {
        self.field.pills().map(|(_, id)| id).filter(|id| id.starts_with(LIMIT_IN) || id.starts_with(LIMIT_FROM))
    }

    /// Whether the search is limited: it then finds only messages.
    pub fn limited(&self) -> bool {
        self.limits().next().is_some()
    }

    /// Where the message search looks, as the limits say.
    pub fn scope(&self) -> MessageScope {
        let mut scope = MessageScope::default();
        for id in self.limits() {
            if let Some(room) = id.strip_prefix(LIMIT_IN) {
                scope.rooms.push(room.to_owned());
            } else if let Some(person) = id.strip_prefix(LIMIT_FROM) {
                scope.senders.push(person.to_owned());
            }
        }
        scope
    }

    /// What the results are for: the query, the words of it the messages are searched for, and
    /// the limits. A change to any searches again.
    fn key(&self) -> String {
        let mut key = self.query();
        let words = self.message_words();
        if words != key {
            key.push('\u{1e}');
            key.push_str(&words);
        }
        if let Some(person) = self.person_word().filter(|_| self.limitable) {
            key.push('\u{1d}');
            key.push_str(&person);
        }
        for id in self.limits() {
            key.push('\u{1f}');
            key.push_str(id);
        }
        key
    }

    pub fn waiting(&self) -> bool {
        !self.query().is_empty() && self.searched.as_deref() != Some(self.key().as_str())
    }
}

/// The people this device knows, as the offers list them: the members of rooms whose lists are
/// loaded, then the partners of direct chats, which only fill in for people not loaded. A person
/// may come more than once; the first comes first.
fn known_people(account: &super::AccountData) -> impl Iterator<Item = (&str, &str, Option<&matrix_core::MediaRef>)> {
    let members = account.members.values().flat_map(|members| &members.people).map(|member| as_found(&member.person));
    // A chat named after its one partner carries their name; any other (named, or with several
    // people) says nothing of them: they go by their ID. Its picture may be the chat's own, so
    // it lends none.
    let direct = account.rooms.iter().filter(|room| room.kind == RoomKind::Direct).flat_map(|room| {
        let theirs = room.name_from_member && room.dm_users.len() == 1;
        room.dm_users.iter().map(move |id| (id.as_str(), if theirs { room.name.as_str() } else { id.as_str() }, None))
    });
    members.chain(direct)
}

/// A person as the offers list them: user ID, name and picture.
fn as_found(person: &Person) -> (&str, &str, Option<&matrix_core::MediaRef>) {
    (person.id.as_str(), person.name.as_str(), person.avatar.as_ref())
}

/// How a limit to `room` reads in its pill: `#general`, or a direct chat's name.
pub fn room_label(room: &RoomSummary, settings: &super::Settings) -> String {
    match room.kind {
        RoomKind::Group => format!("#{}", room.name),
        RoomKind::Direct => settings.room_name(room).into_owned(),
    }
}

/// A message picked in search, waiting for its timeline and history to arrive.
#[derive(Debug)]
pub struct MessageJump {
    pub account: matrix_core::AccountId,
    pub key: matrix_core::TimelineKey,
    pub event_id: String,
}

impl super::State {
    pub fn open_search(&mut self) {
        if self.screen() == super::Screen::Chat
            && self.nav.account.is_some()
            && self.modal.is_none()
            && self.preview.is_none()
        {
            self.popover = Some(super::Popover::Search);
            self.search.field.focused = true;
        }
    }

    pub fn open_directory_result(&mut self, room: &RoomPreview) {
        use super::{LinkDialog, LinkStep, Modal};
        use matrix_core::{LinkTarget, Permalink};

        let Some(account) = self.nav.account.clone() else { return };
        if let Some(data) = self.accounts.get(&account) {
            if data.space(&room.room_id).is_some() {
                self.open_found_space(&room.room_id);
                return;
            }
            if data.room(&room.room_id).is_some() {
                self.open_found_room(&room.room_id);
                return;
            }
        }
        let via = account.as_str().split_once(':').map(|(_, server)| server.to_owned()).into_iter().collect();
        let link =
            Permalink { target: LinkTarget::Room { room: room.room_id.clone(), event: None }, via, action: None };
        self.reset_search();
        self.popover = None;
        self.modal = Some(Modal::Link(LinkDialog {
            link,
            account,
            chosen: true,
            step: LinkStep::Preview(Box::new(room.clone())),
        }));
    }

    pub(super) fn search_destinations(&mut self, now: Instant, account: &matrix_core::AccountId) {
        use super::Purpose;
        use matrix_core::Command;

        // A dismissal belongs to its word: once the word is gone, the next one offers again.
        if suggest::query(&self.search.field).is_none() {
            self.search.suggest.reset();
        }
        self.search.limitable = true;
        // Only what this device knows decides it: a directory answer arriving must not change
        // the words searched, which would search, and clear that answer, again.
        if self.popover == Some(super::Popover::Search) {
            self.search.picking = self.offers_known_limit();
        }
        let previous = self.search.requests();
        let due = self.search.due(now);
        let current = self.search.requests();
        for request in previous {
            if !current.contains(&request) {
                self.engine.send(Command::Cancel(request));
            }
        }
        let Some(term) = due else { return };
        // A limited search finds messages only.
        let filter = if self.search.limited() { SearchFilter::Messages } else { self.search.filter };
        let words = self.search.message_words();
        if filter.includes(SearchFilter::Messages) && !words.is_empty() {
            let command = Command::SearchMessages { account: account.clone(), term: words, scope: self.search.scope() };
            self.search.message_status = SearchStatus::Searching(self.dispatch(command, Purpose::MessageSearch));
        }
        // An `@` word asks the user directory for itself, so people this device doesn't know can
        // be picked too, with or without limits.
        let person = self.search.person_word();
        let people = person.or_else(|| filter.includes(SearchFilter::People).then(|| term.clone()));
        if let Some(people) = people {
            let command = Command::SearchPeople { account: account.clone(), term: people };
            self.search.request = Some(self.dispatch(command, Purpose::People));
        }
        for (category, kind) in
            [(SearchFilter::Rooms, DirectoryKind::Rooms), (SearchFilter::Spaces, DirectoryKind::Spaces)]
        {
            if filter.includes(category) {
                let command = Command::SearchDirectory { account: account.clone(), term: term.clone(), kind };
                let request = self.dispatch(command, Purpose::DirectorySearch);
                self.search.directory_mut(kind).status = SearchStatus::Searching(request);
            }
        }
    }

    /// Searches the messages of every chat of the account for the hashtag `tag` (without its
    /// `#`): a hashtag pressed in a message. Messages alone, as this device searches them: the
    /// people and public room directories would send the words of an encrypted chat to the
    /// server. The caret rests after it, so it is searched as written rather than offering
    /// rooms to limit the search to; Ctrl+F's room pill narrows it to one chat.
    pub fn search_hashtag(&mut self, tag: &str) {
        if !matrix_core::hashtags::is_tag(tag) {
            return;
        }
        // A room window has no top bar: the main window searches, as the room's account.
        if self.in_room_window() {
            let Some(account) = self.nav.account.clone() else { return };
            self.focus_main_window();
            // A dialog open there (another window's) comes first: nothing changes under it.
            if self.modal.is_some() {
                return;
            }
            self.within(None, |s| {
                s.select_account(&account);
                s.search_hashtag(tag);
            });
            return;
        }
        self.reset_search();
        self.open_search();
        if self.popover == Some(super::Popover::Search) {
            self.search.filter = SearchFilter::Messages;
            self.search.field.insert(&format!("#{tag} "));
        }
    }

    /// Opens the top bar's search limited to the open room or direct chat (Ctrl+F): its pill,
    /// then the caret. With no chat open, the search opens as it is.
    pub fn search_in_chat(&mut self) {
        let pill = self.active_account().and_then(|account| {
            let room = account.room(self.active_room_id()?)?;
            let place = room_label(room, &self.settings);
            Some((format!("{LIMIT_IN}{}", room.room_id), crate::i18n::tf!("search.limit_in", place = place)))
        });
        let Some((id, label)) = pill else {
            self.open_search();
            return;
        };
        // Already limited to this chat alone: the search as it stands opens again.
        if self.search.limits().filter(|limit| limit.starts_with(LIMIT_IN)).eq([id.as_str()]) {
            self.open_search();
            return;
        }
        // The words of a search showing (a hashtag pressed) carry on, in this chat alone.
        let words =
            Some(self.search.query()).filter(|words| self.popover == Some(super::Popover::Search) && !words.is_empty());
        self.reset_search();
        self.open_search();
        if self.popover == Some(super::Popover::Search) {
            let field = &mut self.search.field;
            field.undo_group(|edit| {
                edit.insert_pill(id, &label);
                edit.insert(" ");
                if let Some(words) = &words {
                    edit.insert(&format!("{words} "));
                }
            });
        }
    }

    /// Whether the `@` or `#` word being typed matches a room, or a person this device knows:
    /// [`State::search_limit_suggestions`] less the user directory, stopping at the first.
    fn offers_known_limit(&self) -> bool {
        let Some(query) = suggest::query(&self.search.field).filter(|query| self.search.offers_limits(query)) else {
            return false;
        };
        if self.search.suggest.is_dismissed(&query) {
            return false;
        }
        let Some(account) = self.active_account() else { return false };
        let taken = self.search.scope();
        let lower = query.text.to_lowercase();
        let room =
            account.rooms.iter().any(|room| !taken.rooms.contains(&room.room_id) && self.room_named(room, &query.text));
        room || (query.trigger == Trigger::Person
            && known_people(account).any(|(id, name, _)| {
                !taken.senders.iter().any(|sender| sender == id) && self.person_named(id, name, &query.text, &lower)
            }))
    }

    /// Whether `room` is offered for the typed text: by its name.
    fn room_named(&self, room: &RoomSummary, typed: &str) -> bool {
        typed.is_empty() || matches(&self.settings.room_name(room), typed) || matches(&room.name, typed)
    }

    /// Whether a person is offered for the typed text: by name, or by user ID (`@ada` finds
    /// `@ada:example.org`).
    /// `lower` is `typed` in lower case, worked out once for every person.
    fn person_named(&self, id: &str, name: &str, typed: &str, lower: &str) -> bool {
        typed.is_empty()
            || matches(&self.settings.person_name(name), typed)
            || id.get(1..).is_some_and(|id| id.to_lowercase().starts_with(lower))
    }

    /// The rooms and people offered for the `@` or `#` word being typed in the top bar's
    /// search, to limit it to: rooms and direct chats first, then people. `None` when no such
    /// word is typed, the user dismissed its list, or nothing matches.
    pub fn search_limit_suggestions(&self) -> Option<(Query, Vec<Suggestion>)> {
        if self.popover != Some(super::Popover::Search) {
            return None;
        }
        let query = suggest::query(&self.search.field).filter(|query| self.search.offers_limits(query))?;
        if self.search.suggest.is_dismissed(&query) {
            return None;
        }
        let account = self.active_account()?;
        let typed = query.text.as_str();
        let lower = typed.to_lowercase();
        let taken = self.search.scope();
        let mut rooms: Vec<&RoomSummary> = account
            .rooms
            .iter()
            .filter(|room| !taken.rooms.contains(&room.room_id))
            .filter(|room| self.room_named(room, typed))
            .collect();
        rooms.sort_by_key(|room| std::cmp::Reverse(account.search_usage.room(&room.room_id)));
        let mut found: Vec<Suggestion> = rooms
            .into_iter()
            .take(if query.trigger == Trigger::Room { suggest::MOST } else { LIMITS_OFFERED })
            .map(|room| Suggestion::Room {
                room_id: room.room_id.clone(),
                name: room_label(room, &self.settings),
                avatar: room.avatar.clone(),
            })
            .collect();
        if query.trigger == Trigger::Person {
            // Everyone this device knows: the members of rooms it has listed, the people of
            // direct chats, and who the user directory found for the text.
            let mut seen = HashSet::new();
            let mut people: Vec<_> = known_people(account)
                // The directory's answer is for the word: with none typed, it is for other text.
                .chain(self.search.people.iter().filter(|_| !typed.is_empty()).map(as_found))
                // Matched before telling people apart: a person known by several names is
                // offered under the one that matches.
                .filter(|(id, name, _)| self.person_named(id, name, typed, &lower))
                .filter(|(id, _, _)| !taken.senders.iter().any(|sender| sender == id) && seen.insert(*id))
                .collect();
            people.sort_by_cached_key(|(id, name, _)| {
                (std::cmp::Reverse(account.search_usage.person(id)), name.to_lowercase())
            });
            found.extend(people.into_iter().take(LIMITS_OFFERED).map(|(id, name, avatar)| Suggestion::Person {
                user_id: id.to_owned(),
                name: name.to_owned(),
                avatar: avatar.cloned(),
            }));
        }
        (!found.is_empty()).then_some((query, found))
    }

    /// The top bar's search field's keys: Up and Down move through the offered limits, Tab or
    /// Enter take one, Escape hides them; else Escape closes the search.
    pub fn search_input_key(&mut self, key: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
        use rune::Key;
        let plain = !(key.mods.ctrl || key.mods.alt || key.mods.cmd || key.mods.logo);
        if let Some((query, found)) = self.search_limit_suggestions().filter(|_| plain) {
            let count = found.len();
            match key.key {
                Key::Down | Key::Up => {
                    self.search.suggest.step(&query, count, if key.key == Key::Down { 1 } else { -1 });
                    // In a short window the list scrolls: the picked offer stays in sight.
                    if let Some(picked) = found.get(self.search.suggest.selected(&query, count)) {
                        tx.scroll_into_view(format!("{LIMIT_OFFER}{}", picked.id()));
                    }
                }
                Key::Escape => self.search.suggest.dismiss(&query),
                Key::Tab | Key::Enter if !key.mods.shift => {
                    let index = self.search.suggest.selected(&query, count);
                    if let Some(suggestion) = found.get(index) {
                        self.limit_search(&query, suggestion);
                    }
                }
                _ => return self.leave_search_field(key, tx),
            }
            return true;
        }
        self.leave_search_field(key, tx)
    }

    /// Escape in the search field closes the search and leaves the field, which a key typed
    /// there would open again.
    fn leave_search_field(&mut self, key: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
        if key.key != rune::Key::Escape || self.popover.is_none() {
            return false;
        }
        self.close_popover();
        tx.blur();
        true
    }

    /// Takes an offered limit pressed in the list.
    pub fn pick_search_limit(&mut self, suggestion: &Suggestion) {
        if let Some((query, _)) = self.search_limit_suggestions() {
            self.limit_search(&query, suggestion);
        }
    }

    /// Swaps the typed `@` or `#` word for the limit's pill.
    fn limit_search(&mut self, query: &Query, suggestion: &Suggestion) {
        let (id, label) = match suggestion {
            Suggestion::Room { room_id, name, .. } => {
                (format!("{LIMIT_IN}{room_id}"), crate::i18n::tf!("search.limit_in", place = name))
            }
            Suggestion::Person { user_id, name, .. } => (
                format!("{LIMIT_FROM}{user_id}"),
                crate::i18n::tf!("search.limit_from", person = self.settings.person_name(name)),
            ),
            _ => return,
        };
        let range = self.search.word(query);
        self.search.field.undo_group(|edit| {
            edit.replace_with_pill(range, id, &label);
            edit.insert(" ");
        });
        self.search.suggest.reset();
        self.search.field.focused = true;
    }

    /// Drop results and stop their local history scan when a search is left.
    pub fn reset_search(&mut self) {
        for request in self.search.requests() {
            self.engine.send(matrix_core::Command::Cancel(request));
        }
        self.search = PeopleSearch::default();
    }

    pub fn select_search_filter(&mut self, filter: SearchFilter) {
        let selected = if self.search.filter == filter { SearchFilter::All } else { filter };
        for request in self.search.requests() {
            self.engine.send(matrix_core::Command::Cancel(request));
        }
        let mut field = std::mem::take(&mut self.search.field);
        field.focused = true;
        self.search = PeopleSearch { field, filter: selected, searched: None, ..PeopleSearch::default() };
        self.popover = Some(super::Popover::Search);
    }

    pub fn open_found_message(&mut self, hit: &MessageHit) {
        self.reset_search();
        self.open_message(
            &matrix_core::TimelineKey { room_id: hit.room_id.clone(), thread: hit.thread.clone() },
            &hit.event_id,
        );
    }

    /// Open a message from search or pinned messages, loading history until it is on screen.
    pub fn open_message(&mut self, key: &matrix_core::TimelineKey, event_id: &str) {
        let Some(account) = self.nav.account.clone() else { return };
        // This jump is the latest: a lookup still on its way for an earlier one is let go.
        self.locating = None;
        self.popover = None;
        if self.in_window_showing(&account, &key.room_id, |s| s.open_message(key, event_id)) {
            return;
        }
        self.message_jump =
            Some(MessageJump { account: account.clone(), key: key.clone(), event_id: event_id.to_owned() });
        self.open_room(&account, &key.room_id);
        if let Some(root) = &key.thread {
            self.open_thread(root);
        }
    }

    pub fn position_message(&mut self, tx: &mut rune::Tx) -> bool {
        let Some(jump) = &self.message_jump else { return false };
        if self.nav.account.as_ref() != Some(&jump.account)
            || self.active_room_id() != Some(jump.key.room_id.as_str())
            || !self.open_timelines.contains(&(jump.account.clone(), jump.key.clone()))
        {
            self.message_jump = None;
            return false;
        }
        if !self.timelines_ready.contains(&(jump.account.clone(), jump.key.clone())) {
            return false;
        }
        let Some(timeline) = self.accounts.get(&jump.account).and_then(|a| a.timeline(&jump.key)) else { return false };
        if let Some(entry) = timeline.entries.iter().find(|entry| {
            matches!(&entry.kind,
            super::EntryView::Message(item) if item.message.event_id == jump.event_id)
        }) {
            let prefix = if jump.key.thread.is_some() { "thread-msg" } else { "msg" };
            tx.scroll_into_view(format!("{prefix}-{}", entry.id));
            let event_id = jump.event_id.clone();
            self.message_jump = None;
            self.flash(&event_id);
            return true;
        }
        if timeline.loading || timeline.history_error.is_some() {
            return false;
        }
        if timeline.reached_start {
            self.message_jump = None;
            self.notice = Some(super::Notice::problem(crate::i18n::t!("search.message_unavailable").to_owned()));
            return true;
        }
        let (account, key) = (jump.account.clone(), jump.key.clone());
        if let Some(timeline) = self.accounts.kept_timeline_mut(&account, &key) {
            timeline.loading = true;
        }
        self.dispatch(
            matrix_core::Command::LoadOlder { account: account.clone(), key: key.clone() },
            super::Purpose::History { account, key },
        );
        true
    }
}

/// Whether `name` matches a typed query: every word of it starts a word of the name, ignoring
/// case ("gr ho" finds "Grace Hopper").
pub fn matches(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // The query splits as the name does, so `#general` or `release-notes` find what they name.
    let query = query.to_lowercase();
    let mut parts = query.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty()).peekable();
    // Symbols alone (`💬`) name no word: they find nothing, rather than everything.
    if parts.peek().is_none() {
        return query.trim().is_empty();
    }
    parts.all(|part| words.iter().any(|word| word.starts_with(part)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_of_symbols_alone_should_match_nothing() {
        assert!(!matches("#general", "💬"));
        assert!(!matches("#general", "#"));
        assert!(matches("#general", " "));
    }

    #[test]
    fn a_query_should_split_at_punctuation_as_the_name_does() {
        assert!(matches("#release-notes", "#release-notes"));
        assert!(matches("#general", "#gen"));
        assert!(!matches("#general", "#random"));
    }

    #[test]
    fn a_query_should_match_the_starts_of_words() {
        assert!(matches("Grace Hopper", "gr ho"));
        assert!(matches("#release-notes", "notes"));
        assert!(!matches("Grace Hopper", "race"));
    }

    /// Types `text` and lets it rest, returning what is due then.
    fn typed(search: &mut PeopleSearch, text: &str, at: Instant) -> Option<String> {
        search.field = TextEdit::new(text);
        search.due(at);
        search.due(at + SEARCH_PAUSE)
    }

    #[test]
    fn a_changed_query_should_be_searched_once() {
        let (mut search, now) = (PeopleSearch::default(), Instant::now());
        assert_eq!(typed(&mut search, "ada", now).as_deref(), Some("ada"));
        assert_eq!(search.due(now + SEARCH_PAUSE * 2), None);
    }

    #[test]
    fn a_query_still_being_typed_should_not_be_searched() {
        let (mut search, now) = (PeopleSearch::default(), Instant::now());
        search.field = TextEdit::new("a");
        search.due(now);
        search.field = TextEdit::new("ad");
        assert_eq!(search.due(now + SEARCH_PAUSE), None);
        assert_eq!(search.due(now + SEARCH_PAUSE * 2).as_deref(), Some("ad"));
    }

    #[test]
    fn clearing_the_query_should_clear_the_results() {
        let (mut search, now) = (PeopleSearch::default(), Instant::now());
        typed(&mut search, "ada", now);
        search.people.push(Person::default());
        search.field = TextEdit::new("  ");
        assert_eq!(search.due(now), None);
        assert!(search.people.is_empty());
    }

    #[test]
    fn suggestions_should_stay_while_nothing_is_typed() {
        let mut search = PeopleSearch { request: Some(RequestId(1)), ..PeopleSearch::default() };
        search.found(RequestId(1), vec![Person::default()]);
        assert_eq!(search.due(Instant::now()), None);
        assert_eq!(search.people.len(), 1);
    }

    #[test]
    fn an_answer_to_an_old_search_should_be_dropped() {
        let mut search = PeopleSearch { request: Some(RequestId(2)), ..PeopleSearch::default() };
        search.found(RequestId(1), vec![Person::default()]);
        assert!(search.people.is_empty());
    }

    #[test]
    fn an_answer_arriving_after_the_text_changed_should_be_dropped() {
        let (mut search, now) = (PeopleSearch::default(), Instant::now());
        typed(&mut search, "ada", now);
        search.request = Some(RequestId(1));
        search.field = TextEdit::new("grace");
        search.due(now + SEARCH_PAUSE * 2);
        search.found(RequestId(1), vec![Person::default()]);
        assert!(search.people.is_empty());
    }

    #[test]
    fn going_back_to_a_query_whose_search_was_dropped_should_search_it_again() {
        let (mut search, now) = (PeopleSearch::default(), Instant::now());
        typed(&mut search, "ada", now);
        search.field = TextEdit::new("ad");
        search.due(now + SEARCH_PAUSE);
        assert_eq!(typed(&mut search, "ada", now + SEARCH_PAUSE * 2).as_deref(), Some("ada"));
    }

    #[test]
    fn typing_should_wait_until_the_query_has_been_searched() {
        let mut search = PeopleSearch::default();
        search.field.insert("no local match");
        assert!(search.waiting());
        let now = Instant::now();
        search.due(now);
        assert!(search.waiting());
        search.due(now + SEARCH_PAUSE);
        assert!(!search.waiting());
    }
}
