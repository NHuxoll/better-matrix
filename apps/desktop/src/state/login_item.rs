//! Opening the app at login (Settings › General). The system keeps the answer, not the app's
//! settings: the user can change it in the system's own settings too, so it is read again each
//! time Settings opens, and a change shows once the system took it.

use rune::LoginItemStatus;

use super::{Notice, State};
use crate::i18n::tf;

/// Whether the app opens at login, as the system has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpenAtLogin {
    /// Not asked yet: no switch shows until the system answers.
    #[default]
    Unknown,
    /// The system can't open the app at login (an unbundled macOS binary, a Flatpak, which
    /// can't be asked): no switch.
    Unavailable,
    /// The system's answer. `approval`: registered, but waiting for the user to allow it in the
    /// system's settings (macOS Login Items, Windows Startup Apps).
    Known { on: bool, approval: bool },
    /// A change asked of the system and not answered yet: the switch shows it.
    Changing(bool),
}

impl OpenAtLogin {
    fn from_status(status: LoginItemStatus) -> Self {
        match status {
            LoginItemStatus::Enabled => Self::Known { on: true, approval: false },
            LoginItemStatus::Disabled => Self::Known { on: false, approval: false },
            LoginItemStatus::RequiresApproval => Self::Known { on: true, approval: true },
            LoginItemStatus::NotFound | LoginItemStatus::Unsupported => Self::Unavailable,
        }
    }

    /// What the switch shows; none while the system hasn't answered or can't.
    pub fn shown(self) -> Option<bool> {
        match self {
            Self::Known { on, .. } | Self::Changing(on) => Some(on),
            Self::Unknown | Self::Unavailable => None,
        }
    }

    /// Whether the system waits for the user to allow it in its own settings.
    pub fn needs_approval(self) -> bool {
        matches!(self, Self::Known { approval: true, .. })
    }
}

impl State {
    /// Asks the system whether the app opens at login (Settings opened); the answer arrives
    /// through [`State::open_at_login_read`].
    pub(super) fn read_open_at_login(&mut self) {
        if let Some(status) = self.shell.read_login_item() {
            self.open_at_login_read(status);
        }
    }

    /// The system said whether the app opens at login. A change asked meanwhile answers for
    /// itself.
    pub fn open_at_login_read(&mut self, status: LoginItemStatus) {
        if !matches!(self.open_at_login, OpenAtLogin::Changing(_)) {
            self.open_at_login = OpenAtLogin::from_status(status);
        }
    }

    /// The Settings switch: asks the system to open the app at login, or not. Ignored while a
    /// change is on its way.
    pub fn toggle_open_at_login(&mut self) {
        let OpenAtLogin::Known { on, .. } = self.open_at_login else { return };
        self.open_at_login = OpenAtLogin::Changing(!on);
        if let Some(result) = self.shell.set_login_item(!on) {
            self.open_at_login_set(result);
        }
    }

    /// The system took the change (and says where it stands now), or refused it: the switch
    /// goes back and a notice says why.
    pub fn open_at_login_set(&mut self, result: Result<LoginItemStatus, rune::LoginItemError>) {
        match result {
            Ok(status) => self.open_at_login = OpenAtLogin::from_status(status),
            Err(error) => {
                if let OpenAtLogin::Changing(on) = self.open_at_login {
                    self.open_at_login = OpenAtLogin::Known { on: !on, approval: false };
                }
                self.notice = Some(Notice::problem(tf!("notice.open_at_login", error = error)));
                // Where it stands after the failure, in case it changed partly.
                self.read_open_at_login();
            }
        }
    }
}

#[cfg(test)]
mod tests;
