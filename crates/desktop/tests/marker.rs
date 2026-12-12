use carry_desktop::marker::{
    COLOUR_KEY, CURSOR, Colour, Defaults, Placed, Rect, Spot, Steps, TIP, Tab, choose, colour,
    place,
};
use std::collections::HashMap;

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

#[test]
fn tab_accepts_each_form_field_and_the_last_tab_finishes() {
    let mut steps = Steps::new(3);
    assert_eq!(steps.at(), 0);
    assert_eq!(steps.tab(), Tab::Next(1));
    assert_eq!(steps.at(), 1);
    assert_eq!(steps.tab(), Tab::Next(2));
    assert_eq!(steps.tab(), Tab::Finish);
    assert_eq!(steps.tab(), Tab::Finish);
}

#[test]
fn a_single_stop_finishes_on_the_first_tab() {
    assert_eq!(Steps::new(1).tab(), Tab::Finish);
    assert_eq!(Steps::new(0).tab(), Tab::Finish);
}

#[test]
fn the_cell_marker_follows_the_value_and_stays_inside_its_row() {
    let cell = area(400., 300., 150., 40.);
    let placed = place(Spot::Cell, cell, 470., SCREEN);
    let (x, _) = tip(placed);
    assert!(x > 470. && x < 476., "tip at {x}");
    assert_eq!(placed.size, CURSOR);
    assert!(placed.y >= cell.y && placed.y + placed.size <= cell.y + cell.height);
    let short = area(400., 300., 150., 16.);
    let placed = place(Spot::Cell, short, 470., SCREEN);
    assert!(placed.size < CURSOR);
    assert!(placed.y >= short.y && placed.y + placed.size <= short.y + short.height);
}

#[test]
fn the_text_box_marker_sits_at_the_bottom_under_the_caret() {
    let body = area(100., 200., 500., 300.);
    let placed = place(Spot::TextBox, body, 380., SCREEN);
    let (x, _) = tip(placed);
    assert!((x - 106.).abs() < 1., "tip at {x}");
    let bottom = placed.y + placed.size;
    assert!(bottom <= 500. && bottom > 490., "bottom at {bottom}");
}

#[test]
fn the_field_marker_hangs_under_the_active_field_after_its_value() {
    let field = area(100., 200., 400., 22.);
    let placed = place(Spot::Field, field, 180., SCREEN);
    let (x, y) = tip(placed);
    assert!(x > 180. && x < 186., "tip at {x}");
    assert!(y > 211. && y < 222., "tip at {y}");
    assert!(placed.y + placed.size > 222.);
}

#[test]
fn a_text_box_taller_than_the_screen_keeps_the_marker_on_screen() {
    let body = area(100., 200., 500., 2000.);
    let placed = place(Spot::TextBox, body, 380., SCREEN);
    assert!(placed.y + placed.size <= SCREEN.height);
    assert!(placed.y >= body.y);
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
