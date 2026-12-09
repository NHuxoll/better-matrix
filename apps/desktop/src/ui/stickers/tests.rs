use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::state::State;
use crate::{demo, ui};

fn runtime(scene: fn(&mut State)) -> Runtime<State> {
    let mut state = State::detached();
    scene(&mut state);
    let mut rt = Runtime::new(state, ui::view, (1200.0, 760.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(0.0);
}

fn focus(rt: &mut Runtime<State>, key: &'static str) {
    rt.update(move |_, tx| tx.focus(key, true));
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some(key));
}

#[test]
fn the_arrows_should_move_down_the_gif_grid_to_the_gif_below() {
    let mut rt = runtime(demo::gif_picker);
    focus(&mut rt, "gif-demo0");
    press(&mut rt, Key::Down);
    assert_eq!(rt.presented_focus_key(), Some("gif-demo2"));
    press(&mut rt, Key::Right);
    assert_eq!(rt.presented_focus_key(), Some("gif-demo3"));
}

#[test]
fn the_arrows_should_move_down_the_stickers_from_one_pack_to_the_next() {
    let mut rt = runtime(|s| {
        demo::typing(s, "");
        s.popover = Some(crate::state::Popover::Stickers(crate::state::ComposerTarget::Room));
    });
    let below = format!("sticker-{}/-ship_it", demo::DEMO_THREAD.0);
    focus(&mut rt, "sticker-user-wave");
    press(&mut rt, Key::Down);
    assert_eq!(rt.presented_focus_key(), Some(below.as_str()));
    press(&mut rt, Key::Up);
    assert_eq!(rt.presented_focus_key(), Some("sticker-user-wave"));
}

#[test]
fn enter_on_a_focused_sticker_should_send_it() {
    let mut rt = runtime(|s| {
        demo::typing(s, "");
        s.popover = Some(crate::state::Popover::Stickers(crate::state::ComposerTarget::Room));
    });
    focus(&mut rt, "sticker-user-wave");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.popover, None, "sent, the picker closes");
}
