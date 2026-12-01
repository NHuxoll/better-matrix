//! The **jump to newest** button over the room's timeline. It shows once the timeline is
//! scrolled more than a screen away from its newest message, and hides at or near the bottom.
//! While the "New" divider is below what shows, it goes there first (the first unread message);
//! pressed again, it goes to the newest message. Closing it hides it until the timeline is back
//! near its bottom.
//!
//! The timeline's viewport reports whether it stands more than a screen above its bottom
//! (Rune's `on_far_from_bottom`), and which rows show; [`NewestJump`] works out the button from
//! those.

use rune::Tx;

use super::State;

/// Where the divider lands when the button goes to it: below the button, which sits over the
/// timeline's top.
pub const UNREAD_TOP: f32 = 56.0;

/// How many frames the button stays hidden once another room shows: the next room's rows
/// report in the frame it opens, but where the shared viewport stands for it only a frame later.
const SETTLE_FRAMES: u8 = 3;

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
    /// Another room just showed: the button waits for its viewport's report.
    hold: Hold,
}

/// The wait after a room switch, counted in frames (a frame's polls share its clock).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hold {
    #[default]
    None,
    /// Starts at the next poll.
    Pending,
    /// Frames still to wait, and the clock of the last one counted.
    Frames { left: u8, seen: f64 },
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

    /// The room's timeline closed or another opened: the next room's starts afresh, after a
    /// moment for its viewport to report. Where the viewport stands is kept: the same viewport
    /// shows every room, and reports only when that changes.
    pub fn timeline_changed(&mut self) {
        self.button = JumpButton::Hidden;
        self.unread_below = None;
        self.hold = Hold::Pending;
    }

    /// Counts down the wait after a room switch, a frame at a time, asking `tx` for the next
    /// frame meanwhile. True when the button changed.
    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let clock = tx.clock();
        let left = match self.hold {
            Hold::None => return false,
            Hold::Pending => SETTLE_FRAMES,
            Hold::Frames { left, seen } if clock > seen => left.saturating_sub(1),
            Hold::Frames { left, .. } => left,
        };
        if left == 0 {
            self.hold = Hold::None;
            return self.settle();
        }
        self.hold = Hold::Frames { left, seen: clock };
        tx.wake_at(clock);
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
            _ if !self.far || self.hold != Hold::None => JumpButton::Hidden,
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
