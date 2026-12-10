use super::*;

#[test]
fn zooming_in_should_step_to_the_next_level() {
    assert_eq!(Zoom::DEFAULT.larger().percent(), 110);
}

#[test]
fn zooming_out_should_step_to_the_previous_level() {
    assert_eq!(Zoom::DEFAULT.smaller().percent(), 90);
}

#[test]
fn one_hundred_percent_should_draw_at_the_design_size() {
    assert!((Zoom::DEFAULT.factor() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn zoom_should_stop_at_its_smallest_and_largest_levels() {
    assert_eq!(Zoom::from_percent(67).smaller().percent(), 67);
    assert_eq!(Zoom::from_percent(175).larger().percent(), 175);
}

#[test]
fn a_saved_zoom_should_snap_to_the_nearest_level() {
    assert_eq!(Zoom::from_percent(93).percent(), 90);
}

#[test]
fn an_appearance_should_read_back_from_its_id() {
    assert_eq!(Appearance::from_id(Appearance::Dark.id()), Appearance::Dark);
}

#[test]
fn an_unknown_appearance_should_follow_the_system() {
    assert_eq!(Appearance::from_id("sepia"), Appearance::System);
}

#[test]
fn messages_should_lay_out_in_classic_rows_by_default() {
    assert_eq!(Settings::default().message_layout, MessageLayout::Rows);
}

#[test]
fn a_message_layout_should_read_back_from_its_id() {
    assert_eq!(MessageLayout::from_id(MessageLayout::Bubbles.id()), MessageLayout::Bubbles);
}

#[test]
fn an_unknown_message_layout_should_show_classic_rows() {
    assert_eq!(MessageLayout::from_id("cards"), MessageLayout::Rows);
}

#[test]
fn the_default_name_order_should_keep_the_matrix_display_name() {
    assert_eq!(Settings::default().person_name("Hopper, Grace"), "Hopper, Grace");
}

#[test]
fn the_comma_swap_should_keep_both_parts_and_the_comma() {
    assert_eq!(NameFormat::CommaSwap.apply("  García Márquez, Gabriel José  "), "Gabriel José, García Márquez");
}

#[test]
fn comma_to_space_should_show_last_comma_first_as_first_last() {
    assert_eq!(NameFormat::CommaToSpace.apply("Hopper, Grace"), "Grace Hopper");
}

#[test]
fn the_space_swap_should_put_the_last_word_first() {
    assert_eq!(NameFormat::SpaceSwap.apply("Grace Brewster Hopper"), "Hopper Grace Brewster");
}

#[test]
fn space_to_comma_should_show_first_last_as_last_comma_first() {
    assert_eq!(NameFormat::SpaceToComma.apply(" Grace  Hopper "), "Hopper, Grace");
}

#[test]
fn leetspeak_should_swap_every_look_alike_letter_for_its_digit() {
    assert_eq!(NameFormat::Leet.apply("Anna Müller"), "4nn4 Mü113r");
}

#[test]
fn leetspeak_should_leave_user_ids_alone() {
    assert_eq!(NameFormat::Leet.apply("@alice:example.org"), "@alice:example.org");
}

#[test]
fn leetspeak_should_be_saved_and_read_back_as_a_preset() {
    assert_eq!(NameFormat::preset(NameFormat::Leet.id()), NameFormat::Leet);
}

#[test]
fn comma_formats_should_leave_incomplete_and_ambiguous_names_as_entered() {
    for format in [NameFormat::CommaSwap, NameFormat::CommaToSpace] {
        for name in ["Grace Hopper", "Hopper,", ", Grace", "Hopper, Grace, Jr.", "@hopper,grace:example.org"] {
            assert_eq!(format.apply(name), name);
        }
    }
}

#[test]
fn space_formats_should_leave_single_words_comma_names_and_user_ids_as_entered() {
    for format in [NameFormat::SpaceSwap, NameFormat::SpaceToComma] {
        for name in ["Grace", "Hopper, Grace", "@grace hopper:example.org"] {
            assert_eq!(format.apply(name), name);
        }
    }
}

#[test]
fn a_custom_format_should_replace_the_first_match_with_its_groups() {
    let format = NameFormat::Custom(CustomNameFormat::new(r"^(\w+)\s+(\w+)$", "$2, $1").unwrap());
    assert_eq!(format.apply("Grace Hopper"), "Hopper, Grace");
    assert_eq!(format.apply("Grace Brewster Hopper"), "Grace Brewster Hopper");
}

#[test]
fn a_custom_group_number_should_end_where_its_digits_do() {
    let format = NameFormat::Custom(CustomNameFormat::new(r"(\w+)", "$1x").unwrap());
    assert_eq!(format.apply("Grace"), "Gracex");
}

#[test]
fn a_two_digit_group_reference_should_fall_back_to_one_digit_as_in_javascript() {
    let format = NameFormat::Custom(CustomNameFormat::new("^(Jane)$", "$10 Jr.").unwrap());
    assert_eq!(format.apply("Jane"), "Jane0 Jr.");
}

#[test]
fn a_replacement_should_read_dollar_forms_as_javascript_does() {
    let format = NameFormat::Custom(CustomNameFormat::new(r"(\S+), (\S+)", "$2 [$&] $$ $0 $team $3").unwrap());
    assert_eq!(format.apply("Doe, Jane"), "Jane [Doe, Jane] $ $0 $team $3");
}

#[test]
fn a_replacement_should_reach_the_text_around_the_match_and_named_groups() {
    let format = NameFormat::Custom(CustomNameFormat::new("(?<last>Doe)", "$<last>|$`|$'").unwrap());
    assert_eq!(format.apply("Jane Doe Jr"), "Jane Doe|Jane | Jr Jr");
}

#[test]
fn a_replacement_should_write_what_the_phone_writes() {
    // As the Android app (Hermes) shows "Grace Hopper" with this rule.
    let format = NameFormat::Custom(CustomNameFormat::new(r"^(?<f>\S+) (\S+)$", "$2 [$<f>] $10 $& $$ $` $'").unwrap());
    assert_eq!(format.apply("Grace Hopper"), "Hopper [Grace] Grace0 Grace Hopper $  ");
}

#[test]
fn a_custom_format_should_leave_a_missing_name_empty() {
    let format = NameFormat::Custom(CustomNameFormat::new("^(.*)$", "[$1]").unwrap());
    assert_eq!(format.apply(""), "");
}

#[test]
fn a_custom_format_with_an_empty_pattern_should_change_nothing() {
    let format = NameFormat::Custom(CustomNameFormat::new("", "$1").unwrap());
    assert_eq!(format.apply("Grace Hopper"), "Grace Hopper");
}

#[test]
fn a_custom_format_that_empties_a_name_should_show_it_as_set() {
    let format = NameFormat::Custom(CustomNameFormat::new(".*", "").unwrap());
    assert_eq!(format.apply("Grace Hopper"), "Grace Hopper");
}

#[test]
fn a_custom_pattern_that_is_not_a_regular_expression_should_be_refused() {
    assert!(CustomNameFormat::new("(unclosed", "").is_err());
}

#[test]
fn every_preset_should_read_back_from_its_id() {
    for format in NameFormat::PRESETS {
        assert_eq!(NameFormat::preset(format.id()), format);
    }
}

#[test]
fn a_mention_display_name_with_a_colon_should_still_reorder() {
    assert_eq!(mention_name("@Hopper: Ops, Grace", "@grace:x", &NameFormat::CommaSwap), "@Grace, Hopper: Ops");
}

#[test]
fn a_mention_whose_label_is_its_user_id_should_stay_as_entered() {
    let id = "@hopper,grace:x";
    assert_eq!(mention_name(id, id, &NameFormat::CommaSwap), id);
}
