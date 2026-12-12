use super::Input;
use carry_desktop::{
    island::{Hint, Pane, Turn},
    notch::{
        self, BODY, BUBBLE, Below, Face, Font, GLYPH, Glyph, INSET, Layout, MUTED, Mark, PILL,
        PILL_HEIGHT, SIDE, SKIP, SOFT, TAB, TEXT, TITLE, WARN,
    },
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions, NSAttributedStringNSExtendedStringDrawing,
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSGraphicsContext, NSLineBreakMode, NSLineCapStyle,
    NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSResponder, NSStringDrawingOptions,
    NSView, NSWindow,
};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString, NSTimer,
};
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

const LINK: &str = "Open Settings →";
const CLEAR: &str = "clear";
const DRAW: &str = "✎ draw";
const ROOM: f64 = 10_000.;
const FRAME: f64 = 1. / 60.;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
    pub(crate) face: Face,
    pub(crate) layout: Layout,
    pub(crate) accent: u32,
    pub(crate) draws: bool,
    pub(crate) phase: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tween {
    from: NSRect,
    to: NSRect,
    start: Instant,
}

#[derive(Default)]
pub(crate) struct Held {
    scene: RefCell<Option<Scene>>,
    tween: Cell<Option<Tween>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Spot {
    pub(crate) frame: NSRect,
    pub(crate) input: Input,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CarryNotchView"]
    #[ivars = Held]
    pub(crate) struct NotchView;

    impl NotchView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::YES
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(scene) = self.ivars().scene.borrow().as_ref() {
                paint(scene, self.bounds().size);
            }
        }

        #[unsafe(method(step:))]
        fn step(&self, timer: &NSTimer) {
            if self.advance() {
                timer.invalidate();
            }
        }
    }
);

impl NotchView {
    pub(crate) fn new(frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Held::default());
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setAutoresizingMask(
            objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
                | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view
    }

    pub(crate) fn show(&self, scene: Scene) {
        *self.ivars().scene.borrow_mut() = Some(scene);
        self.setNeedsDisplay(true);
    }

    pub(crate) fn morph(
        &self,
        window: &NSWindow,
        to: NSRect,
        animate: bool,
    ) -> Option<Retained<NSTimer>> {
        let from = window.frame();
        if !animate || from == to {
            self.ivars().tween.set(None);
            window.setFrame_display(to, true);
            return None;
        }
        self.ivars().tween.set(Some(Tween {
            from,
            to,
            start: Instant::now(),
        }));
        Some(unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                FRAME,
                self,
                sel!(step:),
                None,
                true,
            )
        })
    }

    fn advance(&self) -> bool {
        let Some(tween) = self.ivars().tween.get() else {
            return true;
        };
        let Some(window) = self.window() else {
            return true;
        };
        let t = (tween.start.elapsed().as_secs_f64() * 1000. / notch::MORPH_MS as f64).min(1.);
        let eased = 1. - (1. - t).powi(3);
        let mix = |a: f64, b: f64| a + (b - a) * eased;
        window.setFrame_display(
            NSRect::new(
                NSPoint::new(
                    mix(tween.from.origin.x, tween.to.origin.x),
                    mix(tween.from.origin.y, tween.to.origin.y),
                ),
                NSSize::new(
                    mix(tween.from.size.width, tween.to.size.width),
                    mix(tween.from.size.height, tween.to.size.height),
                ),
            ),
            true,
        );
        if t >= 1. {
            self.ivars().tween.set(None);
        }
        t >= 1.
    }

    pub(crate) fn pulse(&self, phase: f64, listened: Option<u64>) {
        let mut held = self.ivars().scene.borrow_mut();
        let Some(scene) = held.as_mut() else {
            return;
        };
        if !moving(&scene.face) {
            return;
        }
        scene.phase = phase;
        if let (Some(ms), Some(Mark::Glyph(Glyph::Wave))) = (listened, &scene.face.left) {
            scene.face.right = Some(Mark::Words(notch::clock(ms)));
        }
        drop(held);
        self.setNeedsDisplay(true);
    }
}

fn moving(face: &Face) -> bool {
    [&face.left, &face.right].into_iter().flatten().any(|mark| {
        matches!(
            mark,
            Mark::Glyph(Glyph::Wave | Glyph::Dots) | Mark::Both(Glyph::Progress(_), _)
        )
    })
}

pub(crate) fn ink(hex: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from((hex >> shift) & 0xff) / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn font(role: Font) -> Retained<NSFont> {
    let (size, weight) = match role {
        Font::Ear => (12., 0.23),
        Font::Title => (14., 0.3),
        Font::Body => (12.5, 0.),
        Font::Small => (11.5, 0.23),
    };
    NSFont::systemFontOfSize_weight(size, weight)
}

fn styled(words: &str, role: Font, colour: &NSColor, wrap: bool) -> Retained<NSAttributedString> {
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakMode(if wrap {
        NSLineBreakMode::ByWordWrapping
    } else {
        NSLineBreakMode::ByTruncatingTail
    });
    let font = font(role);
    unsafe {
        NSAttributedString::new_with_attributes(
            &NSString::from_str(words),
            &NSDictionary::from_slices(
                &[
                    NSFontAttributeName,
                    NSForegroundColorAttributeName,
                    NSParagraphStyleAttributeName,
                ],
                &[
                    font.as_ref() as &AnyObject,
                    colour.as_ref() as &AnyObject,
                    paragraph.as_ref() as &AnyObject,
                ],
            ),
        )
    }
}

pub(crate) fn measure(words: &str, role: Font) -> f64 {
    styled(words, role, &ink(TEXT), false).size().width
}

fn tall(words: &str, role: Font, width: f64) -> f64 {
    styled(words, role, &ink(TEXT), true)
        .boundingRectWithSize_options_context(
            NSSize::new(width, ROOM),
            NSStringDrawingOptions::UsesLineFragmentOrigin,
            None,
        )
        .size
        .height
        .ceil()
}

fn write(words: &str, role: Font, colour: &NSColor, frame: NSRect) {
    let wrap = frame.size.height > line(role) * 1.5;
    styled(words, role, colour, wrap).drawWithRect_options_context(
        frame,
        NSStringDrawingOptions::UsesLineFragmentOrigin
            | NSStringDrawingOptions::TruncatesLastVisibleLine,
        None,
    );
}

fn line(role: Font) -> f64 {
    match role {
        Font::Title => TITLE,
        Font::Ear | Font::Body => BODY,
        Font::Small => 15.,
    }
}

fn centred(words: &str, role: Font, colour: &NSColor, (x0, x1): (f64, f64), mid: f64) {
    let size = styled(words, role, colour, false).size();
    let x = (x0 + x1 - size.width) / 2.;
    write(
        words,
        role,
        colour,
        rect(x, mid - size.height / 2., size.width + 1., size.height),
    );
}

fn fill(path: &NSBezierPath, colour: &NSColor) {
    colour.setFill();
    path.fill();
}

fn pill(frame: NSRect, colour: &NSColor) {
    let radius = frame.size.height / 2.;
    fill(
        &NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(frame, radius, radius),
        colour,
    );
}

fn circle(centre: NSPoint, size: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithOvalInRect(rect(
        centre.x - size / 2.,
        centre.y - size / 2.,
        size,
        size,
    ))
}

fn cursor(centre: NSPoint, colour: &NSColor) {
    let path = NSBezierPath::bezierPath();
    let points = [
        (0., 0.),
        (0., 12.),
        (3., 9.2),
        (5.3, 14.),
        (7.2, 13.1),
        (5., 8.5),
        (9., 8.5),
    ];
    for (at, (x, y)) in points.into_iter().enumerate() {
        let point = NSPoint::new(centre.x - 4.5 + x, centre.y - 7. + y);
        if at == 0 {
            path.moveToPoint(point);
        } else {
            path.lineToPoint(point);
        }
    }
    path.closePath();
    fill(&path, colour);
}

fn glyph(glyph: Glyph, centre: NSPoint, accent: &NSColor, phase: f64) {
    match glyph {
        Glyph::Dot => fill(&circle(centre, notch::DOT), accent),
        Glyph::Ring => {
            let ring = circle(centre, notch::DOT - 1.);
            ring.setLineWidth(1.5);
            ink(MUTED).setStroke();
            ring.stroke();
        }
        Glyph::Cursor => cursor(centre, accent),
        Glyph::Wave => {
            for bar in 0..5 {
                let at = bar as f64;
                let swing =
                    ((phase * 9. + at * 0.9).sin() * 0.5 + 0.5) * (1. - (at - 2.).abs() / 4.);
                let height = 4. + 10. * swing;
                pill(
                    rect(
                        centre.x - 11. + at * 4.5,
                        centre.y - height / 2.,
                        3.,
                        height,
                    ),
                    accent,
                );
            }
        }
        Glyph::Dots => {
            for dot in 0..3 {
                let at = dot as f64;
                let alpha = 0.35 + 0.65 * ((phase * 4. - at * 0.8).sin() * 0.5 + 0.5);
                fill(
                    &circle(NSPoint::new(centre.x - 7. + at * 7., centre.y), 4.),
                    &ink(MUTED).colorWithAlphaComponent(alpha),
                );
            }
        }
        Glyph::Check => centred(
            "✓",
            Font::Title,
            accent,
            (centre.x - 8., centre.x + 8.),
            centre.y,
        ),
        Glyph::Cross => centred(
            "×",
            Font::Title,
            &ink(WARN),
            (centre.x - 8., centre.x + 8.),
            centre.y,
        ),
        Glyph::Progress(done) => {
            let track = circle(centre, 12.);
            track.setLineWidth(2.);
            ink(0x3a3c44).setStroke();
            track.stroke();
            if done > 0. {
                let arc = NSBezierPath::bezierPath();
                arc.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
                    centre,
                    6.,
                    -90.,
                    -90. + 360. * done,
                    false,
                );
                arc.setLineWidth(2.);
                arc.setLineCapStyle(NSLineCapStyle::Round);
                accent.setStroke();
                arc.stroke();
            }
        }
    }
}

fn mark(mark: &Mark, (x0, x1): (f64, f64), mid: f64, accent: &NSColor, phase: f64) {
    match mark {
        Mark::Glyph(shape) => glyph(*shape, NSPoint::new((x0 + x1) / 2., mid), accent, phase),
        Mark::Words(words) => centred(words, Font::Ear, &ink(TEXT), (x0, x1), mid),
        Mark::Both(shape, words) => {
            glyph(
                *shape,
                NSPoint::new(x0 + INSET + GLYPH / 2., mid),
                accent,
                phase,
            );
            let start = x0 + INSET + GLYPH + 6.;
            centred(
                words,
                Font::Ear,
                &ink(TEXT),
                (start, start + measure(words, Font::Ear).ceil()),
                mid,
            );
        }
    }
}

fn ears(scene: &Scene) -> [(Option<&Mark>, (f64, f64)); 2] {
    let face = &scene.face;
    let layout = &scene.layout;
    if layout.joined() {
        let need = |m: &Option<Mark>| m.as_ref().map_or(0., |m| notch::need(m, &measure));
        let (left, right) = (need(&face.left), need(&face.right));
        let start = (layout.frame.width - left - right) / 2.;
        [
            (face.left.as_ref(), (start, start + left)),
            (face.right.as_ref(), (start + left, start + left + right)),
        ]
    } else {
        [
            (face.left.as_ref(), layout.left_ear()),
            (face.right.as_ref(), layout.right_ear()),
        ]
    }
}

struct Said {
    title: NSRect,
    detail: Option<NSRect>,
    tab: Option<NSRect>,
    link: Option<NSRect>,
}

fn said(layout: &Layout, title: &str, detail: Option<&str>, tab: bool, link: bool) -> Said {
    let side = if tab { TAB + 12. } else { 0. };
    let room = layout.frame.width - 2. * SIDE - side;
    let rows = |words: &str, role: Font, most: f64| {
        notch::rows(measure(words, role), room, most) * line(role)
    };
    let title_h = rows(title, Font::Title, 2.);
    let mut y = layout.top + 10.;
    let title = rect(SIDE, y, room, title_h);
    y += title_h;
    let detail = detail.map(|words| {
        y += 3.;
        let h = rows(words, Font::Body, 2.);
        let frame = rect(SIDE, y, room, h);
        y += h;
        frame
    });
    let link = link.then(|| {
        y += 4.;
        rect(SIDE, y, measure(LINK, Font::Small).ceil() + 2., BODY)
    });
    let tab = tab.then(|| {
        rect(
            layout.frame.width - SIDE - TAB,
            layout.top + (layout.below - PILL_HEIGHT) / 2.,
            TAB,
            PILL_HEIGHT,
        )
    });
    Said {
        title,
        detail,
        tab,
        link,
    }
}

struct Talk {
    area: NSRect,
    input: NSRect,
    hint: NSRect,
    clear: Option<NSRect>,
    draw: Option<NSRect>,
}

fn hint_words(hint: &Hint) -> String {
    match hint {
        Hint::Talk(_) => "hold ⌥ to talk".into(),
        Hint::Allow(line) => format!("{line} →"),
    }
}

fn talk(layout: &Layout, turns: &[Turn], hint: &Hint, draws: bool) -> Talk {
    let width = layout.frame.width;
    let input = rect(
        SIDE,
        layout.frame.height - 14. - 30.,
        width - 2. * SIDE,
        30.,
    );
    let hint_w = measure(&hint_words(hint), Font::Small).ceil() + 2.;
    let hint = rect(
        input.origin.x + input.size.width - 12. - hint_w,
        input.origin.y + 7.,
        hint_w,
        16.,
    );
    let mut edge = width - SIDE;
    let mut button = |words: &str| {
        let w = measure(words, Font::Small).ceil() + 2.;
        edge -= w;
        let frame = rect(edge, layout.top + 6., w, 16.);
        edge -= 14.;
        frame
    };
    let draw = draws.then(|| button(DRAW));
    let clear = (!turns.is_empty()).then(|| button(CLEAR));
    let top = layout.top + 28.;
    Talk {
        area: rect(SIDE, top, width - 2. * SIDE, input.origin.y - 8. - top),
        input,
        hint,
        clear,
        draw,
    }
}

pub(crate) fn field_frame(scene: &Scene) -> NSRect {
    let Below::Chat { turns, hint } = &scene.face.below else {
        return rect(0., 0., 0., 0.);
    };
    let talk = talk(&scene.layout, turns, hint, scene.draws);
    rect(
        talk.input.origin.x + 12.,
        talk.input.origin.y + 5.,
        talk.hint.origin.x - talk.input.origin.x - 20.,
        20.,
    )
}

fn choices(scene: &Scene, options: &[String]) -> Vec<NSRect> {
    let y = scene.layout.top + 10. + TITLE + 10.;
    notch::pills(options, scene.layout.frame.width, &measure)
        .into_iter()
        .map(|at| rect(at.x, y + at.y, at.width, at.height))
        .collect()
}

pub(crate) fn spots(scene: &Scene) -> Vec<Spot> {
    let spot = |frame: NSRect, input: Input| Spot { frame, input };
    match &scene.face.below {
        Below::Question { options, .. } => choices(scene, options)
            .into_iter()
            .enumerate()
            .map(|(at, frame)| {
                let input = if at < options.len() {
                    Input::Choose(at)
                } else {
                    Input::Escape
                };
                spot(frame, input)
            })
            .collect(),
        Below::Answer {
            title,
            detail,
            tab,
            settings: Some(pane),
        } => said(&scene.layout, title, detail.as_deref(), *tab, true)
            .link
            .map(|link| spot(link, Input::Settings(*pane)))
            .into_iter()
            .collect(),
        Below::Chat { turns, hint } => {
            let talk = talk(&scene.layout, turns, hint, scene.draws);
            let clear = talk.clear.map(|frame| spot(frame, Input::Clear));
            let draw = talk.draw.map(|frame| spot(frame, Input::Draw));
            let allow = matches!(hint, Hint::Allow(_))
                .then(|| spot(talk.hint, Input::Settings(Pane::InputMonitoring)));
            clear.into_iter().chain(draw).chain(allow).collect()
        }
        _ => Vec::new(),
    }
}

fn turn_height(turn: &Turn, width: f64) -> f64 {
    match turn {
        Turn::You(said) => tall(said, Font::Body, width * 0.72) + 10.,
        _ => tall(&carry_words(turn), Font::Body, width),
    }
}

fn carry_words(turn: &Turn) -> String {
    match turn {
        Turn::You(said) | Turn::Reply(said) => said.clone(),
        Turn::Answer(lines) => lines.join(" · "),
        Turn::Question { question, options } => {
            let choices = options
                .iter()
                .enumerate()
                .map(|(at, option)| format!("{} {option}", at + 1))
                .collect::<Vec<_>>();
            format!("{question}  {}", choices.join(" · "))
        }
        Turn::Missed(miss) => miss.line(),
        Turn::Done { line, verified } => format!("{} {line}", if *verified { "✓" } else { "×" }),
    }
}

fn turns(turns: &[Turn], area: NSRect, accent: &NSColor) {
    let width = area.size.width;
    let mut bottom = area.origin.y + area.size.height;
    NSGraphicsContext::saveGraphicsState_class();
    NSBezierPath::bezierPathWithRect(area).addClip();
    for turn in turns.iter().rev() {
        if bottom < area.origin.y {
            break;
        }
        let height = turn_height(turn, width);
        let top = bottom - height;
        match turn {
            Turn::You(said) => {
                let size = styled(said, Font::Body, &ink(TEXT), true)
                    .boundingRectWithSize_options_context(
                        NSSize::new(width * 0.72, ROOM),
                        NSStringDrawingOptions::UsesLineFragmentOrigin,
                        None,
                    )
                    .size;
                let wide = size.width.ceil() + 20.;
                let bubble = rect(area.origin.x + width - wide, top, wide, height);
                fill(
                    &NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bubble, 11., 11.),
                    &ink(BUBBLE),
                );
                write(
                    said,
                    Font::Body,
                    &ink(TEXT),
                    rect(
                        bubble.origin.x + 10.,
                        top + 5.,
                        size.width.ceil() + 1.,
                        height - 10.,
                    ),
                );
            }
            other => {
                let colour = match other {
                    Turn::Missed(_) => ink(SOFT),
                    Turn::Done { verified: true, .. } => accent.retain(),
                    _ => ink(TEXT),
                };
                write(
                    &carry_words(other),
                    Font::Body,
                    &colour,
                    rect(area.origin.x, top, width, height),
                );
            }
        }
        bottom = top - 8.;
    }
    NSGraphicsContext::restoreGraphicsState_class();
}

fn below(scene: &Scene, accent: &NSColor) {
    let layout = &scene.layout;
    match &scene.face.below {
        Below::Nothing => {}
        Below::Line { words, live } => write(
            words,
            Font::Body,
            &ink(if *live { TEXT } else { MUTED }),
            rect(SIDE, layout.top + 4., layout.frame.width - 2. * SIDE, BODY),
        ),
        Below::Answer {
            title,
            detail,
            tab,
            settings,
        } => {
            let said = said(layout, title, detail.as_deref(), *tab, settings.is_some());
            write(title, Font::Title, &ink(TEXT), said.title);
            if let (Some(words), Some(frame)) = (detail, said.detail) {
                write(words, Font::Body, &ink(MUTED), frame);
            }
            if let Some(frame) = said.link {
                write(LINK, Font::Small, accent, frame);
            }
            if let Some(frame) = said.tab {
                pill(frame, accent);
                centred(
                    "⇥ tab",
                    Font::Small,
                    &ink(0x000000),
                    (frame.origin.x, frame.origin.x + frame.size.width),
                    frame.origin.y + frame.size.height / 2.,
                );
            }
        }
        Below::Question { question, options } => {
            write(
                question,
                Font::Title,
                &ink(TEXT),
                rect(
                    SIDE,
                    layout.top + 10.,
                    layout.frame.width - 2. * SIDE,
                    TITLE,
                ),
            );
            for (at, frame) in choices(scene, options).into_iter().enumerate() {
                pill(frame, &ink(PILL));
                let mid = frame.origin.y + frame.size.height / 2.;
                let span = (frame.origin.x, frame.origin.x + frame.size.width);
                match options.get(at) {
                    Some(option) => {
                        let number = format!("{}", at + 1);
                        let number_w = measure(&format!("{number} "), Font::Small);
                        let label = format!("{number} {option}");
                        let start = (span.0 + span.1 - measure(&label, Font::Small)) / 2.;
                        write(
                            &number,
                            Font::Small,
                            accent,
                            rect(start, mid - 7.5, number_w, 15.),
                        );
                        write(
                            option,
                            Font::Small,
                            &ink(TEXT),
                            rect(start + number_w, mid - 7.5, span.1 - start - number_w, 15.),
                        );
                    }
                    None => centred(SKIP, Font::Small, &ink(MUTED), span, mid),
                }
            }
        }
        Below::Chat { turns: said, hint } => {
            let talk = talk(layout, said, hint, scene.draws);
            if let Some(frame) = talk.clear {
                write(CLEAR, Font::Small, &ink(MUTED), frame);
            }
            if let Some(frame) = talk.draw {
                write(DRAW, Font::Small, accent, frame);
            }
            turns(said, talk.area, accent);
            pill(talk.input, &ink(PILL));
            let colour = match hint {
                Hint::Talk(_) => ink(MUTED),
                Hint::Allow(_) => ink(WARN),
            };
            write(&hint_words(hint), Font::Small, &colour, talk.hint);
        }
    }
}

fn paint(scene: &Scene, size: NSSize) {
    let layout = &scene.layout;
    let radius = layout.radius;
    let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        rect(0., -radius, size.width, size.height + radius),
        radius,
        radius,
    );
    fill(&shape, &NSColor::blackColor());
    NSGraphicsContext::saveGraphicsState_class();
    shape.addClip();
    let shift = objc2_foundation::NSAffineTransform::new();
    shift.translateXBy_yBy((size.width - layout.frame.width) / 2., 0.);
    shift.concat();
    let accent = ink(scene.accent);
    let mid = layout.top / 2.;
    for (held, span) in ears(scene) {
        if let Some(held) = held {
            mark(held, span, mid, &accent, scene.phase);
        }
    }
    below(scene, &accent);
    NSGraphicsContext::restoreGraphicsState_class();
}
