//! The macOS app bundle and the permalinks the app is launched with
//! (`better-matrix matrix:r/rust:matrix.org`, as the desktop entry or Windows registry starts it).
//!
//! Rune keeps one process per app (`rune::single_instance`) and hands a later launch's arguments
//! to the running one. Links shaped `scheme://…` (`https://matrix.to/#/…`) reach
//! `App::on_open_url`; an opaque `matrix:r/…` URI isn't a link to Rune, so the running process
//! picks it out of the launch's raw arguments (`App::on_open_args`, [`links`]). A launch that
//! becomes the running process reads its own. macOS hands every link to `on_open_url` and never
//! starts a second process.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use matrix_core::Permalink;

/// The macOS app bundle containing `executable`, if it was launched from one.
pub fn app_bundle(executable: &Path) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && bundle.extension()? == "app")
        .then(|| bundle.to_path_buf())
}

/// The permalinks among `args` that Rune doesn't pass on by itself, each once.
pub fn links<A: AsRef<OsStr>>(args: impl IntoIterator<Item = A>) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for arg in args {
        // A permalink is text: an argument that isn't UTF-8 is none.
        let Some(arg) = arg.as_ref().to_str() else { continue };
        if Permalink::is_permalink(arg) && !rune_passes_on(arg) && !links.iter().any(|link| link == arg) {
            links.push(arg.to_owned());
        }
    }
    links
}

/// Whether Rune takes `arg` for a link (`scheme://…`, a scheme of two or more letters, digits,
/// `+`, `-` or `.`, starting with a letter) and gives it to `App::on_open_url` itself.
fn rune_passes_on(arg: &str) -> bool {
    let Some((scheme, _)) = arg.split_once("://") else { return false };
    scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opaque_matrix_uri_should_be_picked_out() {
        assert_eq!(links(["matrix:r/rust:matrix.org"]), ["matrix:r/rust:matrix.org"]);
    }

    #[test]
    fn a_matrix_to_link_should_be_left_to_rune() {
        assert!(links(["https://matrix.to/#/#rust:matrix.org"]).is_empty());
    }

    #[test]
    fn arguments_that_are_not_permalinks_should_be_ignored() {
        assert!(links(["--snap", "shot.png", "matrix:nothing"]).is_empty());
    }

    #[test]
    fn the_same_link_given_twice_should_be_picked_out_once() {
        assert_eq!(links(["matrix:u/grace:example.org", "matrix:u/grace:example.org"]), ["matrix:u/grace:example.org"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_argument_that_is_not_utf8_should_be_skipped() {
        use std::os::unix::ffi::OsStrExt;
        let raw = OsStr::from_bytes(b"matrix:r/\xff:example.org");
        assert_eq!(links([raw, OsStr::new("matrix:r/a:example.org")]), ["matrix:r/a:example.org"]);
    }
}
