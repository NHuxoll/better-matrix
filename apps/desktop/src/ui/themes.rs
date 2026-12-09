//! Themes in Settings → Appearance: the colour mode, painted with the themes chosen for each
//! mode; the themes, each a light and a dark swatch to choose for that mode; and the editor for
//! the user's own.

use rune::{Color, El, ScrollSpec, col, el, icon, row, text, text_input};

use super::components::{ButtonKind, button, closable_dialog, field_input, icon_button, select_button, switch_row};
use super::icons;
use super::theme::{Palette, font};
use crate::i18n::{t, tf, tp};
use crate::state::{
    Appearance, EditMode, Popover, Role, SelectFor, State, SystemLook, ThemeEditor, ThemeField, ThemeId,
};

/// The most cards that share a row.
const COLUMNS: usize = 3;
/// The narrowest a theme card gets: its two swatches with their rings, the gap between them,
/// and its padding.
const CARD_MIN: f32 = 2.0 * (SWATCH + 12.0) + 14.0 + 28.0;
const GAP: f32 = 12.0;
const PREVIEW_HEIGHT: f32 = 118.0;
const SWATCH: f32 = 52.0;

/// The colour mode: System, Light and Dark, each a little window in the colours it shows.
pub fn color_mode(s: &State, columns: usize, look: &SystemLook, p: &Palette) -> El {
    let (light, dark) = (Palette::new(&s.mode_colors(false, look)), Palette::new(&s.mode_colors(true, look)));
    let cards = Appearance::ALL.map(|appearance| {
        let preview = match appearance {
            Appearance::System => split_preview(&light, &dark),
            Appearance::Light => preview(&light),
            Appearance::Dark => preview(&dark),
        };
        let selected = s.settings.appearance == appearance;
        col()
            .key(format!("appearance-{}", appearance.id()))
            // The chosen card's thicker border takes its width from the padding, so nothing in it
            // moves.
            .padding(if selected { 9.0 } else { 10.0 })
            .gap(10.0)
            .items_center()
            .radius(12.0)
            .fill(p.surface)
            .border(if selected { 2.0 } else { 1.0 }, if selected { p.accent } else { p.divider })
            .hover(p.hover)
            .role("radio")
            .checked(selected)
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .label(appearance.label())
            .child(preview)
            .child(
                text(appearance.label())
                    .font(if selected { font::BODY_STRONG } else { font::BODY })
                    .color(if selected { p.text } else { p.text_muted }),
            )
            .on_press(move |s: &mut State| s.set_appearance(appearance))
    });
    section(t!("theme.color_mode"), None, grid(cards.into(), columns), p)
}

/// A little window drawn in `c`: a sidebar, a header, lines of text, a card and the composer.
fn preview(c: &Palette) -> El {
    let line = |w: f32, color: Color| el().w(w).h(7.0).radius(3.5).fill(color);
    let dot = |color: Color| el().size(5.0, 5.0).radius(2.5).fill(color);
    let sidebar = col()
        .w_frac(0.22)
        .h_full()
        .padding(7.0)
        .gap(6.0)
        .fill(c.sidebar_bg)
        .border_sides([0.0, 1.0, 0.0, 0.0], c.sidebar_divider)
        .child(el().w_full().h(9.0).radius(4.5).fill(c.sidebar_selected))
        .child(el().w_frac(0.8).h(6.0).radius(3.0).fill(c.sidebar_text_muted.alpha(0.35)))
        .child(el().w_frac(0.6).h(6.0).radius(3.0).fill(c.sidebar_text_muted.alpha(0.35)));
    let card = col()
        .pin(None, Some(10.0), Some(10.0), None)
        .padding(7.0)
        .gap(6.0)
        .radius(7.0)
        .fill(c.surface)
        .border(1.0, c.divider)
        .children(
            [c.success, c.accent, c.warning]
                .map(|color| row().gap(5.0).center_y().child(dot(color)).child(line(24.0, c.text_muted.alpha(0.4)))),
        );
    let composer = row()
        .pin(Some(10.0), None, Some(10.0), Some(9.0))
        .h(20.0)
        .px(6.0)
        .center_y()
        .radius(10.0)
        .fill(c.bg)
        .border(1.0, c.divider)
        .child(line(40.0, c.text_muted.alpha(0.35)))
        .child(el().grow(1.0))
        .child(el().size(12.0, 12.0).radius(6.0).fill(c.accent));
    let main = el()
        .grow(1.0)
        .h_full()
        .fill(c.bg)
        .child(
            col()
                .padding(10.0)
                .gap(7.0)
                .child(line(30.0, c.text_muted.alpha(0.3)))
                .child(line(56.0, c.text.alpha(0.55)))
                .child(line(42.0, c.text.alpha(0.4))),
        )
        .child(card)
        .child(composer);
    row().w_full().h(PREVIEW_HEIGHT).radius(8.0).clip_rounded(8.0).border(1.0, c.divider).child(sidebar).child(main)
}

/// [`preview`] in the light colours on the left half and the dark on the right.
fn split_preview(light: &Palette, dark: &Palette) -> El {
    let right = el()
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w_frac(0.5)
        .clip_rounded(0.0)
        .child(el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w_frac(2.0).child(preview(dark)));
    el().w_full().h(PREVIEW_HEIGHT).radius(8.0).clip_rounded(8.0).child(preview(light)).child(right)
}

/// The themes: each with a light and a dark swatch choosing it for that mode, then a card to make
/// a new one; Import beside the heading.
pub fn themes(s: &State, columns: usize, look: &SystemLook, p: &Palette) -> El {
    let mut cards: Vec<El> = s.themes().into_iter().map(|id| theme_card(s, id, look, p)).collect();
    cards.push(create_card(p));
    let import =
        button(t!("theme.import"), ButtonKind::Secondary, true, p).key("theme-import").on_press(State::import_theme);
    let on = s.settings.system_accent;
    let accent = switch_row(t!("theme.system_accent"), Some(t!("theme.system_accent_hint")), on, p)
        .key("theme-system-accent")
        .on_press(move |s: &mut State| s.set_system_accent(!on));
    section(t!("theme.themes"), Some(import), col().w_full().gap(GAP).child(grid(cards, columns)).child(accent), p)
}

fn theme_card(s: &State, id: ThemeId, look: &SystemLook, p: &Palette) -> El {
    let key = id.id();
    let name = s.theme_name(id);
    let swatches = row()
        .w_full()
        .gap(14.0)
        .center()
        .child(swatch(s, id, false, &name, look, p))
        .child(swatch(s, id, true, &name, look, p));
    let mut actions = row().gap(2.0).center_y();
    if let ThemeId::Custom(custom) = id {
        actions = actions.child(
            icon_button(&icons::PENCIL, &tf!("theme.edit", name = name), false, p.text_muted, p)
                .key(format!("theme-{key}-edit"))
                .on_press(move |s: &mut State| s.edit_theme(custom)),
        );
    }
    actions = actions.child(
        icon_button(&icons::COPY, &tf!("theme.duplicate", name = name), false, p.text_muted, p)
            .key(format!("theme-{key}-duplicate"))
            .on_press(move |s: &mut State| s.duplicate_theme(id)),
    );
    col()
        .key(format!("theme-{key}"))
        .padding(14.0)
        .gap(12.0)
        .radius(12.0)
        .fill(p.surface)
        .border(1.0, p.divider)
        .child(swatches)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(text(name).font(font::BODY_STRONG).color(p.text).grow(1.0).min_w(0.0).truncate())
                .child(actions),
        )
}

/// A round swatch of a theme in one mode: its background with its accent glowing in it. Chosen
/// for that mode, it has a ring and the mode's sun or moon.
fn swatch(s: &State, id: ThemeId, dark: bool, name: &str, look: &SystemLook, p: &Palette) -> El {
    let c = Palette::new(&s.look_of(id, dark, look));
    // A theme chosen but gone (Omarchy not read, settings from another machine) paints as
    // Default, so Default wears its ring.
    let theme = if dark { s.settings.dark_theme } else { s.settings.light_theme };
    let chosen = theme == id || (id == ThemeId::default() && !s.themes().contains(&theme));
    let orb = el()
        .size(SWATCH, SWATCH)
        .radius(SWATCH / 2.0)
        .fill(c.bg)
        .radial_gradient(
            [0.72, 0.28],
            SWATCH * 0.75,
            [(0.0, c.accent), (0.55, c.accent.alpha(0.35)), (1.0, c.bg.alpha(0.0))],
        )
        .border(1.0, p.divider);
    let mode = if dark { t!("appearance.dark") } else { t!("appearance.light") };
    let ring = SWATCH + 12.0;
    el().key(format!("theme-{}-{}", id.id(), if dark { "dark" } else { "light" }))
        .size(ring, ring)
        .radius(ring / 2.0)
        .center()
        .border(2.0, if chosen { p.accent } else { Color::TRANSPARENT })
        .hover(p.hover)
        .role("radio")
        .checked(chosen)
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .label(tf!("theme.choose_for", name = name, mode = mode))
        .child(orb)
        .children(chosen.then(|| {
            el().absolute(ring - 22.0, ring - 22.0)
                .size(20.0, 20.0)
                .radius(10.0)
                .center()
                .fill(p.surface)
                .border(1.0, p.divider)
                .child(icon(if dark { &icons::MOON } else { &icons::SUN }, 12.0).color(p.text))
        }))
        .on_press(move |s: &mut State| s.set_theme(dark, id))
}

fn create_card(p: &Palette) -> El {
    col()
        .key("theme-create")
        .min_h(140.0)
        .padding(14.0)
        .gap(10.0)
        .center()
        .radius(12.0)
        .border(1.5, p.divider)
        .border_dash(5.0, 4.0)
        .hover(p.hover)
        .role("button")
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .label(t!("theme.create"))
        .child(icon(&icons::BRUSH, 20.0).color(p.text))
        .child(text(t!("theme.create")).font(font::BODY_STRONG).color(p.text))
        .on_press(State::create_theme)
}

/// A heading, something at its end, and what it heads.
fn section(title: &str, end: Option<El>, content: El, p: &Palette) -> El {
    col()
        .w_full()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .min_h(36.0)
                .center_y()
                .child(text(title.to_owned()).font(font::HEADER).color(p.text).grow(1.0).min_w(0.0))
                .children(end),
        )
        .child(content)
}

/// How many cards fit side by side in `width`: up to [`COLUMNS`], at least one.
pub fn columns(width: f32) -> usize {
    let fit = ((width + GAP) / (CARD_MIN + GAP)).floor();
    if fit.is_finite() { (fit as usize).clamp(1, COLUMNS) } else { 1 }
}

/// Cards in rows of `columns`, all as wide.
fn grid(cards: Vec<El>, columns: usize) -> El {
    let mut rows = col().w_full().gap(GAP);
    let mut cards = cards.into_iter().peekable();
    while cards.peek().is_some() {
        let mut line = row().w_full().gap(GAP).items_stretch();
        let mut placed = 0;
        for card in cards.by_ref().take(columns) {
            line = line.child(card.grow(1.0).min_w(0.0));
            placed += 1;
        }
        for _ in placed..columns {
            line = line.child(el().grow(1.0).min_w(0.0));
        }
        rows = rows.child(line);
    }
    rows
}

// ----- the editor ------------------------------------------------------------------------------

/// The width of the editor's labels, so its fields line up.
const LABEL_WIDTH: f32 = 120.0;

pub fn editor(s: &State, editor: &ThemeEditor, p: &Palette) -> El {
    let name = field_input(&editor.name, t!("theme.name_placeholder"), p)
        .key("theme-name")
        .label(t!("theme.name"))
        .on_edit(|s: &mut State| s.theme_field(ThemeField::Name))
        .on_submit(|s: &mut State, _| s.save_theme());
    let open = s.popover == Some(Popover::Select(SelectFor::ThemeBase));
    let base = select_button(&s.theme_name(editor.base), None, open, p)
        .key("select-theme-base")
        .on_press(|s: &mut State| s.open_select(SelectFor::ThemeBase));
    let advanced = switch_row(t!("theme.advanced"), None, editor.advanced, p)
        .key("theme-advanced")
        .w(160.0)
        .on_press(State::toggle_theme_advanced);
    let roles: &[Role] = if editor.advanced { &Role::ALL } else { &Role::BASIC };
    let colors = roles.iter().fold(col().w_full().gap(8.0), |list, role| list.child(color_row(editor, *role, p)));
    let content = col()
        .w_full()
        .gap(14.0)
        .child(field_row(t!("theme.name"), name, p))
        .child(field_row(t!("theme.based_on"), base, p))
        .child(field_row(t!("theme.mode"), mode_switch(editor.mode, p), p))
        .child(
            row()
                .w_full()
                .mt(6.0)
                .center_y()
                .child(text(t!("theme.colors")).font(font::BODY_STRONG).color(p.text).grow(1.0))
                .child(advanced),
        )
        .child(colors)
        .children(editor.unreadable().map(|mode| {
            let mode = if mode.dark() { t!("appearance.dark") } else { t!("appearance.light") };
            text(tf!("theme.unreadable", mode = mode)).key("theme-unreadable").font(font::META).color(p.danger).wrap()
        }))
        .child(css(editor, p));
    let mut buttons = Vec::new();
    if editor.editing.is_some() {
        buttons.push(
            button(t!("theme.delete"), ButtonKind::Danger, true, p)
                .key("theme-delete")
                .on_press(State::ask_delete_theme),
        );
        buttons.push(el().grow(1.0));
    }
    buttons.push(
        button(t!("common.cancel"), ButtonKind::Secondary, true, p).key("theme-cancel").on_press(State::close_modal),
    );
    let (save, save_label) = match editor.editing {
        Some(_) => ("theme-save", t!("common.save")),
        None => ("theme-create-save", t!("theme.create")),
    };
    let valid = editor.valid();
    let mut save = button(save_label, ButtonKind::Primary, valid, p).key(save);
    if valid {
        save = save.on_press(State::save_theme);
    }
    buttons.push(save);
    let title = if editor.editing.is_some() { t!("theme.edit_title") } else { t!("theme.create") };
    closable_dialog("theme-editor", title, content, buttons, p).w(520.0)
}

/// A label at the left and its control filling the rest.
fn field_row(label: &str, control: El, p: &Palette) -> El {
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(text(label.to_owned()).font(font::BODY).color(p.text).w(LABEL_WIDTH).wrap())
        .child(el().grow(1.0).min_w(0.0).child(control.w_full()))
}

/// Light or dark: which mode's colours the editor shows.
fn mode_switch(mode: EditMode, p: &Palette) -> El {
    let option = |this: EditMode, label: &str, key: &str| {
        let on = mode == this;
        el().key(key.to_owned())
            .grow(1.0)
            .h(30.0)
            .center()
            .radius(6.0)
            .fill(if on { p.bg } else { Color::TRANSPARENT })
            .border(1.0, if on { p.divider } else { Color::TRANSPARENT })
            .role("radio")
            .checked(on)
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .label(label.to_owned())
            .child(text(label.to_owned()).font(if on { font::BODY_STRONG } else { font::BODY }).color(if on {
                p.text
            } else {
                p.text_muted
            }))
            .on_press(move |s: &mut State| s.set_theme_edit_mode(this))
    };
    row()
        .w_full()
        .padding(3.0)
        .gap(3.0)
        .radius(8.0)
        .fill(p.hover)
        .border(1.0, p.divider)
        .role("radiogroup")
        .child(option(EditMode::Light, t!("appearance.light"), "theme-mode-light"))
        .child(option(EditMode::Dark, t!("appearance.dark"), "theme-mode-dark"))
}

/// A colour's swatch, name and field; the field's edge turns red while it holds no colour.
fn color_row(editor: &ThemeEditor, role: Role, p: &Palette) -> El {
    let color = editor.color(editor.mode, role);
    let Some(edit) = editor.field(editor.mode, role) else { return el() };
    let swatch = el()
        .size(30.0, 30.0)
        .radius(7.0)
        .fill(color.unwrap_or(Color::TRANSPARENT))
        .border(1.0, p.divider)
        .children(color.is_none().then(|| icon(&icons::ALERT, 16.0).color(p.danger)));
    let field = field_input(edit, "#000000", p)
        .key(format!("theme-color-{}", role.token()))
        .label(role.label())
        .font(font::BODY.mono())
        .w(170.0)
        .py(6.0)
        .border(1.0, if color.is_some() { p.divider } else { p.danger })
        .on_edit(move |s: &mut State| s.theme_field(ThemeField::Color(role)))
        .on_input_change(move |s: &mut State, _| s.theme_color_typed(role));
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(swatch)
        .child(text(role.label()).font(font::BODY).color(p.text).grow(1.0).min_w(0.0).truncate())
        .child(field)
}

/// The CSS section: closed, a disclosure; open, a field for a theme's CSS and Apply.
fn css(editor: &ThemeEditor, p: &Palette) -> El {
    let toggle = row()
        .key("theme-css-toggle")
        .gap(8.0)
        .py(4.0)
        .center_y()
        .role("button")
        .expanded(editor.css_open)
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .label(t!("theme.css"))
        .child(icon(if editor.css_open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT }, 16.0).color(p.text))
        .child(text(t!("theme.css")).font(font::BODY_STRONG).color(p.text))
        .on_press(State::toggle_theme_css);
    let mut section = col().w_full().gap(10.0).mt(4.0).child(toggle);
    if !editor.css_open {
        return section;
    }
    let input = text_input(&editor.css, font::META.mono())
        .key("theme-css")
        .on_edit(|s: &mut State| s.theme_field(ThemeField::Css))
        .w_full()
        .wrap_anywhere()
        .min_h(110.0)
        .reveal_caret_on_focus(true)
        .placeholder(
            ":root {\n  --background: oklch(0.98 0.005 95);\n  --primary: #d97757;\n}\n.dark { … }",
            p.text_muted,
        )
        .label(t!("theme.css"))
        .color(p.text)
        .padding(10.0);
    let field = col()
        .key("theme-css-scroll")
        .w_full()
        .h(130.0)
        .radius(8.0)
        .fill(p.bg)
        .border(1.0, p.divider)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(input);
    let result = editor.css_applied.map(|used| {
        let said = if used == 0 { t!("theme.css_none").to_owned() } else { tp!("theme.css_applied", used) };
        text(said)
            .key("theme-css-result")
            .font(font::META)
            .color(if used == 0 { p.danger } else { p.text_muted })
            .wrap()
    });
    section = section.child(text(t!("theme.css_hint")).font(font::META).color(p.text_muted).wrap()).child(field).child(
        row().w_full().gap(10.0).center_y().child(el().grow(1.0).min_w(0.0).children(result)).child({
            let ready = !editor.css.text.trim().is_empty();
            let apply = button(t!("theme.css_apply"), ButtonKind::Secondary, ready, p).key("theme-css-apply");
            if ready { apply.on_press(State::apply_theme_css) } else { apply }
        }),
    );
    section
}

#[cfg(test)]
mod tests;
