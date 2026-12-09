//! The app's taskbar button (Windows), Dock icon (macOS) or launcher icon (Linux): its badge
//! counts what wants the user's attention, a notification or a ringing call flashes it, and the
//! Dock icon's menu offers the rooms opened most (macOS). Rune does all three
//! ([`rune::WindowHandle::set_taskbar`], [`rune::WindowHandle::flash`], [`rune::set_jump_list`]).
//! Called on the UI thread, as Rune asks.
//!
//! Linux shows the badge through Unity's `LauncherEntry` (GNOME's Dash to Dock and Ubuntu Dock,
//! Plasma's task manager, Cinnamon, Plank), on the desktop entry named by the app id
//! (`chat.bettermatrix.desktop.desktop`): the AppImage installs none, so it shows none. A flash
//! asks for attention there (X11 urgency, Wayland `xdg_activation_v1`); on macOS it bounces the
//! Dock icon once.
//!
//! Windows gets no jump list: the app has an explicit AppUserModelID (`rune-notify`), and Rune's
//! jump list doesn't name it (`ICustomDestinationList::SetAppID`), which Windows requires then.

use std::sync::{Arc, Mutex};

use rune::WindowHandle;

/// The count shown and the window showing it; shared with the hook that hears the window made.
#[derive(Clone, Default)]
pub struct Taskbar(Arc<Mutex<Shown>>);

#[derive(Default)]
struct Shown {
    /// None until the native window exists, and always headless.
    window: Option<WindowHandle>,
    count: u32,
    /// None until the first is offered, which replaces whatever an earlier run left.
    jump_list: Option<rune::JumpList>,
    /// A call rings: the button flashes until it stops.
    ringing: bool,
}

impl Taskbar {
    /// The app's native window was made (again): its new button shows the count.
    pub fn attach(&self, window: &WindowHandle) {
        let Ok(mut shown) = self.0.lock() else { return };
        shown.window = Some(window.clone());
        badge(window, shown.count);
        if shown.ringing {
            window.flash(true);
        }
    }

    /// Shows `count` on the badge (0 hides it); the window is told only when it changes.
    pub fn show(&self, count: u32) {
        let Ok(mut shown) = self.0.lock() else { return };
        if shown.count == count {
            return;
        }
        shown.count = count;
        if let Some(window) = &shown.window {
            badge(window, count);
        }
    }

    /// Flashes the button for a notification, until the window comes to the front. A window
    /// already in front flashes nothing.
    pub fn flash(&self) {
        if let Ok(shown) = self.0.lock()
            && let Some(window) = &shown.window
        {
            window.flash(true);
        }
    }

    /// Flashes the button while a call rings (`ringing`), and stops once none does (answered,
    /// declined or gone): a flash left on would outlast what it called for.
    pub fn ring(&self, ringing: bool) {
        let Ok(mut shown) = self.0.lock() else { return };
        if shown.ringing == ringing {
            return;
        }
        shown.ringing = ringing;
        if let Some(window) = &shown.window {
            window.flash(ringing);
        }
    }

    /// Whether the button flashes for a ringing call.
    #[cfg(test)]
    pub fn ringing(&self) -> bool {
        self.0.lock().is_ok_and(|shown| shown.ringing)
    }

    /// Offers `list` as the jump list when it changed, to the system only when `native`.
    pub fn jump_list(&self, list: rune::JumpList, native: bool) {
        let Ok(mut shown) = self.0.lock() else { return };
        if shown.jump_list.as_ref() == Some(&list) {
            return;
        }
        shown.jump_list = Some(list.clone());
        if native {
            rune::set_jump_list(list);
        }
    }

    /// The jump list last offered.
    #[cfg(test)]
    pub fn shown_jump_list(&self) -> rune::JumpList {
        self.0.lock().ok().and_then(|shown| shown.jump_list.clone()).unwrap_or_default()
    }

    /// The count the badge shows.
    pub fn count(&self) -> u32 {
        self.0.lock().map_or(0, |shown| shown.count)
    }
}

fn badge(window: &WindowHandle, count: u32) {
    let description = crate::i18n::tp!("taskbar.badge", count);
    window.set_taskbar(rune::Taskbar::new().badge(count, description));
}
