mod keys;

pub(crate) use self::keys::{Mode, Pressed, mode, pressed, watch};

use super::{
    draw::Overlay,
    ui::{colour, cursor_colour},
};
use carry_agent::Question;
use carry_desktop::{
    island::{
        BACKGROUND, Display, Island, RADIUS, SECONDARY, View, place, waiting_line, working_line,
    },
    marker::{Colour, Rect},
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObjectProtocol},
};
use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSEventType, NSFont, NSForegroundColorAttributeName,
    NSPanel, NSResponder, NSRunningApplication, NSScreen, NSStatusBar, NSStatusWindowLevel,
    NSTextField, NSView, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(20);

const PAD: f64 = 14.;
const ROW: f64 = 24.;
const WIDE: f64 = 380.;
const COMPACT_HEIGHT: f64 = 30.;
const BARS: usize = 9;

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
}

#[derive(Clone, PartialEq)]
struct Shown {
    view: View,
    chat: bool,
    caption: &'static str,
    accent: u32,
}

pub(crate) struct Panel {
    panel: Retained<KeyPanel>,
    field: Retained<NSTextField>,
    shown: Option<Shown>,
    rows: Vec<(NSRect, Input)>,
    bars: Vec<Retained<NSView>>,
    front: Option<Retained<NSRunningApplication>>,
    began: Instant,
}

fn accent(colour: Colour) -> u32 {
    match colour {
        Colour::Ink => SECONDARY,
        other => other.hex(),
    }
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

fn size(shown: &Shown) -> (f64, f64) {
    match &shown.view {
        _ if shown.chat => (WIDE, 86.),
        View::Compact => (196., COMPACT_HEIGHT),
        View::Listening { .. } | View::Thinking { .. } => (340., 58.),
        View::Answer { lines } => (WIDE, 26. + 19. * lines.len().max(1) as f64),
        View::Question { options, .. } => (WIDE, 62. + ROW * options.len() as f64),
        View::Unclear => (300., 58.),
        View::Done { .. } => (340., 40.),
        View::Working { .. } | View::Waiting { .. } => (WIDE, 40.),
    }
}

fn text(
    view: &NSView,
    words: &str,
    at: (f64, f64),
    width: f64,
    (size, weight, ink): (f64, f64, &NSColor),
    mtm: MainThreadMarker,
) {
    let label = NSTextField::labelWithString(&NSString::from_str(words), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
    label.setTextColor(Some(ink));
    let height = (size * 1.45).ceil();
    let frame = view.frame();
    label.setFrame(NSRect::new(
        NSPoint::new(at.0, frame.size.height - at.1 - height),
        NSSize::new(width, height),
    ));
    view.addSubview(&label);
}

fn right(
    view: &NSView,
    words: &str,
    top: f64,
    size: f64,
    ink: &NSColor,
    mtm: MainThreadMarker,
) -> f64 {
    let label = NSTextField::labelWithString(&NSString::from_str(words), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(size, 0.3)));
    label.setTextColor(Some(ink));
    label.sizeToFit();
    let fitted = label.frame().size;
    let frame = view.frame();
    let x = frame.size.width - PAD - fitted.width;
    label.setFrame(NSRect::new(
        NSPoint::new(x, frame.size.height - top - fitted.height),
        fitted,
    ));
    view.addSubview(&label);
    x
}

fn dot(view: &NSView, at: (f64, f64), size: f64, ink: &NSColor, mtm: MainThreadMarker) {
    let frame = view.frame();
    let spot = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(
            NSPoint::new(at.0, frame.size.height - at.1 - size),
            NSSize::new(size, size),
        ),
    );
    spot.setWantsLayer(true);
    let layer = spot.layer().unwrap();
    layer.setBackgroundColor(Some(&ink.CGColor()));
    layer.setCornerRadius(size / 2.);
    view.addSubview(&spot);
}

impl Panel {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        let panel: Retained<KeyPanel> = unsafe {
            msg_send![
                super(KeyPanel::alloc(mtm).set_ivars(Cell::new(false))),
                initWithContentRect: NSRect::new(NSPoint::new(0., 0.), NSSize::new(196., COMPACT_HEIGHT)),
                styleMask: NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        panel.setLevel(NSStatusWindowLevel);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setHasShadow(true);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        unsafe { panel.setReleasedWhenClosed(false) };
        let field = NSTextField::textFieldWithString(&NSString::new(), mtm);
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
        field.setTextColor(Some(&NSColor::whiteColor()));
        field.setFont(Some(&NSFont::systemFontOfSize_weight(14., 0.)));
        let muted = colour(SECONDARY).colorWithAlphaComponent(0.7);
        let hint = unsafe {
            NSAttributedString::new_with_attributes(
                &NSString::from_str("Ask Carry · e.g. set these to Vendor review"),
                &NSDictionary::from_slices(
                    &[NSForegroundColorAttributeName],
                    &[muted.as_ref() as &AnyObject],
                ),
            )
        };
        field.setPlaceholderAttributedString(Some(&hint));
        Self {
            panel,
            field,
            shown: None,
            rows: Vec::new(),
            bars: Vec::new(),
            front: None,
            began: Instant::now(),
        }
    }

    pub(crate) fn window_number(&self) -> isize {
        self.panel.windowNumber()
    }

    pub(crate) fn typed(&self) -> String {
        self.field.stringValue().to_string()
    }

    pub(crate) fn render(&mut self, island: &Island, mtm: MainThreadMarker) -> bool {
        let shown = Shown {
            view: island.view().clone(),
            chat: island.chatting(),
            caption: island.caption(),
            accent: accent(cursor_colour()),
        };
        if self.shown.as_ref() == Some(&shown) {
            return false;
        }
        let was_chat = self.shown.as_ref().is_some_and(|before| before.chat);
        let (width, height) = size(&shown);
        let at = place(&display(mtm), width, height);
        let content = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(at.width, at.height)),
        );
        content.setWantsLayer(true);
        let layer = content.layer().unwrap();
        layer.setBackgroundColor(Some(&colour(BACKGROUND).CGColor()));
        layer.setCornerRadius(RADIUS.min(at.height / 2.));
        layer.setBorderWidth(0.5);
        layer.setBorderColor(Some(
            &NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., 0.14).CGColor(),
        ));
        layer.setMasksToBounds(true);
        self.rows.clear();
        self.bars.clear();
        self.fill(&content, &shown, mtm);
        let frame = flipped(at, mtm);
        let animate = self.shown.is_some() && !reduced();
        self.panel.setContentView(Some(&content));
        self.panel.setFrame_display_animate(frame, true, animate);
        self.panel.orderFrontRegardless();
        if shown.chat && !was_chat {
            self.focus_chat();
        } else if !shown.chat && was_chat {
            self.release();
        }
        println!(
            "Island frame: {:.0} {:.0} {:.0} {:.0}",
            at.x, at.y, at.width, at.height
        );
        println!("Island: {}", word(&shown));
        self.shown = Some(shown);
        true
    }

    fn fill(&mut self, view: &NSView, shown: &Shown, mtm: MainThreadMarker) {
        let white = NSColor::whiteColor();
        let muted = colour(SECONDARY);
        let ink = colour(shown.accent);
        let width = view.frame().size.width;
        let inner = width - 2. * PAD;
        if shown.chat {
            dot(view, (PAD, 15.), 7., &ink, mtm);
            text(
                view,
                shown.caption,
                (PAD + 13., 10.),
                180.,
                (11.5, 0.3, &muted),
                mtm,
            );
            let x = right(view, "✎ Draw", 10., 11.5, &ink, mtm);
            self.rows.push((
                NSRect::new(NSPoint::new(x - 6., 86. - 30.), NSSize::new(width - x, 30.)),
                Input::Draw,
            ));
            self.field
                .setFrame(NSRect::new(NSPoint::new(PAD, 26.), NSSize::new(inner, 22.)));
            view.addSubview(&self.field);
            text(
                view,
                "↵ send · esc close · hold right ⌥ to talk",
                (PAD, 64.),
                inner,
                (10.5, 0., &muted),
                mtm,
            );
            return;
        }
        match &shown.view {
            View::Compact => {
                dot(view, (PAD, 11.5), 7., &ink, mtm);
                text(
                    view,
                    shown.caption,
                    (PAD + 13., 7.),
                    inner - 13.,
                    (12., 0.3, &white),
                    mtm,
                );
            }
            View::Listening { partial } => {
                for bar in 0..BARS {
                    let spot = NSView::initWithFrame(
                        NSView::alloc(mtm),
                        NSRect::new(
                            NSPoint::new(PAD + 6. * bar as f64, 22.),
                            NSSize::new(3., 14.),
                        ),
                    );
                    spot.setWantsLayer(true);
                    let layer = spot.layer().unwrap();
                    layer.setBackgroundColor(Some(&ink.CGColor()));
                    layer.setCornerRadius(1.5);
                    view.addSubview(&spot);
                    self.bars.push(spot);
                }
                self.pulse();
                let left = PAD + 6. * BARS as f64 + 10.;
                let line = if partial.is_empty() {
                    "Listening…"
                } else {
                    partial
                };
                text(
                    view,
                    line,
                    (left, 10.),
                    width - left - PAD,
                    (13., 0.3, &white),
                    mtm,
                );
                text(
                    view,
                    "release to send",
                    (left, 31.),
                    width - left - PAD,
                    (11., 0., &muted),
                    mtm,
                );
            }
            View::Thinking { asked } => {
                dot(view, (PAD, 15.), 7., &ink, mtm);
                text(
                    view,
                    "Thinking…",
                    (PAD + 13., 10.),
                    inner - 13.,
                    (13., 0.3, &white),
                    mtm,
                );
                text(
                    view,
                    &format!("“{asked}”"),
                    (PAD + 13., 31.),
                    inner - 13.,
                    (11., 0., &muted),
                    mtm,
                );
            }
            View::Answer { lines } => {
                let hint = right(view, "⇥ tab to apply", 12., 11.5, &ink, mtm);
                let first = lines.first().map_or("", String::as_str);
                text(
                    view,
                    first,
                    (PAD, 10.),
                    hint - PAD - 8.,
                    (13.5, 0.4, &white),
                    mtm,
                );
                for (at, line) in lines.iter().enumerate().skip(1) {
                    text(
                        view,
                        line,
                        (PAD, 12. + 19. * at as f64),
                        inner,
                        (11.5, 0., &muted),
                        mtm,
                    );
                }
            }
            View::Question { question, options } => {
                text(view, question, (PAD, 10.), inner, (13.5, 0.4, &white), mtm);
                let height = view.frame().size.height;
                for (at, option) in options.iter().enumerate() {
                    let top = 34. + ROW * at as f64;
                    let number = format!("{}", at + 1);
                    dot(view, (PAD, top + 3.), 16., &colour(0x23262d), mtm);
                    text(
                        view,
                        &number,
                        (PAD + 4.5, top + 2.),
                        12.,
                        (11., 0.5, &ink),
                        mtm,
                    );
                    text(
                        view,
                        option,
                        (PAD + 26., top),
                        inner - 26.,
                        (13., 0.2, &white),
                        mtm,
                    );
                    self.rows.push((
                        NSRect::new(
                            NSPoint::new(0., height - top - ROW),
                            NSSize::new(width, ROW),
                        ),
                        Input::Choose(at),
                    ));
                }
                let keys = format!("press 1–{} or click · esc to cancel", options.len());
                text(
                    view,
                    &keys,
                    (PAD, 38. + ROW * options.len() as f64),
                    inner,
                    (10.5, 0., &muted),
                    mtm,
                );
            }
            View::Unclear => {
                dot(view, (PAD, 15.), 7., &colour(0xe08a00), mtm);
                text(
                    view,
                    "Didn’t catch that",
                    (PAD + 13., 10.),
                    inner - 13.,
                    (13.5, 0.4, &white),
                    mtm,
                );
                text(
                    view,
                    "Try “set these to …”",
                    (PAD + 13., 31.),
                    inner - 13.,
                    (11., 0., &muted),
                    mtm,
                );
            }
            View::Done { line, verified } => {
                let (sign, tint) = if *verified {
                    ("✓", ink.clone())
                } else {
                    ("×", colour(0xe08a00))
                };
                text(view, sign, (PAD, 10.), 16., (14., 0.6, &tint), mtm);
                text(
                    view,
                    line,
                    (PAD + 20., 11.),
                    inner - 20.,
                    (13., 0.3, &white),
                    mtm,
                );
            }
            View::Working { step, action } => {
                dot(view, (PAD, 15.), 7., &ink, mtm);
                text(
                    view,
                    &working_line(*step, action),
                    (PAD + 13., 11.),
                    inner - 13.,
                    (13., 0.3, &white),
                    mtm,
                );
            }
            View::Waiting { question } => {
                dot(view, (PAD, 15.), 7., &colour(0xe08a00), mtm);
                text(
                    view,
                    &waiting_line(question),
                    (PAD + 13., 11.),
                    inner - 13.,
                    (13., 0.3, &white),
                    mtm,
                );
            }
        }
    }

    pub(crate) fn pulse(&self) {
        let phase = self.began.elapsed().as_secs_f64() * 9.;
        for (at, bar) in self.bars.iter().enumerate() {
            let swing =
                ((phase + at as f64 * 0.9).sin() * 0.5 + 0.5) * (1. - (at as f64 - 4.).abs() / 6.);
            let height = 4. + 18. * swing;
            let mut frame = bar.frame();
            frame.origin.y = 29. - height / 2.;
            frame.size.height = height;
            bar.setFrame(frame);
        }
    }

    pub(crate) fn click(&self, event: &NSEvent) -> Option<Input> {
        if event.r#type() != NSEventType::LeftMouseUp
            || event.windowNumber() != self.window_number()
        {
            return None;
        }
        let point = event.locationInWindow();
        self.rows
            .iter()
            .find(|(rect, _)| {
                point.x >= rect.origin.x
                    && point.x <= rect.origin.x + rect.size.width
                    && point.y >= rect.origin.y
                    && point.y <= rect.origin.y + rect.size.height
            })
            .map(|(_, input)| input.clone())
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
        let field: &NSResponder = &self.field;
        self.panel.makeFirstResponder(Some(field));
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

fn word(shown: &Shown) -> String {
    if shown.chat {
        return "chat".into();
    }
    match &shown.view {
        View::Compact => format!("compact · {}", shown.caption),
        View::Listening { .. } => "listening".into(),
        View::Thinking { .. } => "thinking".into(),
        View::Answer { lines } => format!("answer · {}", lines.first().map_or("", String::as_str)),
        View::Question { question, options } => {
            format!("question · {question} · {} choices", options.len())
        }
        View::Unclear => "unclear".into(),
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
        self.panel.render(&self.island, mtm);
        mode(match self.island.view() {
            View::Question { .. } => Mode::Question,
            View::Working { .. } => Mode::Stop,
            View::Waiting { .. } => Mode::Gate,
            View::Compact | View::Unclear | View::Done { .. } if self.overlay.is_some() => {
                Mode::Draw
            }
            _ => Mode::Off,
        });
    }

    pub(crate) fn draw(&mut self, on: bool, mtm: MainThreadMarker) {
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
