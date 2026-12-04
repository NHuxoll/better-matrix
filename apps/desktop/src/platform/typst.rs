//! Typesets a chat snippet with bundled fonts and packages from Typst Universe.

mod packages;

use std::path::Path;
use std::sync::{Arc, LazyLock};

use image::{ExtendedColorType, ImageEncoder, codecs::png};
use typst::diag::FileResult;
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, Source};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_kit::files::FileStore;
use typst_layout::PagedDocument;
use typst_render::RenderOptions;

const PREAMBLE: &str = "#set page(width: 360pt, height: auto, margin: 12pt, fill: white)\n#set text(size: 12pt)\n";
const PIXELS_PER_POINT: f32 = 2.0;
// Match the image decoder's longest side and cap each RGBA buffer at 64 MiB.
const MAX_SIDE_PX: f64 = 8192.0;
const MAX_PIXELS: f64 = 16_777_216.0;

#[derive(Debug)]
pub struct Rendering {
    pub png: Arc<[u8]>,
    pub pixels: rune::Pixels,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug)]
pub enum RenderError {
    Empty,
    TooLong,
    Diagnostics(String),
    MultiplePages,
    Image,
    Cancelled,
}

pub fn render(source: &str, package_cache: Option<&Path>) -> Result<Rendering, RenderError> {
    render_current(source, package_cache, || true)
}

pub(super) fn render_current(
    source: &str,
    package_cache: Option<&Path>,
    current: impl Fn() -> bool,
) -> Result<Rendering, RenderError> {
    let result = render_snippet(source, package_cache, current);
    // Typst retains memoized compiler and renderer values until the caller ages them out.
    typst::comemo::evict(2);
    result
}

fn render_snippet(
    source: &str,
    package_cache: Option<&Path>,
    current: impl Fn() -> bool,
) -> Result<Rendering, RenderError> {
    if !current() {
        return Err(RenderError::Cancelled);
    }
    if source.trim().is_empty() {
        return Err(RenderError::Empty);
    }
    if !matrix_core::typst::source_fits(source) {
        return Err(RenderError::TooLong);
    }

    let world = Snippet {
        main: Source::detached(format!("{PREAMBLE}{source}")),
        files: FileStore::new(packages::PackageFiles::new(package_cache)),
    };
    let document = typst::compile::<PagedDocument>(&world).output.map_err(|errors| {
        let message = errors.iter().take(5).map(|error| error.message.as_str()).collect::<Vec<_>>().join("\n");
        RenderError::Diagnostics(message)
    })?;
    if !current() {
        return Err(RenderError::Cancelled);
    }
    let [page] = document.pages() else { return Err(RenderError::MultiplePages) };
    let pixel_per_pt = raster_scale(page.frame.width().to_pt(), page.frame.height().to_pt())?;
    let options = RenderOptions { pixel_per_pt: pixel_per_pt.into(), ..RenderOptions::default() };
    let pixmap = typst_render::render(page, &options);
    if !current() {
        return Err(RenderError::Cancelled);
    }
    let (width, height) = (pixmap.width(), pixmap.height());
    // Both the preview and PNG use straight alpha. Convert the raster in place once.
    let rgba = pixmap.take_demultiplied();
    let mut png_bytes = Vec::new();
    png::PngEncoder::new_with_quality(&mut png_bytes, png::CompressionType::Default, png::FilterType::Adaptive)
        .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|_| RenderError::Image)?;
    let pixels = rune::Pixels::new();
    pixels.set(width, height, rgba);
    Ok(Rendering {
        png: png_bytes.into(),
        pixels,
        width: width as f32 / PIXELS_PER_POINT,
        height: height as f32 / PIXELS_PER_POINT,
    })
}

fn raster_scale(width: f64, height: f64) -> Result<f64, RenderError> {
    if [width, height].iter().any(|side| !side.is_finite() || *side < 0.0) {
        return Err(RenderError::Image);
    }
    let (width, height) = (width.max(0.5), height.max(0.5));
    // Typst rounds each side to the nearest pixel, with a minimum of one.
    let area_before_rounding = MAX_PIXELS - 2.0 * MAX_SIDE_PX - 1.0;
    Ok(f64::from(PIXELS_PER_POINT)
        .min(MAX_SIDE_PX / width.max(height))
        .min((area_before_rounding / (width * height)).sqrt()))
}

struct Snippet {
    main: Source,
    files: FileStore<packages::PackageFiles>,
}

static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| LazyHash::new(Library::builder().build()));
static FONTS: LazyLock<Vec<Font>> =
    LazyLock::new(|| typst_assets::fonts().flat_map(|data| Font::iter(Bytes::new(data))).collect());
static BOOK: LazyLock<LazyHash<FontBook>> = LazyLock::new(|| LazyHash::new(FontBook::from_fonts(FONTS.iter())));

impl World for Snippet {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &BOOK
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main() { Ok(self.main.clone()) } else { self.files.source(id) }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }

    fn font(&self, index: usize) -> Option<Font> {
        FONTS.get(index).cloned()
    }

    fn today(&self, _: Option<Duration>) -> Option<Datetime> {
        None
    }
}

#[cfg(test)]
mod tests;
