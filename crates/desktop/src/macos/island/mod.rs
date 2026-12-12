mod keys;

pub(crate) use self::keys::{Mode, Pressed, mode, pressed, watch};

use super::{
    draw::Overlay,
    ui::{colour, cursor_colour, draws},
};
use carry_agent::Question;
use carry_desktop::{
    island::{
        BACKGROUND, Display, Hint, Island, Pane, RADIUS, SECONDARY, Turn, View, place,
        waiting_line, working_line,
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
    NSPanel, NSResponder, NSRunningApplication, NSScreen, NSScrollView, NSStatusBar,
    NSStatusWindowLevel, NSTextField, NSView, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSPoint, NSRange, NSRect, NSSize, NSString, NSURL,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(20);

const PAD: f64 = 14.;
const ROW: f64 = 24.;
const WIDE: f64 = 400.;
const HEAD: f64 = 32.;
const SCROLL: f64 = 260.;
const SPACE: f64 = 10.;
const SCROLLER: f64 = 18.;
const COMPACT_WIDTH: f64 = 196.;
const COMPACT_HEIGHT: f64 = 30.;
const LISTENING: (f64, f64) = (340., 58.);
const BARS: usize = 9;
const BUBBLE: u32 = 0x23262d;
const WARN: u32 = 0xe08a00;
const TALL: f64 = 10_000.;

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

define_class!(
    #[unsafe(super(NSView, NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CarryIslandCanvas"]
    struct Canvas;

    impl Canvas {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::YES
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
    fn word(&self) -> String {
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
    view: View,
    chat: bool,
    caption: &'static str,
    accent: u32,
    draws: bool,
    turns: Vec<Turn>,
    hint: Hint,
}

enum Shape {
    Compact,
    Listening,
    Talk,
}

impl Shown {
    fn shape(&self) -> Shape {
        match &self.view {
            _ if self.chat => Shape::Talk,
            View::Compact => Shape::Compact,
            View::Listening { .. } => Shape::Listening,
            _ => Shape::Talk,
        }
    }
}

type Style<'a> = (f64, f64, &'a NSColor);

pub(crate) struct Panel {
    panel: Retained<KeyPanel>,
    field: Retained<NSTextField>,
    shown: Option<Shown>,
    rows: Vec<(Retained<NSView>, NSRect, Input)>,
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

pub(crate) fn open_pane(pane: Pane) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(&pane.url())) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn rect(x: f64, top: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, top), NSSize::new(width, height))
}

fn canvas(width: f64, height: f64, mtm: MainThreadMarker) -> Retained<NSView> {
    let this = Canvas::alloc(mtm).set_ivars(());
    let canvas: Retained<Canvas> =
        unsafe { msg_send![super(this), initWithFrame: rect(0., 0., width, height)] };
    Retained::into_super(canvas)
}

fn styled(field: &NSTextField, (size, weight, ink): Style<'_>) {
    field.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
    field.setTextColor(Some(ink));
}

fn text(
    view: &NSView,
    words: &str,
    (x, top): (f64, f64),
    width: f64,
    style: Style<'_>,
    mtm: MainThreadMarker,
) -> f64 {
    let label = NSTextField::labelWithString(&NSString::from_str(words), mtm);
    styled(&label, style);
    let height = (style.0 * 1.45).ceil();
    label.setFrame(rect(x, top, width, height));
    view.addSubview(&label);
    height
}

fn wrapped(
    words: &str,
    width: f64,
    style: Style<'_>,
    mtm: MainThreadMarker,
) -> (Retained<NSTextField>, NSSize) {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(words), mtm);
    styled(&label, style);
    label.setPreferredMaxLayoutWidth(width);
    let fitted = label.sizeThatFits(NSSize::new(width, TALL));
    let size = NSSize::new(fitted.width.ceil().min(width), fitted.height.ceil());
    (label, size)
}

fn wrap(
    view: &NSView,
    words: &str,
    (x, top): (f64, f64),
    width: f64,
    style: Style<'_>,
    mtm: MainThreadMarker,
) -> f64 {
    let (label, size) = wrapped(words, width, style, mtm);
    label.setFrame(NSRect::new(NSPoint::new(x, top), size));
    view.addSubview(&label);
    size.height
}

fn right(
    view: &NSView,
    words: &str,
    (edge, top): (f64, f64),
    style: Style<'_>,
    mtm: MainThreadMarker,
) -> NSRect {
    let label = NSTextField::labelWithString(&NSString::from_str(words), mtm);
    styled(&label, style);
    label.sizeToFit();
    let fitted = label.frame().size;
    let frame = rect(edge - fitted.width, top, fitted.width, fitted.height);
    label.setFrame(frame);
    view.addSubview(&label);
    frame
}

fn spot(view: &NSView, frame: NSRect, radius: f64, ink: &NSColor, mtm: MainThreadMarker) {
    let spot = NSView::initWithFrame(NSView::alloc(mtm), frame);
    spot.setWantsLayer(true);
    let layer = spot.layer().unwrap();
    layer.setBackgroundColor(Some(&ink.CGColor()));
    layer.setCornerRadius(radius);
    view.addSubview(&spot);
}

fn dot(view: &NSView, (x, top): (f64, f64), size: f64, ink: &NSColor, mtm: MainThreadMarker) {
    spot(view, rect(x, top, size, size), size / 2., ink, mtm);
}

fn grown(frame: NSRect, by: f64) -> NSRect {
    rect(
        frame.origin.x - by,
        frame.origin.y - by,
        frame.size.width + 2. * by,
        frame.size.height + 2. * by,
    )
}

fn inside(point: NSPoint, frame: &NSRect) -> bool {
    point.x >= frame.origin.x
        && point.x <= frame.origin.x + frame.size.width
        && point.y >= frame.origin.y
        && point.y <= frame.origin.y + frame.size.height
}

fn footer(shown: &Shown) -> f64 {
    match &shown.view {
        _ if shown.chat => 50.,
        View::Thinking { .. } | View::Working { .. } | View::Waiting { .. } => 24.,
        _ => 20.,
    }
}

impl Panel {
    pub(crate) fn new(mtm: MainThreadMarker) -> Self {
        let panel: Retained<KeyPanel> = unsafe {
            msg_send![
                super(KeyPanel::alloc(mtm).set_ivars(Cell::new(false))),
                initWithContentRect: rect(0., 0., COMPACT_WIDTH, COMPACT_HEIGHT),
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
            draws: draws(),
            turns: island.history().turns().cloned().collect(),
            hint: island.hint(),
        };
        if self.shown.as_ref() == Some(&shown) {
            return false;
        }
        let was_chat = self.shown.as_ref().is_some_and(|before| before.chat);
        let turns_changed = self
            .shown
            .as_ref()
            .is_none_or(|before| before.turns != shown.turns);
        self.rows.clear();
        self.bars.clear();
        let content = match shown.shape() {
            Shape::Compact => self.compact(&shown, mtm),
            Shape::Listening => self.listening(&shown, mtm),
            Shape::Talk => self.talk(&shown, mtm),
        };
        let size = content.frame().size;
        let at = place(&display(mtm), size.width, size.height);
        if at.width > size.width {
            content.setFrameSize(NSSize::new(at.width, size.height));
            let subviews = content.subviews();
            for index in 0..subviews.count() {
                let subview = subviews.objectAtIndex(index);
                let mut frame = subview.frame();
                frame.origin.x += (at.width - size.width) / 2.;
                subview.setFrame(frame);
            }
            for (view, frame, _) in &mut self.rows {
                if view.as_ref() as &NSView == content.as_ref() as &NSView {
                    frame.origin.x += (at.width - size.width) / 2.;
                }
            }
        }
        content.setWantsLayer(true);
        let layer = content.layer().unwrap();
        layer.setBackgroundColor(Some(&colour(BACKGROUND).CGColor()));
        layer.setCornerRadius(RADIUS.min(at.height / 2.));
        layer.setBorderWidth(0.5);
        layer.setBorderColor(Some(
            &NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., 0.14).CGColor(),
        ));
        layer.setMasksToBounds(true);
        let frame = flipped(at, mtm);
        let animate = self.shown.is_some() && !reduced();
        self.panel.setContentView(Some(&content));
        self.panel.setFrame_display_animate(frame, true, animate);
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
        println!("Island: {}", word(&shown));
        for (view, frame, input) in &self.rows {
            let window = view.convertRect_toView(*frame, None);
            println!(
                "Island button: {} {:.0} {:.0} {:.0} {:.0}",
                input.word(),
                at.x + window.origin.x,
                at.y + at.height - window.origin.y - window.size.height,
                window.size.width,
                window.size.height
            );
        }
        if turns_changed {
            let words = shown.turns.iter().map(Turn::word).collect::<Vec<_>>();
            println!("Chat turns: {}", words.join(" · "));
        }
        self.shown = Some(shown);
        true
    }

    fn compact(&mut self, shown: &Shown, mtm: MainThreadMarker) -> Retained<NSView> {
        let content = canvas(COMPACT_WIDTH, COMPACT_HEIGHT, mtm);
        let ink = colour(shown.accent);
        dot(&content, (PAD, 11.5), 7., &ink, mtm);
        text(
            &content,
            shown.caption,
            (PAD + 13., 7.),
            COMPACT_WIDTH - 2. * PAD - 13.,
            (12., 0.3, &NSColor::whiteColor()),
            mtm,
        );
        content
    }

    fn listening(&mut self, shown: &Shown, mtm: MainThreadMarker) -> Retained<NSView> {
        let (width, height) = LISTENING;
        let content = canvas(width, height, mtm);
        let ink = colour(shown.accent);
        for bar in 0..BARS {
            let spot = NSView::initWithFrame(
                NSView::alloc(mtm),
                rect(PAD + 6. * bar as f64, 22., 3., 14.),
            );
            spot.setWantsLayer(true);
            let layer = spot.layer().unwrap();
            layer.setBackgroundColor(Some(&ink.CGColor()));
            layer.setCornerRadius(1.5);
            content.addSubview(&spot);
            self.bars.push(spot);
        }
        self.pulse();
        let left = PAD + 6. * BARS as f64 + 10.;
        let line = match &shown.view {
            View::Listening { partial } if !partial.is_empty() => partial.as_str(),
            _ => "Listening…",
        };
        text(
            &content,
            line,
            (left, 10.),
            width - left - PAD,
            (13., 0.3, &NSColor::whiteColor()),
            mtm,
        );
        text(
            &content,
            "release to send",
            (left, 31.),
            width - left - PAD,
            (11., 0., &colour(SECONDARY)),
            mtm,
        );
        content
    }

    fn talk(&mut self, shown: &Shown, mtm: MainThreadMarker) -> Retained<NSView> {
        let inner = WIDE - 2. * PAD;
        let mark = self.rows.len();
        let (mut doc, mut full) = self.turns(shown, inner, mtm);
        if full > SCROLL {
            self.rows.truncate(mark);
            (doc, full) = self.turns(shown, inner - SCROLLER, mtm);
        }
        let seen = full.min(SCROLL);
        let gap = if full > 0. { 8. } else { 0. };
        let height = HEAD + seen + gap + footer(shown) + 8.;
        let content = canvas(WIDE, height, mtm);
        self.head(&content, shown, mtm);
        if full > 0. {
            let scroll =
                NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(PAD, HEAD, inner, seen));
            scroll.setDrawsBackground(false);
            scroll.setHasVerticalScroller(full > seen);
            scroll.setAutohidesScrollers(true);
            scroll.setDocumentView(Some(&doc));
            let clip = scroll.contentView();
            clip.setDrawsBackground(false);
            clip.scrollToPoint(NSPoint::new(0., full - seen));
            scroll.reflectScrolledClipView(&clip);
            content.addSubview(&scroll);
        }
        self.foot(&content, shown, HEAD + seen + gap, mtm);
        content
    }

    fn head(&mut self, content: &NSView, shown: &Shown, mtm: MainThreadMarker) {
        let ink = colour(shown.accent);
        let muted = colour(SECONDARY);
        dot(content, (PAD, 12.5), 7., &ink, mtm);
        text(
            content,
            shown.caption,
            (PAD + 13., 8.),
            180.,
            (11.5, 0.3, &muted),
            mtm,
        );
        let mut edge = WIDE - PAD;
        if shown.draws {
            let draw = right(content, "✎ Draw", (edge, 8.), (11.5, 0.3, &ink), mtm);
            self.rows
                .push((Retained::from(content), grown(draw, 6.), Input::Draw));
            edge = draw.origin.x - 16.;
        }
        if !shown.turns.is_empty() {
            let clear = right(content, "Clear", (edge, 8.), (11.5, 0.3, &muted), mtm);
            self.rows
                .push((Retained::from(content), grown(clear, 6.), Input::Clear));
        }
    }

    fn turns(
        &mut self,
        shown: &Shown,
        width: f64,
        mtm: MainThreadMarker,
    ) -> (Retained<NSView>, f64) {
        let doc = canvas(width, TALL, mtm);
        let white = NSColor::whiteColor();
        let muted = colour(SECONDARY);
        let ink = colour(shown.accent);
        let last = shown.turns.len().saturating_sub(1);
        let mut top = 0.;
        for (at, turn) in shown.turns.iter().enumerate() {
            if at > 0 {
                top += SPACE;
            }
            let live = at == last && !shown.chat;
            top += match turn {
                Turn::You(said) => {
                    let (label, size) = wrapped(said, width * 0.78, (12.5, 0.1, &white), mtm);
                    let x = width - size.width - 10.;
                    spot(
                        &doc,
                        rect(x - 10., top, size.width + 20., size.height + 10.),
                        9.,
                        &colour(BUBBLE),
                        mtm,
                    );
                    label.setFrame(NSRect::new(NSPoint::new(x, top + 5.), size));
                    doc.addSubview(&label);
                    size.height + 10.
                }
                Turn::Answer(lines) => {
                    let first = lines.first().map_or("", String::as_str);
                    let mut height = wrap(&doc, first, (0., top), width, (13.5, 0.4, &white), mtm);
                    for line in lines.iter().skip(1) {
                        height += 2.;
                        height += wrap(
                            &doc,
                            line,
                            (0., top + height),
                            width,
                            (11.5, 0., &muted),
                            mtm,
                        );
                    }
                    height
                }
                Turn::Question { question, options } => {
                    let open = live && matches!(shown.view, View::Question { .. });
                    let mut height =
                        wrap(&doc, question, (0., top), width, (13.5, 0.4, &white), mtm);
                    height += 4.;
                    for (index, option) in options.iter().enumerate() {
                        let row = top + height;
                        dot(&doc, (0., row + 3.), 16., &colour(BUBBLE), mtm);
                        let number = if open { &ink } else { &muted };
                        text(
                            &doc,
                            &format!("{}", index + 1),
                            (4.5, row + 2.),
                            12.,
                            (11., 0.5, number),
                            mtm,
                        );
                        text(
                            &doc,
                            option,
                            (26., row),
                            width - 26.,
                            (13., 0.2, &white),
                            mtm,
                        );
                        if open {
                            self.rows.push((
                                doc.clone(),
                                rect(0., row, width, ROW),
                                Input::Choose(index),
                            ));
                        }
                        height += ROW;
                    }
                    height
                }
                Turn::Reply(said) => wrap(&doc, said, (0., top), width, (13., 0.2, &white), mtm),
                Turn::Missed(miss) => {
                    dot(&doc, (0., top + 5.), 7., &colour(WARN), mtm);
                    let mut height = wrap(
                        &doc,
                        &miss.line(),
                        (13., top),
                        width - 13.,
                        (13., 0.2, &white),
                        mtm,
                    );
                    if let Some(pane) = miss.pane().filter(|_| at == last) {
                        height += 4.;
                        let link = right(
                            &doc,
                            "Open Settings →",
                            (0., top + height),
                            (11.5, 0.4, &ink),
                            mtm,
                        );
                        let link = rect(13., link.origin.y, link.size.width, link.size.height);
                        let label = doc.subviews().lastObject();
                        if let Some(label) = label {
                            label.setFrame(link);
                        }
                        self.rows
                            .push((doc.clone(), grown(link, 4.), Input::Settings(pane)));
                        height += link.size.height;
                    }
                    height
                }
                Turn::Done { line, verified } => {
                    let (sign, tint) = if *verified {
                        ("✓", ink.clone())
                    } else {
                        ("×", colour(WARN))
                    };
                    text(&doc, sign, (0., top - 1.), 16., (14., 0.6, &tint), mtm);
                    wrap(&doc, line, (20., top), width - 20., (13., 0.3, &white), mtm)
                }
            };
        }
        doc.setFrameSize(NSSize::new(width, top));
        (doc, top)
    }

    fn foot(&mut self, content: &NSView, shown: &Shown, top: f64, mtm: MainThreadMarker) {
        let inner = WIDE - 2. * PAD;
        let muted = colour(SECONDARY);
        let ink = colour(shown.accent);
        let hint = |panel: &mut Self, words: &str, top: f64| match &shown.hint {
            Hint::Allow(line) => {
                let frame = right(
                    content,
                    &format!("{line} →"),
                    (WIDE - PAD, top),
                    (10.5, 0.4, &colour(WARN)),
                    mtm,
                );
                let frame = rect(PAD, frame.origin.y, frame.size.width, frame.size.height);
                if let Some(label) = content.subviews().lastObject() {
                    label.setFrame(frame);
                }
                panel.rows.push((
                    Retained::from(content),
                    grown(frame, 4.),
                    Input::Settings(Pane::InputMonitoring),
                ));
            }
            Hint::Talk(line) => {
                text(
                    content,
                    &format!("{words}{line}"),
                    (PAD, top),
                    inner,
                    (10.5, 0., &muted),
                    mtm,
                );
            }
        };
        match &shown.view {
            _ if shown.chat => {
                self.field.setFrame(rect(PAD, top, inner, 22.));
                content.addSubview(&self.field);
                hint(self, "↵ send · esc close · ", top + 28.);
            }
            View::Thinking { .. } => {
                dot(content, (PAD, top + 6.), 7., &ink, mtm);
                text(
                    content,
                    "Thinking…",
                    (PAD + 13., top + 1.),
                    inner - 13.,
                    (13., 0.3, &NSColor::whiteColor()),
                    mtm,
                );
            }
            View::Working { step, action } => {
                dot(content, (PAD, top + 6.), 7., &ink, mtm);
                text(
                    content,
                    &working_line(*step, action),
                    (PAD + 13., top + 1.),
                    inner - 13.,
                    (13., 0.3, &NSColor::whiteColor()),
                    mtm,
                );
            }
            View::Waiting { question } => {
                dot(content, (PAD, top + 6.), 7., &colour(WARN), mtm);
                text(
                    content,
                    &waiting_line(question),
                    (PAD + 13., top + 1.),
                    inner - 13.,
                    (13., 0.3, &NSColor::whiteColor()),
                    mtm,
                );
            }
            View::Answer { .. } => {
                text(
                    content,
                    "⇥ tab to apply · esc to dismiss",
                    (PAD, top + 2.),
                    inner,
                    (11.5, 0.3, &ink),
                    mtm,
                );
            }
            View::Question { options, .. } => {
                let keys = format!("press 1–{} or click · esc to cancel", options.len());
                text(
                    content,
                    &keys,
                    (PAD, top + 2.),
                    inner,
                    (10.5, 0., &muted),
                    mtm,
                );
            }
            _ => hint(self, "click to type · ", top + 2.),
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
            .find(|(view, frame, _)| inside(view.convertPoint_fromView(point, None), frame))
            .map(|(_, _, input)| input.clone())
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
        self.panel.render(&self.island, mtm);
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
