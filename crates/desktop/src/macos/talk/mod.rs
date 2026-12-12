mod focus;
mod keys;
mod speech;

pub(super) use self::{
    focus::focus,
    keys::{pressed, tab_ups, talk_down, watch},
    speech::{Engine, Grant, Offline, engine, hear, microphone, recognition},
};
