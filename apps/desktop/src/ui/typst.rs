//! The desktop composer's Typst editor and the source of a sent Typst message.

use rune::{El, ScrollSpec, SurfaceFit, col, el, row, text, text_input};

use super::components::{ButtonKind, button, closable_dialog, dialog, labelled};
use super::theme::{Palette, font};
use crate::i18n::{t, tf};
use crate::platform::typst::RenderError;
use crate::state::{State, TypstPreview};

const DIALOG_WIDTH: f32 = 560.0;

pub fn form(s: &State, window_width: f32, p: &Palette) -> El {
    let form = &s.typst_form;
    let source = text_input(&form.source, font::BODY.mono())
        .key("typst-source")
        .on_edit(|s: &mut State| &mut s.typst_form.source)
        .on_input_change(|s: &mut State, _| s.typst_source_changed())
        .read_only(form.sending())
        .w_full()
        .wrap_anywhere()
        .min_h(114.0)
        .reveal_caret_on_focus(true)
        .placeholder(t!("typst.placeholder"), p.text_muted)
        .label(t!("typst.source"))
        .color(p.text)
        .padding(10.0);
    let editor = col()
        .key("typst-editor")
        .w_full()
        .h(136.0)
        .radius(8.0)
        .fill(p.bg)
        .border(1.0, p.divider)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(source);
    let mut content = col().w_full().gap(12.0).child(labelled(t!("typst.source"), editor, p));
    match form.preview() {
        Some(TypstPreview::Rendering(_)) => {
            content = content.child(text(t!("typst.rendering")).font(font::BODY).color(p.text_muted));
        }
        Some(TypstPreview::Ready(rendered)) => {
            let scale = (400.0 / rendered.width).min(320.0 / rendered.height).min(1.0);
            content = content.child(labelled(
                t!("typst.preview"),
                el().key("typst-image")
                    .w_full()
                    .max_w(rendered.width * scale)
                    .aspect_ratio(rendered.width / rendered.height)
                    .self_start()
                    .role("img")
                    .label(t!("typst.preview"))
                    .pixels_fit(&rendered.pixels, SurfaceFit::Fit),
                p,
            ));
        }
        Some(TypstPreview::Failed(error)) => {
            content = content.child(
                text(error_message(error))
                    .key("typst-error")
                    .w_full()
                    .font(font::BODY)
                    .color(p.danger)
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
        None => {}
    }
    let compact = window_width < DIALOG_WIDTH + 16.0;
    let padding = if compact { 8.0 } else { 16.0 };
    let send = t!("typst.send");
    let visible_send = if form.sending() {
        t!("message.sending")
    } else if compact {
        t!("composer.send")
    } else {
        send
    };
    let send_button = button(visible_send, ButtonKind::Primary, s.can_send_typst(), p)
        .px(padding)
        .key("typst-send")
        .label(send)
        .on_press(State::send_typst);
    let cancel = if form.failed() {
        button(t!("drafts.discard"), ButtonKind::Secondary, true, p)
            .key("typst-discard")
            .on_press(State::discard_failed_typst)
    } else {
        button(if form.sending() { t!("common.close") } else { t!("common.cancel") }, ButtonKind::Secondary, true, p)
            .key("typst-cancel")
            .on_press(State::close_modal)
    };
    let actions = row().w_full().min_w(0.0).gap(8.0).justify_end().children([
        cancel.px(padding),
        button(t!("typst.preview"), ButtonKind::Secondary, form.can_render(), p)
            .px(padding)
            .key("typst-preview")
            .on_press(State::preview_typst),
        if compact { send_button.help(send) } else { send_button },
    ]);
    let frame = if form.failed() { closable_dialog } else { dialog };
    frame("typst-dialog", t!("typst.title"), content, vec![actions], p).w(DIALOG_WIDTH)
}

pub fn source(source: &str, p: &Palette) -> El {
    let content = el().w_full().padding(12.0).radius(8.0).fill(p.bg).child(
        text(source.to_owned())
            .key("typst-source-code")
            .w_full()
            .font(font::BODY.mono())
            .color(p.text)
            .wrap_anywhere()
            .selectable(true),
    );
    let original = source.to_owned();
    let copy = button(t!("actions.copy_code"), ButtonKind::Secondary, true, p).key("typst-source-copy").on_press(
        move |s: &mut State, tx: &mut rune::Tx| {
            tx.copy(original.clone());
            s.notice = Some(crate::state::Notice::done(t!("typst.source_copied").to_owned()));
        },
    );
    closable_dialog("typst-source-dialog", t!("typst.source"), content, vec![copy], p).w(640.0)
}

fn error_message(error: &RenderError) -> String {
    match error {
        RenderError::Empty => t!("typst.empty").to_owned(),
        RenderError::TooLong => t!("typst.too_long").to_owned(),
        RenderError::Diagnostics(error) => tf!("typst.diagnostics", error = error),
        RenderError::MultiplePages => t!("typst.one_page").to_owned(),
        RenderError::Image | RenderError::Cancelled => t!("typst.failed").to_owned(),
    }
}
