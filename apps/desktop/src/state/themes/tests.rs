use rune::{Color, oklch};

use super::*;

fn close(a: Color, b: Color) -> bool {
    [a.r - b.r, a.g - b.g, a.b - b.b, a.a - b.a].iter().all(|d| d.abs() < 0.004)
}

#[test]
fn the_default_theme_should_keep_the_apps_own_colors() {
    assert_eq!(Preset::Default.colors(false), default_colors(false));
    assert_eq!(Preset::Default.colors(true), default_colors(true));
}

#[test]
fn every_preset_should_read_all_of_its_tokens() {
    // Claude's light and T3 Chat's dark destructive leave out: the app's own danger reads better.
    for (preset, counts) in [(Preset::Claude, (12, 13)), (Preset::T3Chat, (13, 12)), (Preset::Vercel, (13, 13))] {
        let tokens = read_tokens(preset.css().unwrap_or_default());
        assert_eq!((tokens.light.len(), tokens.dark.len()), counts, "{preset:?}");
    }
}

#[test]
fn every_presets_danger_should_stand_out_from_its_background() {
    for preset in [Preset::Default, Preset::Claude, Preset::T3Chat, Preset::Vercel] {
        for dark in [false, true] {
            let colors = preset.colors(dark);
            let gap = (colors[Role::Danger].to_oklab()[0] - colors[Role::Background].to_oklab()[0]).abs();
            assert!(gap >= 0.2, "{preset:?} dark={dark}: {gap}");
        }
    }
}

#[test]
fn a_preset_should_paint_with_its_primary_as_the_accent() {
    assert_eq!(Preset::Claude.colors(false)[Role::Accent], oklch(0.6171, 0.1375, 39.0427));
}

#[test]
fn a_preset_should_keep_the_default_colors_it_gives_no_token_for() {
    assert_eq!(Preset::Vercel.colors(true)[Role::Success], default_colors(true)[Role::Success]);
}

#[test]
fn a_dark_preset_should_count_as_dark_and_a_light_one_as_light() {
    for preset in Preset::ALL {
        assert!(preset.colors(true).dark() && !preset.colors(false).dark(), "{preset:?}");
    }
}

#[test]
fn hex_colors_should_read_in_every_length() {
    assert_eq!(parse_color("#fff"), Some(Color::WHITE));
    assert_eq!(parse_color("#000000"), Some(Color::BLACK));
    assert!(parse_color("#00000080").is_some_and(|c| (c.a - 0.5).abs() < 0.01));
}

#[test]
fn rgb_should_read_with_or_without_commas() {
    assert_eq!(parse_color("rgb(255, 255, 255)"), Some(Color::WHITE));
    assert_eq!(parse_color("rgb(255 255 255 / 100%)"), Some(Color::WHITE));
}

#[test]
fn hsl_should_read_as_shadcn_writes_it_bare() {
    assert!(parse_color("0 0% 100%").is_some_and(|c| close(c, Color::WHITE)));
    assert!(parse_color("hsl(0, 0%, 0%)").is_some_and(|c| close(c, Color::BLACK)));
}

#[test]
fn oklch_should_read_with_a_percentage_and_an_alpha() {
    let read = parse_color("oklch(62.31% 0.188 259.81 / 0.5)");
    assert!(read.is_some_and(|c| close(c, oklcha(0.6231, 0.188, 259.81, 0.5))));
}

#[test]
fn something_that_isnt_a_color_should_not_read() {
    assert_eq!(parse_color("var(--primary)"), None);
    assert_eq!(parse_color("1rem"), None);
    assert_eq!(parse_color("#12345"), None);
}

#[test]
fn a_color_should_show_as_hex_and_read_back() {
    let accent = default_colors(false)[Role::Accent];
    let shown = format_color(accent);
    assert_eq!(shown.len(), 7);
    assert!(parse_color(&shown).is_some_and(|c| close(c, accent)));
}

#[test]
fn a_translucent_color_should_keep_its_alpha_in_hex() {
    assert_eq!(format_color(Color::BLACK.alpha(0.5)).len(), 9);
}

#[test]
fn css_should_set_light_from_root_and_dark_from_dark() {
    let tokens = read_tokens(":root { --primary: #ff0000; }\n.dark { --primary: #0000ff; }");
    assert_eq!(tokens.light, vec![("primary".to_owned(), parse_color("#ff0000").unwrap_or_default())]);
    assert_eq!(tokens.dark, vec![("primary".to_owned(), parse_color("#0000ff").unwrap_or_default())]);
}

#[test]
fn css_outside_a_block_should_be_loose() {
    let tokens = read_tokens("--background: #ffffff;\n--foreground: #000000");
    assert_eq!(tokens.loose.len(), 2);
}

#[test]
fn css_should_pass_over_comments_references_and_other_blocks() {
    let css = "/* --primary: #ff0000; */\n@theme inline { --color-primary: var(--primary); }\n:root { --radius: 0.5rem; --primary: #00ff00; }";
    let tokens = read_tokens(css);
    assert_eq!((tokens.light.len(), tokens.dark.len(), tokens.loose.len()), (1, 0, 0));
}

#[test]
fn setting_a_token_should_move_the_roles_that_follow_it() {
    let red = parse_color("#ff0000").unwrap_or_default();
    let (colors, used) = default_colors(false).with_tokens(&[("primary".to_owned(), red)], false);
    assert_eq!(used, 1);
    assert_eq!(colors[Role::SidebarUnread], red.alpha(0.12));
}

#[test]
fn a_role_set_itself_should_not_follow_its_source() {
    let (red, blue) = (parse_color("#ff0000").unwrap_or_default(), parse_color("#0000ff").unwrap_or_default());
    let tokens = [("primary".to_owned(), red), ("sidebar-unread".to_owned(), blue)];
    assert_eq!(default_colors(false).with_tokens(&tokens, false).0[Role::SidebarUnread], blue);
}

#[test]
fn tokens_the_app_doesnt_paint_with_should_not_count() {
    let tokens = [("chart-1".to_owned(), Color::WHITE)];
    assert_eq!(default_colors(false).with_tokens(&tokens, false), (default_colors(false), 0));
}

const OMARCHY: &str = "mode = \"dark\"\naccent = \"#78824b\" # olive\nbackground = #222222\nforeground = '#c2c2b0'\n# red = \"#ff0000\"\n";

#[test]
fn an_omarchy_theme_should_paint_with_its_background_text_and_accent() {
    let colors = omarchy_colors(OMARCHY).unwrap_or_else(|| default_colors(true));
    assert_eq!(colors[Role::Background], parse_color("#222222").unwrap_or_default());
    assert_eq!(colors[Role::Text], parse_color("#c2c2b0").unwrap_or_default());
    assert_eq!(colors[Role::Accent], parse_color("#78824b").unwrap_or_default());
}

#[test]
fn an_omarchy_comment_should_not_set_a_color() {
    let colors = omarchy_colors(OMARCHY).unwrap_or_else(|| default_colors(true));
    assert_eq!(colors[Role::Danger], default_colors(true)[Role::Danger]);
}

#[test]
fn an_omarchy_theme_without_a_background_should_not_read() {
    assert_eq!(omarchy_colors("foreground = \"#ffffff\""), None);
}

#[test]
fn a_light_omarchy_theme_should_count_as_light() {
    let colors = omarchy_colors("mode = \"light\"\nbackground = \"#fafafa\"\nforeground = \"#222222\"");
    assert!(colors.is_some_and(|c| !c.dark()));
}

#[test]
fn a_theme_id_should_read_back_from_its_id() {
    for id in [ThemeId::Preset(Preset::T3Chat), ThemeId::Omarchy, ThemeId::Custom(7)] {
        assert_eq!(ThemeId::from_id(&id.id()), id);
    }
}

#[test]
fn an_unknown_theme_id_should_be_the_default_theme() {
    assert_eq!(ThemeId::from_id("solarized"), ThemeId::default());
}

#[test]
fn a_theme_gone_should_paint_with_the_default_theme() {
    assert_eq!(colors_of(ThemeId::Custom(3), true, None, &[]), default_colors(true));
    assert_eq!(colors_of(ThemeId::Omarchy, false, None, &[]), default_colors(false));
}

#[test]
fn a_saved_theme_should_read_back_as_it_was_kept() {
    let theme = CustomTheme::from_saved(
        &CustomTheme {
            id: 2,
            name: "Ember".into(),
            light: default_colors(false),
            dark: default_colors(true),
            hand_set: vec![(EditMode::Light, Role::Surface)],
        }
        .saved(),
    );
    assert_eq!(CustomTheme::from_saved(&theme.saved()), theme);
}

#[test]
fn an_editor_field_without_a_color_should_hold_back_saving() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    assert!(editor.valid());
    editor.light[Role::Accent.index()] = rune::TextEdit::new("blue-ish");
    assert!(!editor.valid());
}

#[test]
fn an_editor_without_a_name_should_hold_back_saving() {
    let editor = ThemeEditor::new("  ", ThemeId::default(), &default_colors(false), &default_colors(true));
    assert!(!editor.valid());
}

#[test]
fn applying_css_should_fill_each_modes_fields_from_its_block() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new(":root { --primary: #ff0000; }\n.dark { --background: #101010; }");
    assert_eq!(editor.apply_css(&default_colors(false), &default_colors(true)), 2);
    assert_eq!(editor.light[Role::Accent.index()].text, "#ff0000");
    assert_eq!(editor.dark[Role::Background.index()].text, "#101010");
}

#[test]
fn applying_loose_css_should_fill_the_mode_showing() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.mode = EditMode::Dark;
    editor.css = rune::TextEdit::new("--primary: #ff0000;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_eq!(editor.dark[Role::Accent.index()].text, "#ff0000");
    assert_ne!(editor.light[Role::Accent.index()].text, "#ff0000");
}

#[test]
fn applying_css_without_colors_should_say_so() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new(":root { --radius: 1rem; }");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_eq!(editor.css_applied, Some(0));
}

#[test]
fn hex_with_a_character_that_isnt_a_digit_should_not_read() {
    assert_eq!(parse_color("#é"), None);
    assert_eq!(parse_color("#aé"), None);
    assert_eq!(parse_color("#ggg"), None);
}

#[test]
fn a_components_block_under_dark_should_not_set_the_dark_theme() {
    let tokens = read_tokens(".dark .button { --primary: #ff0000; }\n.dark-preview { --primary: #00ff00; }");
    assert!(tokens.dark.is_empty() && tokens.light.is_empty());
}

#[test]
fn a_dark_root_selector_should_set_the_dark_theme() {
    assert_eq!(read_tokens(":root.dark { --primary: #ff0000; }").dark.len(), 1);
}

#[test]
fn a_dark_media_query_should_set_the_dark_theme() {
    let tokens = read_tokens("@media (prefers-color-scheme: dark) { :root { --primary: #ff0000; } }");
    assert_eq!((tokens.light.len(), tokens.dark.len()), (0, 1));
}

#[test]
fn the_sidebar_background_token_should_set_the_sidebar() {
    assert_eq!(Role::from_token("sidebar-background"), Some(Role::Sidebar));
}

#[test]
fn colors_made_from_main_ones_should_keep_the_main_ones() {
    let (background, text, accent, sidebar) =
        (hex_color("#101820"), hex_color("#e0e0d0"), hex_color("#ff7700"), hex_color("#0a1018"));
    let colors = Colors::from_main(&default_colors(true), background, text, accent, sidebar);
    assert_eq!(
        (colors[Role::Background], colors[Role::Text], colors[Role::Accent], colors[Role::Sidebar]),
        (background, text, accent, sidebar)
    );
    assert_ne!(colors[Role::Surface], default_colors(true)[Role::Surface]);
}

#[test]
fn typing_a_main_color_should_make_the_others_again() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    let surface = editor.light[Role::Surface.index()].text.clone();
    editor.light[Role::Background.index()] = rune::TextEdit::new("#202020");
    editor.typed(Role::Background);
    assert_ne!(editor.light[Role::Surface.index()].text, surface);
}

#[test]
fn typing_a_main_color_should_leave_colors_set_by_hand() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.light[Role::Surface.index()] = rune::TextEdit::new("#123456");
    editor.typed(Role::Surface);
    editor.light[Role::Background.index()] = rune::TextEdit::new("#202020");
    editor.typed(Role::Background);
    assert_eq!(editor.light[Role::Surface.index()].text, "#123456");
}

#[test]
fn an_editor_with_an_unreadable_dark_color_should_name_dark_mode() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.dark[Role::Accent.index()] = rune::TextEdit::new("blue-ish");
    assert_eq!(editor.unreadable(), Some(EditMode::Dark));
}

fn hex_color(text: &str) -> Color {
    parse_color(text).unwrap_or(Color::BLACK)
}

#[test]
fn css_under_a_print_media_query_should_not_count() {
    let tokens = read_tokens("@media print { :root { --foreground: #abcdef; } }");
    assert!(tokens.light.is_empty() && tokens.dark.is_empty() && tokens.loose.is_empty());
}

#[test]
fn css_in_shadcns_base_layer_should_count() {
    let tokens = read_tokens("@layer base { :root { --primary: #ff0000; } .dark { --primary: #00ff00; } }");
    assert_eq!((tokens.light.len(), tokens.dark.len()), (1, 1));
}

#[test]
fn a_selector_list_naming_both_modes_should_set_both() {
    let tokens = read_tokens(":root, .dark { --primary: #123456; }");
    assert_eq!((tokens.light.len(), tokens.dark.len()), (1, 1));
}

#[test]
fn applying_css_should_leave_colors_set_by_hand_it_doesnt_name() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.light[Role::OwnBubble.index()] = rune::TextEdit::new("#ff00ff");
    editor.typed(Role::OwnBubble);
    editor.css = rune::TextEdit::new("--primary: #00aa00;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_eq!(editor.light[Role::OwnBubble.index()].text, "#ff00ff");
}

#[test]
fn a_dark_sidebar_under_dark_text_should_get_light_text() {
    let light = default_colors(false);
    let colors =
        Colors::from_main(&light, light[Role::Background], light[Role::Text], light[Role::Accent], Color::BLACK);
    assert!(colors[Role::SidebarText].to_oklab()[0] > 0.8);
}

#[test]
fn colors_with_the_same_values_should_share_an_identity() {
    assert_eq!(default_colors(true).identity(), default_colors(true).identity());
    assert_ne!(default_colors(true).identity(), default_colors(false).identity());
}

#[test]
fn a_print_media_query_asking_for_dark_should_not_count() {
    let tokens = read_tokens("@media print and (prefers-color-scheme: dark) { :root { --primary: #abcdef; } }");
    assert!(tokens.light.is_empty() && tokens.dark.is_empty());
}

#[test]
fn muted_sidebar_text_should_read_on_a_sidebar_far_from_the_background() {
    let colors = Colors::from_main(
        &default_colors(false),
        Color::WHITE,
        Color::BLACK,
        oklch(0.6, 0.15, 260.0),
        hex_color("#484848"),
    );
    let gap = (colors[Role::SidebarTextMuted].to_oklab()[0] - colors[Role::Sidebar].to_oklab()[0]).abs();
    assert!(gap >= 0.25, "{gap}");
}

#[test]
fn applying_css_naming_a_main_color_should_make_the_rest() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    let surface = editor.light[Role::Surface.index()].text.clone();
    editor.css = rune::TextEdit::new(":root { --background: #101010; --foreground: #eeeeee; }");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_ne!(editor.light[Role::Surface.index()].text, surface);
}

#[test]
fn applying_css_should_refill_a_field_set_by_hand_that_doesnt_read() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.light[Role::Surface.index()] = rune::TextEdit::new("#12");
    editor.typed(Role::Surface);
    editor.css = rune::TextEdit::new("--primary: #00aa00;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert!(editor.colors(EditMode::Light).is_some());
}

#[test]
fn a_minified_dark_media_query_should_set_the_dark_theme() {
    assert_eq!(read_tokens("@media(prefers-color-scheme:dark){:root{--primary:#ff0000}}").dark.len(), 1);
}

#[test]
fn colors_following_one_set_by_hand_should_follow_it_when_the_rest_is_made_again() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new(":root { --background: #ffffff; --foreground: #000000; --border: #ff0000; }");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_eq!(editor.light[Role::SidebarDivider.index()].text, "#ff0000");
}

#[test]
fn muted_sidebar_text_should_stay_made_on_the_sidebar_when_muted_text_was_set_by_hand() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.light[Role::TextMuted.index()] = rune::TextEdit::new("#7a7a7a");
    editor.typed(Role::TextMuted);
    editor.light[Role::Sidebar.index()] = rune::TextEdit::new("#3b6fd4");
    editor.typed(Role::Sidebar);
    let colors = editor.colors(EditMode::Light).unwrap_or_else(|| default_colors(false));
    let gap = (colors[Role::SidebarTextMuted].to_oklab()[0] - colors[Role::Sidebar].to_oklab()[0]).abs();
    assert!(gap >= 0.2, "{gap}");
}

#[test]
fn a_field_set_by_hand_and_refilled_should_no_longer_count_as_set_by_hand() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.light[Role::Surface.index()] = rune::TextEdit::new("#12");
    editor.typed(Role::Surface);
    editor.css = rune::TextEdit::new("--primary: #00aa00;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert!(!editor.hand_set.contains(&(EditMode::Light, Role::Surface)));
}

#[test]
fn css_setting_muted_text_after_the_sidebar_should_leave_room_names_readable() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new("--sidebar: #444444;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new("--muted-foreground: #444444;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_ne!(editor.light[Role::SidebarTextMuted.index()].text, "#444444");
}

#[test]
fn a_selection_fill_from_css_should_get_text_that_reads_on_it() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css =
        rune::TextEdit::new("--background: #fff; --foreground: #000; --sidebar: #fff; --sidebar-accent: #000;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    let colors = editor.colors(EditMode::Light).unwrap_or_else(|| default_colors(false));
    let gap = (colors[Role::SidebarSelectedText].to_oklab()[0] - colors[Role::SidebarSelected].to_oklab()[0]).abs();
    assert!(gap >= 0.45, "{gap}");
}

#[test]
fn css_naming_the_selected_rooms_text_should_keep_it() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new("--sidebar-accent: #000; --sidebar-accent-foreground: #ff0000;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    assert_eq!(editor.light[Role::SidebarSelectedText.index()].text, "#ff0000");
}

#[test]
fn typing_a_selection_fill_should_give_the_selected_room_text_that_reads_on_it() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.light[Role::SidebarSelected.index()] = rune::TextEdit::new("#000000");
    editor.typed(Role::SidebarSelected);
    let colors = editor.colors(EditMode::Light).unwrap_or_else(|| default_colors(false));
    assert!(colors[Role::SidebarSelectedText].to_oklab()[0] > 0.8);
}

#[test]
fn a_translucent_selection_should_be_read_over_the_sidebar() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.css = rune::TextEdit::new("--sidebar: #ffffff; --sidebar-foreground: #000000; --sidebar-accent: #0000000d;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    let colors = editor.colors(EditMode::Light).unwrap_or_else(|| default_colors(false));
    assert!(colors[Role::SidebarSelectedText].to_oklab()[0] < 0.3);
}

#[test]
fn a_half_clear_light_selection_on_a_dark_sidebar_should_get_dark_text() {
    let mut editor = ThemeEditor::new("Ember", ThemeId::default(), &default_colors(false), &default_colors(true));
    editor.mode = EditMode::Dark;
    editor.css = rune::TextEdit::new("--sidebar: #000000; --sidebar-foreground: #ffffff; --sidebar-accent: #ffffff93;");
    editor.apply_css(&default_colors(false), &default_colors(true));
    let colors = editor.colors(EditMode::Dark).unwrap_or_else(|| default_colors(true));
    assert!(colors[Role::SidebarSelectedText].to_oklab()[0] < 0.3);
}

fn hue(color: Color) -> f32 {
    let [_, a, b, _] = color.to_oklab();
    b.atan2(a)
}

fn chroma(color: Color) -> f32 {
    let [_, a, b, _] = color.to_oklab();
    a.hypot(b)
}

#[test]
fn another_accent_should_turn_the_colours_made_from_it_to_its_hue() {
    let accent = oklch(0.65, 0.2, 145.0);
    let colors = default_colors(true).with_accent(accent);
    for role in [Role::SidebarSelected, Role::SidebarSelectedText, Role::SidebarUnread, Role::OwnBubble] {
        assert!((hue(colors[role]) - hue(accent)).abs() < 0.05, "{role:?}");
        let (was, now) = (default_colors(true)[role].to_oklab(), colors[role].to_oklab());
        assert!((was[0] - now[0]).abs() < 0.02, "{role:?} keeps its lightness");
    }
}

#[test]
fn a_grey_accent_should_make_the_colours_from_it_grey() {
    let colors = default_colors(false).with_accent(oklch(0.5, 0.0, 0.0));
    assert!(chroma(colors[Role::SidebarSelected]) < 0.005);
    assert!(chroma(colors[Role::OwnBubble]) < 0.005);
}

#[test]
fn a_light_accent_should_get_dark_text_on_it() {
    let colors = default_colors(false).with_accent(oklch(0.85, 0.15, 90.0));
    assert!(colors[Role::OnAccent].to_oklab()[0] < 0.3);
}

#[test]
fn more_contrast_should_draw_muted_text_and_dividers_closer_to_the_text() {
    let (base, strong) = (default_colors(false), default_colors(false).with_more_contrast());
    let gap = |c: &Colors, role: Role| (c[role].to_oklab()[0] - c[Role::Text].to_oklab()[0]).abs();
    for role in [Role::TextMuted, Role::Divider, Role::BubbleMeta] {
        assert!(gap(&strong, role) < gap(&base, role), "{role:?}");
    }
    assert_eq!(strong[Role::Accent], base[Role::Accent]);
}
