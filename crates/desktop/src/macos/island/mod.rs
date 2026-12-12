mod keys;
mod paint;
mod preview;

pub(crate) use self::{
    keys::{Mode, Pressed, mode, pressed, watch},
    preview::preview,
};

use self::paint::{NotchView, Scene, Spot, field_frame, measure, spots};
use super::{
    draw::Overlay,
    ui::{cursor_colour, draws},
};
use carry_agent::Question;
use carry_desktop::{
    island::{Display, Island, Pane, Turn, View, waiting_line, working_line},
    marker::Rect,
    notch::{self, Cutout, Face, MUTED, TEXT},
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObjectProtocol},
};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSColor, NSEvent, NSEventMask, NSEventType, NSFont,
    NSForegroundColorAttributeName, NSPanel, NSResponder, NSRunningApplication, NSScreen,
    NSStatusBar, NSStatusWindowLevel, NSTextField, NSWindow, NSWindowCollectionBehavior,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSAttributedString, NSDate, NSDefaultRunLoopMode, NSDictionary, NSPoint, NSRange, NSRect,
    NSSize, NSString, NSTimer, NSURL,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(20);

define_class!(
    #[unsafe(super(NSPanel, NSWindow, NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CarryIslandPanel"]
    #[ivars = Cell<bool>]
    pub(crate) struct KeyPanel;

    impl KeyPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> Bool {
            Bool::new(self.ivars().get())
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> Bool {
            Bool::NO
        }
    }
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Choose(usize),
    Send(String),
    Draw,
    Escape,
    Open,
    Clear,
    Settings(Pane),
}

impl Input {
    pub(super) fn word(&self) -> String {
        match self {
            Self::Choose(index) => format!("choice {}", index + 1),
            Self::Send(_) => "send".into(),
            Self::Draw => "draw".into(),
            Self::Escape => "escape".into(),
            Self::Open => "open".into(),
            Self::Clear => "clear".into(),
            Self::Settings(pane) => format!("settings · {pane:?}"),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Shown {
    face: Face,
    chat: bool,
    accent: u32,
    draws: bool,
    word: String,
    turns: Vec<&'static str>,
}

pub(crate) struct Panel {
    panel: Retained<KeyPanel>,
    view: Retained<NotchView>,
    field: Retained<NSTextField>,
    shown: Option<Shown>,
    spots: Vec<Spot>,
    docked: bool,
    timer: Option<Retained<NSTimer>>,
    front: Option<Retained<NSRunningApplication>>,
    began: Instant,
    listening: Option<Instant>,
}

pub(crate) fn display(mtm: MainThreadMarker) -> Display {
    let screen = NSScreen::screens(mtm).objectAtIndex(0);
    let frame = screen.frame();
    let visible = screen.visibleFrame();
    let top = frame.origin.y + frame.size.height;
    let menu_bar = (top - (visible.origin.y + visible.size.height))
        .max(NSStatusBar::systemStatusBar().thickness());
    let notched = screen.respondsToSelector(objc2::sel!(auxiliaryTopLeftArea));
    let (inset, notch) = if notched {
        let inset = screen.safeAreaInsets().top;
        let left = screen.auxiliaryTopLeftArea();
        let right = screen.auxiliaryTopRightArea();
        let notch = (inset > 0. && left.size.width > 0. && right.size.width > 0.)
            .then_some((left.origin.x + left.size.width, right.origin.x));
        (inset, notch)
    } else {
        (0., None)
    };
    Display {
        frame: Rect {
            x: frame.origin.x,
            y: 0.,
            width: frame.size.width,
            height: frame.size.height,
        },
        top_inset: inset,
        menu_bar,
        notch,
    }
}

fn flipped(rect: Rect, mtm: MainThreadMarker) -> NSRect {
    let height = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    NSRect::new(
        NSPoint::new(rect.x, height - rect.y - rect.height),
        NSSize::new(rect.width, rect.height),
    )
}

fn reduced() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

pub(crate) fn open_pane(pane: Pane) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(&pane.url())) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn inside(point: NSPoint, frame: &NSRect) -> bool {
    point.x >= frame.origin.x
        && point.x <= frame.origin.x + frame.size.width
        && point.y >= frame.origin.y
        && point.y <= frame.origin.y + frame.size.height
}

pub(crate) fn field(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let field = NSTextField::textFieldWithString(&NSString::new(), mtm);
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    field.setTextColor(Some(&paint::ink(TEXT)));
    field.setFont(Some(&NSFont::systemFontOfSize_weight(13., 0.)));
    let hint = unsafe {
        NSAttributedString::new_with_attributes(
            &NSString::from_str("Ask Carry…"),
            &NSDictionary::from_slices(
                &[NSForegroundColorAttributeName],
                &[paint::ink(MUTED).as_ref() as &AnyObject],
            ),
        )
    };
    field.setPlaceholderAttributedString(Some(&hint));
    field
}

impl Panel {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        let start = NSRect::new(NSPoint::new(0., 0.), NSSize::new(200., 32.));
        let panel: Retained<KeyPanel> = unsafe {
            msg_send![
                super(KeyPanel::alloc(mtm).set_ivars(Cell::new(false))),
                initWithContentRect: start,
                styleMask: NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        panel.setLevel(NSStatusWindowLevel);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setHasShadow(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        let view = NotchView::new(start, mtm);
        panel.setContentView(Some(&view));
        Self {
            panel,
            view,
            field: field(mtm),
            shown: None,
            spots: Vec::new(),
            docked: false,
            timer: None,
            front: None,
            began: Instant::now(),
            listening: None,
        }
    }

    pub(crate) fn window_number(&self) -> isize {
        self.panel.windowNumber()
    }

    pub(crate) fn typed(&self) -> String {
        self.field.stringValue().to_string()
    }

    pub(crate) fn under_mouse(&self) -> bool {
        self.panel.isVisible() && inside(NSEvent::mouseLocation(), &self.panel.frame())
    }

    fn listened_ms(&mut self, island: &Island) -> u64 {
        if matches!(island.view(), View::Listening { .. }) && !island.chatting() {
            let since = *self.listening.get_or_insert_with(Instant::now);
            since.elapsed().as_millis() as u64
        } else {
            self.listening = None;
            0
        }
    }

    pub(crate) fn render(&mut self, island: &Island, mtm: MainThreadMarker) -> bool {
        let listened = self.listened_ms(island);
        let shown = Shown {
            face: notch::face(island, listened),
            chat: island.chatting(),
            accent: notch::accent(cursor_colour()),
            draws: draws(),
            word: word(island),
            turns: island.history().turns().map(Turn::word).collect(),
        };
        if self.shown.as_ref() == Some(&shown) {
            return false;
        }
        let before = self.shown.take();
        let was_chat = before.as_ref().is_some_and(|before| before.chat);
        let display = display(mtm);
        let layout = notch::layout(&shown.face, Cutout::of(&display), display.frame, measure);
        let scene = Scene {
            face: shown.face.clone(),
            layout,
            accent: shown.accent,
            draws: shown.draws,
            phase: self.began.elapsed().as_secs_f64(),
        };
        self.spots = spots(&scene);
        if shown.chat {
            self.field.setFrame(field_frame(&scene));
            if !self.docked {
                self.view.addSubview(&self.field);
                self.docked = true;
            }
        } else if self.docked {
            self.field.removeFromSuperview();
            self.docked = false;
        }
        self.view.show(scene);
        let at = layout.frame;
        let animate = before.is_some() && !reduced();
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
        self.timer = self.view.morph(&self.panel, flipped(at, mtm), animate);
        self.panel.orderFrontRegardless();
        if shown.chat && !was_chat {
            self.focus_chat();
        } else if shown.chat {
            self.refocus();
        } else if was_chat {
            self.release();
        }
        println!(
            "Island frame: {:.0} {:.0} {:.0} {:.0}",
            at.x, at.y, at.width, at.height
        );
        println!("Island: {}", shown.word);
        for spot in &self.spots {
            println!(
                "Island button: {} {:.0} {:.0} {:.0} {:.0}",
                spot.input.word(),
                at.x + spot.frame.origin.x,
                at.y + spot.frame.origin.y,
                spot.frame.size.width,
                spot.frame.size.height
            );
        }
        if before.is_none_or(|before| before.turns != shown.turns) {
            println!("Chat turns: {}", shown.turns.join(" · "));
        }
        self.shown = Some(shown);
        true
    }

    pub(crate) fn pulse(&self) {
        let listened = self
            .listening
            .map(|since| since.elapsed().as_millis() as u64);
        self.view
            .pulse(self.began.elapsed().as_secs_f64(), listened);
    }

    pub(crate) fn click(&self, event: &NSEvent) -> Option<Input> {
        if event.r#type() != NSEventType::LeftMouseUp
            || event.windowNumber() != self.window_number()
        {
            return None;
        }
        let point = self
            .view
            .convertPoint_fromView(event.locationInWindow(), None);
        self.spots
            .iter()
            .find(|spot| inside(point, &spot.frame))
            .map(|spot| spot.input.clone())
            .or_else(|| {
                self.shown
                    .as_ref()
                    .is_some_and(|shown| !shown.chat)
                    .then_some(Input::Open)
            })
    }

    pub(crate) fn key(&self, event: &NSEvent) -> Option<Input> {
        if event.r#type() != NSEventType::KeyDown || event.windowNumber() != self.window_number() {
            return None;
        }
        match event.keyCode() {
            36 | 76 => Some(Input::Send(self.typed())),
            53 => Some(Input::Escape),
            _ => None,
        }
    }

    fn focus_chat(&mut self) {
        self.front = NSWorkspace::sharedWorkspace().frontmostApplication();
        self.field.setStringValue(&NSString::new());
        self.panel.ivars().set(true);
        self.panel.makeKeyAndOrderFront(None);
        self.refocus();
    }

    fn refocus(&self) {
        self.panel.makeKeyWindow();
        let field: &NSResponder = &self.field;
        self.panel.makeFirstResponder(Some(field));
        if let Some(editor) = self.field.currentEditor() {
            let end = self.field.stringValue().length();
            editor.setSelectedRange(NSRange::new(end, 0));
        }
    }

    pub(crate) fn release(&mut self) {
        self.field.setStringValue(&NSString::new());
        self.panel.ivars().set(false);
        self.panel.makeFirstResponder(None);
        self.panel.orderOut(None);
        self.panel.orderFrontRegardless();
        if let Some(front) = self.front.take() {
            front.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        }
    }

    pub(crate) fn close(&self) {
        self.panel.orderOut(None);
    }
}

fn word(island: &Island) -> String {
    if island.chatting() {
        return "chat".into();
    }
    match island.view() {
        View::Compact if island.hovering() => "hover".into(),
        View::Compact => match island.progress() {
            Some((step, of)) => format!("job · {step}/{of}"),
            None if island.drawing() => "drawing".into(),
            None if island.active() => "watching".into(),
            None => "paused".into(),
        },
        View::Listening { .. } => "listening".into(),
        View::Thinking { .. } => "thinking".into(),
        View::Answer { lines } => format!("answer · {}", lines.first().map_or("", String::as_str)),
        View::Question { question, options } => {
            format!("question · {question} · {} choices", options.len())
        }
        View::Replied(_) => "reply".into(),
        View::Missed(miss) => format!("missed · {}", miss.word()),
        View::Done { line, verified } => {
            format!("done · {} {line}", if *verified { "✓" } else { "×" })
        }
        View::Working { step, action } => format!("working · {}", working_line(*step, action)),
        View::Waiting { question } => format!("waiting · {}", waiting_line(question)),
    }
}

pub(crate) struct Front {
    pub(crate) island: Island,
    pub(crate) panel: Panel,
    pub(crate) overlay: Option<Overlay>,
}

pub(crate) type Shared = Rc<RefCell<Front>>;

impl Front {
    pub(crate) fn shared(active: bool, mtm: MainThreadMarker) -> Shared {
        Rc::new(RefCell::new(Self {
            island: Island::new(active),
            panel: Panel::new(mtm),
            overlay: None,
        }))
    }

    pub(crate) fn show(&mut self, mtm: MainThreadMarker) {
        self.island.hover(self.panel.under_mouse());
        self.panel.render(&self.island, mtm);
        self.panel.pulse();
        mode(match self.island.view() {
            View::Question { .. } if !self.island.chatting() => Mode::Question,
            View::Working { .. } if !self.island.chatting() => Mode::Stop,
            View::Waiting { .. } if !self.island.chatting() => Mode::Gate,
            View::Compact | View::Missed(_) | View::Replied(_) | View::Done { .. }
                if self.overlay.is_some() =>
            {
                Mode::Draw
            }
            _ => Mode::Off,
        });
    }

    pub(crate) fn draw(&mut self, on: bool, mtm: MainThreadMarker) {
        if on && !draws() {
            println!("Draw: hidden; set the CarryDraw default to turn it on");
            return;
        }
        match (on, self.overlay.take()) {
            (true, None) => {
                println!("Draw: on");
                let mut overlay = Overlay::open(mtm);
                overlay.prepare();
                self.overlay = Some(overlay);
            }
            (true, Some(overlay)) => self.overlay = Some(overlay),
            (false, Some(overlay)) => {
                overlay.close();
                println!("Draw: off");
            }
            (false, None) => {}
        }
        self.island.draw(self.overlay.is_some());
        if on && self.island.chatting() {
            self.island.escape();
        }
        self.show(mtm);
    }
}

pub(crate) fn question(asked: &Question, mtm: MainThreadMarker) -> Option<String> {
    println!(
        "Question: {} · {}",
        asked.question,
        asked.options.join(" | ")
    );
    let mut front = Front {
        island: Island::new(true),
        panel: Panel::new(mtm),
        overlay: None,
    };
    front.island.ask(&asked.question, asked.options.clone());
    front.show(mtm);
    let app = NSApplication::sharedApplication(mtm);
    let began = Instant::now();
    let chosen = 'wait: loop {
        if began.elapsed() >= WAIT {
            break None;
        }
        let until = NSDate::dateWithTimeIntervalSinceNow(0.05);
        while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&until),
            unsafe { NSDefaultRunLoopMode },
            true,
        ) {
            if let Some(Input::Choose(index)) = front.panel.click(&event) {
                break 'wait front.island.choose(index);
            }
            app.sendEvent(&event);
        }
        for key in pressed() {
            match key {
                Pressed::Escape => break 'wait None,
                Pressed::Tab => {}
                Pressed::Digit(digit) => {
                    if let Some(option) = front.island.key(digit) {
                        break 'wait Some(option);
                    }
                }
            }
        }
    };
    mode(Mode::Off);
    match &chosen {
        Some(option) => println!("Chose: {option}"),
        None => println!("Question dismissed"),
    }
    front.panel.close();
    chosen
}
