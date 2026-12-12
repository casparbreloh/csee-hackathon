mod focus;
mod keys;
mod speech;

pub(super) use self::{
    focus::focus,
    keys::{poll, shortcut, tab_ups, watch},
    speech::{ENGINE, Engine, Grant, Offline, hear, microphone, recognition},
};
