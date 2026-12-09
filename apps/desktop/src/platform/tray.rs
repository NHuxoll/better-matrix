//! The tray icon (a menu-bar item on macOS): Rune's [`rune::Tray`] on every platform. Its menu
//! opens the window or quits; a click opens the window (Linux, Windows) or the menu (macOS).
//!
//! The app quits when the window is closed and the tray is lost, since nothing else reaches it
//! then, so the tray must tell when no host shows it. Rune says whether a host shows it
//! ([`rune::Tray::host_shown`]); a watcher ([`Watch`]) turns that into a verdict a moment's
//! absence (a panel or Explorer restarting) doesn't trip. Linux checks more than Rune does
//! (`tray/linux.rs`): Plasma's host and watcher outlive the panel's tray widget, so a host can
//! be registered with nothing on screen to show the icon.

#[cfg(target_os = "linux")]
#[path = "tray/linux.rs"]
mod linux;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use rune::{AppHandle, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::i18n::t;
use crate::state::State;

const TITLE: &str = "Better Matrix";
const OPEN: &str = "better-matrix.tray.open";
const QUIT: &str = "better-matrix.tray.quit";
/// How often the watcher checks that a host shows the icon.
const CHECK_INTERVAL: Duration = Duration::from_secs(2);
/// How long a new icon may take to show before it counts as lost.
const FIRST_SHOW: Duration = Duration::from_secs(5);
/// Checks in a row a shown icon may miss (a panel or Explorer restarting) before it is lost.
const MISSES: u8 = 5;

pub struct Tray {
    tray: rune::Tray,
    /// Whether the icon shows its attention dot.
    attention: std::cell::Cell<bool>,
    /// Set by the watcher once no host shows the icon; it wakes the app then.
    lost: Arc<AtomicBool>,
    /// Set by the watcher once its check saw a host show the icon (Rune's word and, on Linux,
    /// the panel's).
    confirmed: Arc<AtomicBool>,
    /// Stops the watcher when the tray goes.
    _stop: Option<std::sync::mpsc::Sender<()>>,
}

impl Tray {
    /// Shows the tray icon, its attention dot up when `attention`. On the UI thread: macOS
    /// makes its status item there.
    pub fn show(app: AppHandle<State>, attention: bool) -> Option<Self> {
        let shown = Arc::new(AtomicU8::new(UNKNOWN));
        let icon = picture(attention)
            .inspect_err(|error| eprintln!("better-matrix: could not draw the tray icon: {error}"))
            .ok()?;
        let spec = TraySpec::new(crate::APP_ID, TITLE, icon)
            .tooltip(TITLE)
            .menu(menu())
            // macOS opens a menu-bar item's menu on a click; elsewhere a click opens the window.
            .menu_on_primary_click(cfg!(target_os = "macos"));
        let tray = rune::Tray::new(spec, {
            let (app, shown) = (app.clone(), Arc::clone(&shown));
            move |event| match event {
                // A Wayland host hands over the token that lets the window take focus.
                TrayEvent::Activate { token: Some(token) } => app.activate(token),
                TrayEvent::Activate { token: None } => app.open(),
                TrayEvent::Menu(id) if id == OPEN => app.open(),
                TrayEvent::Menu(id) if id == QUIT => app.update(|s: &mut State, tx| s.quit(tx)),
                TrayEvent::HostChanged(host) => shown.store(if host { SHOWN } else { HIDDEN }, Ordering::Relaxed),
                _ => {}
            }
        })
        .inspect_err(|error| eprintln!("better-matrix: could not show the system tray icon: {error}"))
        .ok()?;
        tray.set_accessibility_label(TITLE);
        // An answer that came before the handler could hear it.
        if let Some(host) = tray.host_shown() {
            let seen = if host { SHOWN } else { HIDDEN };
            let _ = shown.compare_exchange(UNKNOWN, seen, Ordering::Relaxed, Ordering::Relaxed);
        }
        let lost = Arc::new(AtomicBool::new(false));
        // macOS shows a menu-bar item from the start and never loses it.
        let confirmed = Arc::new(AtomicBool::new(false));
        let stop =
            if cfg!(target_os = "macos") { None } else { watch(app, shown, Arc::clone(&lost), Arc::clone(&confirmed)) };
        Some(Self { tray, attention: std::cell::Cell::new(attention), lost, confirmed, _stop: stop })
    }

    /// Whether a host was seen showing the icon (macOS's menu bar always does): until then the
    /// window closed to it may be closed to nothing.
    pub fn seen(&self) -> bool {
        cfg!(target_os = "macos") || self.confirmed.load(Ordering::Relaxed)
    }

    /// No host shows the icon any more.
    pub fn unavailable(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Shows the attention dot, or takes it away.
    pub fn set_attention(&self, attention: bool) {
        if self.attention.get() == attention {
            return;
        }
        let shown = picture(attention)
            .map_err(|error| error.to_string())
            .and_then(|icon| self.tray.set_icon(icon).map_err(|error| error.to_string()));
        // Kept only once shown: one that failed is tried again next time.
        match shown {
            Ok(()) => self.attention.set(attention),
            Err(error) => eprintln!("better-matrix: could not change the system tray icon: {error}"),
        }
    }

    /// Its menu again, in the language now chosen.
    pub fn relabel(&self) {
        self.tray.set_menu(menu());
    }
}

fn menu() -> Vec<TrayItem> {
    vec![TrayItem::action(OPEN, t!("tray.open")), TrayItem::action(QUIT, t!("tray.quit"))]
}

/// What Rune said of the host, as the watcher reads it.
const UNKNOWN: u8 = 0;
const SHOWN: u8 = 1;
const HIDDEN: u8 = 2;

/// Starts the watcher: every [`CHECK_INTERVAL`] it asks whether a host shows the icon and,
/// once [`Watch`] calls it lost, marks it and wakes the app. Dropping the sender stops it.
fn watch(
    app: AppHandle<State>,
    shown: Arc<AtomicU8>,
    lost: Arc<AtomicBool>,
    confirmed: Arc<AtomicBool>,
) -> Option<std::sync::mpsc::Sender<()>> {
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let spawned = std::thread::Builder::new().name("system-tray".into()).spawn(move || {
        #[cfg(target_os = "linux")]
        let mut host = linux::Host::connect();
        let mut watch = Watch::new(Instant::now());
        while stopped.recv_timeout(CHECK_INTERVAL) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let rune = match shown.load(Ordering::Relaxed) {
                SHOWN => Seen::Shown,
                HIDDEN => Seen::Absent,
                _ => Seen::Unsure,
            };
            #[cfg(target_os = "linux")]
            let seen = rune.and(host.as_mut().map_or(Seen::Unsure, linux::Host::check));
            #[cfg(not(target_os = "linux"))]
            let seen = rune;
            if seen == Seen::Shown {
                confirmed.store(true, Ordering::Relaxed);
            }
            if watch.lost(seen, Instant::now()) {
                lost.store(true, Ordering::Relaxed);
                app.wake();
                return;
            }
        }
    });
    spawned.inspect_err(|error| eprintln!("better-matrix: could not watch the system tray: {error}")).ok().map(|_| stop)
}

/// What one check saw of the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// A host shows it.
    Shown,
    /// No host is there to show it.
    Absent,
    /// Unknown, or a host is there but doesn't list it (yet).
    Unsure,
}

impl Seen {
    /// Both say it shows; either says it is absent; else unsure.
    #[cfg_attr(not(any(target_os = "linux", test)), expect(dead_code, reason = "only Linux checks twice"))]
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Shown, Self::Shown) => Self::Shown,
            (Self::Absent, _) | (_, Self::Absent) => Self::Absent,
            _ => Self::Unsure,
        }
    }
}

/// When the icon counts as lost: a new one that no host shows within [`FIRST_SHOW`] (or none is
/// there), and one shown before that misses [`MISSES`] checks in a row, so a panel or Explorer
/// restarting has time to come back.
#[derive(Debug)]
struct Watch {
    started: Instant,
    ever_shown: bool,
    misses: u8,
}

impl Watch {
    fn new(started: Instant) -> Self {
        Self { started, ever_shown: false, misses: 0 }
    }

    fn lost(&mut self, seen: Seen, now: Instant) -> bool {
        if seen == Seen::Shown {
            self.ever_shown = true;
            self.misses = 0;
            return false;
        }
        if !self.ever_shown {
            return seen == Seen::Absent || now.duration_since(self.started) >= FIRST_SHOW;
        }
        self.misses = self.misses.saturating_add(1);
        self.misses >= MISSES
    }
}

/// The tray's picture: the app's icon, with a dot in its corner while something wants the user's
/// attention (`attention`, what the taskbar badge counts), as Discord's does. macOS draws a
/// template image in the menu bar's own colour.
fn picture(attention: bool) -> Result<TrayIcon, image::ImageError> {
    #[cfg(target_os = "macos")]
    let png = include_bytes!("../../../../packaging/icons/better-matrix-tray-template.png");
    #[cfg(not(target_os = "macos"))]
    let png = include_bytes!("../../../../packaging/icons/better-matrix-256.png");
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)?.into_rgba8();
    let mut image = if cfg!(target_os = "macos") {
        image
    } else {
        image::imageops::resize(&image, 32, 32, image::imageops::FilterType::Triangle)
    };
    if attention {
        mark(&mut image);
    }
    let (width, height) = image.dimensions();
    Ok(TrayIcon::rgba(width, height, image.into_raw()).template(cfg!(target_os = "macos")))
}

/// The attention dot's colour: red, as unread marks are. On macOS the menu bar draws a template
/// image in its own colour, so there only its shape shows.
const DOT: image::Rgba<u8> = image::Rgba([237, 66, 69, 255]);

/// Puts the attention dot in `image`'s bottom-right corner, with a clear ring around it so it
/// reads apart from the icon under it (on any panel colour, and in a one-colour template).
fn mark(image: &mut image::RgbaImage) {
    let size = image.width().min(image.height()) as f32;
    let radius = size * 0.16;
    let ring = radius + size * 0.06;
    let (cx, cy) = (image.width() as f32 - ring, image.height() as f32 - ring);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let distance = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
        if distance <= radius {
            // A soft edge: the last half pixel fades.
            let alpha = ((radius - distance + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            *pixel = image::Rgba([DOT[0], DOT[1], DOT[2], alpha]);
        } else if distance <= ring {
            *pixel = image::Rgba([0, 0, 0, 0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attention_dot_should_sit_in_the_bottom_right_corner_apart_from_the_icon() {
        let mut image = image::RgbaImage::from_pixel(32, 32, image::Rgba([10, 20, 30, 255]));
        mark(&mut image);
        // The dot's middle, a clear ring around it, and the icon untouched elsewhere.
        assert_eq!(*image.get_pixel(25, 25), DOT);
        assert_eq!(image.get_pixel(19, 25)[3], 0);
        assert_eq!(*image.get_pixel(4, 4), image::Rgba([10, 20, 30, 255]));
    }

    #[test]
    fn a_new_icon_with_no_host_should_be_lost_at_once() {
        let now = Instant::now();
        assert!(Watch::new(now).lost(Seen::Absent, now));
    }

    #[test]
    fn a_new_icon_should_have_a_moment_to_show() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        assert!(!watch.lost(Seen::Unsure, now + CHECK_INTERVAL));
        assert!(watch.lost(Seen::Unsure, now + FIRST_SHOW));
    }

    #[test]
    fn a_shown_icon_should_outlast_a_panel_restarting() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        watch.lost(Seen::Shown, now);
        let missed: Vec<bool> = (1..MISSES).map(|_| watch.lost(Seen::Absent, now)).collect();
        assert!(missed.iter().all(|lost| !lost));
        assert!(!watch.lost(Seen::Shown, now));
    }

    #[test]
    fn a_shown_icon_should_be_lost_once_its_host_stays_gone() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        watch.lost(Seen::Shown, now);
        let lost = (0..MISSES).map(|_| watch.lost(Seen::Absent, now)).last();
        assert_eq!(lost, Some(true));
    }

    #[test]
    fn either_check_saying_absent_should_count_as_absent() {
        assert_eq!(Seen::Shown.and(Seen::Absent), Seen::Absent);
        assert_eq!(Seen::Shown.and(Seen::Unsure), Seen::Unsure);
        assert_eq!(Seen::Shown.and(Seen::Shown), Seen::Shown);
    }
}
