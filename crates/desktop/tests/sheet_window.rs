#![cfg(target_os = "macos")]

use agent_desktop_core::{
    AdapterError, AppInfo, Deadline, ObservationOps, Rect, SystemOps, WindowInfo, WindowState,
};
use carry_desktop::locate::sheet_window::SheetWindow;

const BUNDLE: &str = "com.apple.Numbers";

struct Desktop(AppInfo, WindowInfo);

impl ObservationOps for Desktop {
    fn focused_app(&self, _: Deadline) -> Result<Option<AppInfo>, AdapterError> {
        Ok(Some(self.0.clone()))
    }
}

impl SystemOps for Desktop {
    fn acquire_interaction_lease(
        &self,
        deadline: Deadline,
    ) -> Result<agent_desktop_core::InteractionLease, AdapterError> {
        agent_desktop_core::InteractionLease::guarded(deadline, ())
    }

    fn focused_window(&self, _: Deadline) -> Result<Option<WindowInfo>, AdapterError> {
        Ok(Some(self.1.clone()))
    }
}

fn sheet() -> Desktop {
    let app = AppInfo {
        name: "Numbers".into(),
        bundle_id: Some(BUNDLE.into()),
        aliases: Vec::new(),
        pid: 7u32.into(),
        process_instance: Some("session".into()),
        presentation: None,
    };
    let window = WindowInfo {
        id: "w-41".into(),
        title: "Budget".into(),
        app: app.name.clone(),
        pid: app.pid,
        process_instance: app.process_instance.clone(),
        bounds: Some(Rect {
            x: -800.,
            y: 30.,
            width: 720.,
            height: 500.,
        }),
        state: WindowState {
            is_focused: true,
            visible: Some(true),
            ..WindowState::default()
        },
    };
    Desktop(app, window)
}

#[test]
fn same_size_sibling_is_not_the_selected_window() {
    let desktop = sheet();
    let selected = SheetWindow::focused(&desktop, BUNDLE, 41).unwrap();
    assert_eq!(selected.number, 41);
    assert_eq!(selected.bounds.x, -800.);
    assert!(SheetWindow::focused(&desktop, BUNDLE, 42).is_none());
}

#[test]
fn a_new_process_reusing_the_window_number_invalidates_placement() {
    let mut desktop = sheet();
    let selected = SheetWindow::focused(&desktop, BUNDLE, 41).unwrap();
    desktop.0.process_instance = Some("relaunch".into());
    assert!(SheetWindow::focused(&desktop, BUNDLE, 41).is_none());
    desktop
        .1
        .process_instance
        .clone_from(&desktop.0.process_instance);
    assert_ne!(
        SheetWindow::focused(&desktop, BUNDLE, 41).unwrap(),
        selected
    );
}

#[test]
fn an_unrelated_app_with_the_same_name_cannot_supply_a_sheet() {
    let mut desktop = sheet();
    desktop.0.bundle_id = Some("example.fake".into());
    assert!(SheetWindow::focused(&desktop, BUNDLE, 41).is_none());
}

#[test]
fn a_hidden_window_cannot_supply_pixels() {
    let mut desktop = sheet();
    desktop.1.state.visible = Some(false);
    assert!(SheetWindow::focused(&desktop, BUNDLE, 41).is_none());
}

#[test]
fn the_same_editor_process_must_still_own_focus_after_locking() {
    use carry_desktop::locate::Foreground;
    let mut desktop = sheet();
    let target = Foreground::capture(&desktop, BUNDLE, Deadline::after(90).unwrap()).unwrap();
    assert!(target.acquire(&desktop).is_some());
    desktop.0.process_instance = Some("relaunch".into());
    assert!(target.acquire(&desktop).is_none());
    desktop.0.process_instance = None;
    assert!(Foreground::capture(&desktop, BUNDLE, Deadline::after(90).unwrap()).is_none());
}

#[test]
fn a_new_document_in_the_same_app_cannot_use_an_old_approval() {
    let mut desktop = sheet();
    let target = SheetWindow::focused(&desktop, BUNDLE, 41).unwrap();
    assert!(target.acquire(&desktop).is_some());
    desktop.1.id = "w-43".into();
    assert!(target.acquire(&desktop).is_none());
}

#[test]
fn a_failed_desktop_lease_withholds_the_write_before_another_focus_read() {
    use carry_desktop::locate::Foreground;
    struct Busy;
    impl SystemOps for Busy {}
    impl ObservationOps for Busy {
        fn focused_app(&self, _: Deadline) -> Result<Option<AppInfo>, AdapterError> {
            panic!("must hold the desktop lease before rechecking")
        }
    }
    let target = Foreground::capture(&sheet(), BUNDLE, Deadline::after(90).unwrap()).unwrap();
    assert!(target.acquire(&Busy).is_none());
}
