//! The operating system services the app uses, including notifications, the taskbar badge,
//! and the keychain. State uses [`Shell`] for those and Rune transactions for file dialogs.

mod attachments;
mod awake;
mod files;
pub mod launch;
mod notify;
mod quit;
mod secrets;
pub mod sound;
mod taskbar;
mod tray;
pub mod typst;
pub mod updates;
pub mod video;
pub mod widget_window;

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use rune::AppHandle;
use rune::prefs::Prefs;

#[cfg(test)]
pub use notify::Recorded;
pub use notify::{Toast, ToastAction, ToastKind, ToastTarget};
pub use secrets::{system_keychain, system_secrets};
pub use taskbar::Taskbar;

use crate::i18n::Language;
use crate::state::{
    Appearance, Colors, CustomNameFormat, CustomTheme, Emoticons, MessageLayout, NameFormat, PlaybackSpeed,
    RecentStatusMessages, RecentStickers, SavedTheme, Settings, State, ThemeId, Visits, Zoom,
};

/// The OS services the app uses, or inert stand-ins when headless.
pub struct Shell {
    app: Option<AppHandle<State>>,
    updates: Option<std::sync::mpsc::Sender<updates::Release>>,
    notifier: Box<dyn notify::Notifier>,
    taskbar: Taskbar,
    /// The tray icon, shown while the app runs: the user reaches the app here while its window
    /// is minimized or closed.
    tray: Option<tray::Tray>,
    /// When to try the tray icon again while the window shows and it isn't up: at once at
    /// first, then [`TRAY_RETRY`] after each try, so a panel that starts late still gets it.
    tray_due: Option<std::time::Instant>,
    #[cfg(all(unix, not(target_os = "macos")))]
    file_dialog: files::DialogScope,
    /// Whether the system shows the jump list: macOS only (see `taskbar`'s notes on Windows).
    /// Headless, as on macOS, so tests see it.
    offers_jump_list: bool,
    prefs: Arc<Mutex<Prefs>>,
    /// Counts document renders: a render keeps going while it is the latest and not stopped.
    document: Arc<std::sync::atomic::AtomicU64>,
    /// Counts settings saves: only the latest writes, so quick changes can't land out of order.
    saves: Arc<std::sync::atomic::AtomicU64>,
    /// Finish the latest settings write even if the user quits straight after making a change.
    settings_save: Option<std::thread::JoinHandle<()>>,
    /// Counts saves of the rooms opened, which go apart from the settings.
    visit_saves: Arc<std::sync::atomic::AtomicU64>,
    sticker_saves: Arc<std::sync::atomic::AtomicU64>,
    status_message_saves: Arc<std::sync::atomic::AtomicU64>,
    /// The system keychain alone (no files standing in for it): the user's GIPHY key lives
    /// there. None headless.
    secrets: Option<Arc<dyn matrix_core::SecretStore>>,
    /// Counts GIPHY key saves, and keeps them one at a time: only the latest writes.
    key_saves: Arc<(std::sync::atomic::AtomicU64, Mutex<()>)>,
    /// Where files made for a moment go (audio to play, voice memos being recorded): private to
    /// the user, and emptied at launch and exit.
    scratch: std::path::PathBuf,
    /// The widget windows open, each in a process of its own; headless, none (what was asked is
    /// kept).
    widget_windows: widget_window::Windows,
    /// How often quitting asked first, headless.
    quit_asked: Mutex<u32>,
    /// Headless, whether a tray stands in as shown.
    #[cfg(test)]
    tray_stub: bool,
    /// The computer kept awake during a call.
    awake: awake::Awake,
    /// Whether the app opens at login, headless: the system's stand-in.
    login_item: Mutex<bool>,
    /// The files asked to be opened or shown in their folder, kept headless only.
    path_requests: Mutex<Vec<rune::PathRequest>>,
}

/// How long after a try the tray icon is tried again while it isn't up.
const TRAY_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

/// Wakes `app` after `wait` for the tray's next try: an idle app may have no other turn then.
fn wake_for_tray(app: AppHandle<State>, wait: std::time::Duration) {
    let spawned = std::thread::Builder::new().name("tray-retry".into()).spawn(move || {
        std::thread::sleep(wait);
        app.wake();
    });
    if let Err(error) = spawned {
        eprintln!("better-matrix: could not schedule the tray's next try: {error}");
    }
}

/// What the tray icon needs at the end of a turn ([`Shell::settle_tray`]).
#[derive(Debug, PartialEq, Eq)]
enum TrayStep {
    Stay,
    /// The window is closed and its tray lost: nothing else reaches the app.
    Quit,
    /// Lost while the window shows: let go until it is due again.
    LetGo,
    /// Show it (again).
    Show,
}

/// The step for a window `visible` or not, its tray (`Some(lost)`, or `None` for no tray) and
/// whether another try is `due`.
fn tray_step(visible: bool, lost: Option<bool>, due: bool) -> TrayStep {
    match (visible, lost) {
        (_, Some(false)) | (false, None) => TrayStep::Stay,
        (false, Some(true)) => TrayStep::Quit,
        (true, _) if due => TrayStep::Show,
        (true, Some(true)) => TrayStep::LetGo,
        (true, None) => TrayStep::Stay,
    }
}

impl std::fmt::Debug for Shell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shell").field("windowed", &self.app.is_some()).finish_non_exhaustive()
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        self.file_dialog.cancel();
        self.tray = None;
        if let Some(save) = self.settings_save.take() {
            let _ = save.join();
        }
    }
}

impl Shell {
    /// The real services, delivering results to the app through `app`.
    /// `taskbar` is the one `main` attaches the window to.
    pub fn native(app: AppHandle<State>, prefs: Prefs, scratch: std::path::PathBuf, taskbar: Taskbar) -> Self {
        video::prepare();
        let notifier = notify::system(app.clone());
        Self {
            updates: updates::start(app.clone(), scratch.with_file_name("updates")),
            widget_windows: widget_window::Windows::native(app.clone()),
            quit_asked: Mutex::default(),
            #[cfg(test)]
            tray_stub: false,
            awake: awake::Awake::default(),
            login_item: Mutex::default(),
            path_requests: Mutex::default(),
            app: Some(app),
            notifier,
            taskbar,
            tray: None,
            tray_due: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            file_dialog: files::DialogScope::default(),
            offers_jump_list: cfg!(target_os = "macos"),
            prefs: Arc::new(Mutex::new(prefs)),
            document: Arc::default(),
            saves: Arc::default(),
            settings_save: None,
            visit_saves: Arc::default(),
            sticker_saves: Arc::default(),
            status_message_saves: Arc::default(),
            secrets: None,
            key_saves: Arc::default(),
            scratch,
        }
    }

    /// No OS at all: dialogs never answer, notifications go nowhere, settings stay in memory.
    pub fn headless() -> Self {
        Self {
            app: None,
            updates: None,
            notifier: Box::new(notify::Silent),
            taskbar: Taskbar::default(),
            tray: None,
            tray_due: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            file_dialog: files::DialogScope::default(),
            offers_jump_list: true,
            prefs: Arc::new(Mutex::new(Prefs::memory())),
            document: Arc::default(),
            saves: Arc::default(),
            settings_save: None,
            visit_saves: Arc::default(),
            sticker_saves: Arc::default(),
            status_message_saves: Arc::default(),
            secrets: None,
            key_saves: Arc::default(),
            scratch: std::env::temp_dir(),
            widget_windows: widget_window::Windows::headless(),
            quit_asked: Mutex::default(),
            #[cfg(test)]
            tray_stub: false,
            awake: awake::Awake::default(),
            login_item: Mutex::default(),
            path_requests: Mutex::default(),
        }
    }

    /// Like [`Shell::headless`], but keeps every notification it is asked to show.
    #[cfg(test)]
    pub fn recording() -> (Self, std::sync::Arc<std::sync::Mutex<notify::Recorded>>) {
        let posted = std::sync::Arc::new(std::sync::Mutex::new(notify::Recorded::default()));
        let prefs = Arc::new(Mutex::new(Prefs::memory()));
        (
            Self {
                app: None,
                updates: None,
                notifier: Box::new(notify::Recording(posted.clone())),
                taskbar: Taskbar::default(),
                tray: None,
                tray_due: None,
                #[cfg(all(unix, not(target_os = "macos")))]
                file_dialog: files::DialogScope::default(),
                offers_jump_list: true,
                prefs,
                document: Arc::default(),
                saves: Arc::default(),
                settings_save: None,
                visit_saves: Arc::default(),
                sticker_saves: Arc::default(),
                status_message_saves: Arc::default(),
                secrets: None,
                key_saves: Arc::default(),
                scratch: std::env::temp_dir(),
                widget_windows: widget_window::Windows::headless(),
                quit_asked: Mutex::default(),
                #[cfg(test)]
                tray_stub: false,
                awake: awake::Awake::default(),
                login_item: Mutex::default(),
                path_requests: Mutex::default(),
            },
            posted,
        )
    }

    /// Reads the Omarchy theme again off the UI thread; it arrives through
    /// [`State::omarchy_theme_read`]. Switching themes in Omarchy can hand focus back before its
    /// files are all written, so a second read follows a few seconds later.
    pub fn read_omarchy_theme(&self) {
        /// Long enough for `omarchy-theme-set` to finish writing the theme it switched to.
        const SETTLE: std::time::Duration = std::time::Duration::from_secs(3);
        let Some(app) = self.app.clone().filter(|_| cfg!(target_os = "linux")) else { return };
        let spawned = std::thread::Builder::new().name("omarchy-theme".into()).spawn(move || {
            let colors = read_omarchy_theme();
            // Not Omarchy at all (no `omarchy/` above `current/theme/colors.toml`): nothing to
            // read again.
            let omarchy =
                omarchy_theme_file().is_some_and(|file| file.ancestors().nth(3).is_some_and(|dir| dir.exists()));
            if colors.is_none() && !omarchy {
                return;
            }
            app.update(move |s: &mut State, _| s.omarchy_theme_read(colors));
            std::thread::sleep(SETTLE);
            let colors = read_omarchy_theme();
            app.update(move |s: &mut State, _| s.omarchy_theme_read(colors));
        });
        if let Err(error) = spawned {
            eprintln!("better-matrix: could not read the Omarchy theme: {error}");
        }
    }

    /// Renders a PDF's pages on a worker; they arrive through [`State::document_page`], then
    /// [`State::document_rendered`], each with the render's number, which this returns: what an
    /// earlier render of the same file still sends is told apart.
    pub fn render_document(&self, bytes: std::sync::Arc<[u8]>) -> u64 {
        /// More pages than anyone reads in a preview; the file itself has them all.
        const MAX_PAGES: usize = 60;
        use std::sync::atomic::Ordering;
        let render = self.document.fetch_add(1, Ordering::Relaxed) + 1;
        let Some(app) = self.app.clone() else { return render };
        let latest = Arc::clone(&self.document);
        let spawned = std::thread::Builder::new().name("pdf".into()).spawn(move || {
            let keep_going = || latest.load(Ordering::Relaxed) == render;
            let result = crate::state::render_document(&bytes, MAX_PAGES, keep_going, |page, size| {
                app.update(move |s: &mut State, _| s.document_page(render, page, size));
            });
            app.update(move |s: &mut State, _| s.document_rendered(render, result));
        });
        if let Err(error) = spawned {
            eprintln!("better-matrix: could not render the document: {error}");
        }
        render
    }

    /// Renders off the UI thread in the app, and immediately in headless scenes and tests.
    pub fn render_typst(
        &self,
        source: String,
        request: std::sync::Weak<()>,
    ) -> Option<Result<typst::Rendering, typst::RenderError>> {
        let Some(app) = self.app.clone() else { return Some(typst::render(&source, None)) };
        let cache = self.scratch.with_file_name("typst-packages");
        let worker = std::thread::Builder::new().name("typst".into()).spawn(move || {
            let result = typst::render_current(&source, Some(&cache), || request.strong_count() > 0);
            app.update(move |s, _| s.typst_rendered(&request, result));
        });
        worker.err().map(|_| Err(typst::RenderError::Image))
    }

    /// Keeps the user's GIPHY key in `secrets`: the system keychain ([`system_keychain`]).
    pub fn with_secrets(mut self, secrets: Arc<dyn matrix_core::SecretStore>) -> Self {
        self.secrets = Some(secrets);
        self
    }

    /// Reads the user's GIPHY key from the keychain off the UI thread; it arrives through
    /// [`State::gif_key_loaded`]. False when there is no keychain to ask (headless).
    pub fn load_gif_key(&self) -> bool {
        let (Some(app), Some(secrets)) = (self.app.clone(), self.secrets.clone()) else { return false };
        let spawned = std::thread::Builder::new().name("giphy-key".into()).spawn(move || {
            let key = match secrets.get(GIPHY_SECRET) {
                Ok(key) => key,
                Err(error) => {
                    eprintln!("better-matrix: could not read the GIPHY key: {error}");
                    None
                }
            };
            app.update(move |s: &mut State, _| s.gif_key_loaded(key));
        });
        if spawned.is_err() {
            eprintln!("better-matrix: could not read the GIPHY key");
            return false;
        }
        true
    }

    /// Keeps the user's GIPHY key in the keychain (`None` removes it), off the UI thread; of
    /// quick changes, the latest writes. A failure comes back through
    /// [`State::gif_key_not_kept`] with the key asked for and `previous`, the key kept before.
    pub fn save_gif_key(&self, key: Option<String>, previous: Option<String>) {
        use std::sync::atomic::Ordering;
        let Some(secrets) = self.secrets.clone() else { return };
        let (app, saves) = (self.app.clone(), Arc::clone(&self.key_saves));
        let save = saves.0.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = std::thread::Builder::new().name("save-giphy-key".into()).spawn(move || {
            let Ok(_one_at_a_time) = saves.1.lock() else { return };
            if saves.0.load(Ordering::Relaxed) != save {
                return;
            }
            let written = match &key {
                Some(key) => secrets.set(GIPHY_SECRET, key),
                None => secrets.delete(GIPHY_SECRET),
            };
            if let (Err(error), Some(app)) = (written, app) {
                let error = error.to_string();
                app.update(move |s: &mut State, _| s.gif_key_not_kept(key, previous, &error));
            }
        });
    }

    /// Asks the system whether the app opens at login, off the UI thread (it may touch files,
    /// the registry or a daemon); the answer arrives through [`State::open_at_login_read`].
    /// Headless, the stand-in answers at once.
    pub fn read_login_item(&self) -> Option<rune::LoginItemStatus> {
        let Some(app) = self.app.clone() else { return Some(self.headless_login_item()) };
        let spawned = std::thread::Builder::new().name("login-item".into()).spawn(move || {
            let status = rune::login_item_status();
            app.update(move |s: &mut State, _| s.open_at_login_read(status));
        });
        if let Err(error) = spawned {
            eprintln!("better-matrix: could not ask whether the app opens at login: {error}");
        }
        None
    }

    /// Has the system open the app at login, or not, off the UI thread; the result arrives
    /// through [`State::open_at_login_set`]. Headless, the stand-in changes at once.
    pub fn set_login_item(&self, on: bool) -> Option<Result<rune::LoginItemStatus, rune::LoginItemError>> {
        let Some(app) = self.app.clone() else {
            if let Ok(mut login_item) = self.login_item.lock() {
                *login_item = on;
            }
            return Some(Ok(self.headless_login_item()));
        };
        let spawned = std::thread::Builder::new().name("login-item".into()).spawn(move || {
            let result = rune::set_login_item(on);
            app.update(move |s: &mut State, _| s.open_at_login_set(result));
        });
        spawned.err().map(|error| Err(rune::LoginItemError::Failed(error.to_string())))
    }

    fn headless_login_item(&self) -> rune::LoginItemStatus {
        if self.login_item.lock().is_ok_and(|on| *on) {
            rune::LoginItemStatus::Enabled
        } else {
            rune::LoginItemStatus::Disabled
        }
    }

    /// The folder for files made for a moment.
    pub fn scratch(&self) -> &std::path::Path {
        &self.scratch
    }

    /// Stops the document render under way, if any: its preview closed.
    pub fn stop_document(&self) {
        self.document.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Saves this device's settings, off the UI thread (the prefs file is rewritten whole).
    pub fn save_settings(&mut self, settings: Settings) {
        self.settings_save = save(&self.prefs, &self.saves, "settings", move |prefs| write_settings(prefs, &settings));
    }

    /// Show the tray icon unless it is up, on the UI thread (macOS makes its status item there).
    fn show_tray(&mut self) {
        if self.tray_lost()
            && let Some(app) = self.app.clone()
        {
            // A lost tray goes first, so two icons never show at once.
            self.tray = None;
            self.tray = tray::Tray::show(app, self.taskbar.count() > 0);
        }
    }

    /// Keep the closed window reachable through the tray, showing it again if it was lost, or
    /// quit. The app quits through its handle if the tray is lost while the window is closed
    /// ([`Shell::settle_tray`]).
    pub fn close_window(&mut self, close_to_tray: bool, tx: &mut rune::Tx) {
        #[cfg(all(unix, not(target_os = "macos")))]
        self.file_dialog.cancel();
        if close_to_tray {
            self.show_tray();
        }
        if !close_to_tray || self.tray.is_none() {
            tx.quit();
        }
    }

    /// Whether closing the window leaves the app reachable through the tray: a host shows it
    /// (showing it first if it isn't up).
    pub fn tray_ready(&mut self) -> bool {
        #[cfg(test)]
        if self.app.is_none() {
            return self.tray_stub;
        }
        self.show_tray();
        !self.tray_lost() && self.tray.as_ref().is_some_and(tray::Tray::seen)
    }

    /// Headless, a tray shows from now on.
    #[cfg(test)]
    pub fn stub_tray(&mut self) {
        self.tray_stub = true;
    }

    /// No tray icon, or one the system no longer shows.
    fn tray_lost(&self) -> bool {
        self.tray.as_ref().is_none_or(tray::Tray::unavailable)
    }

    /// Rune has now applied this turn's window requests and published the visibility. The tray
    /// icon shows once the window first does, and stays while the app runs, as Discord's does.
    /// A tray lost while the window shows is let go and tried again a while later; lost while
    /// it is closed, nothing reaches the app, so it quits.
    pub fn settle_tray(&mut self) {
        let Some(app) = self.app.clone() else { return };
        if rune::quitting() {
            return;
        }
        let lost = if self.tray.is_some() { Some(self.tray_lost()) } else { None };
        let now = std::time::Instant::now();
        match tray_step(app.is_visible(), lost, self.tray_due.is_none_or(|due| now >= due)) {
            TrayStep::Stay => {}
            TrayStep::Quit => app.quit(),
            TrayStep::LetGo => {
                self.tray = None;
                wake_for_tray(app, self.tray_due.map_or(TRAY_RETRY, |due| due.saturating_duration_since(now)));
            }
            TrayStep::Show => {
                self.tray_due = Some(now + TRAY_RETRY);
                self.show_tray();
                if self.tray.is_none() {
                    wake_for_tray(app, TRAY_RETRY);
                }
            }
        }
    }

    /// Relabels the tray icon's menu in the language now chosen.
    pub fn relabel_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.relabel();
        }
    }

    /// The rooms opened on this device, as last saved: read from the prefs already loaded.
    pub fn visits(&self) -> Visits {
        self.prefs.lock().ok().and_then(|prefs| prefs.get(VISITS)).unwrap_or_default()
    }

    /// Saves the rooms opened, off the UI thread, apart from the settings: one write per open.
    pub fn save_visits(&self, visits: Visits) {
        let _ = save(&self.prefs, &self.visit_saves, "visits", move |prefs| prefs.set(VISITS, &visits));
    }

    /// The stickers sent lately on this device, as last saved: read from the prefs already
    /// loaded.
    pub fn recent_stickers(&self) -> RecentStickers {
        self.prefs.lock().ok().and_then(|prefs| prefs.get(RECENT_STICKERS)).unwrap_or_default()
    }

    /// Saves the stickers sent lately, off the UI thread, apart from the settings.
    pub fn save_recent_stickers(&self, recent: RecentStickers) {
        let _ = save(&self.prefs, &self.sticker_saves, "stickers", move |prefs| prefs.set(RECENT_STICKERS, &recent));
    }

    /// The status messages set lately on this device, as last saved: read from the prefs already
    /// loaded.
    pub fn recent_status_messages(&self) -> RecentStatusMessages {
        self.prefs.lock().ok().and_then(|prefs| prefs.get(RECENT_STATUS_MESSAGES)).unwrap_or_default()
    }

    /// Saves the status messages set lately, off the UI thread, apart from the settings.
    pub fn save_recent_status_messages(&self, recent: RecentStatusMessages) {
        let _ = save(&self.prefs, &self.status_message_saves, "status messages", move |prefs| {
            prefs.set(RECENT_STATUS_MESSAGES, &recent)
        });
    }

    /// A player for `media`'s file on the picked speaker; the view runs again once it is
    /// decoded, and if it can't play, the app hears it through [`State::audio_failed`]. Headless, Rune's player and its fake speaker.
    pub fn player(
        &self,
        path: std::path::PathBuf,
        speaker: Option<String>,
        media: matrix_core::MediaRef,
        clip: u64,
    ) -> sound::Player {
        if let Some(app) = self.app.clone() {
            // Decoded, the clip's card shows its length and waveform, even while it is paused.
            let decoded = {
                let app = app.clone();
                move || app.update(|_: &mut State, _| {})
            };
            let failed =
                move |error: String| app.update(move |s: &mut State, _| s.audio_failed(&media, Some(clip), error));
            sound::Player::Native(sound::NativePlayer::open(path, speaker, decoded, failed))
        } else {
            sound::Player::Rune(rune::Player::audio(path))
        }
    }

    /// A video player for a saved file on the picked speaker, playing at once; the view runs
    /// again when it loads, ends or fails. GStreamer's opens on a worker (its first start can
    /// wait on the plugin scan begun at launch) and arrives through [`State::video_opened`] with
    /// `visit`: `None` then. Rune's opens here. Headless, a stand-in that plays nothing and
    /// reports `dimensions` as its size.
    pub fn open_video(
        &self,
        path: std::path::PathBuf,
        speaker: Option<String>,
        dimensions: Option<(u32, u32)>,
        visit: u64,
    ) -> Option<video::Player> {
        let Some(app) = self.app.clone() else {
            return Some(video::Player::Detached(video::Detached::new(None, dimensions)));
        };
        let changed: rune::Waker = {
            let app = app.clone();
            Arc::new(move || app.update(|_: &mut State, _| {}))
        };
        if !video::OPENS_ON_A_WORKER {
            return Some(video::Player::open(path, speaker.as_deref(), changed));
        }
        let spawned = std::thread::Builder::new().name("video-open".into()).spawn(move || {
            let player = video::Player::open(path, speaker.as_deref(), changed);
            app.update(move |s: &mut State, _| s.video_opened(visit, player));
        });
        if let Err(error) = spawned {
            eprintln!("better-matrix: could not open the video: {error}");
        }
        None
    }

    /// A recording from the picked microphone; headless, Rune's recorder and its fake microphone.
    pub fn recorder(&self, path: std::path::PathBuf, microphone: Option<String>) -> sound::Recorder {
        if self.app.is_some() {
            sound::Recorder::Native(sound::NativeRecorder::to_file(path, microphone))
        } else {
            sound::Recorder::Rune(rune::Recorder::to_file(path))
        }
    }

    /// Stops a voice memo and writes its file: on a worker for the app's own recorder, whose
    /// result arrives through [`State::voice_memo_recorded`] (`None` here), at once otherwise.
    pub fn finish_recording(
        &self,
        recorder: sound::Recorder,
        memo: crate::state::MemoFor,
    ) -> Option<Result<sound::Recording, String>> {
        match (recorder, &self.app) {
            (sound::Recorder::Native(native), Some(app)) => {
                let app = app.clone();
                let spawned = std::thread::Builder::new().name("voice-memo".into()).spawn(move || {
                    let result = native.stop();
                    app.update(move |s: &mut State, tx| s.voice_memo_recorded(memo, result, tx));
                });
                spawned.err().map(|error| Err(error.to_string()))
            }
            (recorder, _) => Some(recorder.stop()),
        }
    }

    /// The ring of an incoming call on the picked speaker, until dropped; none headless.
    pub fn ring(&self, speaker: Option<String>) -> Option<sound::Ring> {
        self.app.is_some().then(|| sound::Ring::start(speaker))
    }

    /// The widget windows: running widgets' pages, beside the app.
    pub fn widget_windows(&mut self) -> &mut widget_window::Windows {
        &mut self.widget_windows
    }

    /// What was asked of the widget windows, headless.
    #[cfg(test)]
    pub fn widget_window_calls(&self) -> &[widget_window::WindowCall] {
        self.widget_windows.calls()
    }

    /// Shows a notification, and flashes the taskbar button (or launcher or Dock icon). Its actions come back as
    /// [`State::toast_action`].
    pub fn notify(&self, toast: &Toast) {
        self.notifier.post(toast);
        self.taskbar.flash();
    }

    /// Shows `toast` in place of the notification with its id (a conversation's next burst).
    pub fn replace_notification(&self, toast: &Toast) {
        self.notifier.replace(toast);
        self.taskbar.flash();
    }

    /// Takes back the notification `id` (a ring that ended), if it shows.
    pub fn withdraw_notification(&self, id: &str) {
        self.notifier.withdraw(id);
    }

    /// Whether notifications show the sender's picture: only then is it worth waiting for.
    pub fn notifications_show_pictures(&self) -> bool {
        self.notifier.shows_pictures()
    }

    /// Brings the window forward, restoring it if minimised: a link from the system opened
    /// something in it.
    pub fn bring_forward(&self) -> bool {
        let Some(app) = &self.app else { return false };
        app.open();
        true
    }

    /// Shows `count` on the taskbar badge (0 hides it), and the tray icon's attention dot while
    /// it isn't 0.
    pub fn show_badge(&self, count: u32) {
        self.taskbar.show(count);
        if let Some(tray) = &self.tray {
            tray.set_attention(count > 0);
        }
    }

    /// Flashes the taskbar button (bounces the Dock icon) while a call rings, and stops once
    /// none does.
    pub fn show_ringing(&self, ringing: bool) {
        self.taskbar.ring(ringing);
    }

    /// Keeps the computer awake at `scope` while a call runs; `None` lets it sleep again.
    pub fn keep_awake(&mut self, scope: Option<rune::KeepAwakeScope>) {
        self.awake.keep(scope, self.app.is_some());
    }

    /// How the computer is kept awake.
    #[cfg(test)]
    pub fn kept_awake(&self) -> Option<rune::KeepAwakeScope> {
        self.awake.wanted()
    }

    /// Whether the taskbar button flashes for a ringing call.
    #[cfg(test)]
    pub fn ringing(&self) -> bool {
        self.taskbar.ringing()
    }

    /// The count the taskbar badge shows.
    #[cfg(test)]
    pub fn badge(&self) -> u32 {
        self.taskbar.count()
    }

    /// Whether the system shows a jump list; elsewhere the rooms opened aren't even kept.
    pub fn offers_jump_list(&self) -> bool {
        self.offers_jump_list
    }

    /// Offers `list` in the Dock icon's menu (macOS); a pick opens its link. Headless, it is
    /// only kept.
    pub fn show_jump_list(&self, list: rune::JumpList) {
        self.taskbar.jump_list(list, self.app.is_some());
    }

    /// The jump list last offered.
    #[cfg(test)]
    pub fn jump_list(&self) -> rune::JumpList {
        self.taskbar.shown_jump_list()
    }
}

const LANGUAGE: &str = "language";
const APPEARANCE: &str = "appearance";
const LIGHT_THEME: &str = "light_theme";
const DARK_THEME: &str = "dark_theme";
/// The themes the user made.
const THEMES: &str = "themes";
const MESSAGE_LAYOUT: &str = "message_layout";
const LINK_GIFS: &str = "link_gifs";
const LINK_PREVIEWS: &str = "link_previews";
const MAPS: &str = "maps";
const EMOTICONS: &str = "emoticons";
const ZOOM: &str = "zoom";
const SYSTEM_ACCENT: &str = "system_accent";
const CLOSE_TO_TRAY: &str = "close_to_tray";
/// Before the name format: on showed "Last, First" names as "First, Last".
const REVERSE_DISPLAY_NAMES: &str = "reverse_display_names";
const NAME_FORMAT: &str = "name_format";
/// The custom name format's pattern and replacement, in one value so a save never splits them.
const CUSTOM_NAMES: &str = "custom_names";
const RING_SOUND: &str = "ring_sound";
const PLAYBACK_SPEED: &str = "playback_speed";
const MICROPHONE: &str = "microphone";
const SPEAKER: &str = "speaker";
const CAMERA: &str = "camera";
const LAST_ACCOUNT: &str = "last_account";
const HIDDEN_EVENTS: &str = "hidden_events";
const ROOM_CHANGES: &str = "room_changes";
const VISITS: &str = "visits";
/// The user's GIPHY key in the keychain.
const GIPHY_SECRET: &str = "giphy-api-key";
const RECENT_STICKERS: &str = "recent_stickers";
const RECENT_STATUS_MESSAGES: &str = "recent_status_messages";

/// Runs `write` on the prefs on a worker of its own, unless a newer save counted by `saves`
/// comes first: that one writes instead, so quick changes can't land out of order.
fn save(
    prefs: &Arc<Mutex<Prefs>>,
    saves: &Arc<std::sync::atomic::AtomicU64>,
    what: &'static str,
    write: impl FnOnce(&mut Prefs) -> Result<(), rune::prefs::PrefsError> + Send + 'static,
) -> Option<std::thread::JoinHandle<()>> {
    use std::sync::atomic::Ordering;
    let (prefs, saves) = (Arc::clone(prefs), Arc::clone(saves));
    let save = saves.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::Builder::new()
        .name(format!("save-{what}"))
        .spawn(move || {
            let Ok(mut prefs) = prefs.lock() else { return };
            // A newer save is on its way: it writes instead.
            if saves.load(Ordering::Relaxed) != save {
                return;
            }
            if let Err(error) = write(&mut prefs) {
                eprintln!("better-matrix: could not save {what}: {error}");
            }
        })
        .inspect_err(|error| eprintln!("better-matrix: could not start the {what} save: {error}"))
        .ok()
}

fn write_settings(prefs: &mut Prefs, settings: &Settings) -> Result<(), rune::prefs::PrefsError> {
    prefs.set(CLOSE_TO_TRAY, &settings.close_to_tray)?;
    // The rule before the choice: a save cut short leaves Custom with the rule it had.
    prefs.set(CUSTOM_NAMES, &(settings.custom_names.pattern(), settings.custom_names.replacement()))?;
    prefs.set(NAME_FORMAT, &settings.name_format.id())?;
    prefs.set(LANGUAGE, &settings.language.id())?;
    prefs.set(APPEARANCE, &settings.appearance.id())?;
    // The themes before the choice: a save cut short leaves no mode on a theme not yet kept.
    prefs.set(THEMES, &settings.themes.iter().map(CustomTheme::saved).collect::<Vec<_>>())?;
    prefs.set(LIGHT_THEME, &settings.light_theme.id())?;
    prefs.set(DARK_THEME, &settings.dark_theme.id())?;
    prefs.set(MESSAGE_LAYOUT, &settings.message_layout.id())?;
    prefs.set(ZOOM, &settings.zoom.percent())?;
    prefs.set(SYSTEM_ACCENT, &settings.system_accent)?;
    prefs.set(LINK_GIFS, &settings.show_link_gifs)?;
    prefs.set(LINK_PREVIEWS, &settings.show_link_previews)?;
    prefs.set(MAPS, &settings.show_maps)?;
    prefs.set(EMOTICONS, &settings.emoticons.id())?;
    prefs.set(RING_SOUND, &settings.ring_sound)?;
    prefs.set(PLAYBACK_SPEED, &settings.playback_speed.percent())?;
    prefs.set(MICROPHONE, &settings.devices.microphone)?;
    prefs.set(SPEAKER, &settings.devices.speaker)?;
    prefs.set(CAMERA, &settings.devices.camera)?;
    prefs.set(HIDDEN_EVENTS, &settings.show_hidden_events)?;
    prefs.set(ROOM_CHANGES, &settings.show_room_changes)?;
    prefs.set(LAST_ACCOUNT, &settings.last_account.as_ref().map(matrix_core::AccountId::as_str))
}

/// Where the Omarchy desktop keeps its current theme's palette: `colors.toml` under
/// `$XDG_STATE_HOME/omarchy/current/theme` (`~/.local/state` by default). None off Linux.
fn omarchy_theme_file() -> Option<std::path::PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".local/state")))?;
    Some(state.join("omarchy/current/theme/colors.toml"))
}

/// The Omarchy theme's colours, when the app runs on Omarchy (its current theme has a palette):
/// read at launch before the first frame (a small file), so a chosen Omarchy theme shows at once.
pub fn read_omarchy_theme() -> Option<Colors> {
    let text = std::fs::read_to_string(omarchy_theme_file()?).ok()?;
    crate::state::omarchy_colors(&text)
}

/// This device's saved settings, read at launch before the first frame (a small file).
pub fn load_settings(prefs: &Prefs) -> Settings {
    let custom_names = prefs
        .get::<(String, String)>(CUSTOM_NAMES)
        .and_then(|(pattern, replacement)| CustomNameFormat::new(&pattern, &replacement).ok())
        .unwrap_or_default();
    Settings {
        last_account: prefs.get::<String>(LAST_ACCOUNT).map(matrix_core::AccountId::new),
        language: prefs.get::<String>(LANGUAGE).map_or(Language::System, |id| Language::from_id(&id)),
        appearance: prefs.get::<String>(APPEARANCE).map_or(Appearance::System, |id| Appearance::from_id(&id)),
        light_theme: prefs.get::<String>(LIGHT_THEME).map_or_else(ThemeId::default, |id| ThemeId::from_id(&id)),
        dark_theme: prefs.get::<String>(DARK_THEME).map_or_else(ThemeId::default, |id| ThemeId::from_id(&id)),
        themes: prefs.get::<Vec<SavedTheme>>(THEMES).unwrap_or_default().iter().map(CustomTheme::from_saved).collect(),
        message_layout: prefs
            .get::<String>(MESSAGE_LAYOUT)
            .map_or_else(MessageLayout::default, |id| MessageLayout::from_id(&id)),
        zoom: prefs.get::<u16>(ZOOM).map_or_else(Zoom::default, Zoom::from_percent),
        system_accent: prefs.get::<bool>(SYSTEM_ACCENT).unwrap_or(true),
        close_to_tray: prefs.get::<bool>(CLOSE_TO_TRAY).unwrap_or(true),
        name_format: load_name_format(prefs, &custom_names),
        custom_names,
        show_link_gifs: prefs.get::<bool>(LINK_GIFS).unwrap_or(true),
        show_link_previews: prefs.get::<bool>(LINK_PREVIEWS).unwrap_or(true),
        show_maps: prefs.get::<bool>(MAPS).unwrap_or(true),
        emoticons: prefs.get::<String>(EMOTICONS).map_or_else(Emoticons::default, |id| Emoticons::from_id(&id)),
        devices: matrix_core::DeviceChoice {
            microphone: prefs.get::<Option<String>>(MICROPHONE).flatten(),
            speaker: prefs.get::<Option<String>>(SPEAKER).flatten(),
            camera: prefs.get::<Option<String>>(CAMERA).flatten(),
        },
        ring_sound: prefs.get::<bool>(RING_SOUND).unwrap_or(true),
        playback_speed: prefs.get::<u16>(PLAYBACK_SPEED).map_or_else(Default::default, PlaybackSpeed::from_percent),
        show_hidden_events: prefs.get::<bool>(HIDDEN_EVENTS).unwrap_or(false),
        show_room_changes: prefs.get::<bool>(ROOM_CHANGES).unwrap_or(false),
    }
}

/// The saved name format. Settings saved before it had a switch for reversing "Last, First".
fn load_name_format(prefs: &Prefs, custom: &CustomNameFormat) -> NameFormat {
    match prefs.get::<String>(NAME_FORMAT).as_deref() {
        Some("custom") => NameFormat::Custom(custom.clone()),
        Some(id) => NameFormat::preset(id),
        None if prefs.get::<bool>(REVERSE_DISPLAY_NAMES) == Some(true) => NameFormat::CommaSwap,
        None => NameFormat::AsSet,
    }
}

/// Empties the scratch folder and makes it again, readable only by the user. Played audio from
/// encrypted rooms lands there decrypted, so nothing in it outlives a run.
pub fn reset_scratch(scratch: &std::path::Path) {
    let _ = std::fs::remove_dir_all(scratch);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(error) = builder.create(scratch) {
        eprintln!("better-matrix: could not make the scratch folder {}: {error}", scratch.display());
    }
}
