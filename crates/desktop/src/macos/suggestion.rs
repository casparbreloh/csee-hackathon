use carry_agent::{Plan, Proposal, Question};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSFont, NSPanel, NSScreen, NSTextField,
    NSView, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString};
use std::{
    cell::Cell,
    error::Error,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    Offer,
    Ask,
    Done,
    Problem,
}

pub(super) struct Card {
    pub(super) title: String,
    pub(super) lines: Vec<String>,
    pub(super) badge: String,
    pub(super) tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pick {
    Primary,
    Alternative,
}

const WIDTH: f64 = 380.;
const TITLE_CHARS: usize = 40;
const LINE_CHARS: usize = 58;

fn clip(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= limit {
        return flat;
    }
    let kept: String = flat.chars().take(limit - 1).collect();
    format!("{}…", kept.trim_end())
}

impl Card {
    pub(super) fn offer(plan: &Plan) -> Self {
        let runs = match plan.runs {
            0 => None,
            1 => Some("matched 1 past run".to_owned()),
            n => Some(format!("matched {n} past runs")),
        };
        let mut lines = Vec::new();
        if !plan.reason.is_empty() {
            lines.push(plan.reason.clone());
        }
        lines.extend(runs);
        let mut keys = String::from("Esc dismiss");
        if let Some(alternative) = &plan.alternative {
            keys = format!("⌥⇥ {} instead · {keys}", alternative.title());
        }
        lines.push(keys);
        Self {
            title: plan.action.title(),
            lines,
            badge: "Tab ⇥".into(),
            tone: Tone::Offer,
        }
    }

    pub(super) fn ask(question: &Question) -> Self {
        Self {
            title: question.question.clone(),
            lines: question
                .options
                .iter()
                .enumerate()
                .map(|(i, option)| format!("{}  {option}", i + 1))
                .collect(),
            badge: "?".into(),
            tone: Tone::Ask,
        }
    }

    pub(super) fn receipt(message: &str, verified: bool) -> Self {
        Self {
            title: message.into(),
            lines: Vec::new(),
            badge: if verified { "✓" } else { "!" }.into(),
            tone: if verified { Tone::Done } else { Tone::Problem },
        }
    }
}

fn rgb(red: f64, green: f64, blue: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.)
}

fn label(
    view: &NSView,
    text: &str,
    frame: NSRect,
    size: f64,
    color: &NSColor,
    mtm: MainThreadMarker,
) {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(size, 0.23)));
    label.setTextColor(Some(color));
    label.setFrame(frame);
    view.addSubview(&label);
}

fn panel(anchor: NSPoint, card: &Card, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let height = 46. + 18. * card.lines.len() as f64;
    let screen = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    let origin = NSPoint::new(anchor.x - WIDTH / 2., screen - anchor.y - height);
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(origin, NSSize::new(WIDTH, height)),
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setLevel(NSFloatingWindowLevel);
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    let view = panel.contentView().unwrap();
    view.setWantsLayer(true);
    let layer: Retained<objc2_quartz_core::CALayer> = view.layer().unwrap();
    layer.setCornerRadius(15.);
    let dark = NSColor::colorWithSRGBRed_green_blue_alpha(0.09, 0.1, 0.14, 0.98);
    layer.setBackgroundColor(Some(&dark.CGColor()));
    layer.setBorderWidth(1.);
    layer.setBorderColor(Some(&NSColor::darkGrayColor().CGColor()));
    let accent = match card.tone {
        Tone::Offer | Tone::Done => rgb(0.52, 0.79, 1.),
        Tone::Ask | Tone::Problem => rgb(0.98, 0.75, 0.3),
    };
    let muted = rgb(0.64, 0.67, 0.74);
    let top = height - 34.;
    label(
        &view,
        "✦",
        NSRect::new(NSPoint::new(15., top), NSSize::new(22., 22.)),
        18.,
        &accent,
        mtm,
    );
    label(
        &view,
        &clip(&card.title, TITLE_CHARS),
        NSRect::new(NSPoint::new(41., top), NSSize::new(WIDTH - 110., 20.)),
        14.,
        &NSColor::whiteColor(),
        mtm,
    );
    label(
        &view,
        &card.badge,
        NSRect::new(NSPoint::new(WIDTH - 62., top), NSSize::new(53., 20.)),
        13.,
        &accent,
        mtm,
    );
    for (i, line) in card.lines.iter().enumerate() {
        let y = top - 20. - 18. * i as f64;
        label(
            &view,
            &clip(line, LINE_CHARS),
            NSRect::new(NSPoint::new(41., y), NSSize::new(WIDTH - 56., 17.)),
            12.,
            &muted,
            mtm,
        );
    }
    panel.orderFrontRegardless();
    panel
}

fn tick(seconds: f64) {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

pub(super) fn show(anchor: NSPoint, card: &Card, seconds: f64, mtm: MainThreadMarker) {
    let panel = panel(anchor, card, mtm);
    tick(seconds);
    panel.orderOut(None);
}

fn frontmost(app_id: &str) -> bool {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| id.to_string() == app_id)
}

pub(super) fn accept(
    app_id: &str,
    anchor: NSPoint,
    card: &Card,
    alternative: bool,
    mtm: MainThreadMarker,
) -> Result<Option<Pick>, Box<dyn Error>> {
    let accepted: Cell<Option<Option<Pick>>> = Cell::new(None);
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagShift;
    let panel = panel(anchor, card, mtm);
    let result = CGEventTap::with_enabled(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::ScrollWheel,
        ],
        |_, kind, event| {
            if accepted.get().is_some() {
                return CallbackResult::Keep;
            }
            let tab = matches!(kind, CGEventType::KeyDown)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE)
                    == i64::from(KeyCode::TAB)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0
                && frontmost(app_id);
            let held = event.get_flags() & modifiers;
            let pick = match (tab, held) {
                (true, held) if held.is_empty() => Some(Pick::Primary),
                (true, held) if alternative && held == CGEventFlags::CGEventFlagAlternate => {
                    Some(Pick::Alternative)
                }
                _ => None,
            };
            accepted.set(Some(pick));
            if pick.is_some() {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(15) {
                tick(0.03);
                if let Some(answer) = accepted.get() {
                    return answer;
                }
                if !frontmost(app_id) {
                    break;
                }
            }
            None
        },
    );
    panel.orderOut(None);
    result.map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}

pub(super) fn preview(proposal: &Proposal, mtm: MainThreadMarker) {
    let width = NSScreen::screens(mtm).objectAtIndex(0).frame().size.width;
    let anchor = NSPoint::new(width / 2., 160.);
    match proposal {
        Proposal::Wait => println!("Carry stays quiet"),
        Proposal::Ask(question) => show(anchor, &Card::ask(question), 6., mtm),
        Proposal::Offer(plan) => {
            show(anchor, &Card::offer(plan), 6., mtm);
            let done = format!("Done: {}", plan.action.title());
            show(anchor, &Card::receipt(&done, true), 2.5, mtm);
        }
    }
}
