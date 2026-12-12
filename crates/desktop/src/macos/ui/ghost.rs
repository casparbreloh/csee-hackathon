use super::draw::{frame, hex, overlay, text_field, width};
use carry_agent::{Cell, Field};
use carry_desktop::marker::{INSET, Rect, SINGLE_LINE};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSColor, NSFont, NSPanel, NSTextField, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

const GHOST: u32 = 0x9aa0b2;
const ACCEPTED: u32 = 0x151823;
const GUESS: u32 = 0xe08a00;
const FILE_FONT: f64 = 13.;
const BODY_FONT: f64 = 13.;
const BACKING: f64 = 3.;

#[derive(Clone)]
pub(crate) struct Area {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl From<Rect> for Area {
    fn from(rect: Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

impl Area {
    pub(crate) fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

pub(crate) struct Ghost {
    pub(crate) panel: Retained<NSPanel>,
    pub(crate) end: f64,
    ink: Retained<NSTextField>,
}

impl Ghost {
    pub(crate) fn accept(&self) {
        self.ink.setTextColor(Some(&hex(ACCEPTED)));
    }
}

fn line(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    mtm: MainThreadMarker,
) -> Retained<NSTextField> {
    let label = text_field(text, font, mtm);
    label.setTextColor(Some(color));
    label
}

fn centred(label: &NSTextField, x: f64, width: f64, height: f64, size: f64) {
    let line = (size * 1.3).min(height);
    label.setFrame(NSRect::new(
        NSPoint::new(x, (height - line) / 2.),
        NSSize::new(width.max(0.), line),
    ));
}

pub(crate) fn cell(area: &Area, cell: &Cell, mtm: MainThreadMarker) -> Ghost {
    let size = (area.height * 0.34).clamp(11., 24.);
    let font = NSFont::systemFontOfSize(size);
    let filled = cell
        .before
        .as_deref()
        .is_some_and(|before| !before.trim().is_empty());
    let panel = overlay(
        frame(
            area.x + 1.,
            area.y + 1.,
            (area.width - 2.).max(1.),
            (area.height - 2.).max(1.),
            mtm,
        ),
        mtm,
    );
    let view = panel.contentView().unwrap();
    if filled {
        view.layer()
            .unwrap()
            .setBackgroundColor(Some(&NSColor::whiteColor().CGColor()));
    }
    let height = (area.height - 2.).max(1.);
    let mark = if cell.guessed { size * 0.8 } else { 0. };
    let room = (area.width - 2. * INSET - mark).max(0.);
    let shown = width(&cell.value, &font, mtm).min(room);
    let ink = line(&cell.value, &font, &hex(GHOST), mtm);
    centred(&ink, INSET - 1., shown + 4., height, size);
    view.addSubview(&ink);
    if cell.guessed {
        let guess = line(
            "?",
            &NSFont::boldSystemFontOfSize(size * 0.8),
            &hex(GUESS),
            mtm,
        );
        centred(&guess, INSET + shown + 1., mark + 2., height, size);
        view.addSubview(&guess);
    }
    panel.orderFrontRegardless();
    Ghost {
        panel,
        end: area.x + INSET + shown + mark,
        ink,
    }
}

pub(crate) fn text(area: &Area, field: &Field, mtm: MainThreadMarker) -> Ghost {
    let panel = overlay(frame(area.x, area.y, area.width, area.height, mtm), mtm);
    let view = panel.contentView().unwrap();
    let room = (area.width - 2. * INSET).max(0.);
    let (ink, end) = if area.height < SINGLE_LINE {
        let inner = (area.height - 2. * BACKING).max(1.);
        let backing = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(BACKING, BACKING),
                NSSize::new((area.width - 2. * BACKING).max(1.), inner),
            ),
        );
        backing.setWantsLayer(true);
        let layer = backing.layer().unwrap();
        layer.setBackgroundColor(Some(&NSColor::whiteColor().CGColor()));
        layer.setCornerRadius(inner / 2.);
        view.addSubview(&backing);
        let size = (area.height * 0.55).clamp(11., 16.);
        let font = NSFont::systemFontOfSize(size);
        let shown = width(&field.value, &font, mtm).min(room);
        let ink = line(&field.value, &font, &hex(GHOST), mtm);
        centred(&ink, INSET - 2., shown + 4., area.height, size);
        (ink, area.x + INSET + shown)
    } else {
        let ink = NSTextField::wrappingLabelWithString(&NSString::from_str(&field.value), mtm);
        ink.setFont(Some(&NSFont::systemFontOfSize(BODY_FONT)));
        ink.setTextColor(Some(&hex(GHOST)));
        ink.setFrame(NSRect::new(
            NSPoint::new(INSET - 2., INSET / 2.),
            NSSize::new(room, (area.height - INSET / 2.).max(0.)),
        ));
        (ink, area.x + INSET)
    };
    view.addSubview(&ink);
    panel.orderFrontRegardless();
    Ghost { panel, end, ink }
}

pub(crate) fn file(area: &Area, name: &str, to: &str, mtm: MainThreadMarker) -> Ghost {
    let font = NSFont::systemFontOfSize(FILE_FONT);
    let destination = format!("→ {to}");
    let shown = width(&destination, &font, mtm);
    let x = if area.height < SINGLE_LINE {
        area.x + width(name, &font, mtm) + 6.
    } else {
        area.x + (area.width - shown) / 2.
    };
    let height = area.height.min(SINGLE_LINE);
    let y = area.y + (area.height - height) / 2.;
    let panel = overlay(frame(x, y, shown + 6., height, mtm), mtm);
    let faint = NSColor::colorWithSRGBRed_green_blue_alpha(1., 1., 1., 0.78);
    let ink = line(&destination, &font, &faint, mtm);
    centred(&ink, 0., shown + 4., height, FILE_FONT);
    panel.contentView().unwrap().addSubview(&ink);
    panel.orderFrontRegardless();
    Ghost {
        panel,
        end: x + shown,
        ink,
    }
}
