//! Decoded media for the timeline, bounded by the bytes its decoded images hold. Rune decodes
//! on its own worker and wakes the window when an image is ready; this tracks what was asked
//! for, counts each image at an estimate until it is decoded and at what Rune holds for it after
//! ([`MediaCache::measure`]), and evicts the oldest entries past the budget. A failed download
//! is tried again after a wait ([`Retries`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use matrix_core::{MediaRef, Upload};
use rune::{Image, ImageCache, ImageLimits, Waker};

use super::retry::Retries;

/// 64 MiB of decoded pixels.
const BUDGET_BYTES: usize = 64 << 20;
/// The most an animation's decoded frames may hold before Rune streams it: past this it keeps
/// the first frame and the file, and decodes the others as they show, two at a time.
const ANIMATION_BYTES: u64 = 16 << 20;
/// The most failed downloads remembered; past it, the longest ago go first.
const FAILURES_KEPT: usize = 512;

#[derive(Debug)]
enum Entry {
    Loading,
    Ready {
        image: Image,
        /// What it counts for in the budget: an estimate until decoded, then what Rune holds.
        bytes: usize,
        measured: bool,
        /// When it was last used, as a place in [`MediaCache::used`].
        used: u64,
    },
    /// Downloaded but not an image Rune can decode: trying again would fetch the same bytes.
    Undecodable,
}

#[derive(Default)]
pub struct MediaCache {
    decoder: Option<ImageCache>,
    /// Wakes the window: for work finished off the UI thread, such as upload thumbnails.
    waker: Option<Waker>,
    entries: HashMap<MediaRef, Entry>,
    /// Ready entries by when they were last used, least recently first, for eviction.
    used: BTreeMap<u64, MediaRef>,
    /// The next use's place in `used`.
    uses: u64,
    /// Images eviction leaves, and the budget doesn't count: the pictures lists show.
    kept: HashSet<MediaRef>,
    /// Ready entries still counted at their estimate.
    unmeasured: Vec<MediaRef>,
    bytes: usize,
    retries: Retries<MediaRef>,
}

impl std::fmt::Debug for MediaCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaCache").field("entries", &self.entries.len()).field("bytes", &self.bytes).finish()
    }
}

/// The bytes Rune holds for a decoded still image of `width` by `height`: RGBA at full size and
/// at every halving down to one pixel (its mip chain). The estimate an image counts at until
/// Rune has decoded it.
pub fn decoded_bytes(width: u32, height: u32) -> usize {
    let (mut w, mut h, mut total) = (width.max(1) as usize, height.max(1) as usize, 0);
    loop {
        total += w * h * 4;
        if w == 1 && h == 1 {
            return total;
        }
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
}

/// The size of the image a fetch of `size` brings, for an original of `dimensions`: a thumbnail
/// fits its box, keeping the aspect ratio, and is never larger than the original.
pub fn fetched_size(size: matrix_core::MediaSize, dimensions: Option<(u32, u32)>) -> Option<(u32, u32)> {
    match (size, dimensions) {
        (matrix_core::MediaSize::Original, dimensions) => dimensions,
        (matrix_core::MediaSize::Thumbnail { width, height }, None) => Some((width, height)),
        (matrix_core::MediaSize::Thumbnail { width, height }, Some((w, h))) => {
            let scale = (f64::from(width) / f64::from(w.max(1))).min(f64::from(height) / f64::from(h.max(1))).min(1.0);
            let fit = |side: u32| (f64::from(side) * scale).ceil() as u32;
            Some((fit(w), fit(h)))
        }
    }
}

/// The size of an image fetched for a timeline preview, for the budget: `size` is what
/// [`matrix_core::Attachment::preview`] asks for. A sender's own thumbnail comes as `Original`,
/// but it is a thumbnail all the same, so it counts as fitting the preview box, not as the full
/// image whose `dimensions` the attachment carries.
pub fn preview_size(size: matrix_core::MediaSize, dimensions: Option<(u32, u32)>) -> Option<(u32, u32)> {
    match size {
        matrix_core::MediaSize::Original => fetched_size(matrix_core::MediaSize::PREVIEW, dimensions),
        thumbnail => fetched_size(thumbnail, dimensions),
    }
}

impl MediaCache {
    /// Gives the cache a decoder that wakes the window; without one (headless) nothing loads.
    pub fn attach(&mut self, waker: Waker) {
        self.decoder = Some(ImageCache::new(waker.clone()));
        self.waker = Some(waker);
    }

    /// Whether images can load at all: there is a decoder (none headless).
    pub fn can_load(&self) -> bool {
        self.decoder.is_some()
    }

    /// Whether `media` has to be fetched at `now`: it isn't here, and if it failed, its wait
    /// is over.
    pub fn wants(&self, media: &MediaRef, now: Instant) -> bool {
        self.decoder.is_some() && !self.entries.contains_key(media) && self.retries.may_try(media, now)
    }

    pub fn loading(&mut self, media: MediaRef) {
        self.entries.insert(media, Entry::Loading);
    }

    /// A download failed: it is tried again after a wait, when something shows it.
    pub fn failed(&mut self, media: MediaRef, now: Instant) {
        if let Some(Entry::Ready { bytes, used, .. }) = self.entries.remove(&media) {
            self.bytes -= bytes;
            self.used.remove(&used);
        }
        self.retries.failed(media, now);
        self.retries.keep_latest(FAILURES_KEPT);
    }

    /// Lets a failed download be tried again at once, its wait forgotten: media the user just
    /// chose to show.
    pub fn try_again(&mut self, media: &MediaRef) {
        self.retries.succeeded(media);
    }

    /// When the next failed download may be tried again, after `now`.
    pub fn next_retry(&self, now: Instant) -> Option<Instant> {
        self.retries.next_after(now)
    }

    /// Decodes downloaded bytes. `dimensions` sizes the estimate it counts at until decoded: one
    /// frame, as an animation's are counted once Rune has read them.
    pub fn loaded(&mut self, media: MediaRef, encoded: std::sync::Arc<[u8]>, dimensions: Option<(u32, u32)>) {
        let Some(decoder) = &self.decoder else { return };
        self.retries.succeeded(&media);
        let bytes = dimensions.map_or(encoded.len() * 4, |(w, h)| decoded_bytes(w, h));
        let image = decoder.load_with_limits(encoded, ImageLimits::new().with_stream_animations_over(ANIMATION_BYTES));
        let used = self.next_use();
        let replaced = self.entries.insert(media.clone(), Entry::Ready { image, bytes, measured: false, used });
        if let Some(Entry::Ready { bytes, used, .. }) = replaced {
            self.bytes -= bytes;
            self.used.remove(&used);
        }
        self.used.insert(used, media.clone());
        self.unmeasured.push(media);
        self.bytes += bytes;
        self.evict();
    }

    /// Counts the images decoded since the last call at what Rune holds for them (every mip
    /// level of every frame it keeps), and drops the ones that could not be decoded. Cheap when
    /// nothing is waiting; call after every wake.
    pub fn measure(&mut self) -> bool {
        if self.unmeasured.is_empty() {
            return false;
        }
        let mut changed = false;
        let entries = &mut self.entries;
        let mut total = self.bytes;
        let mut broken = Vec::new();
        self.unmeasured.retain(|media| {
            let Some(Entry::Ready { image, bytes, measured, .. }) = entries.get_mut(media) else {
                return false;
            };
            if !image.is_ready() {
                return true;
            }
            changed = true;
            if image.error().is_some() {
                broken.push(media.clone());
            } else {
                let held = image.decoded_bytes();
                total = total - *bytes + held;
                *bytes = held;
                *measured = true;
            }
            false
        });
        self.bytes = total;
        for media in broken {
            if let Some(Entry::Ready { bytes, used, .. }) = self.entries.insert(media, Entry::Undecodable) {
                self.bytes -= bytes;
                self.used.remove(&used);
            }
        }
        self.evict();
        changed
    }

    fn next_use(&mut self) -> u64 {
        self.uses += 1;
        self.uses
    }

    /// Past the budget, lets go of the least recently used images but the newest. Kept images
    /// (the pictures lists show) stay and don't count: they are bounded by the lists, and
    /// letting them go would only fetch them again when the lists next change, over and over
    /// once they alone outgrew the budget. The budget bounds everything else.
    fn evict(&mut self) {
        if self.bytes <= BUDGET_BYTES {
            return;
        }
        let kept: usize = self
            .kept
            .iter()
            .filter_map(|media| match self.entries.get(media) {
                Some(Entry::Ready { bytes, .. }) => Some(*bytes),
                _ => None,
            })
            .sum();
        let mut others = self.bytes - kept;
        while others > BUDGET_BYTES {
            let mut unkept = self.used.iter().filter(|(_, media)| !self.kept.contains(*media));
            let Some((&oldest, _)) = unkept.next() else { break };
            // The newest stays even if it alone outgrows the budget.
            if unkept.next().is_none() {
                break;
            }
            let Some(media) = self.used.remove(&oldest) else { break };
            if let Some(Entry::Ready { bytes, .. }) = self.entries.remove(&media) {
                self.bytes -= bytes;
                others -= bytes;
            }
        }
    }

    /// Decodes an image without keeping it here: for one shown on its own, like a preview.
    pub fn decode(&self, encoded: std::sync::Arc<[u8]>) -> Option<Image> {
        self.decoder.as_ref().map(|decoder| decoder.load(encoded))
    }

    /// Waits for Rune to decode `media`'s image, as loaded.
    #[cfg(test)]
    pub fn wait_decoded(&self, media: &MediaRef) {
        if let Some(Entry::Ready { image, .. }) = self.entries.get(media) {
            let _ = image.wait();
        }
    }

    /// The image, once decoded.
    pub fn image(&self, media: &MediaRef) -> Option<&Image> {
        match self.entries.get(media)? {
            Entry::Ready { image, .. } if image.is_ready() && image.error().is_none() => Some(image),
            _ => None,
        }
    }

    /// Whether `media` can't be shown: its last download failed (and isn't being tried again),
    /// or it isn't an image.
    pub fn has_failed(&self, media: &MediaRef) -> bool {
        match self.entries.get(media) {
            // While a retry loads, it still shows as failed, so the row doesn't change height
            // back and forth on every attempt.
            None | Some(Entry::Loading) => self.retries.has_failed(media),
            Some(entry) => matches!(entry, Entry::Undecodable),
        }
    }

    /// Marks images as just used: eviction takes the least recently used first.
    pub fn touch<'a>(&mut self, media: impl Iterator<Item = &'a MediaRef>) {
        for media in media {
            let now = self.uses + 1;
            let Some(Entry::Ready { used, .. }) = self.entries.get_mut(media) else { continue };
            if let Some(media) = self.used.remove(used) {
                self.used.insert(now, media);
            }
            *used = now;
            self.uses = now;
        }
    }

    /// The images that stay outside the budget: the pictures lists show (rooms, spaces,
    /// invitations, accounts). Those no longer kept count again, and may go.
    pub fn keep(&mut self, kept: HashSet<MediaRef>) {
        self.kept = kept;
        self.evict();
    }

    /// Lets go of `media` as eviction would, for tests of what comes back after.
    #[cfg(test)]
    pub fn forget(&mut self, media: &MediaRef) {
        if let Some(Entry::Ready { bytes, used, .. }) = self.entries.remove(media) {
            self.bytes -= bytes;
            self.used.remove(&used);
        }
    }
}

/// The size an upload thumbnail draws at, in points.
pub const THUMBNAIL_SIZE: f32 = 64.0;

/// Whether an upload is a picture, by its name: it shows as a thumbnail in the composer.
pub fn is_image(upload: &Upload) -> bool {
    upload.mime().type_() == "image"
}

/// The largest file read for a thumbnail: a bigger one shows as a file.
const THUMBNAIL_READ: u64 = 64 << 20;

/// The composers' upload thumbnails: one small picture per image upload waiting to be sent,
/// let go once the upload is sent, removed or set aside with its draft. Photos are read,
/// decoded and cut to a 128-pixel square (`matrix_core::upload_thumbnail`: upright, bounded)
/// one at a time on a worker of their own, so only that square is kept, never the whole photo,
/// and a batch of photos doesn't decode all at once. A job whose upload went before its turn is
/// skipped. An SVG is read there too, and rasterized at the thumbnail's size by Rune's worker.
#[derive(Debug)]
pub struct UploadThumbnails {
    shown: Vec<Thumbnail>,
    /// The worker's queue, once it has started.
    jobs: Option<std::sync::mpsc::Sender<Job>>,
    done: std::sync::mpsc::Receiver<(u64, Option<Made>)>,
    finish: std::sync::mpsc::Sender<(u64, Option<Made>)>,
    /// The next job's ID: a picture removed and attached again is a new job, so the old one's
    /// square never lands in its place.
    next: u64,
}

impl Default for UploadThumbnails {
    fn default() -> Self {
        let (finish, done) = std::sync::mpsc::channel();
        Self { shown: Vec::new(), jobs: None, done, finish, next: 0 }
    }
}

#[derive(Debug)]
struct Thumbnail {
    upload: Upload,
    job: u64,
    /// Cleared when the upload goes: the worker then skips the job.
    wanted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    look: Look,
}

#[derive(Debug)]
enum Look {
    Shrinking,
    /// Handed to Rune, which may still refuse it (an SVG it can't draw): drawn meanwhile.
    Rasterizing(Image),
    Ready(Image),
    /// Not a picture the app can read: it shows as a file.
    Failed,
}

struct Job {
    id: u64,
    upload: Upload,
    wanted: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// What the worker made of an upload: a photo's square, or an SVG's bytes for Rune to
/// rasterize at the thumbnail's size.
#[derive(Debug)]
enum Made {
    Square(image::RgbaImage),
    Svg(Vec<u8>),
}

/// A file's bytes, read only if it is a regular file up to [`THUMBNAIL_READ`]: it is looked at
/// before it is opened, as opening a pipe would block the worker for good.
fn read(path: &std::path::Path) -> Option<Vec<u8>> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > THUMBNAIL_READ {
        return None;
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(path).ok()?, THUMBNAIL_READ), &mut bytes)
        .ok()?;
    Some(bytes)
}

/// An upload's thumbnail, made on the worker; `None` if it can't be read or decoded.
fn make(upload: &Upload) -> Option<Made> {
    let bytes: std::borrow::Cow<'_, [u8]> = match upload {
        Upload::Path(path) => read(path)?.into(),
        Upload::Bytes { bytes, .. } => bytes.as_ref().into(),
    };
    if upload.mime().essence_str() == "image/svg+xml" {
        return Some(Made::Svg(bytes.into_owned()));
    }
    matrix_core::upload_thumbnail(&bytes, (THUMBNAIL_SIZE * 2.0) as u32).map(Made::Square)
}

impl UploadThumbnails {
    /// Keeps a thumbnail for each image in `uploads` and none other, queueing the new ones, and
    /// takes in those finished. True when what shows changed. Without a decoder (headless)
    /// there are none: uploads show as files.
    pub fn sync<'a>(&mut self, media: &MediaCache, uploads: impl Iterator<Item = &'a Upload>) -> bool {
        use std::sync::atomic::Ordering;
        let wanted: Vec<&Upload> = uploads.filter(|upload| is_image(upload)).collect();
        let before = self.shown.len();
        self.shown.retain(|thumbnail| {
            let keep = wanted.contains(&&thumbnail.upload);
            thumbnail.wanted.store(keep, Ordering::Relaxed);
            keep
        });
        let mut changed = self.shown.len() != before;
        for upload in wanted {
            if self.shown.iter().any(|thumbnail| &thumbnail.upload == upload) {
                continue;
            }
            let Some(thumbnail) = self.start(media, upload) else { continue };
            self.shown.push(thumbnail);
            changed = true;
        }
        while let Ok(finished) = self.done.try_recv() {
            changed |= self.land(media, finished);
        }
        changed | self.settle()
    }

    /// Takes in what Rune finished: drawn, or refused and shown as a file. True when one did.
    fn settle(&mut self) -> bool {
        let mut changed = false;
        for thumbnail in &mut self.shown {
            if let Look::Rasterizing(image) = &thumbnail.look
                && image.is_ready()
            {
                let image = image.clone();
                thumbnail.look = if image.error().is_some() { Look::Failed } else { Look::Ready(image) };
                changed = true;
            }
        }
        changed
    }

    fn start(&mut self, media: &MediaCache, upload: &Upload) -> Option<Thumbnail> {
        if !media.can_load() {
            return None;
        }
        self.next += 1;
        let (id, wanted) = (self.next, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)));
        let queue = match &self.jobs {
            Some(queue) => queue.clone(),
            None => self.start_worker(media.waker.clone()?)?,
        };
        queue.send(Job { id, upload: upload.clone(), wanted: std::sync::Arc::clone(&wanted) }).ok()?;
        Some(Thumbnail { upload: upload.clone(), job: id, wanted, look: Look::Shrinking })
    }

    /// Starts the worker, which runs until these thumbnails are dropped.
    fn start_worker(&mut self, waker: Waker) -> Option<std::sync::mpsc::Sender<Job>> {
        let (queue, jobs) = std::sync::mpsc::channel::<Job>();
        let finish = self.finish.clone();
        std::thread::Builder::new()
            .name("upload-thumbnails".into())
            .spawn(move || {
                for job in jobs {
                    if !job.wanted.load(std::sync::atomic::Ordering::Relaxed) {
                        continue;
                    }
                    if finish.send((job.id, make(&job.upload))).is_err() {
                        return;
                    }
                    waker();
                }
            })
            .ok()?;
        self.jobs = Some(queue.clone());
        Some(queue)
    }

    /// A job finished; one whose thumbnail has gone (or was made again since) is dropped.
    fn land(&mut self, media: &MediaCache, (job, made): (u64, Option<Made>)) -> bool {
        let Some(thumbnail) =
            self.shown.iter_mut().find(|thumbnail| thumbnail.job == job && matches!(thumbnail.look, Look::Shrinking))
        else {
            return false;
        };
        thumbnail.look = match (made, media.decoder.as_ref()) {
            (Some(Made::Square(square)), Some(decoder)) => {
                Look::Rasterizing(decoder.rgba(square.width(), square.height(), square.into_raw()))
            }
            (Some(Made::Svg(bytes)), Some(decoder)) => Look::Rasterizing(decoder.svg(bytes, THUMBNAIL_SIZE, 2.0)),
            _ => Look::Failed,
        };
        true
    }

    /// Blocks until every thumbnail has finished: for headless scenes and tests, which draw once.
    pub fn wait(&mut self, media: &MediaCache) {
        while self.shown.iter().any(|thumbnail| matches!(thumbnail.look, Look::Shrinking)) {
            let Ok(finished) = self.done.recv_timeout(std::time::Duration::from_secs(10)) else { break };
            self.land(media, finished);
        }
        for thumbnail in &self.shown {
            if let Look::Rasterizing(image) = &thumbnail.look {
                let _ = image.wait();
            }
        }
        self.settle();
    }

    /// The thumbnail of `upload`: `Some(None)` while it is being made (drawn empty), `None` for
    /// a file that isn't a picture the app can read, which shows as a file.
    pub fn get(&self, upload: &Upload) -> Option<Option<&Image>> {
        match &self.shown.iter().find(|thumbnail| &thumbnail.upload == upload)?.look {
            Look::Shrinking => Some(None),
            Look::Rasterizing(image) | Look::Ready(image) => Some(Some(image)),
            Look::Failed => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_core::MediaSize;

    use super::*;

    fn upload(name: &str, bytes: &[u8]) -> Upload {
        Upload::Bytes { name: name.into(), bytes: bytes.into() }
    }

    const PNG: &[u8] = include_bytes!("../../../../packaging/icons/better-matrix-256.png");

    #[test]
    fn a_picture_upload_should_get_a_thumbnail() {
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        thumbnails.wait(&media);
        assert!(matches!(thumbnails.get(&picture), Some(Some(_))));
    }

    #[test]
    fn a_thumbnail_should_keep_a_small_square_not_the_whole_picture() {
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        thumbnails.wait(&media);
        let size = thumbnails.get(&picture).flatten().and_then(Image::size);
        assert_eq!(size, Some([128, 128]));
    }

    #[test]
    fn a_picture_should_draw_empty_while_its_thumbnail_is_made() {
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        assert!(thumbnails.get(&picture).is_some());
    }

    #[test]
    fn a_file_that_is_not_a_picture_should_get_no_thumbnail() {
        let (media, mut thumbnails, pdf) = (cache(), UploadThumbnails::default(), upload("notes.pdf", b"%PDF"));
        thumbnails.sync(&media, [&pdf].into_iter());
        assert!(thumbnails.get(&pdf).is_none());
    }

    #[test]
    fn a_picture_that_cannot_be_decoded_should_show_as_a_file() {
        let (media, mut thumbnails, broken) = (cache(), UploadThumbnails::default(), upload("shot.png", b"nope"));
        thumbnails.sync(&media, [&broken].into_iter());
        thumbnails.wait(&media);
        assert!(thumbnails.get(&broken).is_none());
    }

    #[test]
    fn a_removed_upload_should_let_its_thumbnail_go() {
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        assert!(thumbnails.sync(&media, std::iter::empty()), "a change to draw");
        assert!(thumbnails.get(&picture).is_none());
    }

    #[test]
    fn a_square_finished_for_a_picture_removed_and_attached_again_should_not_land() {
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        let first = thumbnails.shown[0].job;
        thumbnails.sync(&media, std::iter::empty());
        thumbnails.sync(&media, [&picture].into_iter());
        let stale = Made::Square(image::RgbaImage::new(2, 2));
        assert!(!thumbnails.land(&media, (first, Some(stale))));
        assert!(matches!(thumbnails.get(&picture), Some(None)), "still being made, by its own job");
    }

    #[test]
    fn a_removed_upload_should_tell_the_worker_to_skip_it() {
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        let wanted = std::sync::Arc::clone(&thumbnails.shown[0].wanted);
        thumbnails.sync(&media, std::iter::empty());
        assert!(!wanted.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn a_file_that_is_not_a_regular_one_should_not_be_read() {
        assert!(read(&std::env::temp_dir()).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_named_as_a_picture_should_not_be_opened() {
        let dir = std::env::temp_dir().join(format!("bm-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let pipe = dir.join("photo.png");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status().expect("mkfifo runs");
        assert!(made.success());
        // Opening a pipe no one writes to would block here for good.
        let read = read(&pipe);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(read.is_none());
    }

    #[test]
    fn an_svg_rune_cannot_draw_should_turn_into_a_file() {
        let (media, mut thumbnails, broken) = (cache(), UploadThumbnails::default(), upload("shape.svg", b"<svg"));
        thumbnails.sync(&media, [&broken].into_iter());
        // A quick worker's answer is taken in by that `sync` already.
        while matches!(thumbnails.shown[0].look, Look::Shrinking) {
            let finished =
                thumbnails.done.recv_timeout(std::time::Duration::from_secs(10)).expect("the worker read it");
            thumbnails.land(&media, finished);
        }
        // Still waiting for Rune's answer, the sync that hears the refusal says so; a quick
        // refusal was heard by the first sync already.
        if let Look::Rasterizing(image) = &thumbnails.shown[0].look {
            let _ = image.wait();
            assert!(thumbnails.sync(&media, [&broken].into_iter()), "Rune refusing it is a change to draw");
        }
        assert!(thumbnails.get(&broken).is_none());
    }

    #[test]
    fn an_svg_upload_should_get_a_thumbnail() {
        let svg =
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
        let (media, mut thumbnails, picture) = (cache(), UploadThumbnails::default(), upload("shape.svg", svg));
        thumbnails.sync(&media, [&picture].into_iter());
        thumbnails.wait(&media);
        assert!(matches!(thumbnails.get(&picture), Some(Some(_))));
    }

    #[test]
    fn headless_uploads_should_show_as_files() {
        let (media, mut thumbnails, picture) =
            (MediaCache::default(), UploadThumbnails::default(), upload("shot.png", PNG));
        thumbnails.sync(&media, [&picture].into_iter());
        assert!(thumbnails.get(&picture).is_none());
    }

    /// A cache that decodes, and an image counted at 2400×2400: two fit the budget, three don't.
    fn cache() -> MediaCache {
        let mut cache = MediaCache::default();
        cache.attach(std::sync::Arc::new(|| {}));
        cache
    }

    fn load(cache: &mut MediaCache, id: &str) {
        cache.loaded(MediaRef::opaque(id), std::sync::Arc::from(&b"not an image"[..]), Some((2400, 2400)));
    }

    #[test]
    fn making_room_should_let_go_of_the_least_recently_used_image() {
        let mut cache = cache();
        load(&mut cache, "a");
        load(&mut cache, "b");
        cache.touch([MediaRef::opaque("a")].iter());
        load(&mut cache, "c");
        let kept: Vec<bool> = ["a", "b", "c"].map(|id| cache.entries.contains_key(&MediaRef::opaque(id))).into();
        assert_eq!(kept, [true, false, true]);
    }

    fn here(cache: &MediaCache, ids: &[&str]) -> Vec<bool> {
        ids.iter().map(|id| cache.entries.contains_key(&MediaRef::opaque(id))).collect()
    }

    #[test]
    fn making_room_should_keep_the_pictures_lists_show() {
        let mut cache = cache();
        cache.keep([MediaRef::opaque("a")].into_iter().collect());
        for id in ["a", "b", "c", "d"] {
            load(&mut cache, id);
        }
        assert_eq!(here(&cache, &["a", "b", "c", "d"]), [true, false, true, true]);
    }

    #[test]
    fn the_pictures_lists_show_should_stay_though_they_alone_outgrow_the_budget() {
        let mut cache = cache();
        cache.keep(["a", "b", "c"].map(MediaRef::opaque).into_iter().collect());
        for id in ["a", "b", "c", "d"] {
            load(&mut cache, id);
        }
        assert_eq!(here(&cache, &["a", "b", "c", "d"]), [true; 4]);
    }

    #[test]
    fn pictures_no_longer_listed_should_count_against_the_budget_again() {
        let mut cache = cache();
        cache.keep(["a", "b", "c"].map(MediaRef::opaque).into_iter().collect());
        for id in ["a", "b", "c"] {
            load(&mut cache, id);
        }
        cache.keep(HashSet::new());
        assert_eq!(here(&cache, &["a", "b", "c"]), [false, true, true]);
    }

    #[test]
    fn a_thumbnail_should_be_counted_at_its_own_size_not_the_original() {
        let thumbnail = MediaSize::Thumbnail { width: 800, height: 600 };
        assert_eq!(fetched_size(thumbnail, Some((4000, 3000))), Some((800, 600)));
    }

    #[test]
    fn a_senders_own_thumbnail_should_be_counted_as_a_thumbnail() {
        let (width, height) = preview_size(MediaSize::Original, Some((4032, 3024))).unwrap();
        let MediaSize::Thumbnail { width: box_w, height: box_h } = MediaSize::PREVIEW else { unreachable!() };
        assert!(width <= box_w && height <= box_h);
    }

    #[test]
    fn a_small_image_should_not_grow_to_its_thumbnail_box() {
        let thumbnail = MediaSize::Thumbnail { width: 800, height: 600 };
        assert_eq!(fetched_size(thumbnail, Some((200, 100))), Some((200, 100)));
    }

    #[test]
    fn a_still_images_mips_should_count_down_to_one_pixel() {
        assert_eq!(decoded_bytes(4, 2), (8 + 2 + 1) * 4);
    }

    /// A GIF of `frames` `side`-pixel squares.
    fn gif(side: u32, frames: u8) -> std::sync::Arc<[u8]> {
        let frame =
            |shade| image::Frame::new(image::RgbaImage::from_pixel(side, side, image::Rgba([shade, 0, 0, 255])));
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            encoder.encode_frames((0..frames).map(|index| frame(index.wrapping_mul(40)))).expect("a GIF");
        }
        std::sync::Arc::from(bytes)
    }

    /// Loads `bytes` as `id`, waits for Rune to decode it and measures it.
    fn decoded(cache: &mut MediaCache, id: &str, bytes: std::sync::Arc<[u8]>) -> usize {
        let media = MediaRef::opaque(id);
        cache.loaded(media.clone(), bytes, Some((1, 1)));
        if let Some(Entry::Ready { image, .. }) = cache.entries.get(&media) {
            let _ = image.wait();
        }
        cache.measure();
        match cache.entries.get(&media) {
            Some(Entry::Ready { bytes, measured: true, .. }) => *bytes,
            _ => 0,
        }
    }

    #[test]
    fn an_animation_should_count_every_frame_rune_holds() {
        let mut cache = cache();
        assert_eq!(decoded(&mut cache, "a", gif(8, 3)), decoded_bytes(8, 8) * 3);
    }

    #[test]
    fn an_animation_past_its_budget_should_count_what_rune_streams() {
        // 5 frames of 1024² with their mips: about 28 MiB, past the 16 MiB an animation keeps.
        let mut cache = cache();
        let file = gif(1024, 5);
        let streamed = decoded(&mut cache, "a", std::sync::Arc::clone(&file));
        assert!(streamed > 0 && streamed <= decoded_bytes(1024, 1024) * 3 + file.len(), "{streamed}");
    }

    #[test]
    fn a_file_rune_cannot_decode_should_not_be_fetched_again() {
        let mut cache = cache();
        decoded(&mut cache, "a", std::sync::Arc::from(&b"not an image"[..]));
        assert!(cache.has_failed(&MediaRef::opaque("a")) && !cache.wants(&MediaRef::opaque("a"), Instant::now()));
    }
}
