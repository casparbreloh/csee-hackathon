use super::target::{Action, Target};
use carry_desktop::shell::{Shell, Status, ago};
use objc2::{
    MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSImage, NSMenu, NSMenuItem, NSScreen, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSPoint, NSRect, NSString};
use std::time::Instant;

#[derive(Clone, PartialEq)]
struct View {
    status: Status,
    headline: String,
    paused: bool,
    recent: Vec<(String, String)>,
}

pub(super) struct Bar {
    item: Retained<NSStatusItem>,
    menu: Retained<NSMenu>,
    target: Retained<Target>,
    shown: Option<View>,
}

pub(super) fn word(status: Status) -> &'static str {
    match status {
        Status::Watching => "watching",
        Status::Offering => "offer showing",
        Status::Paused => "paused",
        Status::NeedsPermission => "needs permission",
        Status::Error => "error",
    }
}

fn symbol(status: Status) -> (&'static str, &'static str) {
    match status {
        Status::Watching => ("sparkle", "✦"),
        Status::Offering => ("arrow.right.to.line", "⇥"),
        Status::Paused => ("pause.circle", "⏸"),
        Status::NeedsPermission => ("lock.trianglebadge.exclamationmark", "🔒"),
        Status::Error => ("exclamationmark.triangle", "!"),
    }
}

impl Bar {
    pub(super) fn new(target: Retained<Target>, mtm: MainThreadMarker) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Carry"));
        menu.setAutoenablesItems(false);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        item.setMenu(Some(&menu));
        Self {
            item,
            menu,
            target,
            shown: None,
        }
    }

    pub(super) fn frame(&self, mtm: MainThreadMarker) -> Option<NSRect> {
        let window = self.item.button(mtm)?.window()?;
        let frame = window.frame();
        let height = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
        Some(NSRect::new(
            NSPoint::new(frame.origin.x, height - frame.origin.y - frame.size.height),
            frame.size,
        ))
    }

    pub(super) fn render(
        &mut self,
        shell: &Shell,
        now: Instant,
        mtm: MainThreadMarker,
    ) -> Option<Status> {
        let view = View {
            status: shell.status(now),
            headline: shell.headline(now),
            paused: shell.paused(now),
            recent: shell
                .recent()
                .map(|entry| {
                    (
                        format!("{} · {}", entry.title, ago(entry.at, now)),
                        entry.summary.clone(),
                    )
                })
                .collect(),
        };
        if self.shown.as_ref() == Some(&view) {
            return None;
        }
        let changed = self.shown.as_ref().map(|shown| shown.status) != Some(view.status);
        if changed {
            self.icon(view.status, mtm);
        }
        self.fill(&view, mtm);
        let status = view.status;
        self.shown = Some(view);
        changed.then_some(status)
    }

    fn icon(&self, status: Status, mtm: MainThreadMarker) {
        let Some(button) = self.item.button(mtm) else {
            return;
        };
        let (name, fallback) = symbol(status);
        let label = NSString::from_str(&format!("Carry: {}", word(status)));
        match NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(name),
            Some(&label),
        ) {
            Some(image) => {
                image.setTemplate(true);
                button.setImage(Some(&image));
                button.setTitle(&NSString::new());
            }
            None => {
                button.setImage(None);
                button.setTitle(&NSString::from_str(fallback));
            }
        }
        button.setToolTip(Some(&label));
    }

    fn add(
        &self,
        title: &str,
        action: Option<Action>,
        mtm: MainThreadMarker,
    ) -> Retained<NSMenuItem> {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                action.map(|_| Target::action()),
                &NSString::new(),
            )
        };
        match action {
            Some(action) => {
                unsafe { item.setTarget(Some(&self.target)) };
                item.setTag(action.tag());
            }
            None => item.setEnabled(false),
        }
        self.menu.addItem(&item);
        item
    }

    fn separator(&self, mtm: MainThreadMarker) {
        self.menu.addItem(&NSMenuItem::separatorItem(mtm));
    }

    fn fill(&self, view: &View, mtm: MainThreadMarker) {
        self.menu.removeAllItems();
        self.add(&format!("Carry · {}", view.headline), None, mtm);
        self.separator(mtm);
        if view.paused {
            self.add("Resume", Some(Action::Resume), mtm);
        } else {
            self.add("Pause Carry", Some(Action::Pause), mtm);
            self.add("Pause for 1 hour", Some(Action::PauseHour), mtm);
        }
        self.separator(mtm);
        self.add("Recent", None, mtm);
        if view.recent.is_empty() {
            self.add("No receipts yet", None, mtm);
        }
        for (index, (title, summary)) in view.recent.iter().enumerate() {
            let item = self.add(title, Some(Action::Recent(index)), mtm);
            item.setIndentationLevel(1);
            if item.respondsToSelector(sel!(setSubtitle:)) {
                item.setSubtitle(Some(&NSString::from_str(summary)));
            } else {
                item.setTitle(&NSString::from_str(&format!("{title} — {summary}")));
            }
        }
        self.separator(mtm);
        self.add("Permissions…", Some(Action::Permissions), mtm);
        self.separator(mtm);
        let quit = self.add("Quit Carry", Some(Action::Quit), mtm);
        quit.setKeyEquivalent(&NSString::from_str("q"));
    }

    pub(super) fn remove(&self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
