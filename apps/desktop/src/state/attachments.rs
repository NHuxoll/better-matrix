//! Actions on an attachment, independent of the timeline or preview that shows it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use matrix_core::{
    AccountId, Attachment, AttachmentKind, Command, EngineHandle, Event, MediaRef, MediaSize, RequestId,
};
use rune::{DragItem, PromisedFile, Tx};

use super::{ImageStatus, PreviewContent, Purpose, State};
use crate::i18n::{t, tf};

/// Documents, media and archives the system may view; programs and unknown formats are downloaded instead.
pub fn can_open_attachment(file: &Attachment) -> bool {
    if file.media.is_none() {
        return false;
    }
    let name = file.name.trim_end_matches(['.', ' ']);
    let Some(extension) = std::path::Path::new(name).extension().and_then(|extension| extension.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "pdf"
            | "txt"
            | "md"
            | "rtf"
            | "csv"
            | "tsv"
            | "doc"
            | "docx"
            | "odt"
            | "xls"
            | "xlsx"
            | "ods"
            | "ppt"
            | "pptx"
            | "odp"
            | "pages"
            | "numbers"
            | "key"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "ico"
            | "svg"
            | "avif"
            | "heic"
            | "heif"
            | "tif"
            | "tiff"
            | "mp4"
            | "m4v"
            | "mov"
            | "mkv"
            | "webm"
            | "avi"
            | "mpg"
            | "mpeg"
            | "mp3"
            | "m4a"
            | "aac"
            | "ogg"
            | "oga"
            | "opus"
            | "wav"
            | "flac"
            | "zip"
            | "7z"
            | "tar"
            | "gz"
            | "bz2"
            | "xz"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentAction {
    CopyImage,
    Download,
    Open,
    /// Shows the file the user downloaded selected in the system's file manager.
    Reveal,
}

impl State {
    /// The download of `media` was saved at `path`: its menus offer to show it there.
    pub fn download_saved(&mut self, media: MediaRef, path: PathBuf) {
        self.downloads.insert(media, path);
    }

    /// The files asked to be opened or shown in their folder (headless shells keep them).
    #[cfg(test)]
    pub fn shell_path_requests(&self) -> Vec<rune::PathRequest> {
        self.shell.path_requests()
    }

    /// Where the user downloaded `file` this run, if they did: its menu offers to show it there.
    pub fn downloaded(&self, file: &Attachment) -> Option<&std::path::Path> {
        file.media.as_ref().and_then(|media| self.downloads.get(media)).map(PathBuf::as_path)
    }

    /// Acts on a file from its message in `room_id`: nothing while its media is held back there
    /// (ADR 0011), as the menu doesn't offer it then.
    pub fn act_on_message_attachment(
        &mut self,
        account: &AccountId,
        room_id: &str,
        event_id: &str,
        file: &Attachment,
        action: AttachmentAction,
        tx: &mut Tx,
    ) {
        let held = self.accounts.get(account).is_some_and(|data| {
            data.hides_listed_media(room_id, event_id, file, &self.revealed_media)
                || data.ignores_sender_of(room_id, event_id)
        });
        if held {
            self.popover = None;
            return;
        }
        self.act_on_attachment(account.clone(), file, action, tx);
    }

    pub fn act_on_attachment(&mut self, account: AccountId, file: &Attachment, action: AttachmentAction, tx: &mut Tx) {
        self.popover = None;
        // What the preview holds back can't be saved, copied or opened either (ADR 0011).
        // Nor what someone the user ignores sent.
        if (self.preview_held() || self.preview_item_ignored())
            && self.preview.as_ref().is_some_and(|preview| preview.attachment == *file)
        {
            return;
        }
        let Some(media) = file.media.clone() else { return };
        match action {
            AttachmentAction::CopyImage if file.kind == AttachmentKind::Image => {
                if let Some(preview) = self.preview.as_ref().filter(|p| p.account == account && p.attachment == *file)
                    && let PreviewContent::Image { status: ImageStatus::Ready(image), .. } = &preview.content
                {
                    tx.copy_image_then(image, |s: &mut State, result, _| {
                        let error = match result {
                            Ok(()) | Err(rune::CopyImageError::Superseded) => return,
                            Err(rune::CopyImageError::TooLarge) => t!("attachment.copy_too_large").to_owned(),
                            Err(error) => error.to_string(),
                        };
                        s.notice = Some(super::Notice::problem(tf!("notice.copy_image", error = error)));
                    });
                } else {
                    self.dispatch(
                        Command::FetchMedia { account, media, size: MediaSize::Original },
                        Purpose::CopyImage,
                    );
                }
            }
            AttachmentAction::CopyImage => {}
            AttachmentAction::Download => self.download(account, media, &file.name, tx),
            AttachmentAction::Open if can_open_attachment(file) => {
                let path = self.shell.attachment_path(&file.name);
                self.dispatch(Command::SaveMedia { account, media, path: path.clone() }, Purpose::OpenFile(path));
            }
            AttachmentAction::Open => {}
            AttachmentAction::Reveal => {
                let revealed = self.downloads.get(&media).map(|path| self.shell.reveal_path(path));
                if let Some(Err(error)) = revealed {
                    self.notice = Some(super::Notice::problem(tf!("notice.reveal_attachment", error = error)));
                }
            }
        }
    }
}

/// The engine's saves that a drop into another app waits for: dragging an attachment out
/// promises its file, and the promise is kept only once the drop lands, by the engine saving
/// the original where the other app asked. The promise waits off the UI thread (on Windows,
/// for an app that can't take a file late, on it), so its answer is taken from the engine's
/// events before they reach the UI ([`MediaDrops::claim`]) and never waits on the UI thread.
#[derive(Clone, Debug, Default)]
pub struct MediaDrops(Arc<Mutex<HashMap<RequestId, Saved>>>);

/// Where the engine's answer to a drop's save goes: the drop waiting for it.
type Saved = mpsc::Sender<Result<(), String>>;

impl MediaDrops {
    /// Asks `engine` to save `media` to `path` as `account` sees it, and waits for it.
    pub fn save(
        &self,
        engine: &EngineHandle,
        account: AccountId,
        media: MediaRef,
        path: std::path::PathBuf,
    ) -> std::io::Result<()> {
        let (done, saved) = mpsc::channel();
        {
            // Held while sending, so the answer can't be claimed before it is waited for.
            let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let request = engine.send(Command::SaveMedia { account, media, path });
            waiting.insert(request, done);
        }
        saved.recv().map_err(|_| std::io::Error::other(t!("attachment.drop_stopped")))?.map_err(std::io::Error::other)
    }

    /// Takes the answer to a drop's save; any other event is handed back, for the UI.
    pub fn claim(&self, event: Event) -> Option<Event> {
        let Event::Finished { request, result } = &event else { return Some(event) };
        let done = self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(request);
        match done {
            Some(done) => {
                // The drop may have given up waiting: nothing is left to tell.
                let _ = done.send(result.clone());
                None
            }
            None => Some(event),
        }
    }
}

impl State {
    /// What dragging `file` out of the app carries: a promise of the file, under its own name,
    /// saved by `account` once the drop lands. `None` (the press stays a press) without media,
    /// or when the preview holds it back or shows what someone ignored sent (ADR 0011).
    pub fn drag_attachment(&self, account: &AccountId, file: &Attachment) -> Option<DragItem> {
        if (self.preview_held() || self.preview_item_ignored())
            && self.preview.as_ref().is_some_and(|preview| preview.attachment == *file)
        {
            return None;
        }
        let media = file.media.clone()?;
        let (engine, drops, account) = (self.engine.clone(), self.media_drops.clone(), account.clone());
        let mut promise =
            PromisedFile::new(&file.name, move |path| drops.save(&engine, account, media, path.to_owned()))
                .on_error(self.shell.drop_failed());
        if let Some(size) = file.size {
            promise = promise.size_hint(size);
        }
        Some(DragItem::new().promised_file(promise))
    }
}

#[cfg(test)]
mod tests;
