//! This device's settings: language, appearance (themes included), message layout and interface size. Account-wide settings (notification defaults)
//! live on the homeserver and arrive through the engine instead.

use std::borrow::Cow;

use super::themes::{CustomTheme, ThemeId};
use crate::i18n::{Language, t};

/// Light, dark, or whatever the system uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => t!("appearance.system"),
            Self::Light => t!("appearance.light"),
            Self::Dark => t!("appearance.dark"),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|a| a.id() == id).unwrap_or_default()
    }
}

/// How conversations lay out their messages: classic rows, every message under its sender's
/// name as in Slack, or chat bubbles, other people's at the left by their picture and the
/// user's own at the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageLayout {
    #[default]
    Rows,
    Bubbles,
}

impl MessageLayout {
    pub const ALL: [MessageLayout; 2] = [MessageLayout::Rows, MessageLayout::Bubbles];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rows => t!("message_layout.rows"),
            Self::Bubbles => t!("message_layout.bubbles"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Rows => t!("message_layout.rows_hint"),
            Self::Bubbles => t!("message_layout.bubbles_hint"),
        }
    }

    /// A stable name for keys and the prefs file, the same in every language.
    pub fn id(self) -> &'static str {
        match self {
            Self::Rows => "rows",
            Self::Bubbles => "bubbles",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|layout| layout.id() == id).unwrap_or_default()
    }
}

/// What sending a message does with the text emoticons in it (`:)`, `:D`, `<3`): turns each
/// into its emoji (`matrix_core::emoticons`), or sends it as typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Emoticons {
    #[default]
    AsEmoji,
    AsTyped,
}

impl Emoticons {
    pub const ALL: [Emoticons; 2] = [Emoticons::AsEmoji, Emoticons::AsTyped];

    pub fn label(self) -> &'static str {
        match self {
            Self::AsEmoji => t!("settings.emoticons_emoji"),
            Self::AsTyped => t!("settings.emoticons_typed"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::AsEmoji => t!("settings.emoticons_emoji_hint"),
            Self::AsTyped => t!("settings.emoticons_typed_hint"),
        }
    }

    /// A stable name for keys and the prefs file, the same in every language.
    pub fn id(self) -> &'static str {
        match self {
            Self::AsEmoji => "emoji",
            Self::AsTyped => "typed",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|emoticons| emoticons.id() == id).unwrap_or_default()
    }
}

/// How large the whole interface draws, as a browser's page zoom, in percent. It steps through
/// [`Zoom::LEVELS`]; 100% is the design size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zoom(u16);

impl Zoom {
    pub const LEVELS: [u16; 9] = [67, 75, 80, 90, 100, 110, 125, 150, 175];
    pub const DEFAULT: Self = Self(100);

    /// The nearest level to `percent`.
    pub fn from_percent(percent: u16) -> Self {
        let nearest = Self::LEVELS.into_iter().min_by_key(|level| level.abs_diff(percent));
        Self(nearest.unwrap_or(Self::DEFAULT.0))
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    /// The factor the view draws at.
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    /// One level larger, or this one at the top.
    pub fn larger(self) -> Self {
        Self(Self::LEVELS.into_iter().find(|level| *level > self.0).unwrap_or(self.0))
    }

    /// One level smaller, or this one at the bottom.
    pub fn smaller(self) -> Self {
        Self(Self::LEVELS.into_iter().rev().find(|level| *level < self.0).unwrap_or(self.0))
    }
}

impl Default for Zoom {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The account last on screen, restored at the next launch.
    pub last_account: Option<matrix_core::AccountId>,
    pub language: Language,
    pub appearance: Appearance,
    /// The theme light mode paints with.
    pub light_theme: ThemeId,
    /// The theme dark mode paints with.
    pub dark_theme: ThemeId,
    /// The themes the user made.
    pub themes: Vec<CustomTheme>,
    pub message_layout: MessageLayout,
    pub zoom: Zoom,
    /// The Default theme takes the accent colour chosen in the system's settings, when it has
    /// one ([`SystemLook::accent`](super::SystemLook::accent)).
    pub system_accent: bool,
    /// How people's display names show on this device: as they set them, reordered, or
    /// rewritten by the user's own pattern.
    pub name_format: NameFormat,
    /// The custom format last applied, kept while a preset shows names, for choosing Custom
    /// again.
    pub custom_names: CustomNameFormat,
    /// Keep the app running in the system tray when its window closes.
    pub close_to_tray: bool,
    /// Play GIFs linked from Giphy, Tenor and Imgur. Loading them contacts those sites.
    pub show_link_gifs: bool,
    /// Links show a preview card (through the homeserver).
    pub show_link_previews: bool,
    /// Shared places show a map, drawn from OpenStreetMap's tiles: loading it contacts
    /// OpenStreetMap.
    pub show_maps: bool,
    /// Sent messages turn their text emoticons into emoji, or keep them as typed.
    pub emoticons: Emoticons,
    /// The microphone, speaker and camera for calls and voice messages, by name.
    pub devices: matrix_core::DeviceChoice,
    /// Ring aloud for an incoming call; silent, only the notification and the card show.
    pub ring_sound: bool,
    /// How fast voice memos and audio clips play.
    pub playback_speed: PlaybackSpeed,
    /// Timelines draw the events they otherwise leave out (developer tools).
    pub show_hidden_events: bool,
    /// Timelines draw profile and room-setting changes too, not only the room log
    /// (`RoomChange::log_only`).
    pub show_room_changes: bool,
}

/// How fast voice memos and audio clips play, at their own pitch. The speed button on a clip
/// steps through them, and the choice holds for every clip after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackSpeed {
    #[default]
    Normal,
    Faster,
    Fastest,
}

impl PlaybackSpeed {
    /// How many times as fast as recorded.
    pub fn rate(self) -> f64 {
        match self {
            Self::Normal => 1.0,
            Self::Faster => 1.5,
            Self::Fastest => 2.0,
        }
    }

    /// The speed the button moves to: 1×, 1.5×, 2×, then 1× again.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Faster,
            Self::Faster => Self::Fastest,
            Self::Fastest => Self::Normal,
        }
    }

    /// The rate in percent, as it is saved.
    pub fn percent(self) -> u16 {
        (self.rate() * 100.0) as u16
    }

    /// A saved rate; anything unknown plays as recorded.
    pub fn from_percent(percent: u16) -> Self {
        [Self::Faster, Self::Fastest].into_iter().find(|speed| speed.percent() == percent).unwrap_or_default()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            last_account: None,
            language: Language::default(),
            appearance: Appearance::default(),
            light_theme: ThemeId::default(),
            dark_theme: ThemeId::default(),
            themes: Vec::new(),
            message_layout: MessageLayout::default(),
            zoom: Zoom::default(),
            system_accent: true,
            name_format: NameFormat::AsSet,
            custom_names: CustomNameFormat::default(),
            close_to_tray: true,
            show_link_gifs: true,
            show_link_previews: true,
            show_maps: true,
            emoticons: Emoticons::default(),
            devices: matrix_core::DeviceChoice::default(),
            ring_sound: true,
            playback_speed: PlaybackSpeed::default(),
            show_hidden_events: false,
            show_room_changes: false,
        }
    }
}

impl Settings {
    /// English, whatever the system says: headless renders and tests stay the same everywhere.
    pub fn fixed_english() -> Self {
        Self { language: Language::Locale("en"), ..Self::default() }
    }

    pub fn person_name<'a>(&self, name: &'a str) -> Cow<'a, str> {
        self.name_format.apply(name)
    }

    /// A direct chat named after the other person shows that name as a person's; a name
    /// someone gave the room stays as typed.
    pub fn room_name<'a>(&self, room: &'a matrix_core::RoomSummary) -> Cow<'a, str> {
        if room.name_from_member { self.name_format.apply(&room.name) } else { Cow::Borrowed(&room.name) }
    }
}

/// How people's display names show on this device (Settings, General). The name itself stays
/// as its owner set it: the engine, profiles and mentions sent keep it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NameFormat {
    /// As the person set it.
    #[default]
    AsSet,
    /// "Doe, Jane" shows as "Jane Doe".
    CommaToSpace,
    /// "Doe, Jane" shows as "Jane, Doe".
    CommaSwap,
    /// "Jane Doe" shows as "Doe Jane".
    SpaceSwap,
    /// "Jane Doe" shows as "Doe, Jane".
    SpaceToComma,
    /// "Jane Doe" shows as "J4n3 D03": look-alike digits for letters (leetspeak).
    Leet,
    /// The user's own pattern and replacement.
    Custom(CustomNameFormat),
}

impl NameFormat {
    /// The choices the select offers, in its order: as set first.
    pub const PRESETS: [NameFormat; 6] =
        [Self::AsSet, Self::CommaToSpace, Self::CommaSwap, Self::SpaceSwap, Self::SpaceToComma, Self::Leet];

    /// How it is saved, and the stable part of its element keys.
    pub fn id(&self) -> &'static str {
        match self {
            Self::AsSet => "as_set",
            Self::CommaToSpace => "comma_to_space",
            Self::CommaSwap => "comma_swap",
            Self::SpaceSwap => "space_swap",
            Self::SpaceToComma => "space_to_comma",
            Self::Leet => "leet",
            Self::Custom(_) => "custom",
        }
    }

    /// A saved preset; anything else, the custom format included, shows names as set.
    pub fn preset(id: &str) -> Self {
        Self::PRESETS.into_iter().find(|format| format.id() == id).unwrap_or_default()
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::AsSet => t!("settings.name_format_as_set"),
            Self::CommaToSpace => t!("settings.name_format_comma_to_space"),
            Self::CommaSwap => t!("settings.name_format_comma_swap"),
            Self::SpaceSwap => t!("settings.name_format_space_swap"),
            Self::SpaceToComma => t!("settings.name_format_space_to_comma"),
            Self::Leet => t!("settings.name_format_leet"),
            Self::Custom(_) => t!("settings.name_format_custom"),
        }
    }

    /// `name` as this format shows it. No name, a Matrix ID standing in for a missing display
    /// name, and a name the format doesn't fit, show as they are.
    pub fn apply<'a>(&self, name: &'a str) -> Cow<'a, str> {
        if name.is_empty() || (name.starts_with('@') && name.contains(':')) {
            return Cow::Borrowed(name);
        }
        let shown = match self {
            Self::AsSet => None,
            Self::CommaToSpace => last_comma_first(name).map(|(last, first)| format!("{first} {last}")),
            Self::CommaSwap => last_comma_first(name).map(|(last, first)| format!("{first}, {last}")),
            Self::SpaceSwap => first_space_last(name).map(|(first, last)| format!("{last} {first}")),
            Self::SpaceToComma => first_space_last(name).map(|(first, last)| format!("{last}, {first}")),
            Self::Leet => Some(name.chars().map(leet_letter).collect()),
            Self::Custom(custom) => return custom.apply(name),
        };
        shown.map_or(Cow::Borrowed(name), Cow::Owned)
    }
}

/// The look-alike digit leetspeak shows for `letter`, or the letter itself.
fn leet_letter(letter: char) -> char {
    match letter.to_ascii_lowercase() {
        'a' => '4',
        'b' => '8',
        'e' => '3',
        'g' => '9',
        'i' | 'l' => '1',
        'o' => '0',
        's' => '5',
        't' => '7',
        _ => letter,
    }
}

/// A "Last, First" name's two parts, trimmed: exactly one comma, with words on both sides.
fn last_comma_first(name: &str) -> Option<(&str, &str)> {
    let (last, first) = name.split_once(',')?;
    let (last, first) = (last.trim(), first.trim());
    (!last.is_empty() && !first.is_empty() && !first.contains(',')).then_some((last, first))
}

/// A "First Last" name's two parts: the last word is the last name, the words before it the
/// first. A name with a comma, or of one word, has no such parts.
fn first_space_last(name: &str) -> Option<(&str, &str)> {
    let name = name.trim();
    if name.contains(',') {
        return None;
    }
    let (first, last) = name.rsplit_once(char::is_whitespace)?;
    let first = first.trim_end();
    (!first.is_empty() && !last.is_empty()).then_some((first, last))
}

/// The user's own name format: a regular expression and what its first match in a name turns
/// into. The replacement reads as JavaScript's does ([`substitute`]), so a format means the same
/// on the phone. An empty pattern changes nothing.
#[derive(Clone, Debug, Default)]
pub struct CustomNameFormat {
    pattern: String,
    replacement: String,
    regex: Option<regex::Regex>,
}

impl CustomNameFormat {
    /// The format, or why `pattern` isn't a regular expression.
    pub fn new(pattern: &str, replacement: &str) -> Result<Self, regex::Error> {
        let regex = if pattern.is_empty() { None } else { Some(regex::Regex::new(pattern)?) };
        Ok(Self { pattern: pattern.to_owned(), replacement: replacement.to_owned(), regex })
    }

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    pub fn replacement(&self) -> &str {
        &self.replacement
    }

    fn apply<'a>(&self, name: &'a str) -> Cow<'a, str> {
        let Some(regex) = &self.regex else { return Cow::Borrowed(name) };
        let Some(found) = regex.captures(name) else { return Cow::Borrowed(name) };
        let Some(whole) = found.get(0) else { return Cow::Borrowed(name) };
        let mut shown = String::with_capacity(name.len() + self.replacement.len());
        shown.push_str(&name[..whole.start()]);
        substitute(&self.replacement, regex, &found, name, &mut shown);
        shown.push_str(&name[whole.end()..]);
        // A pattern that empties a name would leave a blank where the person was.
        if shown.trim().is_empty() { Cow::Borrowed(name) } else { Cow::Owned(shown) }
    }
}

impl PartialEq for CustomNameFormat {
    fn eq(&self, other: &Self) -> bool {
        self.pattern == other.pattern && self.replacement == other.replacement
    }
}

impl Eq for CustomNameFormat {}

/// `replacement` for the match `found` in `name`, onto `out`, as JavaScript's
/// `String.prototype.replace` reads it: `$$` is a dollar sign, `$&` the match, `` $` `` and `$'`
/// what comes before and after it, `$1` to `$99` a group (two digits only where the pattern has
/// that many groups), `$<name>` a named group; any other `$` stays as typed.
fn substitute(replacement: &str, regex: &regex::Regex, found: &regex::Captures<'_>, name: &str, out: &mut String) {
    let groups = found.len() - 1;
    let group = |i: usize| found.get(i).map_or("", |m| m.as_str());
    let Some(whole) = found.get(0) else { return };
    let named = regex.capture_names().any(|n| n.is_some());
    let mut rest = replacement;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digit = |i: usize| after.as_bytes().get(i).filter(|b| b.is_ascii_digit()).map(|b| usize::from(b - b'0'));
        let (text, used) = match after.as_bytes().first() {
            Some(b'$') => ("$", 1),
            Some(b'&') => (whole.as_str(), 1),
            Some(b'`') => (&name[..whole.start()], 1),
            Some(b'\'') => (&name[whole.end()..], 1),
            Some(b'<') if named => match after.find('>') {
                Some(end) => (found.name(&after[1..end]).map_or("", |m| m.as_str()), end + 1),
                None => ("$", 0),
            },
            _ => match (digit(0), digit(1)) {
                (Some(tens), Some(ones)) if (1..=groups).contains(&(tens * 10 + ones)) => (group(tens * 10 + ones), 2),
                (Some(n), _) if (1..=groups).contains(&n) => (group(n), 1),
                _ => ("$", 0),
            },
        };
        out.push_str(text);
        rest = &after[used..];
    }
    out.push_str(rest);
}

/// The custom name format's fields in Settings → General, until Apply keeps them.
#[derive(Clone, Debug, Default)]
pub struct NameFormatDraft {
    pub pattern: rune::TextEdit,
    pub replacement: rune::TextEdit,
    /// A pattern Apply refused, not a regular expression: the notice shows while the field
    /// still holds it.
    pub refused: Option<String>,
}

impl NameFormatDraft {
    /// The fields holding `custom`.
    pub fn of(custom: &CustomNameFormat) -> Self {
        Self {
            pattern: rune::TextEdit::new(custom.pattern()),
            replacement: rune::TextEdit::new(custom.replacement()),
            refused: None,
        }
    }

    /// The format the fields hold, or why the pattern isn't a regular expression.
    pub fn format(&self) -> Result<CustomNameFormat, regex::Error> {
        CustomNameFormat::new(&self.pattern.text, &self.replacement.text)
    }

    /// Whether the pattern in the field is the one Apply refused.
    pub fn invalid(&self) -> bool {
        self.refused.as_deref() == Some(self.pattern.text.as_str())
    }

    /// Whether the fields hold something other than `custom`, so Apply has something to do.
    pub fn changed(&self, custom: &CustomNameFormat) -> bool {
        self.pattern.text != custom.pattern() || self.replacement.text != custom.replacement()
    }
}

/// Keep a mention's leading @ with the displayed name.
pub(crate) fn mention_name<'a>(label: &'a str, user_id: &str, format: &NameFormat) -> Cow<'a, str> {
    if label == user_id || label.strip_prefix('@') == Some(user_id) {
        return Cow::Borrowed(label);
    }
    if let Some(name) = label.strip_prefix('@') {
        if let Cow::Owned(shown) = format.apply(name) {
            return format!("@{shown}").into();
        }
        return Cow::Borrowed(label);
    }
    format.apply(label)
}

/// A section of the settings modal. New sections are new variants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    General,
    /// The theme, the interface size and how messages lay out.
    Appearance,
    /// Composition, previews, media and the room events shown in conversations.
    MessagesMedia,
    /// The active account's name, picture and contact details.
    Profile,
    Notifications,
    /// The active account's safety: ignored people, media and strangers' invitations.
    Safety,
    /// The active account: its encryption and recovery.
    Account,
    /// The active account's signed-in sessions.
    Sessions,
    /// The microphone, speaker and camera for calls and voice messages.
    VoiceVideo,
    /// The app's version and the third-party software it is built from.
    Info,
}

impl SettingsSection {
    pub const PREFERENCES: [SettingsSection; 5] = [
        SettingsSection::General,
        SettingsSection::Appearance,
        SettingsSection::MessagesMedia,
        SettingsSection::Notifications,
        SettingsSection::VoiceVideo,
    ];

    pub const ACCOUNT: [SettingsSection; 4] =
        [SettingsSection::Profile, SettingsSection::Safety, SettingsSection::Account, SettingsSection::Sessions];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => t!("settings.general"),
            Self::Appearance => t!("settings.appearance"),
            Self::MessagesMedia => t!("settings.messages_media"),
            Self::Profile => t!("settings.profile"),
            Self::Notifications => t!("settings.notifications"),
            Self::Safety => t!("settings.safety"),
            Self::Account => t!("settings.account"),
            Self::Sessions => t!("settings.sessions"),
            Self::VoiceVideo => t!("settings.voice_video"),
            Self::Info => t!("settings.info"),
        }
    }

    /// A stable name for keys, the same in every language.
    pub fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Appearance => "appearance",
            Self::MessagesMedia => "messages-media",
            Self::Profile => "profile",
            Self::Notifications => "notifications",
            Self::Safety => "safety",
            Self::Account => "account",
            Self::Sessions => "sessions",
            Self::VoiceVideo => "voice-video",
            Self::Info => "info",
        }
    }
}

#[cfg(test)]
mod tests;
