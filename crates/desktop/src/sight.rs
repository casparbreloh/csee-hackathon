use carry_agent::request::commands;
use carry_observation::changes::DENIED_APPS;

pub const SETTING: &str = "CARRY_CHAT_SCREEN";
pub const HINT: &str = "Allow Screen Recording so I can see your window.";
const SHARED: &str = "front window shared with each question";

pub struct Front {
    pub bundle: Option<String>,
    pub secure: bool,
    pub own: bool,
}

pub trait Camera {
    fn permitted(&mut self) -> bool;
    fn front(&mut self) -> Option<Front>;
    fn capture(&mut self) -> Option<Vec<u8>>;
}

#[derive(Default)]
pub struct Glance {
    pub image: Option<Vec<u8>>,
    pub screen: String,
    pub hint: Option<&'static str>,
}

pub struct Sight {
    on: bool,
    hinted: bool,
}

fn off(reason: &str) -> Glance {
    Glance {
        screen: format!("off, {reason}"),
        ..Glance::default()
    }
}

impl Sight {
    pub fn new(setting: Option<&str>) -> Self {
        Self {
            on: setting.is_none_or(|value| value.trim() != "0"),
            hinted: false,
        }
    }

    pub fn glance(&mut self, text: &str, model: bool, camera: &mut impl Camera) -> Glance {
        if !self.on {
            return off(&format!("{SETTING}=0"));
        }
        if !model {
            return off("no model to look with");
        }
        if text.trim().is_empty() || commands(text) {
            return Glance {
                screen: SHARED.to_owned(),
                ..Glance::default()
            };
        }
        if !camera.permitted() {
            let hint = (!self.hinted).then_some(HINT);
            self.hinted = true;
            return Glance {
                hint,
                ..off("Screen Recording permission is missing")
            };
        }
        let Some(front) = camera.front() else {
            return off("no front window");
        };
        if front.own {
            return off("Carry itself is in front");
        }
        if front
            .bundle
            .as_deref()
            .is_some_and(|bundle| DENIED_APPS.contains(&bundle))
        {
            return off("the front app is private");
        }
        if front.secure {
            return off("a password field is focused");
        }
        match camera.capture() {
            Some(image) => Glance {
                image: Some(image),
                screen: SHARED.to_owned(),
                hint: None,
            },
            None => off("the window capture failed"),
        }
    }
}
