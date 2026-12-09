//! The view: one function from [`State`] to elements, composed from the screens below, which
//! are composed from [`components`]. Popovers draw last, at the root, over everything.

mod account_dialogs;
mod account_menu;
mod admin;
mod attachments;
mod backdrop;
mod call;
mod components;
mod composer;
mod confirm;
mod developer;
mod drafts;
mod edit_history;
mod emoji;
mod icons;
mod info;
mod link;
mod location;
mod members;
mod message_actions;
mod message_text;
mod overview;
mod pack_manager;
mod panes;
mod people;
mod poll;
mod preview;
mod qr;
mod rail;
mod readers;
mod room;
mod room_discovery;
mod room_menu;
mod safety;
mod saved;
mod schedule;
mod search;
mod security;
mod settings;
mod share;
mod sidebar;
mod sign_in;
mod stickers;
mod suggestions;
mod theme;
mod themes;
mod thread;
mod timeline;
mod typst;
mod widgets;

#[cfg(test)]
mod tests;

use crate::i18n::t;
use rune::{Color, Cx, El, col, el, row, text};

use crate::state::{EmojiFor, Modal, Pane, Popover, Screen, Shortcut, SidePanel, State, SystemLook, WidgetPrompt};
use theme::{Palette, font};

const UNVERIFIED_BAR: &str = "unverified-bar";

/// What the system asks of the app's look, as the window reports it.
fn system_look(cx: &Cx<State>) -> SystemLook {
    // Where the system has no accent of its own, Rune reports macOS's default blue: the
    // Default theme keeps its own then.
    let fallback = rune::SystemAccent::DEFAULT.accent(cx.system_dark());
    let accent = cx.accent();
    let own = [accent.r - fallback.r, accent.g - fallback.g, accent.b - fallback.b].iter().any(|d| d.abs() > 0.01);
    SystemLook {
        accent: own.then_some(accent),
        more_contrast: cx.system_increased_contrast(),
        text_scale: cx.system_text_scale(),
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let look = system_look(cx);
    // The interface size the user picked, on top of the system's text size.
    cx.zoom(s.settings.zoom.factor() * look.text_scale);
    // A popover the keyboard opens takes focus, and gives it back to its trigger when it closes
    // (`components::popover`).
    cx.focus_into_popovers();
    // What the state's own animations (the backdrop) read when they step.
    s.reduced_motion.set(cx.is_reduced_motion());
    let p = Palette::new(&s.theme_colors(cx.system_dark(), &look));
    let account = s.active_account();
    // A room window (ADR 0005) shows its room alone: no rail, top bar or sidebar.
    let room_window = s.in_room_window();
    let (modal, preview) = (s.modal_here(), s.preview_here());
    let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
    let right = account.and_then(|account| {
        s.active_room_id().and_then(|id| account.room(id))?;
        if s.side.is_some() { Some(Pane::SidePanel) } else { s.active_thread().map(|_| Pane::Thread) }
    });
    let layout = s.panes.layout(
        window[0] - if s.accounts.is_empty() || room_window { 0.0 } else { rail::WIDTH },
        !room_window && !s.call_here().is_some_and(|call| call.hide_sidebar),
        right,
    );
    let content = match (s.screen(), account) {
        // Its room gone, the window closes: nothing shows meanwhile.
        (Screen::Chat, Some(account)) if room_window => match s.active_room_id().and_then(|id| account.room(id)) {
            Some(_) => room::room_pane(s, account, &p, cx, &layout),
            None => el().grow(1.0).h_full(),
        },
        (Screen::Chat, Some(account)) => row()
            .grow(1.0)
            .h_full()
            .min_w(0.0)
            .children(
                layout.sidebar.map(|size| panes::resizable(sidebar::sidebar(s, account, &p), Pane::Sidebar, size, &p)),
            )
            .child(room::room_pane(s, account, &p, cx, &layout)),
        (Screen::Chat, None) => room::empty_state(t!("room.pick_account"), &p),
        (Screen::SignIn, _) => {
            let front = sign_in::sign_in(s, &p);
            backdrop::behind(s, front, p.dark, &p)
        }
        (Screen::Restoring, _) => backdrop::behind(s, restoring(&p), p.dark, &p),
    };
    let mut body = row().w_full().grow(1.0).min_h(0.0);
    if !s.accounts.is_empty() && !room_window {
        body = body.child(rail::rail(s, account, &p));
    }
    let mut base = col().w_full().h_full().fill(p.bg);

    let unverified = s.screen() == Screen::Chat
        && !room_window
        && account.and_then(|a| a.security).is_some_and(|security| !security.session_verified);
    if let (Screen::Chat, Some(account), false) = (s.screen(), account, room_window) {
        base = base.child(people::top_bar(s, account, &p, cx.chrome_insets()));
    }
    if unverified {
        base = base.child(unverified_bar(&p));
    }
    let banner_height = if unverified { cx.layout_size(UNVERIFIED_BAR).map_or(0.0, |size| size[1]) } else { 0.0 };
    let mut root = el().key("root").w_full().h_full().child(base.child(body.child(content)));
    // The keymap's shortcuts, wherever focus is: bubbled up from it to here.
    for shortcut in Shortcut::ALL {
        root = root.on_action_id(shortcut.id(), move |s: &mut State, _| s.shortcut(shortcut));
    }
    let panels = match (&s.popover, account) {
        (Some(Popover::AccountSwitcher), _) => {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            vec![account_menu::account_menu(s, window, &p)]
        }
        (Some(Popover::RoomMenu { room_id, notifications }), Some(account)) => {
            room_menu::room_menu(s, account, room_id, *notifications, &p)
        }
        (Some(Popover::Search), Some(account)) => {
            let [width, height] = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            let anchor = if unverified { UNVERIFIED_BAR } else { people::SEARCH_ANCHOR };
            vec![search::search_results(s, account, &p, [width, height - banner_height], anchor)]
        }
        (Some(Popover::SectionMenu(id)), Some(account)) => vec![sidebar::section_menu(s, account, id, &p)],
        (Some(Popover::NewChat), Some(account)) => vec![sidebar::new_chat_panel(s, account, &p)],
        (Some(Popover::CreateMenu), Some(account)) => vec![sidebar::create_menu(s, account, &p)],
        (Some(Popover::RoomFilter), Some(_)) => vec![sidebar::filter_menu(s, &p)],
        (Some(Popover::SpaceMenu(id)), Some(account)) => vec![rail::space_menu(account, id, &p)],
        (Some(Popover::CallDevices(kind)), _) => vec![call::device_menu(s, *kind, &p)],
        (Some(Popover::CallLayout), _) => s.call_here().map(|call| call::layout_menu(call, &p)).into_iter().collect(),
        (Some(Popover::MemberMenu { user_id, submenu }), Some(account)) => match &s.side {
            // From the person panel's More: beside it, for someone the member list may not know.
            Some(SidePanel::Person(person)) if person.id == *user_id => {
                members::menu(s, account, user_id, *submenu, members::PERSON_MORE, Some(person), &p)
            }
            _ => members::menu(s, account, user_id, *submenu, &format!("member-{user_id}"), None, &p),
        },
        (Some(Popover::MessagePeople { key, event_id, which, member, .. }), Some(account)) => {
            readers::panels(s, account, key, event_id, which, member.as_ref(), &p)
        }
        (Some(Popover::MessageMenu { key, event_id, at }), _) => {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            message_actions::menu(s, key, event_id, *at, window, &p)
        }
        (Some(Popover::Emoji(chosen_for)), _) => {
            let anchor = match chosen_for {
                // Beside its message's React, or its More when a bubble's toolbar had no room.
                EmojiFor::Reaction { key, event_id } => {
                    let prefix = if key.thread.is_some() { "thread-" } else { "" };
                    let react = format!("{prefix}react-{event_id}");
                    if cx.layout_size(&react).is_some() { react } else { format!("{prefix}more-{event_id}") }
                }
                EmojiFor::Composer(target) => composer::emoji_button(*target),
                // In the account menu's place: the menu closes while the picker is open.
                EmojiFor::StatusMessage => rail::ACCOUNT_BUTTON.to_owned(),
            };
            vec![emoji::picker(s, chosen_for, anchor, &p)]
        }
        (Some(Popover::Stickers(target)), _) => vec![stickers::picker(s, *target, &p)],
        (Some(Popover::Schedule(target)), _) => vec![schedule::menu(*target, &p)],
        (Some(Popover::Scheduled), _) if !s.scheduled_here().is_empty() => vec![schedule::list(s, &p)],
        (Some(Popover::Update), _) => rail::update_panel(s, &p).into_iter().collect(),
        (Some(Popover::VideoOptions), _) => vec![call::video_options_menu(s, &p)],
        (Some(Popover::Share { shared, anchor }), _) => vec![share::menu(shared, anchor, &p)],
        (Some(Popover::WidgetsMenu), Some(account)) => s
            .active_room_id()
            .and_then(|room_id| account.room(room_id))
            .map(|room| developer::widgets_menu(account, room, &p))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    // A select's list and the saved messages' filter menu belong to their dialogs, so they go
    // over the modal, below.
    let select = match (&s.popover, modal) {
        (Some(Popover::Select(of)), _) => Some(components::modal_popover(settings::select_options(s, of, &p))),
        (_, Some(Modal::Saved(list))) if list.filters_open => {
            saved::filters(s, list, cx.layout_size("root").unwrap_or([1200.0, 760.0]), &p)
        }
        _ => None,
    };
    // What a composer suggests for the word being typed sits over it; the field keeps the keys.
    root = root.children(suggestions::lists(s, &p));
    if !panels.is_empty() {
        let backdrop = if s.popover == Some(Popover::Search) {
            // Keep the top bar and the unverified-session banner clickable above the backdrop.
            let height = cx.layout_size("root").unwrap_or([1200.0, 760.0])[1];
            let top = banner_height + people::TOP_BAR_HEIGHT;
            scrim().absolute(0.0, top).h((height - top).max(0.0))
        } else {
            scrim()
        };
        root = root.child(backdrop).children(panels);
    }
    let dialog = match modal {
        Some(Modal::SignIn) => {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            Some(sign_in::dialog(s, window, p.dark, &p))
        }
        Some(Modal::Settings(section)) => {
            // The window's size, from the root's last layout; a guess until the first one.
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            Some(settings::settings(s, *section, window, &look, &p))
        }
        Some(Modal::Theme(editor)) => Some(themes::editor(s, editor, &p)),
        Some(Modal::Confirm(action)) => Some(confirm::confirm(action, &p)),
        Some(Modal::Report(form)) => Some(safety::report(form, &p)),
        Some(Modal::Source(view)) => Some(developer::source(view, &p)),
        Some(Modal::WidgetPrompt(_)) => s.widget_prompt().map(|prompt| match prompt {
            WidgetPrompt::Permissions(asked) => widgets::permissions(asked, &p),
            prompt @ WidgetPrompt::Access { access, .. } => widgets::access(prompt.key(), access, &p),
            terms @ WidgetPrompt::Terms { policies, .. } => widgets::terms(terms.key(), policies, &p),
        }),
        Some(Modal::Forward { .. } | Modal::Translate(_)) => message_actions::dialog(s, &p),
        Some(Modal::Saved(list)) => {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            s.accounts.get(&list.account).map(|account| saved::saved(s, list, account, window, &p))
        }
        Some(Modal::Poll) => Some(poll::form(s, &p)),
        Some(Modal::Typst) => {
            let [width, _] = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            Some(typst::form(s, width, &p))
        }
        Some(Modal::TypstSource(source)) => Some(typst::source(source, &p)),
        Some(Modal::ShareCode { shared, address, code }) => Some(share::code_dialog(shared, address, code, &p)),
        Some(Modal::LocationMap(viewer)) => {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            Some(location::viewer(s, viewer, window, &p))
        }
        Some(Modal::Location) => Some(location::dialog_for(s, &p)),
        Some(Modal::Packs) => pack_manager::dialog_for(s, &p),
        Some(Modal::EditHistory(history)) => Some(edit_history::dialog_for(s, history, &p)),
        Some(Modal::Link(dialog)) => Some(link::link_dialog(s, dialog, &p)),
        Some(Modal::Invite { room_id, invited, .. }) => {
            account.map(|account| people::invite_dialog(s, account, room_id, invited, &p))
        }
        Some(Modal::Invitation { account, room_id }) => room_discovery::invitation(s, account, room_id, &p),
        Some(Modal::PublicRooms { account, space }) => Some(room_discovery::public_rooms(s, account, space, &p)),
        Some(
            other @ (Modal::RoomForm { .. }
            | Modal::RoomSettings(_)
            | Modal::SpaceRooms { .. }
            | Modal::LeaveSpace { .. }
            | Modal::MemberLevel { .. }),
        ) => {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            admin::dialog_for(s, other, window, &p)
        }
        Some(other) => security::dialog_for(other, &p),
        None => None,
    };
    // The top right corner: a notice (it goes by itself), then the calls ringing, one under the
    // other so neither hides the other. It belongs to the topmost layer over the window (the
    // preview, a dialog, or the window itself), so it stays in reach while a dialog holds the
    // pointer, and paints over that layer's menus.
    let notice = s.notice.as_ref().filter(|_| s.notice_here()).map(|notice| toast(notice, &p));
    let rings = if room_window { None } else { call::rings(s, &p) };
    let corner = (notice.is_some() || rings.is_some()).then(|| {
        col()
            .key("corner")
            .pin(None, Some(56.0 + banner_height), Some(20.0), None)
            .gap(12.0)
            .items_end()
            .raise()
            .children(notice)
            .children(rings)
    });
    // The preview goes over everything, dialogs included.
    let preview = preview.map(|preview| {
        let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
        preview::preview(s, preview, window, &p)
    });
    let (mut corner, dialog_corner) = match (&preview, &dialog) {
        (None, Some(_)) => (None, corner),
        _ => (corner, None),
    };
    if let Some(dialog) = dialog {
        // A dialog stays inside the window, its content scrolling when the window is short.
        let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
        // The theme editor opens over the themes it is made among, dimmed under it.
        // Inert: Tab and presses stay in the editor, so nothing under it can close it.
        // Its delete confirmation too, which goes back to it.
        let editing = matches!(modal, Some(Modal::Theme(_)));
        let deleting = matches!(modal, Some(Modal::Confirm(crate::state::Confirm::DeleteTheme { .. })));
        let behind = (editing || deleting).then(|| {
            el().absolute(0.0, 0.0).w_full().h_full().center().inert().a11y_hidden().child(settings::settings(
                s,
                crate::state::SettingsSection::Appearance,
                window,
                &look,
                &p,
            ))
        });
        root = root.child(
            el().key("modal-layer")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .modal(false, State::close_modal)
                .children(behind)
                // A stray press beside the theme editor would lose a theme half made: only its
                // own Cancel, close button and Escape close it.
                .child(settings::backdrop(!editing))
                // A press inside the dialog that nothing in it takes stays there, rather than
                // reaching the backdrop behind and closing it.
                .child(
                    dialog
                        .max_w((window[0] - 16.0).max(280.0))
                        .max_h((window[1] - 48.0).max(200.0))
                        .on_press(|_: &mut State| {}),
                )
                .children(dialog_corner),
        );
    }
    if let Some(select) = select {
        root = root.child(scrim()).child(select);
    }
    if let Some(preview) = preview {
        root = root.child(preview.children(corner.take()));
        if let (Some(Popover::AttachmentMenu { at }), Some(preview)) = (&s.popover, s.preview_here())
            && !s.preview_held()
        {
            let window = cx.layout_size("root").unwrap_or([1200.0, 760.0]);
            let downloaded = s.downloaded(&preview.attachment).is_some();
            root = root.children(attachments::menu(&preview.account, &preview.attachment, downloaded, *at, window, &p));
        }
    }
    root = root.children(corner);
    if let (Some(drag), Some(account)) = (&s.dragging, account) {
        root = root.child(sidebar::drag_ghost(s, drag, account, &p));
    }
    root
}

/// The launch screen while saved accounts are signed back in.
fn restoring(p: &Palette) -> El {
    col()
        .key("restoring")
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .child(rune::icon(&icons::LOGO, 72.0).color(p.text))
        .child(text(t!("restoring.title")).font(font::HEADER).color(p.text))
        .child(text(t!("restoring.hint")).font(font::BODY).color(p.text_muted))
}

/// A transparent layer under a popover: a press outside the popover, or a right click (on the
/// reaction whose list is open, say), closes it, and so does Escape wherever focus is (Rune's
/// [`El::on_escape`]: a dialog's own Escape comes first, and a held Escape closes only one layer).
fn scrim() -> El {
    el().key("scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(Color::TRANSPARENT)
        .on_press(State::close_popover)
        .on_secondary_press(|s: &mut State, _, _| s.close_popover())
        .on_escape(|s: &mut State, _: &mut rune::Tx| s.close_popover())
}

/// Nudges the user to verify this session, which can't read earlier encrypted messages until
/// then.
fn unverified_bar(p: &Palette) -> El {
    row()
        .key(UNVERIFIED_BAR)
        .w_full()
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .center_y()
        .fill(p.warning.alpha(0.18))
        .child(rune::icon(&icons::LOCK, 16.0).color(p.warning))
        .child(text(t!("account.banner")).font(font::BODY).color(p.text).grow(1.0).wrap())
        .child(
            text(t!("account.banner_action"))
                .key("unverified-verify")
                .font(font::BODY_STRONG)
                .color(p.accent)
                .role("button")
                .cursor(rune::Cursor::Pointer)
                .on_press(State::open_account_settings),
        )
}

/// A message at the window's top right, under the search bar: what went wrong (or worked), and a
/// way to close it. Rune's headless toast makes it a live region (an alert for a problem, a
/// status otherwise) and tells the state while the pointer is over it, which holds its time.
fn toast(notice: &crate::state::Notice, p: &Palette) -> El {
    use crate::state::NoticeKind;
    let (glyph, color) = match notice.kind {
        NoticeKind::Problem => (&icons::ALERT, p.danger),
        NoticeKind::Info => (&icons::INFO, p.accent),
        NoticeKind::Done => (&icons::CHECK, p.success),
    };
    let surface = row()
        .max_w(420.0)
        .pl(14.0)
        .pr(6.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .fill(p.surface)
        .border(1.0, p.divider)
        .shadow(4.0, 24.0, Color::BLACK.alpha(0.35))
        .child(rune::icon(glyph, 18.0).color(color))
        .child(text(notice.message.clone()).font(font::BODY).color(p.text).shrink().wrap())
        .child(
            components::icon_button(&icons::CLOSE, t!("common.dismiss"), false, p.text_muted, p)
                .key("dismiss-notice")
                .on_press(State::dismiss_notice),
        );
    let toast = match notice.kind {
        NoticeKind::Problem => rune_kit::headless::Toast::alert("notice"),
        NoticeKind::Info | NoticeKind::Done => rune_kit::headless::Toast::new("notice"),
    };
    toast.content(surface).on_hover_change(|s: &mut State, over, tx| s.hover_notice(over, tx)).build()
}
