use super::{
    Card,
    draw::{label, panel, rgb},
};
use carry_agent::Cell;
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSPanel, NSScreen, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(crate) use carry_desktop::locate::Area;

pub(crate) fn overlay(area: &Area, mtm: MainThreadMarker) -> Retained<NSPanel> {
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

pub(crate) fn warm(mtm: MainThreadMarker) {
    let far = Area {
        x: -20000.,
        y: -20000.,
        width: 90.,
        height: 25.,
    };
    let card = Card::receipt("Carry", true);
    let panels = [
        shade(&far, "Carry", true, mtm),
        panel(NSPoint::new(far.x, far.y), &card, mtm),
    ];
    for panel in panels {
        panel.orderOut(None);
    }
}

pub(crate) fn ghost(
    cell: &Area,
    value: &str,
    chip: &[String],
    mtm: MainThreadMarker,
) -> Vec<Retained<NSPanel>> {
    vec![shade(cell, value, false, mtm), note(cell, chip, mtm)]
}

pub(crate) fn ghost_cells(
    cells: &[(Area, &Cell)],
    mtm: MainThreadMarker,
) -> Vec<Retained<NSPanel>> {
    cells
        .iter()
        .map(|(area, cell)| shade(area, &cell.value, cell.guessed, mtm))
        .collect()
}

fn shade(cell: &Area, value: &str, guessed: bool, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let indigo = rgb(79. / 255., 70. / 255., 229. / 255.);
    let tint = NSColor::colorWithSRGBRed_green_blue_alpha(238. / 255., 240. / 255., 1., 1.);
    let ghost = overlay(cell, mtm);
    let view = ghost.contentView().unwrap();
    let layer: Retained<objc2_quartz_core::CALayer> = view.layer().unwrap();
    layer.setBackgroundColor(Some(&tint.CGColor()));
    layer.setBorderWidth(2.);
    layer.setBorderColor(Some(&indigo.CGColor()));
    let size = (cell.height * 0.34).clamp(11., 24.);
    let mark = if guessed { size * 1.2 } else { 0. };
    let ink = if guessed {
        rgb(0.42, 0.44, 0.52)
    } else {
        indigo.clone()
    };
    label(
        &view,
        value,
        NSRect::new(
            NSPoint::new(8., (cell.height - size * 1.3) / 2.),
            NSSize::new((cell.width - 12. - mark).max(0.), size * 1.3),
        ),
        size,
        &ink,
        mtm,
    );
    if guessed {
        label(
            &view,
            "?",
            NSRect::new(
                NSPoint::new(cell.width - 4. - mark, (cell.height - size * 1.3) / 2.),
                NSSize::new(mark, size * 1.3),
            ),
            size,
            &rgb(0.85, 0.47, 0.02),
            mtm,
        );
    }
    ghost.orderFrontRegardless();
    ghost
}

pub(crate) fn chip_width(chip: &[String]) -> f64 {
    chip.iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0) as f64
        * 6.6
        + 24.
}

pub(crate) fn note(above: &Area, chip: &[String], mtm: MainThreadMarker) -> Retained<NSPanel> {
    let width = chip_width(chip);
    let height = 12. + 17. * chip.len() as f64;
    let screen = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    let below = above.y + above.height + 6.;
    let area = Area {
        x: above.x,
        y: if below + height > screen {
            (above.y - height - 6.).max(0.)
        } else {
            below
        },
        width: width.max(above.width.min(420.)),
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
    note
}
