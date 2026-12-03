//! A tray entry for the closed main window. Its actions go through Rune's app handle.

#[cfg(target_os = "linux")]
#[path = "tray/linux.rs"]
mod linux;
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[path = "tray/native.rs"]
mod native;

use rune::AppHandle;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
use crate::i18n::t;
use crate::state::State;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
const TITLE: &str = "Better Matrix";

#[cfg(target_os = "linux")]
pub use linux::Tray;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub use native::Tray;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub struct Tray;

/// Shows the tray icon, its attention dot up when `attention`.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub fn show(app: AppHandle<State>, attention: bool) -> Option<Tray> {
    Tray::show(app, attention)
        .inspect_err(|error| eprintln!("better-matrix: could not show the system tray icon: {error}"))
        .ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn show(_: AppHandle<State>, _: bool) -> Option<Tray> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
impl Tray {
    pub fn set_attention(&self, _: bool) {}
}

/// The tray's picture: the app's icon, with a dot in its corner while something wants the user's
/// attention (`attention`, what the taskbar badge counts), as Discord's does.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn icon(attention: bool) -> image::ImageResult<image::RgbaImage> {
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
    Ok(image)
}

/// The attention dot's colour: red, as unread marks are. On macOS the menu bar draws a template
/// image in its own colour, so there only its shape shows.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows", test))]
const DOT: image::Rgba<u8> = image::Rgba([237, 66, 69, 255]);

/// Puts the attention dot in `image`'s bottom-right corner, with a clear ring around it so it
/// reads apart from the icon under it (on any panel colour, and in a one-colour template).
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows", test))]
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
    use super::{DOT, mark};

    #[test]
    fn the_attention_dot_should_sit_in_the_bottom_right_corner_apart_from_the_icon() {
        let mut image = image::RgbaImage::from_pixel(32, 32, image::Rgba([10, 20, 30, 255]));
        mark(&mut image);
        // The dot's middle, a clear ring around it, and the icon untouched elsewhere.
        assert_eq!(*image.get_pixel(25, 25), DOT);
        assert_eq!(image.get_pixel(19, 25)[3], 0);
        assert_eq!(*image.get_pixel(4, 4), image::Rgba([10, 20, 30, 255]));
    }
}
