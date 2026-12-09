//! Sharing a person or a room: the address under their name that copies itself, the share menu
//! (copy the link, copy the address, show the QR code) and the QR code's dialog.

use rune::{Align, El, Side, col, icon, row, text};

use super::components::{ButtonKind, Tone, button, closable_dialog, menu_action, popover_panel};
use super::icons;
use super::qr::qr_code;
use super::theme::{Palette, font};
use crate::i18n::t;
use crate::state::{ShareCopy, Shared, State};

/// How big the QR code is drawn: big enough for a phone to read across a desk.
const CODE_SIDE: f32 = 220.0;

/// `address` (a Matrix ID, a room's alias or ID) small under a name: pressing it copies it.
/// `locked` marks a room only those invited may join.
pub fn address_chip(key: &str, shared: &Shared, address: &str, locked: bool, p: &Palette) -> El {
    let what = match shared {
        Shared::Person(_) => t!("share.copy_id"),
        Shared::Room(_) => t!("share.copy_address"),
    };
    let copied = shared.clone();
    row()
        .key(key.to_owned())
        .min_w(0.0)
        .px(8.0)
        .py(3.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover(p.hover.alpha(p.hover.a * 2.0))
        .role("button")
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .label(format!("{what}: {address}"))
        .help(what.to_owned())
        .children(locked.then(|| icon(&icons::LOCK, 13.0).color(p.text_muted)))
        .child(
            text(address.to_owned())
                .key(format!("{key}-text"))
                .font(font::META.mono())
                .color(p.text_muted)
                .shrink()
                .min_w(0.0)
                .wrap_anywhere(),
        )
        .child(icon(&icons::COPY, 13.0).color(p.text_muted))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.copy_shared(&copied, ShareCopy::Address, tx))
}

/// The share menu below the element keyed `anchor`.
pub fn menu(shared: &Shared, anchor: &str, p: &Palette) -> El {
    let (link, address) = match shared {
        Shared::Person(_) => (t!("share.copy_profile_link"), t!("share.copy_id")),
        Shared::Room(_) => (t!("share.copy_room_link"), t!("share.copy_address")),
    };
    let (by_link, by_address, by_code) = (shared.clone(), shared.clone(), shared.clone());
    let panel = popover_panel(p)
        .w(240.0)
        .key("share-menu")
        .child(
            menu_action(&icons::LINK, link, Tone::Normal, p)
                .key("share-copy-link")
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.copy_shared(&by_link, ShareCopy::Link, tx)),
        )
        .child(
            menu_action(&icons::COPY, address, Tone::Normal, p)
                .key("share-copy-address")
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.copy_shared(&by_address, ShareCopy::Address, tx)),
        )
        .child(
            menu_action(&icons::QR, t!("share.show_code"), Tone::Normal, p)
                .key("share-show-code")
                .on_press(move |s: &mut State| s.show_share_code(&by_code)),
        );
    super::components::popover(panel, anchor.to_owned(), Side::Bottom, Align::End, 6.0)
}

/// The link as a QR code for a phone to scan, the address under it, and a button copying the link.
pub fn code_dialog(shared: &Shared, address: &str, code: &matrix_core::QrImage, p: &Palette) -> El {
    let content = col()
        .w_full()
        .gap(14.0)
        .items_center()
        .child(text(t!("share.code_hint")).font(font::BODY).color(p.text_muted).wrap().w_full())
        .child(qr_code("share-code-image", code, CODE_SIDE))
        .child(
            text(address.to_owned())
                .key("share-code-address")
                .font(font::META.mono())
                .color(p.text)
                .wrap_anywhere()
                .selectable(true),
        );
    let copied = shared.clone();
    let copy = button(t!("share.copy_link"), ButtonKind::Secondary, true, p)
        .key("share-code-copy")
        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.copy_shared(&copied, ShareCopy::Link, tx));
    closable_dialog("share-code", t!("share.code_title"), content, vec![copy], p).w(380.0)
}
