//! GIFs linked from messages: fetched once per link and played by Rune's image cache, each
//! through an [`AnimationControl`] of its own, so animation redraws only the picture and never
//! rebuilds the view. The GIF picker's previews have a cache of their own ([`PICKER_PLAYERS`]),
//! apart from the timelines', and are still: each holds its first frame and plays only while the
//! pointer is over it.
//! Bounded: a GIF whose frames would exceed [`MAX_FRAME_BYTES`] streams (Rune keeps its first
//! frame and at most two more decoded), at most [`MAX_PLAYERS`] play at once, and past
//! [`MAX_TOTAL_BYTES`] of frames across them the GIFs shown longest ago that are off screen are
//! let go. The window pauses every animated image while it isn't focused ([`super::State::animate`]).
//! The downloaded files outlive their players, up to [`MAX_FILE_BYTES`], so a GIF shown again (a
//! chat opened again) plays at once instead of downloading anew.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use rune::{AnimationControl, Image, ImageCache, ImageLimits, Pixels};

use super::retry::Retries;

/// Decoded frames one GIF may hold before it streams: past this Rune keeps its first frame and
/// decodes the others as they show, at most two at a time.
const MAX_FRAME_BYTES: u64 = 48 << 20;
/// GIFs a timeline's players keep; the oldest stop beyond this.
const MAX_PLAYERS: usize = 16;
/// GIFs the GIF picker's players keep: two pages of previews, which hold still.
pub const PICKER_PLAYERS: usize = 48;
/// Decoded frames all GIFs may hold together before those off screen are let go; those on
/// screen keep theirs.
const MAX_TOTAL_BYTES: usize = 128 << 20;
/// Downloaded GIF files a cache keeps after their players go, the latest shown kept longest.
const MAX_FILE_BYTES: usize = 32 << 20;

#[derive(Debug)]
enum Entry {
    /// Being fetched, by the request named once it is sent.
    Loading(Option<matrix_core::RequestId>),
    Playing(Player),
    /// Stopped to make room for newer ones while its timeline is still shown: not fetched
    /// again meanwhile, but resumed (or fetched again) once a player is free for it
    /// ([`GifCache::resume_stopped`]).
    Stopped,
    /// Downloaded, but not a GIF: the link shows as text, and it isn't fetched again.
    Broken,
}

/// One playing GIF: Rune decodes it on its own workers, and its control holds or plays it.
/// Dropping it lets go of the frames once nothing draws them.
#[derive(Debug)]
pub struct Player {
    image: Image,
    control: AnimationControl,
    /// What the view draws: the image under this player's control.
    pixels: Pixels,
    /// Its width and height in pixels, as its header gives them: known from the start, so the
    /// view sizes it before its first frame is decoded.
    size: Option<(u32, u32)>,
    /// Whether its control holds it: told again only on a change, as playing again would start
    /// a GIF over that played its loops out.
    paused: bool,
}

impl Player {
    /// Hands `bytes` to Rune under `limits`, held on its first frame when `paused`.
    fn start(decoder: &ImageCache, bytes: Arc<[u8]>, limits: ImageLimits, paused: bool) -> Self {
        let size = header_size(&bytes);
        let image = decoder.load_with_limits(bytes, limits);
        let control = AnimationControl::new();
        if paused {
            control.pause();
        }
        let pixels = image.controlled(&control);
        Self { image, control, pixels, size, paused }
    }

    /// Holds or resumes the animation.
    fn set_paused(&mut self, paused: bool) {
        if std::mem::replace(&mut self.paused, paused) == paused {
            return;
        }
        if paused {
            self.control.pause();
        } else {
            self.control.play();
        }
    }

    /// The bytes of decoded frames Rune holds for it.
    fn held(&self) -> usize {
        self.image.decoded_bytes()
    }

    pub fn pixels(&self) -> &Pixels {
        &self.pixels
    }

    /// Its width and height in pixels, when its header gives both.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.size
    }
}

/// A GIF's width and height from its header (the logical screen's, little-endian after the
/// six-byte signature), when both are there and not zero.
fn header_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?])));
    Some((side(6)?, side(8)?)).filter(|(w, h)| *w > 0 && *h > 0)
}

pub struct GifCache {
    /// Decodes and plays the GIFs. Its pixels wake the windows drawing them, so it needs no
    /// waker of its own.
    decoder: ImageCache,
    /// How Rune decodes them: past a GIF's budget its frames stream.
    limits: ImageLimits,
    /// GIFs kept playing; the oldest stop beyond this.
    max_players: usize,
    entries: HashMap<String, Entry>,
    /// The GIFs playing, those shown longest ago first.
    playing: VecDeque<String>,
    retries: Retries<String>,
    /// The GIFs on screen, as last shown.
    on_screen: std::collections::HashSet<String>,
    /// The GIFs that play only under the pointer (the GIF picker's previews).
    still: std::collections::HashSet<String>,
    /// The GIF under the pointer.
    hovered: Option<String>,
    /// Downloaded GIF files, the one started longest ago first: what a GIF shown again plays
    /// from, without a download.
    files: VecDeque<(String, Arc<[u8]>)>,
    /// Bytes of the files kept.
    file_bytes: usize,
    /// How many bytes of files it may keep: none for the GIF picker's previews, which GIPHY's
    /// terms let an app show but not keep.
    file_budget: usize,
}

impl std::fmt::Debug for GifCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GifCache").field("entries", &self.entries.len()).field("files", &self.file_bytes).finish()
    }
}

impl Default for GifCache {
    fn default() -> Self {
        Self::with_players(MAX_PLAYERS)
    }
}

impl GifCache {
    /// A cache keeping at most `max_players` GIFs (the GIF picker's has its own).
    pub fn with_players(max_players: usize) -> Self {
        Self {
            decoder: ImageCache::new(Arc::new(|| {})),
            limits: ImageLimits::new().with_stream_animations_over(MAX_FRAME_BYTES),
            max_players,
            entries: HashMap::new(),
            playing: VecDeque::new(),
            retries: Retries::default(),
            on_screen: std::collections::HashSet::new(),
            still: std::collections::HashSet::new(),
            hovered: None,
            files: VecDeque::new(),
            file_bytes: 0,
            file_budget: MAX_FILE_BYTES,
        }
    }

    /// A cache keeping no files once its players go, whose GIFs all stream, so a still one
    /// holds only its first frame decoded: the GIF picker's, a grid of previews that GIPHY's
    /// terms let an app show but not keep.
    pub fn for_previews(mut self) -> Self {
        self.file_budget = 0;
        self.limits = ImageLimits::new().with_stream_animations_over(0);
        self
    }

    /// Whether `url` has to be fetched at `now`: it isn't here, and if it failed, its wait is
    /// over.
    pub fn wants(&self, url: &str, now: Instant) -> bool {
        !self.entries.contains_key(url) && self.retries.may_try(&url.to_owned(), now)
    }

    /// `url` is being fetched by a request tests don't name.
    #[cfg(test)]
    pub fn loading(&mut self, url: &str) {
        self.entries.insert(url.to_owned(), Entry::Loading(None));
    }

    /// `url` is being fetched by `request`: only that request's failure counts
    /// ([`GifCache::fetch_failed`]).
    pub fn fetching(&mut self, url: &str, request: matrix_core::RequestId) {
        self.entries.insert(url.to_owned(), Entry::Loading(Some(request)));
    }

    /// The fetch `request` of `url` failed. A chat left and opened again while it ran fetched
    /// `url` anew, and that newer fetch (or the GIF it already plays) stays; one let go since
    /// (its chat closed) waits for nothing.
    pub fn fetch_failed(&mut self, url: &str, request: matrix_core::RequestId, now: Instant) {
        match self.entries.get(url) {
            Some(Entry::Loading(None)) => {}
            Some(Entry::Loading(Some(asked))) if *asked == request => {}
            _ => return,
        }
        self.failed(url, now);
    }

    /// A download failed: it is tried again after a wait, while its timeline is shown.
    pub fn failed(&mut self, url: &str, now: Instant) {
        self.entries.remove(url);
        self.retries.failed(url.to_owned(), now);
    }

    /// Lets a failed download be tried again at once, its wait forgotten: a GIF the user just
    /// chose to show.
    pub fn try_again(&mut self, url: &str) {
        self.retries.succeeded(&url.to_owned());
    }

    /// Lets every failed download on screen be tried again at once: the window came back, and
    /// what failed while it was away (asleep, its network not up yet) may load now.
    pub fn try_shown_again(&mut self) {
        let on_screen = &self.on_screen;
        self.retries.retain(|url| !on_screen.contains(url));
    }

    /// Starts `url` from its kept file, if it has one: a GIF shown again plays without a
    /// download. Call after [`GifCache::show`], so it plays only if it should.
    pub fn reuse(&mut self, url: &str) -> bool {
        let Some(bytes) = self.files.iter().find(|(kept, _)| kept == url).map(|(_, bytes)| Arc::clone(bytes)) else {
            return false;
        };
        self.entries.insert(url.to_owned(), Entry::Loading(None));
        self.loaded(url.to_owned(), bytes);
        true
    }

    /// Plays again the GIFs on screen stopped to make room, while there is room for them now: a
    /// free player, or one off screen to give way (those on screen never trade places). One
    /// whose kept file went is returned, to fetch again.
    pub fn resume_stopped(&mut self) -> Vec<String> {
        let mut stopped: Vec<String> = self
            .entries
            .iter()
            .filter(|(url, entry)| matches!(entry, Entry::Stopped) && self.on_screen.contains(*url))
            .map(|(url, _)| url.clone())
            .collect();
        stopped.sort_unstable();
        // Players off screen give way; those on screen, and downloads on their way for GIFs on
        // screen (each takes a player when it lands), keep theirs.
        let held = self.playing.iter().filter(|playing| self.on_screen.contains(*playing)).count()
            + self
                .entries
                .iter()
                .filter(|(url, entry)| matches!(entry, Entry::Loading(_)) && self.on_screen.contains(*url))
                .count();
        let room = self.max_players.saturating_sub(held);
        let mut fetch = Vec::new();
        for url in stopped.into_iter().take(room) {
            self.entries.remove(&url);
            if !self.reuse(&url) {
                fetch.push(url);
            }
        }
        fetch
    }

    /// Keeps a downloaded file to play again, as the latest; the oldest go past
    /// [`MAX_FILE_BYTES`].
    fn keep_file(&mut self, url: &str, bytes: &Arc<[u8]>) {
        if let Some(index) = self.files.iter().position(|(kept, _)| kept == url)
            && let Some((_, old)) = self.files.remove(index)
        {
            self.file_bytes -= old.len();
        }
        self.files.push_back((url.to_owned(), Arc::clone(bytes)));
        self.file_bytes += bytes.len();
        while self.file_bytes > self.file_budget {
            let Some((_, gone)) = self.files.pop_front() else { break };
            self.file_bytes -= gone.len();
        }
    }

    /// When the next failed download may be tried again, after `now`.
    pub fn next_retry(&self, now: Instant) -> Option<Instant> {
        self.retries.next_after(now)
    }

    /// Starts playing a downloaded GIF, if it is still wanted: one whose timeline closed while
    /// it downloaded is dropped.
    pub fn loaded(&mut self, url: String, bytes: Arc<[u8]>) {
        if !matches!(self.entries.get(&url), Some(Entry::Loading(_))) {
            return;
        }
        self.retries.succeeded(&url);
        if !bytes.starts_with(b"GIF8") {
            self.entries.insert(url, Entry::Broken);
            return;
        }
        self.keep_file(&url, &bytes);
        let paused = !self.plays(&url);
        let player = Player::start(&self.decoder, bytes, self.limits, paused);
        self.entries.insert(url.clone(), Entry::Playing(player));
        self.playing.push_back(url);
        // Making room: the oldest off screen is forgotten, and fetched again if it comes back;
        // only when every one shows does the oldest stop, holding its place.
        while self.playing.len() > self.max_players {
            match self.playing.iter().position(|url| !self.on_screen.contains(url)) {
                Some(index) => {
                    if let Some(gone) = self.playing.remove(index) {
                        self.entries.remove(&gone);
                    }
                }
                None => {
                    if let Some(oldest) = self.playing.pop_front() {
                        self.entries.insert(oldest, Entry::Stopped);
                    }
                }
            }
        }
    }

    /// Forgets every GIF not in `shown`, stopping it (or dropping it once downloaded): one
    /// shown again is fetched again.
    pub fn keep_only(&mut self, shown: &std::collections::HashSet<String>) {
        self.entries.retain(|url, _| shown.contains(url));
        self.playing.retain(|url| shown.contains(url));
        self.retries.retain(|url| shown.contains(url));
    }

    /// Takes the GIFs on screen (`shown`): they play (a still one only under the pointer), and
    /// every other holds its frame. Past [`MAX_TOTAL_BYTES`] of frames, those off screen are
    /// forgotten, the one shown longest ago first, and fetched again if they come back.
    pub fn show(&mut self, shown: std::collections::HashSet<String>) {
        // Those on screen move behind the rest, keeping their order.
        let (on_screen, off_screen): (VecDeque<String>, VecDeque<String>) =
            self.playing.drain(..).partition(|url| shown.contains(url));
        self.playing = off_screen;
        self.playing.extend(on_screen);
        self.on_screen = shown;
        self.hold_all_but_hovered();
        self.trim(MAX_TOTAL_BYTES);
    }

    /// Takes the GIFs that play only under the pointer.
    pub fn keep_still(&mut self, still: std::collections::HashSet<String>) {
        self.still = still;
        self.hold_all_but_hovered();
    }

    /// Takes the GIF under the pointer (`None`: none): a still one plays while it is there.
    pub fn hover(&mut self, url: Option<String>) {
        self.hovered = url;
        self.hold_all_but_hovered();
    }

    /// The GIF under the pointer.
    pub fn hovered(&self) -> Option<&str> {
        self.hovered.as_deref()
    }

    /// Whether `url` plays now: on screen, and if still, under the pointer. The window holds
    /// them all while it isn't focused.
    fn plays(&self, url: &str) -> bool {
        plays(&self.on_screen, &self.still, self.hovered.as_deref(), url)
    }

    fn hold_all_but_hovered(&mut self) {
        let (on_screen, still, hovered) = (&self.on_screen, &self.still, self.hovered.as_deref());
        for (url, entry) in &mut self.entries {
            if let Entry::Playing(player) = entry {
                player.set_paused(!plays(on_screen, still, hovered, url));
            }
        }
    }

    /// Forgets GIFs off screen, the one shown longest ago first, until their frames come to
    /// `budget` or only those on screen are left.
    fn trim(&mut self, budget: usize) {
        let mut total: usize = self.players().map(Player::held).sum();
        while total > budget {
            let Some(index) = self.playing.iter().position(|url| !self.on_screen.contains(url)) else { return };
            let Some(gone) = self.playing.remove(index) else { return };
            if let Some(Entry::Playing(player)) = self.entries.remove(&gone) {
                total = total.saturating_sub(player.held());
            }
        }
    }

    fn players(&self) -> impl Iterator<Item = &Player> {
        self.entries.values().filter_map(|entry| match entry {
            Entry::Playing(player) => Some(player),
            _ => None,
        })
    }

    /// Blocks until Rune has decoded every player: for headless scenes, which draw once.
    pub fn wait(&self) {
        for player in self.players() {
            let _ = player.image.wait();
        }
    }

    pub fn player(&self, url: &str) -> Option<&Player> {
        match self.entries.get(url)? {
            Entry::Playing(player) => Some(player),
            _ => None,
        }
    }

    /// Whether the last download of `url` failed and isn't being tried again yet.
    pub fn has_failed(&self, url: &str) -> bool {
        // A retry still loading shows as failed, so the row keeps its height.
        match self.entries.get(url) {
            Some(Entry::Broken) => true,
            None | Some(Entry::Loading(_)) => self.retries.has_failed(&url.to_owned()),
            Some(_) => false,
        }
    }
}

/// Whether `url` plays: on screen, and if `still`, under the pointer.
fn plays(
    on_screen: &std::collections::HashSet<String>,
    still: &std::collections::HashSet<String>,
    hovered: Option<&str>,
    url: &str,
) -> bool {
    on_screen.contains(url) && (!still.contains(url) || hovered == Some(url))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Duration;

    use super::*;

    fn shown(urls: &[String]) -> HashSet<String> {
        urls.iter().cloned().collect()
    }

    #[test]
    fn a_gifs_size_should_be_read_from_its_header() {
        assert_eq!(header_size(b"GIF89a\x2c\x01\xc8\x00"), Some((300, 200)));
    }

    #[test]
    fn a_gif_header_cut_short_should_give_no_size() {
        assert_eq!(header_size(b"GIF89a\x2c\x01"), None);
    }

    #[test]
    fn a_gif_off_screen_should_be_the_one_to_make_room() {
        let mut gifs = GifCache::default();
        let urls: Vec<String> = (0..=MAX_PLAYERS).map(|i| format!("https://x/{i}.gif")).collect();
        gifs.show(urls[1..].iter().cloned().collect());
        for url in &urls {
            gifs.loading(url);
            gifs.loaded(url.clone(), Arc::from(&b"GIF89a"[..]));
        }
        assert!(gifs.wants(&urls[0], Instant::now()) && gifs.player(&urls[1]).is_some());
    }

    #[test]
    fn a_gif_stopped_to_make_room_should_not_be_fetched_again_while_shown() {
        let mut gifs = GifCache::default();
        let urls: Vec<String> = (0..=MAX_PLAYERS).map(|i| format!("https://x/{i}.gif")).collect();
        gifs.show(urls.iter().cloned().collect());
        for url in &urls {
            gifs.loading(url);
            gifs.loaded(url.clone(), Arc::from(&b"GIF89a"[..]));
        }
        gifs.keep_only(&shown(&urls));
        assert!(!gifs.wants(&urls[0], Instant::now()));
    }

    #[test]
    fn a_gif_no_longer_shown_should_be_let_go() {
        let mut gifs = GifCache::default();
        gifs.loading("https://x/a.gif");
        gifs.loaded("https://x/a.gif".into(), Arc::from(&b"GIF89a"[..]));
        gifs.keep_only(&HashSet::new());
        assert!(gifs.player("https://x/a.gif").is_none());
    }

    #[test]
    fn a_gif_downloaded_after_its_timeline_closed_should_not_play() {
        let mut gifs = GifCache::default();
        gifs.loading("https://x/a.gif");
        gifs.keep_only(&HashSet::new());
        gifs.loaded("https://x/a.gif".into(), Arc::from(&b"GIF89a"[..]));
        assert!(gifs.player("https://x/a.gif").is_none());
    }

    #[test]
    fn a_gif_shown_again_should_play_from_its_kept_file() {
        let mut gifs = GifCache::default();
        gifs.show(shown(&["a".into()]));
        gifs.loading("a");
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        gifs.keep_only(&HashSet::new());
        gifs.show(shown(&["a".into()]));
        assert!(gifs.reuse("a") && !paused(&gifs, "a"));
    }

    #[test]
    fn a_gif_stopped_to_make_room_should_play_again_once_there_is_room() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into()]));
        for url in ["a", "b"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        assert!(gifs.player("a").is_none(), "a was stopped to make room for b");
        gifs.keep_only(&shown(&["a".into()]));
        gifs.show(shown(&["a".into()]));
        gifs.resume_stopped();
        assert!(gifs.player("a").is_some());
    }

    #[test]
    fn a_gif_stopped_to_make_room_should_take_the_place_of_one_off_screen() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into()]));
        for url in ["a", "b"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        gifs.show(shown(&["a".into()]));
        gifs.resume_stopped();
        assert!(gifs.player("a").is_some() && gifs.player("b").is_none());
    }

    #[test]
    fn stopped_gifs_should_resume_only_as_many_as_there_is_room_for() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into(), "c".into()]));
        for url in ["a", "b", "c"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        // a and b were stopped for c; c goes, freeing one player for the two of them.
        gifs.files.clear();
        gifs.keep_only(&shown(&["a".into(), "b".into()]));
        gifs.show(shown(&["a".into(), "b".into()]));
        assert_eq!(gifs.resume_stopped(), ["a"]);
    }

    #[test]
    fn a_download_on_its_way_should_hold_the_player_it_resumes_into() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into(), "c".into()]));
        for url in ["a", "b", "c"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        gifs.files.retain(|(url, _)| url == "b");
        gifs.keep_only(&shown(&["a".into(), "b".into()]));
        gifs.show(shown(&["a".into(), "b".into()]));
        let fetch = gifs.resume_stopped();
        assert_eq!(fetch, ["a"]);
        gifs.fetching("a", matrix_core::RequestId(1));
        assert!(gifs.resume_stopped().is_empty() && gifs.player("b").is_none(), "b waits while a lands");
    }

    #[test]
    fn a_download_on_its_way_should_hold_the_off_screen_player_it_takes() {
        let mut gifs = GifCache::with_players(2);
        gifs.show(shown(&["a".into(), "b".into(), "c".into(), "d".into()]));
        for url in ["a", "b", "c", "d"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        // a and b were stopped for c and d; c scrolls off screen, d stays.
        gifs.files.retain(|(url, _)| url == "b");
        gifs.show(shown(&["a".into(), "b".into(), "d".into()]));
        assert_eq!(gifs.resume_stopped(), ["a"]);
        gifs.fetching("a", matrix_core::RequestId(1));
        assert!(gifs.resume_stopped().is_empty() && gifs.player("b").is_none(), "c's player is a's");
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        assert!(gifs.player("d").is_some() && gifs.player("a").is_some());
    }

    #[test]
    fn a_failed_download_should_give_its_player_to_a_stopped_gif() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into()]));
        for url in ["a", "b"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        // b scrolls away and c comes, its download taking b's player.
        gifs.show(shown(&["a".into(), "c".into()]));
        gifs.fetching("c", matrix_core::RequestId(1));
        assert!(gifs.resume_stopped().is_empty());
        gifs.fetch_failed("c", matrix_core::RequestId(1), Instant::now());
        gifs.resume_stopped();
        assert!(gifs.player("a").is_some());
    }

    #[test]
    fn gifs_on_screen_should_not_trade_places_to_resume() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into()]));
        for url in ["a", "b"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        gifs.resume_stopped();
        assert!(gifs.player("a").is_none() && gifs.player("b").is_some());
    }

    #[test]
    fn a_gif_stopped_to_make_room_without_its_file_should_be_fetched_again() {
        let mut gifs = GifCache::with_players(1);
        gifs.show(shown(&["a".into(), "b".into()]));
        for url in ["a", "b"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::from(&b"GIF89a"[..]));
        }
        gifs.files.retain(|(url, _)| url != "a");
        gifs.keep_only(&shown(&["a".into()]));
        gifs.show(shown(&["a".into()]));
        assert_eq!(gifs.resume_stopped(), ["a"]);
        assert!(gifs.wants("a", Instant::now()));
    }

    #[test]
    fn a_cache_keeping_no_files_should_download_a_gif_shown_again() {
        let mut gifs = GifCache::with_players(4).for_previews();
        gifs.show(shown(&["a".into()]));
        gifs.loading("a");
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        gifs.keep_only(&HashSet::new());
        assert!(!gifs.reuse("a"));
    }

    #[test]
    fn a_gif_never_downloaded_should_have_no_file_to_play_from() {
        let mut gifs = GifCache::default();
        assert!(!gifs.reuse("a") && gifs.wants("a", Instant::now()));
    }

    #[test]
    fn past_their_budget_the_file_kept_longest_should_go() {
        let mut gifs = GifCache::default();
        let mut file = b"GIF89a".to_vec();
        file.resize(MAX_FILE_BYTES / 2 + 1, 0);
        let big: Arc<[u8]> = Arc::from(file);
        for url in ["a", "b"] {
            gifs.loading(url);
            gifs.loaded(url.into(), Arc::clone(&big));
        }
        gifs.keep_only(&HashSet::new());
        assert_eq!((gifs.reuse("a"), gifs.reuse("b")), (false, true));
    }

    #[test]
    fn a_failed_gif_on_screen_should_be_tried_again_at_once_once_asked() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.show(shown(&["a".into()]));
        gifs.loading("a");
        gifs.failed("a", now);
        gifs.try_shown_again();
        assert!(gifs.wants("a", now));
    }

    #[test]
    fn a_failed_gif_off_screen_should_keep_its_wait_when_failures_are_tried_again() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.loading("a");
        gifs.failed("a", now);
        gifs.try_shown_again();
        assert!(!gifs.wants("a", now));
    }

    #[test]
    fn an_older_fetch_failing_should_leave_the_newer_one_loading() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.fetching("a", matrix_core::RequestId(2));
        gifs.fetch_failed("a", matrix_core::RequestId(1), now);
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        assert!(gifs.player("a").is_some());
    }

    #[test]
    fn an_older_fetch_failing_should_leave_the_gif_playing() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.fetching("a", matrix_core::RequestId(2));
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        gifs.fetch_failed("a", matrix_core::RequestId(1), now);
        assert!(gifs.player("a").is_some() && !gifs.has_failed("a"));
    }

    #[test]
    fn a_fetch_let_go_failing_should_not_make_its_gif_wait() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.fetching("a", matrix_core::RequestId(1));
        gifs.keep_only(&HashSet::new());
        gifs.fetch_failed("a", matrix_core::RequestId(1), now);
        assert!(gifs.wants("a", now));
    }

    #[test]
    fn the_current_fetch_failing_should_wait_to_try_again() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.fetching("a", matrix_core::RequestId(1));
        gifs.fetch_failed("a", matrix_core::RequestId(1), now);
        assert!(gifs.has_failed("a") && !gifs.wants("a", now));
    }

    #[test]
    fn a_failed_gif_should_be_fetched_again_after_a_wait() {
        let (mut gifs, now) = (GifCache::default(), Instant::now());
        gifs.loading("https://x/a.gif");
        gifs.failed("https://x/a.gif", now);
        assert!(!gifs.wants("https://x/a.gif", now));
        assert!(gifs.wants("https://x/a.gif", now + Duration::from_secs(5)));
    }

    #[test]
    fn a_download_that_is_not_a_gif_should_show_as_failed() {
        let mut gifs = GifCache::default();
        gifs.loading("https://x/a.gif");
        gifs.loaded("https://x/a.gif".into(), Arc::from(&b"<html>"[..]));
        assert!(gifs.has_failed("https://x/a.gif") && !gifs.wants("https://x/a.gif", Instant::now()));
    }

    /// A player of a still `side`-pixel square, decoded: Rune holds its mip chain.
    fn holding(gifs: &mut GifCache, url: &str, side: u32) {
        let image = gifs.decoder.rgba(side, side, vec![255; (side * side * 4) as usize]);
        image.wait().expect("a square decodes");
        let control = AnimationControl::new();
        let pixels = image.controlled(&control);
        let player = Player { image, control, pixels, size: None, paused: false };
        gifs.entries.insert(url.to_owned(), Entry::Playing(player));
        gifs.playing.push_back(url.to_owned());
    }

    fn paused(gifs: &GifCache, url: &str) -> bool {
        gifs.player(url).is_some_and(|player| player.paused && !player.control.is_playing())
    }

    /// A GIF of `frames` `side`-pixel squares, each a shade of red.
    fn gif(side: u32, frames: u8) -> Arc<[u8]> {
        let frame =
            |shade| image::Frame::new(image::RgbaImage::from_pixel(side, side, image::Rgba([shade, 0, 0, 255])));
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut bytes, 30);
            encoder.encode_frames((0..frames).map(|index| frame(index.wrapping_mul(10)))).expect("a GIF");
        }
        Arc::from(bytes)
    }

    /// Plays `bytes` as `url` in `gifs`, on screen, and waits for Rune to decode it.
    fn decoded<'a>(gifs: &'a mut GifCache, url: &str, bytes: Arc<[u8]>) -> &'a Player {
        gifs.show(shown(&[url.into()]));
        gifs.loading(url);
        gifs.loaded(url.into(), bytes);
        let player = gifs.player(url).expect("a player");
        player.image.wait().expect("the GIF decodes");
        player
    }

    /// The bytes Rune holds for a still `side`-pixel square: every mip level down to one pixel.
    fn mips(side: usize) -> usize {
        let (mut side, mut total) = (side, 0);
        loop {
            total += side * side * 4;
            if side == 1 {
                return total;
            }
            side /= 2;
        }
    }

    #[test]
    fn a_gif_in_a_message_should_play_while_on_screen() {
        let mut gifs = GifCache::default();
        gifs.show(shown(&["a".into()]));
        gifs.loading("a");
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        assert!(!paused(&gifs, "a"));
    }

    #[test]
    fn a_still_gif_should_hold_its_frame_until_the_pointer_is_over_it() {
        let mut gifs = GifCache::default();
        gifs.keep_still(shown(&["a".into()]));
        gifs.show(shown(&["a".into()]));
        gifs.loading("a");
        gifs.loaded("a".into(), Arc::from(&b"GIF89a"[..]));
        assert!(paused(&gifs, "a"));
        gifs.hover(Some("a".into()));
        assert!(!paused(&gifs, "a"));
        gifs.hover(None);
        assert!(paused(&gifs, "a"));
    }

    #[test]
    fn past_the_budget_the_gif_shown_longest_ago_off_screen_should_go() {
        let mut gifs = GifCache::default();
        for url in ["a", "b", "c"] {
            holding(&mut gifs, url, 4);
        }
        gifs.show(shown(&["a".into()]));
        gifs.show(shown(&["c".into()]));
        gifs.trim(mips(4) * 5 / 2);
        let kept = ["a", "b", "c"].map(|url| gifs.player(url).is_some());
        assert_eq!((kept, gifs.wants("b", Instant::now())), ([true, false, true], true));
    }

    #[test]
    fn gifs_on_screen_should_keep_their_frames_past_the_budget() {
        let mut gifs = GifCache::default();
        holding(&mut gifs, "a", 4);
        holding(&mut gifs, "b", 4);
        gifs.show(shown(&["a".into(), "b".into()]));
        gifs.trim(0);
        assert!(gifs.player("a").is_some() && gifs.player("b").is_some());
    }

    #[test]
    fn a_gif_should_count_the_frames_rune_holds() {
        let mut gifs = GifCache::default();
        let player = decoded(&mut gifs, "a", gif(8, 2));
        assert_eq!((player.image.is_animated(), player.held()), (true, 2 * mips(8)));
    }

    #[test]
    fn a_still_preview_should_hold_only_its_first_frame_and_its_file() {
        let mut gifs = GifCache::with_players(4).for_previews();
        gifs.keep_still(shown(&["a".into()]));
        let bytes = gif(8, 3);
        let file = bytes.len();
        let player = decoded(&mut gifs, "a", bytes);
        assert_eq!((player.image.is_animated(), player.held()), (true, mips(8) + file));
    }

    #[test]
    fn a_gif_over_its_budget_should_keep_animating_streamed() {
        // 10 frames of 1024² with their mips: about 53 MiB, over the 48 MiB a GIF may hold.
        let mut gifs = GifCache::default();
        let bytes = gif(1024, 10);
        let player = decoded(&mut gifs, "a", bytes);
        assert!(player.image.is_animated(), "it still plays");
        assert!(player.held() < 4 * mips(1024), "it holds a few frames, not all ten: {}", player.held());
    }
}
