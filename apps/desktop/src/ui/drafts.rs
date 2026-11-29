//! The Drafts page, opened from the top of the sidebar like Slack's: every message the user
//! started on this account and hasn't sent, the one written last first. A row opens its room (and
//! thread) with the draft back in the composer; its bin throws the draft away.

use matrix_core::{KeptDraft, RoomKind, RoomSummary};
use rune::{El, ScrollSpec, col, el, icon, row, text};

use super::components::{icon_button, media_avatar, when};
use super::icons;
use super::overview::room_mark;
use super::theme::{Palette, font};
use crate::i18n::{t, tf};
use crate::state::{AccountData, State};

/// The drafts this page lists: those of rooms the account is still in.
pub fn listed(account: &AccountData) -> impl Iterator<Item = (&KeptDraft, &RoomSummary)> {
    account.drafts.all().iter().filter_map(|draft| Some((draft, account.room(&draft.key.room_id)?)))
}

pub fn drafts_page(s: &State, account: &AccountData, p: &Palette) -> El {
    let header = row()
        .key("drafts-header")
        .w_full()
        .h(super::theme::HEADER_HEIGHT)
        .px(20.0)
        .gap(10.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.divider)
        .child(icon(&icons::PENCIL, 18.0).color(p.text_muted))
        .child(text(t!("drafts.title")).font(font::HEADER).color(p.text).truncate());
    let rows: Vec<El> = listed(account).map(|(draft, room)| draft_row(s, draft, room, p)).collect();
    let mut list = col().key("drafts-list").w_full().max_w(880.0).padding(24.0).gap(8.0);
    if rows.is_empty() {
        list = list.child(
            col()
                .key("drafts-empty")
                .w_full()
                .py(48.0)
                .gap(8.0)
                .items_center()
                .child(icon(&icons::PENCIL, 28.0).color(p.text_muted))
                .child(text(t!("drafts.empty")).font(font::BODY_STRONG).color(p.text))
                .child(text(t!("drafts.empty_hint")).font(font::META).color(p.text_muted).wrap()),
        );
    }
    list = list.children(rows);
    col().key("drafts").grow(1.0).h_full().min_w(0.0).fill(p.bg).child(header).child(
        col()
            .key("drafts-body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .scroll(ScrollSpec { stick_bottom: false })
            .child(list),
    )
}

/// Where a draft is being written, what it says so far and when it was last written.
fn draft_row(s: &State, draft: &KeptDraft, room: &RoomSummary, p: &Palette) -> El {
    let name = if room.note_to_self { t!("note_to_self.name").into() } else { s.settings.room_name(room) };
    let mark = match room.kind {
        _ if room.note_to_self => room_mark(icon(&icons::NOTE, 18.0).color(p.accent), p),
        RoomKind::Direct => {
            media_avatar(room.dm_users.first().unwrap_or(&room.room_id), &name, room.avatar.as_ref(), &s.media, 34.0)
        }
        RoomKind::Group if room.avatar.is_some() => {
            media_avatar(&room.room_id, &name, room.avatar.as_ref(), &s.media, 34.0)
        }
        RoomKind::Group => room_mark(text("#").font(font::HEADER).color(p.accent), p),
    };
    let place = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(text(name.clone().into_owned()).font(font::BODY_STRONG).color(p.text).shrink().truncate())
        .children(draft.key.thread.as_ref().map(|_| {
            row()
                .gap(4.0)
                .center_y()
                .child(icon(&icons::THREAD, 12.0).color(p.text_muted))
                .child(text(t!("drafts.in_thread")).font(font::META).color(p.text_muted))
        }))
        .child(el().grow(1.0))
        .child(text(when(draft.updated_ms)).font(font::META).color(p.text_muted));
    let id = draft_id(&draft.key);
    let (open, discard) = (draft.key.clone(), draft.key.clone());
    row()
        .key(format!("draft-{id}"))
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .items_start()
        .radius(10.0)
        .fill(p.surface)
        .border(1.0, p.divider)
        .hover(p.hover.alpha(p.hover.a * 2.0))
        .role("button")
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .label(tf!("drafts.open", room = name))
        .on_press_tx(crate::state::navigate(move |s| s.open_draft(&open)))
        .child(mark)
        .child(
            col().grow(1.0).min_w(0.0).gap(4.0).child(place).child(
                text(draft.draft.body.trim().to_owned()).font(font::BODY).color(p.text_muted).wrap().max_lines(3),
            ),
        )
        .child(
            icon_button(&icons::TRASH, t!("drafts.discard"), false, p.text_muted, p)
                .key(format!("draft-discard-{id}"))
                .label(tf!("drafts.discard_in", room = name))
                .help(t!("drafts.discard"))
                .on_press(move |s: &mut State| s.ask_to_discard_draft(&discard)),
        )
}

/// A stable ID for a draft's row: its room, and its thread's root.
fn draft_id(key: &matrix_core::TimelineKey) -> String {
    match &key.thread {
        Some(root) => format!("{}-{root}", key.room_id),
        None => key.room_id.clone(),
    }
}
