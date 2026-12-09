//! The **jump to newest** button over the room's timeline. It shows once the timeline is
//! scrolled more than a screen away from its newest message, and hides at or near the bottom.
//! While the "New" divider is below what shows, it goes there first (the first unread message);
//! pressed again, it goes to the newest message. Closing it hides it until the timeline is back
//! near its bottom.
//!
//! The timeline's viewport reports whether it stands more than a screen above its bottom
//! (Rune's `on_far_from_bottom`), and which rows show; [`NewestJump`] works out the button from
//! those. Another room opens at its newest message, so the button starts hidden there.

use rune::Tx;

use super::State;

/// Where the divider lands when the button goes to it: below the button, which sits under the
/// day's divider stuck at the timeline's top.
pub const UNREAD_TOP: f32 = 88.0;

/// The room timeline's scroll viewport key.
pub const ROOM_TIMELINE: &str = "timeline";

/// What the button does, as a state machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum JumpButton {
    /// At or near the bottom.
    #[default]
    Hidden,
    /// Shown, going to the "New" divider with this row key.
    Unread(String),
    /// Shown, going to the newest message.
    Newest,
    /// Closed by the user while away; shows again once the timeline has been back near its
    /// bottom.
    Dismissed,
}

/// The button and what decides it, as the room's timeline last reported.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewestJump {
    pub button: JumpButton,
    /// More than a screen above the bottom.
    far: bool,
    /// The key of a "New" divider below what shows.
    unread_below: Option<String>,
    /// Another room just showed: the next poll sends the viewport to its bottom.
    to_bottom: bool,
}

impl NewestJump {
    /// The viewport now stands more than a screen above its bottom, or no longer does. True when
    /// the button changed.
    pub fn far_from_bottom(&mut self, far: bool) -> bool {
        self.far = far;
        self.settle()
    }

    /// The rows showing changed; `unread_below` is a "New" divider's key below them. True when
    /// the button changed.
    pub fn rows_shown(&mut self, unread_below: Option<String>) -> bool {
        self.unread_below = unread_below;
        self.settle()
    }

    /// The room's timeline closed or another opened: the next room's opens at its newest
    /// message, so near its bottom. The same viewport shows every room: once it is sent there
    /// ([`Self::poll`]), it reports only if it stood far from the last room's bottom.
    pub fn timeline_changed(&mut self) {
        self.button = JumpButton::Hidden;
        self.unread_below = None;
        self.far = false;
        self.to_bottom = true;
    }

    /// Sends the viewport to the bottom of a room that just opened. Rune pins a `stick_bottom`
    /// viewport only while it overflows, so one that showed a short room wouldn't follow a
    /// longer room's rows down by itself.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        if std::mem::take(&mut self.to_bottom) {
            tx.scroll_to_bottom_instant(ROOM_TIMELINE);
        }
        false
    }

    /// Closes the button until the timeline is back near its bottom.
    pub fn dismiss(&mut self) {
        if matches!(self.button, JumpButton::Unread(_) | JumpButton::Newest) {
            self.button = JumpButton::Dismissed;
        }
    }

    fn settle(&mut self) -> bool {
        let next = match &self.button {
            _ if !self.far => JumpButton::Hidden,
            JumpButton::Dismissed => JumpButton::Dismissed,
            _ => self.unread_below.clone().map_or(JumpButton::Newest, JumpButton::Unread),
        };
        let changed = self.button != next;
        self.button = next;
        changed
    }
}

impl State {
    /// The button's press: to the "New" divider below, else to the newest message.
    pub fn jump_to_newest(&mut self, tx: &mut Tx) {
        match &self.newest_jump.button {
            JumpButton::Unread(key) => tx.scroll_key_to(key.clone(), UNREAD_TOP),
            JumpButton::Newest => tx.scroll_to_bottom(ROOM_TIMELINE),
            JumpButton::Hidden | JumpButton::Dismissed => {}
        }
    }
}

#[cfg(test)]
mod tests;
