use carry_desktop::{locate::grid_frame, marker::Rect};

const W: usize = 840;
const H: usize = 550;
const WIDTHS: [f64; 4] = [80., 128., 96., 88.];
const HEIGHTS: [f64; 5] = [32., 24., 36., 36., 28.];

fn picture(tables: &[(usize, usize, f64)]) -> Vec<u8> {
    let mut rgba = vec![255; W * H * 4];
    let mut line = |x, y| {
        let start = 4 * (y * W + x);
        rgba[start..start + 3].fill(215);
    };
    for &(x, y, zoom) in tables {
        for left in [0., 80., 208., 304., 392.] {
            for i in 0..=(156. * zoom) as usize {
                line(x + (left * zoom) as usize, y + i);
            }
        }
        for top in [0., 32., 56., 92., 128., 156.] {
            for j in 0..=(392. * zoom) as usize {
                line(x + j, y + (top * zoom) as usize);
            }
        }
    }
    for i in 0..H {
        line(798, i);
    }
    for j in 0..W {
        line(j, 23);
    }
    rgba
}

#[test]
fn the_visible_grid_follows_zoom_and_sheet_origin_independently_of_the_window() {
    for (x, y, scale) in [(7, 53, 0.75), (88, 81, 1.25), (143, 114, 1.5)] {
        let pixels = picture(&[(x, y, scale)]);
        let rect = grid_frame(&pixels, W, H, &WIDTHS, &HEIGHTS).unwrap();
        assert!((rect.x - x as f64).abs() <= 1.);
        assert!((rect.y - y as f64).abs() <= 1.);
        assert!((rect.width - 392. * scale).abs() <= 1.);
        assert!((rect.height - 156. * scale).abs() <= 1.);
    }
}

#[test]
fn a_tall_sidebar_does_not_hide_a_short_table() {
    let pixels = picture(&[(39, 75, 0.4)]);
    let rect = grid_frame(&pixels, W, H, &WIDTHS, &HEIGHTS).unwrap();
    assert!((rect.x - 39.).abs() <= 1.);
    assert!((rect.y - 75.).abs() <= 1.);
    assert!((rect.width - 156.8).abs() <= 1.);
    assert!((rect.height - 62.4).abs() <= 1.);
}

#[test]
fn a_short_second_table_makes_an_otherwise_unique_match_ambiguous() {
    let pixels = picture(&[(39, 75, 1.), (465, 298, 0.4)]);
    assert_eq!(grid_frame(&pixels, W, H, &WIDTHS, &HEIGHTS), None);
}

#[test]
fn ambiguous_missing_or_mismatched_table_measurements_never_guess_a_position() {
    let find = |image: &[u8]| -> Option<Rect> { grid_frame(image, W, H, &WIDTHS, &HEIGHTS) };
    assert_eq!(find(&picture(&[(39, 75, 1.), (39, 298, 1.)])), None);
    assert_eq!(find(&picture(&[])), None);
    assert_eq!(find(&[0; 11]), None);
    let image = picture(&[(51, 106, 1.)]);
    assert_eq!(
        grid_frame(&image, W, H, &[95., 113., 96., 88.], &HEIGHTS),
        None
    );
    assert_eq!(
        grid_frame(&image, W, H, &WIDTHS, &[0., 56., 36., 36., 28.]),
        None
    );
}

#[test]
fn a_bottom_selection_outline_does_not_move_the_right_grid_edge() {
    let mut image = picture(&[(39, 75, 1.0)]);
    for y in 140..230 {
        let start = 4 * (W * y + 433);
        image[start..start + 3].fill(69);
    }
    let frame = grid_frame(&image, W, H, &WIDTHS, &HEIGHTS).unwrap();
    assert_eq!(frame.width, 392.);
}
