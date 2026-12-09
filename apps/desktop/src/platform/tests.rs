use super::*;
use matrix_core::AccountId;

#[test]
fn the_last_used_account_should_survive_saving_and_loading_settings() {
    let settings = Settings { last_account: Some(AccountId::new("@ada:example.org")), ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();

    assert_eq!(load_settings(&prefs), settings);
}

#[test]
fn older_settings_should_have_no_last_used_account() {
    let mut prefs = Prefs::memory();
    prefs.set(LANGUAGE, "en").unwrap();

    assert_eq!(load_settings(&prefs).last_account, None);
}

#[test]
fn older_settings_should_close_to_the_tray_by_default() {
    assert!(load_settings(&Prefs::memory()).close_to_tray);
}

#[test]
fn a_preset_name_format_should_survive_saving_and_loading_settings() {
    let settings = Settings { name_format: NameFormat::SpaceToComma, ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();
    assert_eq!(load_settings(&prefs).name_format, NameFormat::SpaceToComma);
}

#[test]
fn a_custom_name_format_should_survive_saving_and_loading_settings() {
    let rule = CustomNameFormat::new(r"^(\w+) (\w+)$", "$2 $1").unwrap();
    let custom = NameFormat::Custom(rule.clone());
    let settings = Settings { name_format: custom.clone(), custom_names: rule, ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();
    let loaded = load_settings(&prefs).name_format;
    assert_eq!(loaded, custom);
    assert_eq!(loaded.apply("Grace Hopper"), "Hopper Grace");
}

#[test]
fn the_custom_name_format_should_be_kept_while_a_preset_shows_names() {
    let rule = CustomNameFormat::new("^(.)", "$1.").unwrap();
    let settings =
        Settings { name_format: NameFormat::CommaSwap, custom_names: rule.clone(), ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();
    assert_eq!(load_settings(&prefs).custom_names, rule);
}

#[test]
fn the_older_reverse_names_switch_should_load_as_the_comma_swap() {
    let mut prefs = Prefs::memory();
    prefs.set(REVERSE_DISPLAY_NAMES, &true).unwrap();
    assert_eq!(load_settings(&prefs).name_format, NameFormat::CommaSwap);
}

#[test]
fn quitting_during_a_settings_save_should_preserve_the_latest_close_preference() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("prefs.json");
    let mut shell = Shell::headless();
    shell.prefs = Arc::new(Mutex::new(Prefs::at(&file)));
    let prefs = Arc::clone(&shell.prefs);
    let (held, waiting) = std::sync::mpsc::channel();
    let other_writer = std::thread::spawn(move || {
        let _guard = prefs.lock().unwrap();
        held.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
    });
    waiting.recv().unwrap();
    shell.save_settings(Settings { close_to_tray: false, ..Settings::default() });
    drop(shell);

    assert!(!load_settings(&Prefs::at(file)).close_to_tray);
    other_writer.join().unwrap();
}

#[test]
fn clearing_the_last_used_account_should_survive_saving_and_loading_settings() {
    let mut prefs = Prefs::memory();
    prefs.set(LAST_ACCOUNT, "@ada:example.org").unwrap();
    write_settings(&mut prefs, &Settings::fixed_english()).unwrap();

    assert_eq!(load_settings(&prefs).last_account, None);
}

#[test]
fn the_emoticons_choice_should_survive_saving_and_loading_settings() {
    let settings = Settings { emoticons: Emoticons::AsTyped, ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();

    assert_eq!(load_settings(&prefs).emoticons, Emoticons::AsTyped);
}

#[test]
fn older_settings_should_turn_emoticons_into_emoji() {
    let mut prefs = Prefs::memory();
    prefs.set(LANGUAGE, "en").unwrap();

    assert_eq!(load_settings(&prefs).emoticons, Emoticons::AsEmoji);
}

#[test]
fn the_message_layout_should_survive_saving_and_loading_settings() {
    let settings = Settings { message_layout: MessageLayout::Bubbles, ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();

    assert_eq!(load_settings(&prefs).message_layout, MessageLayout::Bubbles);
}

#[test]
fn the_rooms_opened_should_read_back_as_saved() {
    let mut visits = Visits::default();
    visits.visit(&AccountId::new("@ada:example.org"), "!room:example.org", false);
    let shell = Shell::headless();
    shell.prefs.lock().unwrap().set(VISITS, &visits).unwrap();

    assert_eq!(shell.visits(), visits);
}

/// Waits up to two seconds for `secrets` to hold `expected` as the GIPHY key.
fn wait_for_key(secrets: &dyn matrix_core::SecretStore, expected: Option<&str>) -> Option<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let kept = secrets.get(GIPHY_SECRET).unwrap();
        if kept.as_deref() == expected || std::time::Instant::now() > deadline {
            return kept;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_gif_key_should_be_kept_in_the_secret_store_and_removed_from_it() {
    let secrets: Arc<dyn matrix_core::SecretStore> = Arc::new(matrix_core::MemorySecrets::default());
    let shell = Shell::headless().with_secrets(Arc::clone(&secrets));
    shell.save_gif_key(Some("first".into()), None);
    assert_eq!(wait_for_key(secrets.as_ref(), Some("first")).as_deref(), Some("first"));
    shell.save_gif_key(Some("second".into()), Some("first".into()));
    assert_eq!(wait_for_key(secrets.as_ref(), Some("second")).as_deref(), Some("second"));
    shell.save_gif_key(None, Some("second".into()));
    assert_eq!(wait_for_key(secrets.as_ref(), None), None);
}

#[test]
fn a_gif_key_should_stay_out_of_the_saved_settings() {
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &Settings::fixed_english()).unwrap();
    assert!(prefs.get::<String>("giphy_key").is_none());
}

/// Keeps a key like the GIPHY key in this machine's real keychain (the Secret Service, Keychain
/// or the Credential Manager) and takes it out again, under a test name: the user's own key
/// stays untouched.
#[test]
#[ignore = "touches the system keychain"]
fn a_key_should_round_trip_through_the_system_keychain() {
    let secrets = system_keychain();
    let name = format!("{GIPHY_SECRET}-test");
    secrets.set(&name, "keychain-test").unwrap();
    assert_eq!(secrets.get(&name).unwrap().as_deref(), Some("keychain-test"));
    secrets.delete(&name).unwrap();
    assert_eq!(secrets.get(&name).unwrap(), None);
}

#[test]
fn the_tray_should_show_once_the_window_does() {
    assert_eq!(tray_step(false, None, true), TrayStep::Stay);
    assert_eq!(tray_step(true, None, true), TrayStep::Show);
}

#[test]
fn a_shown_tray_should_stay_while_the_window_is_open_minimized_or_closed() {
    assert_eq!(tray_step(true, Some(false), true), TrayStep::Stay);
    assert_eq!(tray_step(false, Some(false), true), TrayStep::Stay);
}

#[test]
fn a_tray_lost_while_the_window_shows_should_be_tried_again_when_due() {
    assert_eq!(tray_step(true, Some(true), false), TrayStep::LetGo);
    assert_eq!(tray_step(true, None, false), TrayStep::Stay);
    assert_eq!(tray_step(true, None, true), TrayStep::Show);
}

#[test]
fn a_tray_lost_while_the_window_is_closed_should_quit() {
    assert_eq!(tray_step(false, Some(true), true), TrayStep::Quit);
}

#[test]
fn themes_and_their_choices_should_survive_saving_and_loading_settings() {
    let colors = |dark| crate::state::default_colors(dark);
    let theme = CustomTheme {
        id: 4,
        name: "Ember".into(),
        light: colors(false),
        dark: colors(true),
        hand_set: vec![(crate::state::EditMode::Dark, crate::state::Role::OwnBubble)],
    };
    // Saved colours are hex: a theme read back from hex reads back the same again.
    let theme = CustomTheme::from_saved(&theme.saved());
    let settings = Settings {
        light_theme: ThemeId::Custom(4),
        dark_theme: ThemeId::Omarchy,
        themes: vec![theme],
        ..Settings::fixed_english()
    };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();
    assert_eq!(load_settings(&prefs), settings);
}

#[test]
fn older_settings_should_paint_with_the_default_theme() {
    let settings = load_settings(&Prefs::memory());
    assert_eq!((settings.light_theme, settings.dark_theme), (ThemeId::default(), ThemeId::default()));
}

#[test]
fn keeping_the_themes_own_accent_should_survive_saving_and_loading_settings() {
    let settings = Settings { system_accent: false, ..Settings::fixed_english() };
    let mut prefs = Prefs::memory();
    write_settings(&mut prefs, &settings).unwrap();
    assert!(!load_settings(&prefs).system_accent);
}

#[test]
fn older_settings_should_follow_the_system_accent() {
    assert!(load_settings(&Prefs::memory()).system_accent);
}
