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
    for preset in [Preset::Claude, Preset::T3Chat, Preset::Vercel] {
        let tokens = read_tokens(preset.css().unwrap_or_default());
        assert_eq!((tokens.light.len(), tokens.dark.len()), (13, 13), "{preset:?}");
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
        &CustomTheme { id: 2, name: "Ember".into(), light: default_colors(false), dark: default_colors(true) }.saved(),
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
