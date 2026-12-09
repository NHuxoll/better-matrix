//! The app's keyboard shortcuts: one table of what each does and the keys bound to it, read by
//! Rune's keymap (`App::keymap`), the view's action handlers and any hint that shows a key.

use rune::{KeyContext, Keymap};

use super::{Screen, State};

/// A window-wide command the keymap binds to keys. Its handler sits on the view's root, so it
/// runs wherever focus is, a text field included, unless a modal holds focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Opens the top bar's search.
    Search,
    /// Opens the search limited to the open chat.
    FindInChat,
}

impl Shortcut {
    pub const ALL: [Shortcut; 2] = [Shortcut::Search, Shortcut::FindInChat];

    /// The command ID the keymap and the view's handlers share.
    pub fn id(self) -> &'static str {
        match self {
            Shortcut::Search => "app.search",
            Shortcut::FindInChat => "chat.find",
        }
    }

    /// Its keys, as Rune's keymap reads them (`mod` is Command on macOS, Ctrl elsewhere; a
    /// comma separates alternatives).
    pub fn keys(self) -> &'static str {
        match self {
            Shortcut::Search => "mod+k",
            Shortcut::FindInChat => "mod+f",
        }
    }

    /// The keys as the platform writes them (`Ctrl+K`, `⌘K`), for a hint beside what it opens.
    pub fn label(self) -> String {
        keymap().shortcut_label(self.id(), &KeyContext::default()).unwrap_or_default()
    }
}

/// Every shortcut with its keys.
pub fn keymap() -> Keymap {
    Shortcut::ALL
        .into_iter()
        .fold(Keymap::new(), |keymap, shortcut| keymap.bind_alternatives(shortcut.keys(), shortcut.id()))
}

impl State {
    /// Runs `shortcut` if it applies now; false lets its keys go on to the focused element.
    pub fn shortcut(&mut self, shortcut: Shortcut) -> bool {
        // A room window has no search of its own (ADR 0005): its keys go on to the focused element.
        if self.screen() != Screen::Chat
            || self.nav.account.is_none()
            || self.in_room_window()
            || self.modal.is_some()
            || self.preview.is_some()
        {
            return false;
        }
        match shortcut {
            Shortcut::Search => self.open_search(),
            Shortcut::FindInChat => self.search_in_chat(),
        }
        true
    }
}

#[cfg(test)]
mod tests;
