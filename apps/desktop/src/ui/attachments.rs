//! File actions shared by message menus and the full-size attachment preview.

use matrix_core::{AccountId, Attachment, AttachmentKind};
use rune::{El, col};

use super::components::{Tone, at_point, menu_action, modal_popover, popover_panel};
use super::{icons, theme::Palette};
use crate::i18n::t;
use crate::state::{AttachmentAction, State, can_open_attachment};

/// `message`: the room and event the file was sent in, when offered from its message; the
/// actions then refuse while its media is held back (ADR 0011). `downloaded`: the user saved the
/// file this run, so it can be shown in its folder.
pub fn actions(
    account: &AccountId,
    file: &Attachment,
    message: Option<(&str, &str)>,
    downloaded: bool,
    p: &Palette,
) -> Vec<El> {
    if file.media.is_none() {
        return Vec::new();
    }
    let mut actions =
        vec![(AttachmentAction::Download, &icons::DOWNLOAD, t!("preview.download"), "attachment-download")];
    if downloaded {
        actions.push((AttachmentAction::Reveal, &icons::FOLDER, t!("attachment.reveal"), "attachment-reveal"));
    }
    if can_open_attachment(file) {
        actions.insert(0, (AttachmentAction::Open, &icons::EXTERNAL, t!("attachment.open"), "attachment-open"));
    }
    if file.kind == AttachmentKind::Image {
        actions.insert(
            0,
            (AttachmentAction::CopyImage, &icons::COPY, t!("attachment.copy_image"), "attachment-copy-image"),
        );
    }
    actions
        .into_iter()
        .map(|(action, glyph, label, key)| {
            let (account, file) = (account.clone(), file.clone());
            let message = message.map(|(room_id, event_id)| (room_id.to_owned(), event_id.to_owned()));
            menu_action(glyph, label, Tone::Normal, p).key(key).on_press(move |s: &mut State, tx: &mut rune::Tx| {
                match &message {
                    Some((room_id, event_id)) => {
                        s.act_on_message_attachment(&account, room_id, event_id, &file, action, tx)
                    }
                    None => s.act_on_attachment(account.clone(), &file, action, tx),
                }
            })
        })
        .collect()
}

pub fn menu(
    account: &AccountId,
    file: &Attachment,
    downloaded: bool,
    at: (i32, i32),
    window: [f32; 2],
    p: &Palette,
) -> [El; 2] {
    const WIDTH: f32 = 260.0;
    let menu = modal_popover(col().key("attachment-menu").role("menu").focus_group())
        .child(popover_panel(p).w(WIDTH).children(actions(account, file, None, downloaded, p)));
    at_point(menu, "attachment-menu", at, WIDTH, window)
}
