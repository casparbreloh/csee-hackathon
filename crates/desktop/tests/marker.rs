use carry_agent::{Field, OfferExit, Target};
use carry_desktop::marker::{
    COLOUR_KEY, CURSOR, Colour, Defaults, Input, Keys, Pick, Placed, Rect, Spot, TIP,
    active_marker, choose, colour, lines, place,
};
use std::{cell::Cell, collections::HashMap, time::Duration};

#[test]
fn an_expired_candidate_releases_tab_even_between_marker_ticks() {
    let expired = Cell::new(false);
    let mut keys = Keys::new(false, || expired.get().then_some(OfferExit::TimedOut));
    assert_eq!(keys.poll(Duration::ZERO), None);
    expired.set(true);
    assert!(!keys.intercept(Input::TabDown, Duration::from_millis(1)));
    assert_eq!(keys.poll(Duration::from_millis(30)), Some(Pick::TimedOut));
}

#[test]
fn a_superseded_marker_stops_waiting_for_a_key_and_passes_through_later_tabs() {
    let mut keys = Keys::new(false, || Some(OfferExit::Superseded));
    assert_eq!(keys.poll(Duration::ZERO), Some(Pick::Interrupted));
    assert!(!keys.intercept(Input::TabDown, Duration::from_secs(1)));
}

#[test]
fn a_current_marker_intercepts_one_acceptance_and_keeps_the_demo_time_limit() {
    let mut keys = Keys::new(false, || None);
    assert!(keys.intercept(Input::TabDown, Duration::from_secs(14)));
    assert!(!keys.intercept(Input::TabDown, Duration::from_secs(14)));
    assert_eq!(keys.poll(Duration::from_secs(15)), Some(Pick::Primary));
    let mut keys = Keys::new(false, || None);
    assert!(!keys.intercept(Input::All, Duration::from_secs(15)));
    assert_eq!(keys.poll(Duration::from_secs(15)), Some(Pick::TimedOut));
}

#[derive(Default)]
struct Memory(HashMap<String, String>);

impl Defaults for Memory {
    fn read(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn write(&mut self, key: &str, value: &str) {
        self.0.insert(key.into(), value.into());
    }
}

const SCREEN: Rect = Rect {
    x: 0.,
    y: 0.,
    width: 1440.,
    height: 900.,
};

fn tip(placed: Placed) -> (f64, f64) {
    (
        placed.x + TIP.0 * placed.size,
        placed.y + TIP.1 * placed.size,
    )
}

fn area(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn form() -> Target {
    Target::Text {
        fields: ["Owner", "Queue", "Status"]
            .map(|label| Field {
                label: label.to_owned(),
                value: "Fictional".into(),
                before: None,
                guessed: false,
            })
            .to_vec(),
    }
}

#[test]
fn one_tab_accepts_the_whole_form_at_the_visible_marker() {
    let markers = [(20., 55.), (30., 80.), (60., 105.)];
    let areas = markers.map(|(x, y)| Some(area(x, y, 100., 22.)));
    let active = active_marker(&form(), &areas).unwrap();
    let mut keys = Keys::new(false, || None);
    assert!(keys.intercept(Input::TabDown, Duration::ZERO));
    assert_eq!(keys.poll(Duration::ZERO), Some(Pick::Primary));
    assert_eq!(active, 2);
}

#[test]
fn the_marker_follows_the_bottom_right_edit_even_when_rows_arrive_out_of_order() {
    let positions = [
        area(300., 200., 100., 22.),
        area(200., 200., 100., 22.),
        area(400., 130., 100., 22.),
    ];
    for expected in [0, 1, 2] {
        let mut rows = positions;
        rows.rotate_right(expected);
        assert_eq!(carry_desktop::marker::last_marker(rows), Some(expected));
        assert_eq!(active_marker(&form(), &rows.map(Some)), Some(expected));
    }
}

#[test]
fn a_partial_form_cannot_offer_unseen_fields() {
    let areas = [Some(SCREEN), None, Some(SCREEN)];
    assert_eq!(active_marker(&form(), &areas), None);
    for shown in [0, 1, 2, 4] {
        assert_eq!(active_marker(&form(), &vec![Some(SCREEN); shown]), None);
    }
}

#[test]
fn a_row_keeps_its_last_cell_and_explicit_all_rows_control() {
    let target = Target::Cells {
        table: "Cases".into(),
        row: "R-5".into(),
        values: ["Team", "Stage"]
            .map(|column| carry_agent::Cell {
                column: column.to_owned(),
                value: "Check".into(),
                before: None,
                guessed: false,
            })
            .to_vec(),
    };
    assert_eq!(active_marker(&target, &[Some(SCREEN); 2]), Some(1));
    assert_eq!(active_marker(&target, &[Some(SCREEN)]), None);
    let mut keys = Keys::new(false, || None);
    assert!(keys.intercept(Input::All, Duration::ZERO));
    assert_eq!(keys.poll(Duration::ZERO), Some(Pick::All));
}

#[test]
fn escape_dismisses_only_the_offer_and_other_input_reaches_the_app() {
    for (input, response) in [
        (Input::Dismiss, Pick::Dismissed),
        (Input::Interrupt, Pick::Interrupted),
    ] {
        let mut keys = Keys::new(false, || None);
        assert_eq!(
            keys.intercept(input, Duration::ZERO),
            input == Input::Dismiss
        );
        assert!(!keys.intercept(Input::TabDown, Duration::from_millis(10)));
        assert_eq!(keys.poll(Duration::from_millis(30)), Some(response));
    }
}

#[test]
fn a_talk_enabled_marker_requires_one_uninterrupted_tap() {
    let mut keys = Keys::new(true, || None);
    assert!(!keys.intercept(Input::TabUp, Duration::ZERO));
    assert!(keys.intercept(Input::TabDown, Duration::from_millis(10)));
    assert_eq!(keys.poll(Duration::from_millis(20)), None);
    assert!(keys.intercept(Input::TabUp, Duration::from_millis(30)));
    assert_eq!(keys.poll(Duration::from_millis(40)), Some(Pick::Primary));
    let mut keys = Keys::new(true, || None);
    assert!(keys.intercept(Input::TabDown, Duration::ZERO));
    assert_eq!(keys.poll(Duration::from_millis(250)), Some(Pick::Talk));
    assert!(!keys.intercept(Input::TabUp, Duration::from_millis(300)));
}

#[test]
fn a_release_after_a_delayed_tick_cannot_accept_or_start_listening() {
    let mut keys = Keys::new(true, || None);
    assert!(keys.intercept(Input::TabDown, Duration::ZERO));
    assert!(keys.intercept(Input::TabUp, Duration::from_millis(270)));
    assert_eq!(keys.poll(Duration::from_millis(280)), None);
    assert!(!keys.pressed());
}

#[test]
fn changing_focus_or_chording_before_release_never_confirms_a_tap() {
    let active = Cell::new(true);
    let mut keys = Keys::new(true, || {
        (!active.get()).then_some(OfferExit::ContextChanged)
    });
    assert!(keys.intercept(Input::TabDown, Duration::ZERO));
    active.set(false);
    assert!(!keys.intercept(Input::TabUp, Duration::from_millis(20)));
    assert_eq!(
        keys.poll(Duration::from_millis(30)),
        Some(Pick::Interrupted)
    );
    let mut keys = Keys::new(true, || None);
    assert!(keys.intercept(Input::TabDown, Duration::ZERO));
    assert!(!keys.intercept(Input::Interrupt, Duration::from_millis(10)));
    assert!(!keys.intercept(Input::TabUp, Duration::from_millis(20)));
    assert_eq!(
        keys.poll(Duration::from_millis(30)),
        Some(Pick::Interrupted)
    );
}

#[test]
fn the_cell_marker_follows_the_value_and_stays_inside_its_row() {
    let cell = area(400., 300., 70., 40.);
    let placed = place(Spot::Cell, cell, &[SCREEN]).unwrap();
    let (x, _) = tip(placed);
    assert_eq!(x, 476.);
    assert_eq!(placed.size, CURSOR);
    assert!(placed.y >= cell.y && placed.y + placed.size <= cell.y + cell.height);
    let short = area(400., 300., 70., 16.);
    let placed = place(Spot::Cell, short, &[SCREEN]).unwrap();
    assert!(placed.size < CURSOR);
    assert!(placed.y >= short.y && placed.y + placed.size <= short.y + short.height);
}

#[test]
fn a_wrapped_text_box_follows_the_short_last_line() {
    let last = area(106., 232., 123., 16.);
    let placed = place(Spot::TextBox, last, &[SCREEN]).unwrap();
    let (x, y) = tip(placed);
    assert_eq!(x, 235.);
    assert!(y > 232. && y < 248., "tip at {y}");
}

#[test]
fn a_marker_by_the_right_edge_stays_wholly_on_its_own_display() {
    let left = area(-1280., -100., 1280., 800.);
    let field = area(-180., 670., 174., 24.);
    assert!(place(Spot::Field, field, &[left]).is_none());
    let room = field.room(&[left]).unwrap();
    let placed = place(Spot::Field, room, &[left]).unwrap();
    assert_eq!(placed.tip().0, room.x + room.width + 6.);
    assert!(placed.x + placed.size <= 0.);
    assert!(placed.y + placed.size <= 700.);
}

#[test]
fn the_field_marker_is_centered_in_the_active_field_after_its_value() {
    let field = area(100., 200., 80., 22.);
    let placed = place(Spot::Field, field, &[SCREEN]).unwrap();
    let (x, y) = tip(placed);
    assert_eq!(x, 186.);
    assert!(y > 200. && y < 222.);
    assert_eq!(placed.y + placed.size / 2., 211.);
}

#[test]
fn a_text_box_taller_than_the_screen_keeps_the_marker_on_screen() {
    let visible = area(100., 200., 500., 2000.).room(&[SCREEN]).unwrap();
    assert_eq!(visible.height, 700.);
    let body = area(visible.x, visible.y + visible.height - 16., 274., 16.);
    let placed = place(Spot::TextBox, body, &[SCREEN]).unwrap();
    assert!(placed.y + placed.size <= SCREEN.height);
    assert!(placed.y + placed.size > body.y);
}

#[test]
fn single_line_fields_and_text_boxes_are_told_apart_by_height() {
    assert_eq!(Spot::text(&area(0., 0., 300., 22.)), Spot::Field);
    assert_eq!(Spot::text(&area(0., 0., 300., 300.)), Spot::TextBox);
}

#[test]
fn the_cursor_colour_defaults_to_slate_and_survives_a_restart() {
    let mut defaults = Memory::default();
    assert_eq!(colour(&defaults), Colour::Slate);
    assert_eq!(Colour::Slate.hex(), 0x8a90a6);
    choose(&mut defaults, Colour::Coral);
    let restarted = Memory(defaults.0.clone());
    assert_eq!(colour(&restarted), Colour::Coral);
    assert_eq!(colour(&restarted).hex(), 0xff6b5e);
}

#[test]
fn an_unknown_stored_colour_falls_back_to_slate() {
    let mut defaults = Memory::default();
    defaults.write(COLOUR_KEY, "Chartreuse");
    assert_eq!(colour(&defaults), Colour::Slate);
}

#[test]
fn six_named_presets_with_distinct_colours() {
    let names = Colour::ALL.map(Colour::name);
    assert_eq!(names, ["Slate", "Coral", "Iris", "Tangerine", "Sky", "Ink"]);
    let mut hexes = Colour::ALL.map(Colour::hex).to_vec();
    hexes.sort_unstable();
    hexes.dedup();
    assert_eq!(hexes.len(), 6);
    assert_eq!(Colour::Ink.hex(), 0x2b2d33);
}

#[test]
fn measured_lines_preserve_paragraphs_and_wrap_on_graphemes() {
    let measure = |s: &str| {
        s.chars()
            .map(|c| match c {
                'W' => 3.,
                '\u{301}' => 0.,
                _ => 1.,
            })
            .sum::<f64>()
    };
    assert_eq!(
        lines("Wi to\n\nWe\u{301}Wi\n", 4., 7, measure),
        ["Wi", "to", "", "We\u{301}", "Wi", ""]
    );
    assert_eq!(lines("Wi to", 4., 1, measure), ["W…"]);
    assert_eq!(lines("Wi to", 0., 1, measure), Vec::<String>::new());
}

#[test]
fn displays_above_the_main_screen_and_gaps_use_quartz_points() {
    let upper = area(240., 900., 1024., 768.).flipped(SCREEN.height);
    assert_eq!(upper, area(240., -768., 1024., 768.));
    let screens = [SCREEN, upper];
    let row = area(400., -150., 96., 22.);
    let at = place(Spot::Cell, row, &screens).unwrap();
    assert_eq!(at.tip().0, 502.);
    assert!(at.tip().1 < -128.);
    for x in [20., f64::NAN, f64::INFINITY] {
        assert!(place(Spot::Field, area(x, -150., 100., 22.), &screens).is_none());
    }
}

#[test]
fn a_pill_can_move_around_the_tip_without_covering_the_last_word() {
    let at = place(Spot::File, area(1280., 873., 134., 24.), &[SCREEN]).unwrap();
    let pill = at.pill(SCREEN, 48., 17.);
    assert!(pill.x + pill.width <= SCREEN.width);
    assert!(pill.y + pill.height <= at.y);
    assert_eq!(at.tip().0, 1420.);
}

#[test]
fn the_rounded_tab_pill_fits_on_the_same_screen_even_over_a_display_gap() {
    let second = area(-880., -250., 880., 600.);
    let at = place(Spot::Cell, area(-60., -150., 34., 28.), &[SCREEN, second]).unwrap();
    let pill = at.pill(second, 38., 18.);
    assert!(pill.x + pill.width <= 0.);
    assert!(pill.y > -122.);
}

#[test]
fn measured_room_keeps_the_tip_after_text_at_a_display_edge() {
    let body = area(1300., 100., 140., 200.);
    let room = body.room(&[SCREEN]).unwrap();
    let line = Rect {
        height: 16.,
        ..room
    };
    let placed = place(Spot::TextBox, line, &[SCREEN]).unwrap();
    assert!(placed.tip().0 > line.x + line.width);
    assert!(placed.x + placed.size <= SCREEN.width);
    let above = area(0., -200., 400., 100.);
    assert!(above.room(&[SCREEN]).is_none());
}

#[test]
fn explicit_line_breaks_and_long_words_share_the_visible_line_budget() {
    let width = |s: &str| s.chars().count() as f64;
    assert_eq!(
        lines("a\r\nb\rc\u{2028}d", 3., 4, width),
        ["a", "b", "c", "d"]
    );
    assert_eq!(lines("abcdefgh", 3., 2, width), ["abc", "de…"]);
    assert_eq!(lines("ab cd ef", 4., 3, width), ["ab", "cd", "ef"]);
}

#[test]
fn malformed_frames_cannot_become_display_sized_ghosts() {
    for size in [f64::NAN, f64::INFINITY, -1.] {
        assert!(area(30., 50., size, 22.).room(&[SCREEN]).is_none());
        assert!(area(30., 50., 180., size).room(&[SCREEN]).is_none());
    }
}

#[test]
fn the_tab_pill_follows_the_carry_pointer_and_centers_on_the_line() {
    for spot in [Spot::Cell, Spot::Field, Spot::File, Spot::TextBox] {
        let line = area(240., 90., 85., 26.);
        let at = place(spot, line, &[SCREEN]).unwrap();
        let badge = at.pill(SCREEN, 36., 18.);
        assert_eq!(at.tip().0 - (line.x + line.width), 6.);
        assert_eq!(badge.x, at.x + at.size + 2.);
        assert_eq!(badge.y + badge.height / 2., 103.);
    }
}

#[test]
fn the_tab_hint_is_large_on_spacious_rows_and_stays_within_a_short_row() {
    let tall = place(Spot::Cell, area(40., 115., 160., 55.), &[SCREEN]).unwrap();
    assert_eq!(tall.size, 24.);
    let small = place(Spot::Cell, area(40., 115., 160., 18.), &[SCREEN]).unwrap();
    assert!(small.size <= 16.);
}

#[test]
fn the_tab_pointer_and_shortcut_share_the_same_high_contrast_accent() {
    use carry_desktop::marker::{TAB_INK, TAB_LABEL};
    assert_eq!(TAB_LABEL, "⇥ Tab");
    let channel =
        |shift: u32| ((f64::from((TAB_INK >> shift) & 255) / 255. + 0.055) / 1.055).powf(2.4);
    let luminance = 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0);
    assert!(1.05 / (luminance + 0.05) >= 4.5);
    assert!(channel(0) > channel(16) * 2.);
}

#[test]
fn an_inline_edit_must_show_the_complete_value_before_it_can_take_tab() {
    use carry_desktop::marker::fits_inline;
    assert!(fits_inline("Pickup", 56., 56.));
    assert!(!fits_inline("Pickup", 56., 55.99));
    assert!(!fits_inline("Pickup\nlater", 56., 140.));
    assert!(!fits_inline("Pickup", f64::NAN, 140.));
    assert!(!fits_inline("Pickup", 56., f64::INFINITY));
}

#[test]
fn a_modifier_or_click_since_the_preview_releases_the_next_tab() {
    use carry_desktop::activity::still_selected;
    let before = [u32::MAX, 1, 1, 0, 0, 0, 14];
    for index in 1..before.len() {
        let mut after = before;
        after[index] += 1;
        let mut keys = Keys::new(false, || {
            (!still_selected(before, after)).then_some(OfferExit::ContextChanged)
        });
        assert!(!keys.intercept(Input::TabDown, Duration::from_millis(80)));
        assert_eq!(
            keys.poll(Duration::from_millis(100)),
            Some(Pick::Interrupted)
        );
    }
    let mut tab = before;
    tab[0] = 0;
    assert!(still_selected(before, tab));
    tab[0] += 1;
    assert!(!still_selected(before, tab));
}
