mod draw;
mod ghost;
mod keys;
mod marker;
mod preview;

pub(crate) use self::{
    draw::{hex as colour, label, rgb, screen},
    ghost::{Area, Ghost, cell, file, text},
    keys::{front_bundle, frontmost, in_front},
    marker::{Offer, Stop, cursor_colour, set_cursor_colour},
    preview::{anchored, anchored_at, preview, suggest},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pick {
    Primary,
    All,
    Dismissed,
    TimedOut,
    Interrupted,
}
