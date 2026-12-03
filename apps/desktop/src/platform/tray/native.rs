use std::sync::Arc;

use tray_icon::TrayIconBuilder;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};

use super::{AppHandle, State, TITLE, icon, t};

const OPEN: &str = "better-matrix.tray.open";
const QUIT: &str = "better-matrix.tray.quit";

pub struct Tray {
    // The native tray and its menu belong to Rune's UI thread on both platforms.
    _icon: tray_icon::TrayIcon,
    /// Whether the icon shows its attention dot.
    attention: std::cell::Cell<bool>,
    #[cfg(target_os = "windows")]
    registration: Registration,
}

impl Tray {
    pub fn show(app: AppHandle<State>, attention: bool) -> Result<Self, Box<dyn std::error::Error>> {
        let menu = Menu::with_items(&[
            &MenuItem::with_id(OPEN, t!("tray.open"), true, None),
            &MenuItem::with_id(QUIT, t!("tray.quit"), true, None),
        ])?;
        let icon = native_icon(attention)?;
        let builder = TrayIconBuilder::new().with_tooltip(TITLE).with_menu(Box::new(menu));
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(target_os = "windows")]
        let builder = builder.with_icon(icon).with_menu_on_left_click(false);
        #[cfg(target_os = "macos")]
        // AppKit opens the menu itself. Discard pointer events so they don't queue up unread.
        tray_icon::TrayIconEvent::set_event_handler(Some(|_| {}));
        #[cfg(target_os = "windows")]
        open_on_click(app.clone());
        let icon = builder.build()?;
        #[cfg(target_os = "windows")]
        let registration = {
            // The backend keeps its window even if Explorer refused the initial NIM_ADD.
            // A tooltip update confirms the icon actually registered, including in overflow.
            icon.set_tooltip(Some(TITLE))?;
            Registration::watch(app.clone())?
        };
        MenuEvent::set_event_handler(Some(Arc::new(move |event| match event.id.as_ref() {
            OPEN => app.open(),
            QUIT => app.quit(),
            _ => {}
        })));
        Ok(Self {
            _icon: icon,
            attention: std::cell::Cell::new(attention),
            #[cfg(target_os = "windows")]
            registration,
        })
    }

    /// Shows the attention dot, or takes it away.
    pub fn set_attention(&self, attention: bool) {
        if self.attention.get() == attention {
            return;
        }
        let Ok(icon) = native_icon(attention) else { return };
        #[cfg(target_os = "macos")]
        let shown = self._icon.set_icon_templated(Some(icon));
        #[cfg(target_os = "windows")]
        let shown = self._icon.set_icon(Some(icon));
        // Kept only once shown: one that failed (Explorer restarting) is tried again next time.
        match shown {
            Ok(()) => self.attention.set(attention),
            Err(error) => eprintln!("better-matrix: could not change the system tray icon: {error}"),
        }
    }

    #[cfg(target_os = "windows")]
    pub fn unavailable(&mut self) -> bool {
        self.registration.unavailable(&self._icon)
    }
}

/// The tray's picture as the native tray takes it.
fn native_icon(attention: bool) -> Result<tray_icon::Icon, Box<dyn std::error::Error>> {
    let icon = icon(attention)?;
    let (width, height) = icon.dimensions();
    Ok(tray_icon::Icon::from_rgba(icon.into_raw(), width, height)?)
}

#[cfg(target_os = "windows")]
const CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(target_os = "windows")]
struct Registration {
    _stop: std::sync::mpsc::Sender<()>,
    next_check: std::time::Instant,
    failures: u8,
}

#[cfg(target_os = "windows")]
impl Registration {
    fn watch(app: AppHandle<State>) -> std::io::Result<Self> {
        use std::sync::mpsc::{self, RecvTimeoutError};

        let (stop, dropped) = mpsc::channel();
        std::thread::Builder::new().name("system-tray".into()).spawn(move || {
            while dropped.recv_timeout(CHECK_INTERVAL) == Err(RecvTimeoutError::Timeout) {
                app.wake();
            }
        })?;
        Ok(Self { _stop: stop, next_check: std::time::Instant::now() + CHECK_INTERVAL, failures: 0 })
    }

    fn unavailable(&mut self, icon: &tray_icon::TrayIcon) -> bool {
        let now = std::time::Instant::now();
        if now >= self.next_check {
            self.next_check = now + CHECK_INTERVAL;
            // Explorer can disappear briefly. The backend re-adds the icon on TaskbarCreated,
            // and the same shell call that confirmed registration tells us if it came back.
            self.failures = if icon.set_tooltip(Some(TITLE)).is_ok() { 0 } else { self.failures.saturating_add(1) };
        }
        self.failures >= 5
    }
}

#[cfg(target_os = "windows")]
fn open_on_click(app: AppHandle<State>) {
    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

    // tray-icon's click handler is process-wide and set once. Every tray belongs to this app.
    static HANDLER: std::sync::Once = std::sync::Once::new();
    HANDLER.call_once(move || {
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
            ) {
                app.open();
            }
        }));
    });
}

impl Drop for Tray {
    fn drop(&mut self) {
        MenuEvent::set_event_handler(None);
    }
}
