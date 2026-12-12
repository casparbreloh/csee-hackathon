use super::wake;
use carry_desktop::shell::Wake;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, Sel},
    sel,
};
use objc2_app_kit::{
    NSMenu, NSMenuDelegate, NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Active,
    PauseHour,
    Draw,
    Permissions,
    Quit,
    RunBackground,
    ApplyJob,
    DiscardJob,
    Chat,
    Allow,
    Colour(usize),
    Settings(usize),
    Forget(usize),
    ForgetAll,
}

const COLOUR: isize = 100;
const SETTINGS: isize = 200;
const FORGET: isize = 300;

impl Action {
    pub(super) fn tag(self) -> isize {
        match self {
            Self::Active => 1,
            Self::PauseHour => 2,
            Self::Draw => 3,
            Self::Permissions => 4,
            Self::Quit => 5,
            Self::RunBackground => 6,
            Self::ApplyJob => 7,
            Self::DiscardJob => 8,
            Self::Chat => 9,
            Self::Allow => 10,
            Self::Colour(index) => COLOUR + index as isize,
            Self::Settings(index) => SETTINGS + index as isize,
            Self::Forget(index) => FORGET + index as isize,
            Self::ForgetAll => 11,
        }
    }

    fn from_tag(tag: isize) -> Option<Self> {
        Some(match tag {
            1 => Self::Active,
            2 => Self::PauseHour,
            3 => Self::Draw,
            4 => Self::Permissions,
            5 => Self::Quit,
            6 => Self::RunBackground,
            7 => Self::ApplyJob,
            8 => Self::DiscardJob,
            9 => Self::Chat,
            10 => Self::Allow,
            11 => Self::ForgetAll,
            COLOUR..SETTINGS => Self::Colour((tag - COLOUR) as usize),
            SETTINGS..FORGET => Self::Settings((tag - SETTINGS) as usize),
            FORGET.. => Self::Forget((tag - FORGET) as usize),
            _ => return None,
        })
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CarryShellTarget"]
    #[ivars = RefCell<Vec<isize>>]
    pub(super) struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            println!("Menu opened");
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            println!("Menu closed");
        }
    }

    impl Target {
        #[unsafe(method(activated:))]
        fn activated(&self, _notification: &AnyObject) {
            wake::mark("app activated");
            wake::post(Wake::Activated);
        }

        #[unsafe(method(pick:))]
        fn pick(&self, sender: &AnyObject) {
            let tag: isize = unsafe { msg_send![sender, tag] };
            self.ivars().borrow_mut().push(tag);
        }
    }
);

impl Target {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::new(Vec::new()));
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn watch_activations(&self) {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        unsafe {
            center.addObserver_selector_name_object(
                self,
                sel!(activated:),
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
            );
        }
    }

    pub(super) fn unwatch(&self) {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        unsafe { center.removeObserver(self) };
    }

    pub(super) fn action() -> Sel {
        sel!(pick:)
    }

    pub(super) fn drain(&self) -> Vec<Action> {
        self.ivars()
            .take()
            .into_iter()
            .filter_map(Action::from_tag)
            .collect()
    }
}
