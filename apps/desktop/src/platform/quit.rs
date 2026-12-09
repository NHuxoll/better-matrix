//! Asking before quitting ends a call: the system's own alert (Rune's [`rune::MessageDialog`]),
//! since the window may be closed to the tray when the tray's Quit is picked.

use rune::{MessageButton, MessageButtonRole, MessageDialog, MessageResult};

use super::Shell;
use crate::i18n::t;

/// The question, its first button leaving the call and quitting.
fn dialog() -> MessageDialog {
    MessageDialog::warning(t!("quit.call_title"))
        .detail(t!("quit.call_body"))
        .button(MessageButton::destructive(t!("quit.leave_and_quit")))
        .button(MessageButton::cancel(t!("common.cancel")))
}

/// Whether `result` of [`dialog`] says to quit. With no dialog to show (Linux without zenity
/// or kdialog), the app quits as asked rather than refuse it with no word why.
fn quits(dialog: &MessageDialog, result: MessageResult) -> bool {
    match result {
        MessageResult::Clicked(index) => {
            dialog.effective_buttons().get(index).is_some_and(|button| button.role() == MessageButtonRole::Destructive)
        }
        MessageResult::Dismissed => false,
        MessageResult::Unsupported => true,
    }
}

impl Shell {
    /// Asks whether to leave the call under way and quit. True: quit now. macOS asks at once,
    /// as `NSAlert` runs on the main thread; elsewhere the dialog waits on a worker (zenity is a
    /// process of its own) and quits the app itself if the user agrees, so this is false.
    /// Headless, the question is only kept.
    pub fn confirm_quit(&self) -> bool {
        let Some(app) = self.app.clone() else {
            if let Ok(mut asked) = self.quit_asked.lock() {
                *asked += 1;
            }
            return false;
        };
        let dialog = dialog();
        if cfg!(target_os = "macos") {
            return quits(&dialog, dialog.try_show());
        }
        let spawned = std::thread::Builder::new().name("quit-dialog".into()).spawn(move || {
            if quits(&dialog, dialog.try_show()) {
                app.quit();
            }
        });
        // No worker to ask on: quit as asked.
        spawned.is_err()
    }

    /// How often quitting asked first, headless.
    #[cfg(test)]
    pub fn quit_asked(&self) -> u32 {
        self.quit_asked.lock().map_or(0, |asked| *asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_the_call_should_quit() {
        let dialog = dialog();
        assert!(quits(&dialog, MessageResult::Clicked(0)));
    }

    #[test]
    fn cancelling_or_dismissing_should_keep_the_app_running() {
        let dialog = dialog();
        assert!(!quits(&dialog, MessageResult::Clicked(1)));
        assert!(!quits(&dialog, MessageResult::Dismissed));
    }

    #[test]
    fn no_dialog_to_show_should_quit_as_asked() {
        assert!(quits(&dialog(), MessageResult::Unsupported));
    }
}
