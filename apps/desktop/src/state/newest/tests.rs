use super::{JumpButton, NewestJump};

fn scrolled(far: bool, unread: Option<&str>) -> NewestJump {
    let mut jump = NewestJump::default();
    jump.rows_shown(unread.map(str::to_owned));
    jump.far_from_bottom(far);
    jump
}

#[test]
fn a_timeline_near_its_bottom_should_hide_the_button() {
    assert_eq!(scrolled(false, Some("marker")).button, JumpButton::Hidden);
}

#[test]
fn a_timeline_a_screen_away_should_show_the_button() {
    assert_eq!(scrolled(true, None).button, JumpButton::Newest);
}

#[test]
fn a_new_divider_below_should_be_where_the_button_goes_first() {
    assert_eq!(scrolled(true, Some("marker")).button, JumpButton::Unread("marker".into()));
}

#[test]
fn with_the_divider_reached_the_button_should_go_to_the_newest() {
    let mut jump = scrolled(true, Some("marker"));
    assert!(jump.rows_shown(None));
    assert_eq!(jump.button, JumpButton::Newest);
}

#[test]
fn a_closed_button_should_stay_closed_until_the_bottom_is_reached() {
    let mut jump = scrolled(true, None);
    jump.dismiss();
    assert!(!jump.rows_shown(None));
    assert_eq!(jump.button, JumpButton::Dismissed);
    jump.far_from_bottom(false);
    jump.far_from_bottom(true);
    assert_eq!(jump.button, JumpButton::Newest);
}

#[test]
fn a_report_that_changes_nothing_should_say_so() {
    let mut jump = scrolled(true, None);
    assert!(!jump.rows_shown(None));
}

#[test]
fn the_next_rooms_timeline_should_wait_for_its_viewport_then_keep_where_it_stands() {
    let mut jump = scrolled(true, Some("marker"));
    jump.dismiss();
    jump.timeline_changed();
    // The next room's rows report in its first frame, before its viewport does.
    jump.rows_shown(None);
    assert_eq!(jump.button, JumpButton::Hidden);
    let mut tx = rune::Tx::default();
    jump.poll(&mut tx);
    assert_eq!(jump.button, JumpButton::Hidden);
    // The viewport, still far, said nothing new: once the wait is over, the button shows.
    jump.hold = super::Hold::Frames { left: 1, seen: f64::MIN };
    assert!(jump.poll(&mut tx));
    assert_eq!(jump.button, JumpButton::Newest);
}
