use super::{
    super::ui,
    target::{Action, Target},
};
use carry_desktop::{
    island::Hint,
    marker::Colour,
    shell::{Background, Shell, Status, ago},
};
use objc2::{
    MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuItem, NSScreen, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSString};
use std::time::Instant;

#[derive(Clone, PartialEq)]
struct View {
    status: Status,
    headline: String,
    paused: bool,
    drawing: bool,
    draws: bool,
    remembered: Vec<String>,
    allow: Option<String>,
    recent: Vec<(String, String, Vec<String>)>,
    colour: Colour,
    background: Option<Background>,
}

fn dot(colour: Colour) -> Option<Retained<NSImage>> {
    let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str("circle.fill"),
        Some(&NSString::from_str(colour.name())),
    )?;
    let palette = NSImageSymbolConfiguration::configurationWithPaletteColors(
        &NSArray::from_retained_slice(&[ui::colour(colour.hex())]),
    );
    symbol.imageWithSymbolConfiguration(&palette)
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
        drawing: bool,
        hint: &Hint,
        remembered: Vec<String>,
        now: Instant,
        mtm: MainThreadMarker,
    ) -> Option<Status> {
        let view = View {
            status: shell.status(now),
            headline: shell.headline(now),
            paused: shell.paused(now),
            drawing,
            draws: ui::draws(),
            remembered,
            allow: hint.pane().map(|_| hint.line().to_owned()),
            recent: shell
                .recent()
                .map(|entry| {
                    (
                        format!("{} · {}", entry.title, ago(entry.at, now)),
                        entry.summary.clone(),
                        entry.lines.clone(),
                    )
                })
                .collect(),
            colour: ui::cursor_colour(),
            background: shell.job().cloned(),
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
        self.add_to(&self.menu, title, action, mtm)
    }

    fn add_to(
        &self,
        menu: &NSMenu,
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
        menu.addItem(&item);
        item
    }

    fn submenu(&self, item: &NSMenuItem, title: &str, mtm: MainThreadMarker) -> Retained<NSMenu> {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        menu.setAutoenablesItems(false);
        item.setSubmenu(Some(&menu));
        menu
    }

    fn separator(&self, mtm: MainThreadMarker) {
        self.menu.addItem(&NSMenuItem::separatorItem(mtm));
    }

    fn fill(&self, view: &View, mtm: MainThreadMarker) {
        self.menu.removeAllItems();
        self.add(&format!("Carry · {}", view.headline), None, mtm);
        self.separator(mtm);
        self.add("Chat with Carry…", Some(Action::Chat), mtm);
        if let Some(allow) = &view.allow {
            self.add(&format!("{allow}…"), Some(Action::Allow), mtm);
        }
        self.separator(mtm);
        let active = self.add("Carry active", Some(Action::Active), mtm);
        active.setState(isize::from(!view.paused));
        if !view.paused {
            self.add("Pause for 1 hour", Some(Action::PauseHour), mtm);
        }
        if view.draws {
            let draw = self.add("Draw mode", Some(Action::Draw), mtm);
            draw.setState(isize::from(view.drawing));
        }
        self.separator(mtm);
        let remembers = self.add("Carry remembers", None, mtm);
        remembers.setEnabled(true);
        let rules = self.submenu(&remembers, "Carry remembers", mtm);
        if view.remembered.is_empty() {
            self.add_to(&rules, "Nothing yet", None, mtm);
        }
        for (index, rule) in view.remembered.iter().enumerate() {
            self.add_to(
                &rules,
                &format!("✕ {rule}"),
                Some(Action::Forget(index)),
                mtm,
            );
        }
        if !view.remembered.is_empty() {
            rules.addItem(&NSMenuItem::separatorItem(mtm));
            self.add_to(&rules, "Forget all", Some(Action::ForgetAll), mtm);
        }
        self.separator(mtm);
        match &view.background {
            Some(ready @ Background::Ready { title, .. }) => {
                let item = self.add(&ready.line(), Some(Action::ApplyJob), mtm);
                if item.respondsToSelector(sel!(setSubtitle:)) {
                    item.setSubtitle(Some(&NSString::from_str(title)));
                }
                self.add("Discard background result", Some(Action::DiscardJob), mtm);
            }
            Some(failed @ Background::Failed(_)) => {
                self.add(&failed.line(), None, mtm);
                self.add("Clear", Some(Action::DiscardJob), mtm);
            }
            Some(running) => {
                self.add(&running.line(), None, mtm);
            }
            None => {}
        }
        let idle = !matches!(view.background, Some(Background::Running { .. }));
        self.add(
            "Run in background…",
            idle.then_some(Action::RunBackground),
            mtm,
        );
        self.separator(mtm);
        self.add("Recent", None, mtm);
        if view.recent.is_empty() {
            self.add("No receipts yet", None, mtm);
        }
        for (title, summary, lines) in &view.recent {
            let item = self.add(title, None, mtm);
            item.setEnabled(true);
            item.setIndentationLevel(1);
            let details = self.submenu(&item, title, mtm);
            if lines.is_empty() {
                self.add_to(&details, title, None, mtm);
            }
            for line in lines {
                self.add_to(&details, line, None, mtm);
            }
            if item.respondsToSelector(sel!(setSubtitle:)) {
                item.setSubtitle(Some(&NSString::from_str(summary)));
            } else {
                item.setTitle(&NSString::from_str(&format!("{title} — {summary}")));
            }
        }
        self.separator(mtm);
        let colours = self.add("Cursor colour", None, mtm);
        colours.setEnabled(true);
        let presets = self.submenu(&colours, "Cursor colour", mtm);
        for (index, colour) in Colour::ALL.into_iter().enumerate() {
            let item = self.add_to(&presets, colour.name(), Some(Action::Colour(index)), mtm);
            item.setImage(dot(colour).as_deref());
            if colour == view.colour {
                item.setState(1);
            }
        }
        self.add("Permissions…", Some(Action::Permissions), mtm);
        self.separator(mtm);
        let quit = self.add("Quit Carry", Some(Action::Quit), mtm);
        quit.setKeyEquivalent(&NSString::from_str("q"));
    }

    pub(super) fn remove(&self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
