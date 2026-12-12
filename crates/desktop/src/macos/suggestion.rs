use carry_agent::{Applied, Change, Outcome, Plan, Proposal, Question};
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
    Preview,
    Ask,
    Done,
    Problem,
}

pub(super) struct Card {
    pub(super) title: String,
    pub(super) items: Vec<String>,
    pub(super) lines: Vec<String>,
    pub(super) badge: &'static str,
    pub(super) tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pick {
    Primary,
    Alternative,
    Dismissed,
    TimedOut,
    Interrupted,
}

const WIDTH: f64 = 420.;
const TITLE_CHARS: usize = 44;
const LINE_CHARS: usize = 64;
const TITLE_ROWS: usize = 2;
const PREVIEW_ROWS: usize = 12;

fn wrap(text: &str, limit: usize, rows: usize) -> Vec<String> {
    let mut wrapped: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match wrapped.last_mut() {
            Some(row) if row.chars().count() + 1 + word.chars().count() <= limit => {
                row.push(' ');
                row.push_str(word);
            }
            _ => wrapped.push(word.to_owned()),
        }
    }
    if wrapped.len() > rows {
        let rest = wrapped.split_off(rows - 1).join(" ");
        wrapped.push(clip(&rest, limit));
    }
    wrapped
}

pub(super) fn ghost_cell<'a>(
    plan: &'a Plan,
    hint: &str,
) -> Option<(&'a carry_agent::Cell, Vec<String>)> {
    let (change, also) = plan.in_place()?;
    let carry_agent::Target::Cells { values, .. } = &change.target else {
        return None;
    };
    let [cell] = values.as_slice() else {
        return None;
    };
    if cell.guessed || cell.value.trim().is_empty() {
        return None;
    }
    let mut chip = vec![hint.to_owned()];
    for other in also {
        let carry_agent::Target::File { name, to, .. } = &other.target else {
            return None;
        };
        chip.push(format!("+ also moves {name} to {to} in {}", other.app));
    }
    match plan.runs {
        0 => {}
        1 => chip.push("like 1 past run".into()),
        n => chip.push(format!("like {n} past runs")),
    }
    Some((cell, chip))
}

fn listed(change: &Change) -> String {
    let guessed = match &change.target {
        carry_agent::Target::Cells { values, .. } => values.iter().any(|cell| cell.guessed),
        carry_agent::Target::Text { fields } => fields.iter().any(|field| field.guessed),
        carry_agent::Target::File { .. } => false,
    };
    let mark = if guessed { "? " } else { "" };
    format!("{mark}{} · {}", change.app, change.summary)
}

fn visible(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c.is_control()
            || matches!(c, '\\' | '"' | '\u{ad}' | '\u{61c}' | '\u{200b}'
            | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        {
            result.extend(c.escape_debug());
        } else {
            result.push(c);
        }
    }
    result
}

fn preview_items(changes: &[Change], fits: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    let mut push = |line: String| {
        let mut rest = line.as_str();
        while !rest.is_empty() {
            if rows.len() == PREVIEW_ROWS {
                return None;
            }
            let mut end = rest
                .char_indices()
                .nth(LINE_CHARS + 1)
                .map_or(rest.len(), |(i, _)| i);
            while rest[..end].chars().count() > LINE_CHARS || !fits(&rest[..end]) {
                end = rest[..end]
                    .trim_end()
                    .rmatch_indices(' ')
                    .find(|(i, _)| !rest[..*i].ends_with('?'))
                    .map_or_else(|| rest.floor_char_boundary(end / 2), |(i, _)| i + 1);
                if end == 0 {
                    return None;
                }
            }
            rows.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        Some(())
    };
    let edit = |at: &str, label: &str, value: &str, guessed: bool| {
        let mark = if guessed { "? " } else { "" };
        format!("{at} · {} → {mark}\"{}\"", visible(label), visible(value))
    };
    for change in changes {
        let app = visible(&change.app);
        match &change.target {
            carry_agent::Target::Cells { table, row, values } if !values.is_empty() => {
                let at = format!("{app} · {} · row \"{}\"", visible(table), visible(row));
                for cell in values {
                    push(edit(&at, &cell.column, &cell.value, cell.guessed))?;
                }
            }
            carry_agent::Target::Text { fields } if !fields.is_empty() => {
                for field in fields {
                    push(edit(&app, &field.label, &field.value, field.guessed))?;
                }
            }
            carry_agent::Target::File { name, from, to } => {
                push(format!(
                    "{app} · \"{}\" · \"{}\" → \"{}\"",
                    visible(name),
                    visible(from),
                    visible(to)
                ))?;
            }
            _ => push(format!("{app} · No edits"))?,
        }
    }
    Some(rows)
}

fn applied_line<E: std::fmt::Display>(change: &Change, applied: &Applied<E>) -> String {
    let item = listed(change);
    match applied {
        Applied::Outcome(Outcome::Verified) => format!("✓ {item}"),
        Applied::Outcome(Outcome::ContextChanged) => format!("✗ {item}: changed, nothing done"),
        Applied::Outcome(Outcome::Unverified) => format!("! {item}: not confirmed, check it"),
        Applied::Failed(error) => format!("✗ {item}: {error}"),
        Applied::Skipped => format!("– {item}: not attempted"),
    }
}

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
        let mut card = Self::plan(plan, plan.changes.iter().map(listed).collect());
        card.badge = "Tab ⇥";
        card.tone = Tone::Offer;
        card.lines.push(match &plan.alternative {
            Some(action) => format!("⌥⇥ {} instead · Esc dismiss", action.title()),
            None => "Esc dismiss".into(),
        });
        card
    }

    fn plan(plan: &Plan, items: Vec<String>) -> Self {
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
        Self {
            title: plan.action.title(),
            items,
            lines,
            badge: "Preview",
            tone: Tone::Preview,
        }
    }

    pub(super) fn ask(question: &Question) -> Self {
        Self {
            title: question.question.clone(),
            items: Vec::new(),
            lines: question
                .options
                .iter()
                .enumerate()
                .map(|(i, option)| format!("{}  {option}", i + 1))
                .collect(),
            badge: "?",
            tone: Tone::Ask,
        }
    }

    pub(super) fn applied<E: std::fmt::Display>(
        changes: &[Change],
        applied: &[Applied<E>],
    ) -> Self {
        if changes.is_empty() || changes.len() != applied.len() {
            return Self::receipt("Check the result in each app", false);
        }
        let verified = applied
            .iter()
            .all(|result| matches!(result, Applied::Outcome(Outcome::Verified)));
        let title = match (verified, changes.len()) {
            (true, 1) => "Verified in the app".to_owned(),
            (true, 2) => "Both changes verified".to_owned(),
            (true, n) => format!("All {n} changes verified"),
            (false, _) => "Check the changes below".to_owned(),
        };
        Self {
            items: changes
                .iter()
                .zip(applied)
                .map(|(change, result)| applied_line(change, result))
                .collect(),
            ..Self::receipt(title, verified)
        }
    }

    pub(super) fn receipt(message: impl Into<String>, verified: bool) -> Self {
        Self {
            title: message.into(),
            items: Vec::new(),
            lines: Vec::new(),
            badge: if verified { "✓" } else { "!" },
            tone: if verified { Tone::Done } else { Tone::Problem },
        }
    }
}

fn rgb(red: f64, green: f64, blue: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.)
}

fn text_field(text: &str, size: f64, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(size, 0.23)));
    label
}

fn fits(text: &str, width: f64, size: f64, mtm: MainThreadMarker) -> bool {
    let label = text_field(text, size, mtm);
    label.sizeToFit();
    label.frame().size.width <= width
}

fn label(
    view: &NSView,
    text: &str,
    frame: NSRect,
    size: f64,
    color: &NSColor,
    mtm: MainThreadMarker,
) {
    let label = text_field(text, size, mtm);
    label.setTextColor(Some(color));
    label.setFrame(frame);
    view.addSubview(&label);
}

pub(super) struct Area {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

fn overlay(area: &Area, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let screen = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    let origin = NSPoint::new(area.x, screen - area.y - area.height);
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(origin, NSSize::new(area.width, area.height)),
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setLevel(NSFloatingWindowLevel);
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.contentView().unwrap().setWantsLayer(true);
    panel
}

pub(super) fn ghost(
    cell: &Area,
    value: &str,
    chip: &[String],
    mtm: MainThreadMarker,
) -> Vec<Retained<NSPanel>> {
    let indigo = rgb(79. / 255., 70. / 255., 229. / 255.);
    let tint = NSColor::colorWithSRGBRed_green_blue_alpha(238. / 255., 240. / 255., 1., 0.94);
    let ghost = overlay(cell, mtm);
    let view = ghost.contentView().unwrap();
    let layer: Retained<objc2_quartz_core::CALayer> = view.layer().unwrap();
    layer.setBackgroundColor(Some(&tint.CGColor()));
    layer.setBorderWidth(2.);
    layer.setBorderColor(Some(&indigo.CGColor()));
    let size = (cell.height * 0.34).clamp(11., 24.);
    label(
        &view,
        value,
        NSRect::new(
            NSPoint::new(8., (cell.height - size * 1.3) / 2.),
            NSSize::new(cell.width - 12., size * 1.3),
        ),
        size,
        &indigo,
        mtm,
    );
    ghost.orderFrontRegardless();
    let width = chip
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0) as f64
        * 6.6
        + 24.;
    let height = 12. + 17. * chip.len() as f64;
    let area = Area {
        x: cell.x,
        y: cell.y + cell.height + 6.,
        width: width.max(cell.width),
        height,
    };
    let note = overlay(&area, mtm);
    note.setHasShadow(true);
    let view = note.contentView().unwrap();
    let layer: Retained<objc2_quartz_core::CALayer> = view.layer().unwrap();
    layer.setCornerRadius(8.);
    let dark = NSColor::colorWithSRGBRed_green_blue_alpha(0.09, 0.1, 0.14, 0.96);
    layer.setBackgroundColor(Some(&dark.CGColor()));
    let muted = rgb(0.78, 0.8, 0.86);
    for (i, line) in chip.iter().enumerate() {
        let color = if i == 0 {
            NSColor::whiteColor()
        } else {
            muted.clone()
        };
        label(
            &view,
            line,
            NSRect::new(
                NSPoint::new(12., height - 6. - 17. * (i + 1) as f64),
                NSSize::new(area.width - 18., 16.),
            ),
            11.5,
            &color,
            mtm,
        );
    }
    note.orderFrontRegardless();
    vec![ghost, note]
}

fn panel(anchor: NSPoint, card: &Card, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let title = wrap(&card.title, TITLE_CHARS, TITLE_ROWS);
    let rows = title.len().max(1) - 1 + card.items.len() + card.lines.len();
    let height = 46. + 18. * rows as f64;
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
        Tone::Offer | Tone::Preview | Tone::Done => rgb(0.52, 0.79, 1.),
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
    for (i, row) in title.iter().enumerate() {
        label(
            &view,
            row,
            NSRect::new(
                NSPoint::new(41., top - 18. * i as f64),
                NSSize::new(WIDTH - 110., 20.),
            ),
            14.,
            &NSColor::whiteColor(),
            mtm,
        );
    }
    label(
        &view,
        card.badge,
        NSRect::new(NSPoint::new(WIDTH - 62., top), NSSize::new(53., 20.)),
        13.,
        &accent,
        mtm,
    );
    let bright = rgb(0.88, 0.9, 0.95);
    let first = top - 20. - 18. * (title.len().max(1) - 1) as f64;
    let rows = card
        .items
        .iter()
        .map(|item| (item, &bright))
        .chain(card.lines.iter().map(|line| (line, &muted)));
    for (i, (text, color)) in rows.enumerate() {
        let text = if card.tone == Tone::Preview && i < card.items.len() {
            text.clone()
        } else {
            clip(text, LINE_CHARS)
        };
        label(
            &view,
            &text,
            NSRect::new(
                NSPoint::new(41., first - 18. * i as f64),
                NSSize::new(WIDTH - 56., 17.),
            ),
            12.,
            color,
            mtm,
        );
    }
    panel.orderFrontRegardless();
    panel
}

fn tick(seconds: f64) {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

pub(super) fn linger(panels: Vec<Retained<NSPanel>>, seconds: f64) {
    tick(seconds);
    for panel in &panels {
        panel.orderOut(None);
    }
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
) -> Result<Pick, Box<dyn Error>> {
    hold(app_id, vec![panel(anchor, card, mtm)], alternative)
}

pub(super) fn hold(
    app_id: &str,
    panels: Vec<Retained<NSPanel>>,
    alternative: bool,
) -> Result<Pick, Box<dyn Error>> {
    let response = Cell::new(None);
    let start = Instant::now();
    let expired = || start.elapsed() >= Duration::from_secs(15);
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn
        | CGEventFlags::CGEventFlagShift;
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
            if response.get().is_some() || expired() {
                return CallbackResult::Keep;
            }
            let key = (matches!(kind, CGEventType::KeyDown)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0)
                .then(|| event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE));
            let held = event.get_flags() & modifiers;
            let pick = match key {
                Some(code) if code == i64::from(KeyCode::TAB) && frontmost(app_id) => {
                    if held.is_empty() {
                        Pick::Primary
                    } else if alternative && held == CGEventFlags::CGEventFlagAlternate {
                        Pick::Alternative
                    } else {
                        Pick::Interrupted
                    }
                }
                Some(code)
                    if code == i64::from(KeyCode::ESCAPE)
                        && held.is_empty()
                        && frontmost(app_id) =>
                {
                    Pick::Dismissed
                }
                _ => Pick::Interrupted,
            };
            response.set(Some(pick));
            if matches!(pick, Pick::Primary | Pick::Alternative) {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || {
            while !expired() {
                tick(0.03);
                if let Some(answer) = response.get() {
                    return answer;
                }
                if !frontmost(app_id) {
                    return Pick::Interrupted;
                }
            }
            Pick::TimedOut
        },
    );
    for panel in &panels {
        panel.orderOut(None);
    }
    result.map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}

pub(super) fn preview(proposal: &Proposal, mtm: MainThreadMarker) {
    let width = NSScreen::screens(mtm).objectAtIndex(0).frame().size.width;
    let anchor = NSPoint::new(width / 2., 160.);
    match proposal {
        Proposal::Wait {} => println!("Carry stays quiet"),
        Proposal::Ask(question) => show(anchor, &Card::ask(question), 6., mtm),
        Proposal::Offer(plan) => {
            let items = preview_items(&plan.changes, |row| fits(row, WIDTH - 56., 12., mtm));
            let complete = items.is_some();
            let mut card = Card::plan(
                plan,
                items.unwrap_or_else(|| vec!["Details don’t fit in this preview".into()]),
            );
            if let Some(other) = &plan.alternative {
                card.lines.push(format!("Or {}", other.title()));
            }
            show(anchor, &card, 6., mtm);
            if complete
                && let Some((target, chip)) = ghost_cell(plan, "Preview")
                && visible(&target.value) == target.value
                && fits(&target.value, 226., 55. * 0.34, mtm)
                && chip.iter().all(|line| visible(line) == *line)
            {
                let cell = Area {
                    x: anchor.x - 119.,
                    y: anchor.y,
                    width: 238.,
                    height: 55.,
                };
                linger(ghost(&cell, &target.value, &chip, mtm), 6.);
            }
        }
    }
}
