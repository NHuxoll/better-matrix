use super::*;

#[test]
fn a_png_should_be_copied_as_it_is() {
    let png = include_bytes!("../../../../../packaging/icons/better-matrix-256.png");
    let offer = clipboard_offer(png).unwrap();
    assert_eq!(offer.formats(), ["image/png"]);
    assert_eq!(offer.resolve("image/png").as_deref(), Some(&png[..]));
}

fn jpeg() -> Vec<u8> {
    let mut jpeg = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2).write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
    jpeg.into_inner()
}

#[test]
fn a_jpeg_should_be_offered_as_itself_before_its_png() {
    let jpeg = jpeg();
    let offer = clipboard_offer(&jpeg).unwrap();
    assert_eq!(offer.formats(), ["image/jpeg", "image/png"]);
    assert_eq!(offer.resolve("image/jpeg"), Some(jpeg));
}

#[test]
fn a_jpegs_png_should_keep_its_dimensions() {
    let png = clipboard_offer(&jpeg()).unwrap().resolve("image/png").unwrap();
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (3, 2));
}

#[test]
fn invalid_image_bytes_should_fail_to_copy() {
    assert!(clipboard_offer(b"not an image").is_err());
}

#[test]
fn opening_attachments_should_keep_their_paths_inside_scratch() {
    let shell = Shell::headless();
    for name in ["../../photo.png", "C:\\users\\photo.png", "/photo.png"] {
        let path = shell.attachment_path(name);
        assert_eq!(path.parent(), Some(shell.scratch()));
        assert!(path.file_name().unwrap().to_str().unwrap().ends_with("-photo.png"));
    }
}

#[test]
fn files_with_the_same_name_should_have_separate_open_paths() {
    let shell = Shell::headless();
    assert_ne!(shell.attachment_path("photo.png"), shell.attachment_path("photo.png"));
}

#[test]
fn attachment_open_paths_should_replace_characters_windows_cannot_save() {
    let path = Shell::headless().attachment_path("Screenshot 12:30?.png ");
    assert!(path.file_name().unwrap().to_str().unwrap().ends_with("-Screenshot 12_30_.png"));
}
