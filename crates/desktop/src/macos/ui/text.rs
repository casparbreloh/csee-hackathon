use super::{Area, ghost::overlay};
use carry_agent::Field;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSColor, NSFont, NSPanel, NSTextField};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

const SINGLE_LINE: f64 = 36.;
const BODY_SIZE: f64 = 13.;
const INSET: f64 = 6.;

fn size(area: &Area) -> f64 {
    if area.height < SINGLE_LINE {
        (area.height * 0.55).clamp(11., 16.)
    } else {
        BODY_SIZE
    }
}

fn ghost(area: &Area, field: &Field, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let indigo =
        NSColor::colorWithSRGBRed_green_blue_alpha(79. / 255., 70. / 255., 229. / 255., 1.);
    let ink = if field.guessed {
        NSColor::colorWithSRGBRed_green_blue_alpha(0.42, 0.44, 0.52, 1.)
    } else {
        indigo.clone()
    };
    let tint = NSColor::colorWithSRGBRed_green_blue_alpha(238. / 255., 240. / 255., 1., 0.94);
    let ghost = overlay(area, mtm);
    let view = ghost.contentView().unwrap();
    let layer: Retained<objc2_quartz_core::CALayer> = view.layer().unwrap();
    layer.setBackgroundColor(Some(&tint.CGColor()));
    layer.setBorderWidth(1.5);
    layer.setBorderColor(Some(&indigo.CGColor()));
    layer.setCornerRadius(4.);
    let size = size(area);
    let width = (area.width - 2. * INSET).max(0.);
    let frame = if area.height < SINGLE_LINE {
        let line = (size * 1.3).min(area.height);
        NSRect::new(
            NSPoint::new(INSET, (area.height - line) / 2.),
            NSSize::new(width, line),
        )
    } else {
        NSRect::new(
            NSPoint::new(INSET, INSET / 2.),
            NSSize::new(width, (area.height - INSET).max(0.)),
        )
    };
    let text = NSTextField::wrappingLabelWithString(&NSString::from_str(&field.value), mtm);
    text.setFont(Some(&NSFont::systemFontOfSize(size)));
    text.setTextColor(Some(&ink));
    text.setFrame(frame);
    view.addSubview(&text);
    ghost.orderFrontRegardless();
    ghost
}

pub(crate) fn ghost_text(
    fields: &[(Area, &Field)],
    mtm: MainThreadMarker,
) -> Vec<Retained<NSPanel>> {
    fields
        .iter()
        .map(|(area, field)| ghost(area, field, mtm))
        .collect()
}
