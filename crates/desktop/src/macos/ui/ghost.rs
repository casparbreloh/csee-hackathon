use super::draw::{displays, frame, hex, overlay, text_field};
use carry_agent::{Cell, Field};
use carry_desktop::marker::{INSET, Placed, Rect, SINGLE_LINE, Spot, fits_inline, lines, place};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSColor, NSFont, NSPanel, NSTextField, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

const GHOST: u32 = 0x80829c;
const GUESS: u32 = 0xe08a00;
const FILE_FONT: f64 = 13.;
const BODY_FONT: f64 = 13.;
const BACKING: f64 = 3.;
const LABEL_INSET: f64 = 2.;

pub(crate) struct Ghost {
    pub(crate) panel: Retained<NSPanel>,
    pub(crate) at: Placed,
}

impl Ghost {
    fn new(
        panel: Retained<NSPanel>,
        spot: Spot,
        line: Rect,
        mtm: MainThreadMarker,
    ) -> Option<Self> {
        let at = place(spot, line, &displays(mtm))?;
        Some(Self { panel, at })
    }
}

fn measured(label: &NSTextField) -> f64 {
    label.sizeToFit();
    (label.frame().size.width - 2. * LABEL_INSET).max(0.)
}

fn centre(label: &NSTextField, x: f64, y: f64, height: f64) {
    let size = label.frame().size;
    label.setFrameOrigin(NSPoint::new(
        x - LABEL_INSET,
        y + (height - size.height) / 2.,
    ));
}

fn fitted(
    value: &str,
    room: f64,
    rows: usize,
    font: &NSFont,
    mtm: MainThreadMarker,
) -> Vec<String> {
    let probe = text_field("", font, mtm);
    lines(value, room, rows, |text| {
        probe.setStringValue(&NSString::from_str(text));
        measured(&probe)
    })
}

pub(crate) fn cell(area: &Rect, cell: &Cell, mtm: MainThreadMarker) -> Option<Ghost> {
    let room = area.room(&displays(mtm))?;
    let size = (area.height * 0.34).clamp(11., 24.);
    let font = NSFont::systemFontOfSize(size);
    let height = (room.height - 2.).max(1.);
    let panel = overlay(
        frame(
            area.x + 1.,
            area.y + 1.,
            (area.width - 2.).max(1.),
            height,
            mtm,
        ),
        mtm,
    );
    let view = panel.contentView()?;
    if cell
        .before
        .as_deref()
        .is_some_and(|before| !before.trim().is_empty())
    {
        view.layer()?
            .setBackgroundColor(Some(&NSColor::whiteColor().CGColor()));
    }
    let guess = cell
        .guessed
        .then(|| text_field("?", &NSFont::boldSystemFontOfSize(size * 0.8), mtm));
    let mark = guess.as_ref().map_or(0., |label| measured(label) + 2.);
    let ink = text_field(&cell.value, &font, mtm);
    ink.setTextColor(Some(&hex(GHOST)));
    let shown = measured(&ink);
    if !fits_inline(&cell.value, shown, room.width - mark) {
        return None;
    }
    centre(&ink, INSET - 1., 0., height);
    view.addSubview(&ink);
    if let Some(guess) = guess {
        guess.setTextColor(Some(&hex(GUESS)));
        centre(&guess, INSET + shown + 1., 0., height);
        view.addSubview(&guess);
    }
    Ghost::new(
        panel,
        Spot::Cell,
        Rect {
            width: shown + mark,
            ..room
        },
        mtm,
    )
}

pub(crate) fn text(area: &Rect, field: &Field, mtm: MainThreadMarker) -> Option<Ghost> {
    field_text(area, &field.value, false, None, mtm)
}

pub(crate) fn suffix(
    area: &Rect,
    value: &str,
    typography: Option<(super::super::text::caret::Typeface, char)>,
    mtm: MainThreadMarker,
) -> Option<Ghost> {
    let font = typography.and_then(|(face, last)| {
        let name = NSString::from_str(&face.name);
        let base = NSFont::fontWithName_size(&name, face.points)?;
        let width = measured(&text_field(&last.to_string(), &base, mtm));
        let size = face.size(width, area.height)?;
        NSFont::fontWithName_size(&name, size)
    });
    field_text(area, value, true, font, mtm)
}

fn field_text(
    area: &Rect,
    value: &str,
    exact: bool,
    editor_font: Option<Retained<NSFont>>,
    mtm: MainThreadMarker,
) -> Option<Ghost> {
    let room = area.room(&displays(mtm))?;
    let panel = overlay(frame(area.x, area.y, area.width, room.height, mtm), mtm);
    let view = panel.contentView()?;
    let spot = Spot::text(area);
    let single = spot == Spot::Field;
    if single && !exact {
        let inner = (room.height - 2. * BACKING).max(1.);
        let backing = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(BACKING, BACKING),
                NSSize::new((area.width - 2. * BACKING).max(1.), inner),
            ),
        );
        backing.setWantsLayer(true);
        let layer = backing.layer()?;
        layer.setBackgroundColor(Some(&NSColor::whiteColor().CGColor()));
        layer.setCornerRadius(inner / 2.);
        view.addSubview(&backing);
    }
    let size = if exact {
        (area.height * 0.90).clamp(11., 24.)
    } else if single {
        (area.height * 0.55).clamp(11., 16.)
    } else {
        BODY_FONT
    };
    let font = editor_font.unwrap_or_else(|| NSFont::systemFontOfSize(size));
    let (top, height, rows) = if single {
        (0., room.height, 1)
    } else {
        let probe = text_field("Mg", &font, mtm);
        probe.sizeToFit();
        let height = probe.frame().size.height.max(1.);
        (BACKING, height, ((room.height - BACKING) / height) as usize)
    };
    let values = fitted(value, room.width, rows, &font, mtm);
    if exact && (!single || values.as_slice() != [value]) {
        return None;
    }
    let mut last = None;
    for (row, value) in values.iter().enumerate() {
        let label = text_field(value, &font, mtm);
        label.setTextColor(Some(&hex(GHOST)));
        let width = measured(&label);
        let y = top + row as f64 * height;
        centre(&label, INSET, room.height - y - height, height);
        view.addSubview(&label);
        last = Some(Rect {
            x: room.x,
            y: room.y + y,
            width,
            height,
        });
    }
    Ghost::new(panel, spot, last?, mtm)
}

pub(crate) fn file(area: &Rect, name: &str, to: &str, mtm: MainThreadMarker) -> Option<Ghost> {
    let font = NSFont::systemFontOfSize(FILE_FONT);
    let destination = format!("→ {to}");
    let ink = text_field(&destination, &font, mtm);
    let shown = measured(&ink);
    let x = if area.height < SINGLE_LINE {
        area.x + measured(&text_field(name, &font, mtm)) + INSET
    } else {
        area.x + (area.width - shown) / 2.
    };
    let height = area.height.min(SINGLE_LINE);
    let y = area.y + (area.height - height) / 2.;
    let room = Rect {
        x: x - INSET,
        y,
        width: shown + 2. * INSET,
        height,
    }
    .room(&displays(mtm))?;
    if room.width < shown {
        let value = fitted(&destination, room.width, 1, &font, mtm).pop()?;
        ink.setStringValue(&NSString::from_str(&value));
    }
    let shown = measured(&ink);
    let height = room.height;
    let panel = overlay(
        frame(x - LABEL_INSET, y, shown + 2. * LABEL_INSET, height, mtm),
        mtm,
    );
    ink.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
        1., 1., 1., 0.78,
    )));
    centre(&ink, LABEL_INSET, 0., height);
    panel.contentView()?.addSubview(&ink);
    Ghost::new(
        panel,
        Spot::File,
        Rect {
            width: shown,
            ..room
        },
        mtm,
    )
}
