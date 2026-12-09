use rune::{Env, Runtime, SystemAccent, oklch};

use crate::state::{SettingsSection, State};
use crate::{demo, ui};

fn appearance() -> Runtime<State> {
    let mut state = State::detached();
    demo::seed(&mut state);
    state.open_settings();
    state.show_settings_section(SettingsSection::Appearance);
    let mut rt = Runtime::new(state, ui::view, (1200.0, 1000.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

/// The fill of the chosen colour-mode card's border: the accent the app paints with.
fn accent(rt: &Runtime<State>) -> Option<rune::Color> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some("appearance-system")).expect("card").border_color
}

#[test]
fn the_systems_accent_should_colour_the_default_theme() {
    let mut rt = appearance();
    let before = accent(&rt);
    let green = oklch(0.65, 0.2, 145.0);
    rt.set_system_accent(SystemAccent::new(green, green));
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert_ne!(accent(&rt), before);
    rt.click("theme-system-accent");
    assert!(!rt.state.settings.system_accent);
    // Colours ease to their new values.
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert_eq!(accent(&rt), before, "the theme's own accent again");
}

#[test]
fn the_systems_text_size_should_scale_the_interface_and_say_so() {
    let mut rt = appearance();
    assert!(rt.find("zoom-system").is_none());
    rt.set_system_text_scale(1.25);
    rt.frame(0.0);
    assert!(rt.find("zoom-system").is_some());
    assert!((rt.zoom() - 1.25).abs() < 0.001, "{}", rt.zoom());
}
