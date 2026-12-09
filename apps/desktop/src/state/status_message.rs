//! The status message: what the user says they are up to ("🌴 On vacation"), shown to others
//! beside their presence. Written in the account menu, which shows the message set until the
//! user starts writing one for its account (`State::status_draft`, in `State::status_edit`).

use chrono::{DateTime, Datelike, Days, Local, LocalResult, NaiveDate, NaiveTime, TimeZone};
use matrix_core::{AccountId, Command};
use rune::{TextEdit, Tx};

use super::{Popover, Purpose, State};
use crate::i18n::t;

/// The longest status message the field takes, in characters.
pub const MAX_LENGTH: usize = 100;
/// How many status messages each account remembers for the field's Recent list.
pub const RECENT: usize = 5;

/// A status message the user set lately on one account, with how long it lasted: a deadline
/// relative to when it was set (an hour, today, this week), or none. A custom deadline is a
/// moment that passes, so it is not kept.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentStatusMessage {
    pub account: String,
    pub message: String,
    /// The [`Expiry::id`] of an hour, today or this week; none for never.
    #[serde(default)]
    pub expiry: Option<String>,
}

impl RecentStatusMessage {
    /// How long it lasted, to choose again.
    pub fn expiry(&self) -> Expiry {
        let relative = [Expiry::Hour, Expiry::Today, Expiry::Week];
        relative.into_iter().find(|expiry| self.expiry.as_deref() == Some(expiry.id())).unwrap_or_default()
    }
}

/// The status messages set lately on this device, the latest first, at most [`RECENT`] per
/// account. Saved in this device's prefs
/// ([`crate::platform::Shell::save_recent_status_messages`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RecentStatusMessages(Vec<RecentStatusMessage>);

impl RecentStatusMessages {
    /// Puts `message` first among the account's, once, with how long it lasts. A deadline kept
    /// from before (`Expiry::At`: the message saved again as it was) keeps the length it had.
    pub fn used(&mut self, account: &AccountId, message: &str, expiry: Expiry) {
        let same = |recent: &RecentStatusMessage| recent.account == account.as_str() && recent.message == message;
        let before = self.0.iter().find(|recent| same(recent)).and_then(|recent| recent.expiry.clone());
        self.0.retain(|recent| !same(recent));
        let expiry = match expiry {
            Expiry::Hour | Expiry::Today | Expiry::Week => Some(expiry.id().to_owned()),
            Expiry::At(_) => before,
            Expiry::Never | Expiry::Custom => None,
        };
        let recent = RecentStatusMessage { account: account.as_str().to_owned(), message: message.to_owned(), expiry };
        self.0.insert(0, recent);
        let mut kept = 0;
        self.0.retain(|recent| {
            let own = recent.account == account.as_str();
            kept += usize::from(own);
            !own || kept <= RECENT
        });
    }

    /// An account's status messages, the latest first.
    pub fn of<'a>(&'a self, account: &'a AccountId) -> impl Iterator<Item = &'a RecentStatusMessage> {
        self.0.iter().filter(move |recent| recent.account == account.as_str())
    }

    /// Forgets an account's, when it signs out; true when it had any.
    pub fn forget(&mut self, account: &AccountId) -> bool {
        let before = self.0.len();
        self.0.retain(|recent| recent.account != account.as_str());
        self.0.len() != before
    }
}

/// When a draft status message should clear: an hour after saving it, at the end of the local
/// day or week, or at a local clock time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Expiry {
    #[default]
    Never,
    Hour,
    /// At the next local midnight.
    Today,
    /// At the local midnight that starts next Monday: the end of Sunday.
    Week,
    Custom,
    At(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExpiryPicker {
    #[default]
    Closed,
    Choices,
    Custom,
}

#[derive(Debug, Default)]
pub struct ExpiryDraft {
    pub choice: Expiry,
    /// Whether `choice` was entered under Custom here, rather than kept from the message set.
    pub custom: bool,
    pub picker: ExpiryPicker,
    pub time: TextEdit,
    pub date: TextEdit,
}

impl ExpiryDraft {
    fn deadline(&self, now: &DateTime<Local>) -> Option<u64> {
        if self.picker == ExpiryPicker::Custom {
            return custom_deadline(now, &self.time.text, &self.date.text);
        }
        self.choice.deadline(now)
    }
}

impl Expiry {
    pub const OPTIONS: [Self; 5] = [Self::Never, Self::Hour, Self::Today, Self::Week, Self::Custom];

    pub fn id(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Hour => "hour",
            Self::Today => "today",
            Self::Week => "week",
            Self::Custom => "custom",
            Self::At(_) => "at",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Never => t!("status_message.expiry_never"),
            Self::Hour => t!("schedule.hour"),
            Self::Today => t!("status_message.expiry_today"),
            Self::Week => t!("status_message.expiry_week"),
            Self::Custom | Self::At(_) => t!("status_message.expiry_custom"),
        }
    }

    pub fn current(self, now_ms: u64) -> Self {
        match self {
            Self::At(at) if at <= now_ms => Self::Never,
            _ => self,
        }
    }

    fn deadline<T: TimeZone>(self, now: &DateTime<T>) -> Option<u64> {
        let now_ms = u64::try_from(now.timestamp_millis()).ok()?;
        let today = now.date_naive();
        match self.current(now_ms) {
            Self::Never | Self::Custom => None,
            Self::At(at) => Some(at),
            Self::Hour => Some(now_ms + 60 * 60_000),
            Self::Today => day_start(now, today.succ_opt()?),
            Self::Week => {
                let days = 7 - u64::from(today.weekday().num_days_from_monday());
                day_start(now, today.checked_add_days(Days::new(days))?)
            }
        }
    }
}

/// When local `date` starts. Where a clock change skips midnight, the day starts with its first
/// hour that exists.
fn day_start<T: TimeZone>(now: &DateTime<T>, date: NaiveDate) -> Option<u64> {
    (0..24).find_map(|hour| local_deadline(now, date, NaiveTime::from_hms_opt(hour, 0, 0)?))
}

fn custom_deadline<T: TimeZone>(now: &DateTime<T>, time: &str, date: &str) -> Option<u64> {
    let time = NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()?;
    let date = date.trim();
    if date.is_empty() {
        let today = now.date_naive();
        return local_deadline(now, today, time).or_else(|| local_deadline(now, today.succ_opt()?, time));
    }
    local_deadline(now, NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?, time)
}

/// A fall-back day can have two occurrences of the same local time.
fn local_deadline<T: TimeZone>(now: &DateTime<T>, date: NaiveDate, time: NaiveTime) -> Option<u64> {
    let at = match now.timezone().from_local_datetime(&date.and_time(time)) {
        LocalResult::Single(at) => Some(at).filter(|at| at > now),
        LocalResult::Ambiguous(early, late) => [early, late].into_iter().find(|at| at > now),
        LocalResult::None => None,
    }?;
    u64::try_from(at.timestamp_millis()).ok()
}

/// The messages offered while writing one: a stable ID, an emoji and its words.
pub fn suggestions() -> [(&'static str, &'static str, &'static str); 4] {
    [
        ("vacation", "🌴", t!("status_message.vacation")),
        ("meeting", "📅", t!("status_message.meeting")),
        ("sick", "🤒", t!("status_message.sick")),
        ("remote", "🏠", t!("status_message.remote")),
    ]
}

/// The emoji a status message starts with, if any: what places with little room show of it.
pub fn leading_emoji(message: &str) -> Option<&str> {
    // An emoji is a few code points at most (a flag, a family, a skin tone): the longest
    // prefix the emoji list knows.
    let ends = message.char_indices().map(|(at, c)| at + c.len_utf8()).take(10);
    ends.filter(|&end| emojis::get(&message[..end]).is_some()).last().map(|end| &message[..end])
}

/// `message` parted into the emoji it starts with, if any, and its words.
fn split(message: &str) -> (Option<String>, &str) {
    let message = message.trim_start();
    match leading_emoji(message) {
        Some(emoji) => (Some(emoji.to_owned()), message[emoji.len()..].trim_start()),
        None => (None, message),
    }
}

/// A status message from its emoji, if any, and its words.
fn join(emoji: Option<&str>, words: &str) -> String {
    let words = words.trim();
    match emoji {
        Some(emoji) if words.is_empty() => emoji.to_owned(),
        Some(emoji) => format!("{emoji} {words}"),
        None => words.to_owned(),
    }
}

impl State {
    /// Starts writing the status message of the account on screen, from the one set.
    pub fn edit_status_message(&mut self) {
        let Some(account) = self.active_account() else { return };
        let (id, message) = (account.summary.id.clone(), account.status_message().unwrap_or_default().to_owned());
        self.status_expiry = ExpiryDraft {
            choice: account.status_message_clear_at().map_or(Expiry::Never, Expiry::At).current(super::now_ms()),
            ..ExpiryDraft::default()
        };
        self.choose_status_suggestion(&message);
        self.status_draft = Some(id);
    }

    /// The status message being written: its emoji, then its words.
    pub fn status_draft_message(&self) -> String {
        join(self.status_emoji.as_deref(), &self.status_edit.text)
    }

    /// Wakes the app at the local deadline of the status message of the account on screen, so
    /// the rail stops showing it then, rather than when the server confirms it cleared; true
    /// the first time the app is polled past it.
    pub(super) fn status_deadline(&mut self, tx: &mut Tx) -> bool {
        let Some(at) = self.active_account().and_then(super::AccountData::status_message_clear_at) else {
            return false;
        };
        let now = super::now_ms();
        if at > now {
            tx.wake_after(std::time::Duration::from_millis(at - now));
            return false;
        }
        self.status_deadline_passed.replace(at) != Some(at)
    }

    /// Stops writing, keeping the message set.
    pub fn cancel_status_message(&mut self) {
        self.status_draft = None;
    }

    /// The message's own keys: Backspace at the start of the words takes the emoji off the
    /// button; otherwise as [`Self::status_expiry_key`].
    pub fn status_message_key(&mut self, key: &rune::KeyEvent, tx: &mut Tx) -> bool {
        let edit = &self.status_edit;
        if key.key == rune::Key::Backspace && edit.anchor == 0 && edit.focus == 0 && self.status_emoji.is_some() {
            self.status_emoji = None;
            return true;
        }
        self.status_expiry_key(key, tx)
    }

    /// Escape closes the deadline choices first, then stops writing.
    pub fn status_expiry_key(&mut self, key: &rune::KeyEvent, tx: &mut Tx) -> bool {
        if key.key != rune::Key::Escape {
            return false;
        }
        if self.status_expiry.picker != ExpiryPicker::Closed {
            self.close_status_expiry();
            return true;
        }
        self.cancel_status_message();
        tx.blur();
        true
    }

    /// Saves the message being written.
    pub fn save_status_message(&mut self) {
        let expiry = &self.status_expiry;
        let clear_at = expiry.deadline(&Local::now());
        if expiry.picker == ExpiryPicker::Custom && clear_at.is_none() {
            return;
        }
        let custom = expiry.custom || expiry.picker == ExpiryPicker::Custom;
        let choice = if custom { Expiry::Custom } else { expiry.choice };
        let Some(account) = self.status_draft.take() else { return };
        let message = self.status_draft_message();
        self.status_edit = TextEdit::default();
        self.status_emoji = None;
        self.write_status_message(&account, &message, clear_at, Some(choice));
    }

    /// Puts a status message saved on `account` first among its recent ones.
    pub(super) fn remember_status_message(&mut self, account: &AccountId, message: &str, expiry: Expiry) {
        self.recent_status_messages.used(account, message, expiry);
        self.shell.save_recent_status_messages(self.recent_status_messages.clone());
    }

    /// An emoji typed or pasted at the start of the status message being written goes on the
    /// field's button, as one picked does, while the button has none; true when one did.
    pub(super) fn lift_status_emoji(&mut self) -> bool {
        if self.status_draft.is_none() || self.status_emoji.is_some() {
            return false;
        }
        let edit = &mut self.status_edit;
        let Some(emoji) = leading_emoji(&edit.text).map(str::to_owned) else { return false };
        let cut = edit.text.len() - edit.text[emoji.len()..].trim_start().len();
        let (anchor, focus) = (edit.anchor, edit.focus);
        edit.set_selection(0, cut);
        edit.insert("");
        edit.set_selection(anchor.saturating_sub(cut), focus.saturating_sub(cut));
        self.status_emoji = Some(emoji);
        true
    }

    pub fn status_message_ready(&self) -> bool {
        let expiry = &self.status_expiry;
        expiry.picker != ExpiryPicker::Custom || expiry.deadline(&Local::now()).is_some()
    }

    pub fn toggle_status_expiry(&mut self) {
        if self.status_expiry.picker == ExpiryPicker::Closed {
            self.status_expiry.picker = ExpiryPicker::Choices;
        } else {
            self.close_status_expiry();
        }
    }

    pub fn close_status_expiry(&mut self) {
        let expiry = &mut self.status_expiry;
        if expiry.picker == ExpiryPicker::Custom
            && let Some(at) = expiry.deadline(&Local::now())
        {
            expiry.choice = Expiry::At(at);
            expiry.custom = true;
        }
        expiry.picker = ExpiryPicker::Closed;
        self.status_edit.focused = true;
    }

    pub fn choose_status_expiry(&mut self, expiry: Expiry) {
        if expiry == Expiry::Custom {
            self.status_expiry.picker = ExpiryPicker::Custom;
            self.status_expiry.time.focused = true;
        } else {
            self.status_expiry.choice = expiry;
            self.status_expiry.custom = false;
            self.close_status_expiry();
        }
    }

    /// Fills the field with `message`: its emoji on the field's button, its words in the field.
    pub fn choose_status_suggestion(&mut self, message: &str) {
        let (emoji, words) = split(message);
        self.status_emoji = emoji;
        self.status_edit = TextEdit::new(words);
        self.status_edit.focused = true;
    }

    /// A status message set lately, picked to write again: its words, and how long it lasted.
    pub fn choose_recent_status_message(&mut self, recent: &RecentStatusMessage) {
        self.choose_status_suggestion(&recent.message);
        self.status_expiry.choice = recent.expiry();
        self.status_expiry.custom = false;
        self.status_expiry.picker = ExpiryPicker::Closed;
    }

    /// Sets the status message of `account` to `message`, trimmed and cut at [`MAX_LENGTH`]
    /// characters (blank clears it), showing it at once; closes the account menu.
    pub fn set_status_message(&mut self, account: &AccountId, message: &str) {
        self.write_status_message(account, message, None, None);
    }

    /// With `remember`, how long it lasts, a message saved goes first among the account's
    /// recent ones: at once when it is already set, else once the server takes it.
    fn write_status_message(
        &mut self,
        account: &AccountId,
        message: &str,
        clear_at_ms: Option<u64>,
        remember: Option<Expiry>,
    ) {
        self.status_draft = None;
        self.popover = None;
        let cut: String = message.trim().chars().take(MAX_LENGTH).collect();
        let message = Some(cut.trim_end().to_owned()).filter(|message| !message.is_empty());
        let clear_at_ms = clear_at_ms.filter(|_| message.is_some());
        let Some(data) = self.accounts.get(account) else { return };
        let remember = message.clone().zip(remember);
        if data.saving_status_message.is_none()
            && data.status_message() == message.as_deref()
            && data.status_message_clear_at() == clear_at_ms
        {
            if let Some((message, expiry)) = remember {
                self.remember_status_message(account, &message, expiry);
            }
            return;
        }
        let command = Command::SetStatusMessage { account: account.clone(), message: message.clone(), clear_at_ms };
        let request = self.dispatch(command, Purpose::StatusMessage { account: account.clone(), remember });
        self.accounts.status_message_chosen(account, message, request);
    }

    /// An emoji picked for the message being written: it starts the message, on the field's
    /// button in place of the one before; back to the account menu, writing.
    pub(super) fn status_emoji_chosen(&mut self, emoji: &str) {
        self.popover = Some(Popover::AccountSwitcher);
        if self.status_draft.is_some() {
            self.status_emoji = Some(emoji.to_owned());
            self.status_edit.focused = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(at: DateTime<chrono::Utc>) -> Option<u64> {
        u64::try_from(at.timestamp_millis()).ok()
    }

    #[test]
    fn today_should_clear_at_the_next_midnight() {
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        let midnight = chrono::Utc.with_ymd_and_hms(2026, 11, 28, 0, 0, 0).unwrap();
        assert_eq!(Expiry::Today.deadline(&now), ms(midnight));
    }

    #[test]
    fn this_week_should_clear_when_sunday_ends() {
        // A Friday.
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        let monday = chrono::Utc.with_ymd_and_hms(2026, 11, 30, 0, 0, 0).unwrap();
        assert_eq!(Expiry::Week.deadline(&now), ms(monday));
    }

    #[test]
    fn this_week_on_a_sunday_should_clear_at_midnight() {
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 29, 23, 0, 0).unwrap();
        let monday = chrono::Utc.with_ymd_and_hms(2026, 11, 30, 0, 0, 0).unwrap();
        assert_eq!(Expiry::Week.deadline(&now), ms(monday));
    }

    #[test]
    fn this_week_on_a_monday_should_last_until_the_next_monday() {
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 30, 0, 0, 0).unwrap();
        let next = chrono::Utc.with_ymd_and_hms(2026, 12, 7, 0, 0, 0).unwrap();
        assert_eq!(Expiry::Week.deadline(&now), ms(next));
    }

    #[test]
    fn an_hour_should_clear_an_hour_after_saving() {
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        assert_eq!(Expiry::Hour.deadline(&now), ms(now + chrono::Duration::hours(1)));
    }

    #[test]
    fn a_custom_time_that_already_passed_should_clear_tomorrow() {
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        let tomorrow = chrono::Utc.with_ymd_and_hms(2026, 11, 28, 9, 30, 0).unwrap();
        assert_eq!(custom_deadline(&now, "09:30", ""), Some(tomorrow.timestamp_millis() as u64));
    }

    #[test]
    fn a_custom_expiry_should_allow_future_dates() {
        let now = chrono::Utc.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        let at = chrono::Utc.with_ymd_and_hms(2026, 12, 3, 9, 30, 0).unwrap();
        assert_eq!(custom_deadline(&now, "09:30", "2026-12-03"), Some(at.timestamp_millis() as u64));
    }

    #[test]
    fn a_message_should_start_with_the_emoji_it_begins_with() {
        assert_eq!(leading_emoji("🌴 On vacation"), Some("🌴"));
    }

    #[test]
    fn an_emoji_of_several_code_points_should_count_whole() {
        assert_eq!(leading_emoji("👩‍💻 Coding"), Some("👩‍💻"));
    }

    #[test]
    fn a_message_starting_with_words_should_have_no_emoji() {
        assert_eq!(leading_emoji("Back at 3"), None);
    }

    #[test]
    fn a_message_should_part_into_its_emoji_and_words() {
        assert_eq!(split("  🌴 On vacation"), (Some("🌴".to_owned()), "On vacation"));
        assert_eq!(split("Back at 3"), (None, "Back at 3"));
    }

    #[test]
    fn an_emoji_alone_should_be_a_whole_message() {
        assert_eq!(join(Some("🌴"), "  "), "🌴");
    }

    #[test]
    fn a_recent_status_message_used_again_should_move_first_once() {
        let ada = AccountId::new("@ada:example.org");
        let mut recent = RecentStatusMessages::default();
        recent.used(&ada, "🌴 On vacation", Expiry::Week);
        recent.used(&ada, "📅 In a meeting", Expiry::Hour);
        recent.used(&ada, "🌴 On vacation", Expiry::Week);
        let messages: Vec<&str> = recent.of(&ada).map(|recent| recent.message.as_str()).collect();
        assert_eq!(messages, ["🌴 On vacation", "📅 In a meeting"]);
    }

    #[test]
    fn each_account_should_remember_only_its_latest_status_messages() {
        let (ada, bob) = (AccountId::new("@ada:example.org"), AccountId::new("@bob:example.org"));
        let mut recent = RecentStatusMessages::default();
        recent.used(&bob, "Bob's", Expiry::Never);
        for at in 0..RECENT + 2 {
            recent.used(&ada, &format!("Message {at}"), Expiry::Never);
        }
        assert_eq!(recent.of(&ada).count(), RECENT);
        assert_eq!(recent.of(&ada).next().map(|recent| recent.message.as_str()), Some("Message 6"));
        assert_eq!(recent.of(&bob).count(), 1, "another account's stay");
    }

    #[test]
    fn a_status_message_saved_again_unchanged_should_keep_how_long_it_lasted() {
        let ada = AccountId::new("@ada:example.org");
        let mut recent = RecentStatusMessages::default();
        recent.used(&ada, "Lunch", Expiry::Hour);
        recent.used(&ada, "Lunch", Expiry::At(1_000));
        assert_eq!(recent.of(&ada).next().map(RecentStatusMessage::expiry), Some(Expiry::Hour));
    }

    #[test]
    fn a_recent_status_message_should_keep_only_a_relative_expiry() {
        let ada = AccountId::new("@ada:example.org");
        let mut recent = RecentStatusMessages::default();
        recent.used(&ada, "Lunch", Expiry::Hour);
        recent.used(&ada, "Back soon", Expiry::At(1_000));
        let expiries: Vec<Expiry> = recent.of(&ada).map(RecentStatusMessage::expiry).collect();
        assert_eq!(expiries, [Expiry::Never, Expiry::Hour]);
    }

    #[test]
    fn an_emoji_and_words_should_join_with_a_space() {
        assert_eq!(join(Some("🕒"), "Back at 3 "), "🕒 Back at 3");
    }
}
